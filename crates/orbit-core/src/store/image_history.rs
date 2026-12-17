use super::*;
use crate::{identity::sha256, images::media_preview_url_with_token};
use std::collections::HashSet;

const PAGE_SIZE: usize = 48;

/// Ephemeral only. The runtime nonce changes on restart. The DB lock always
/// comes first, so a reader cannot pair a page with another commit's key.
#[derive(Default)]
pub(super) struct HistoryState {
    generation: u64,
    pending: HashSet<String>,
}

impl Store {
    /// Diagnostics are explicit and still report the complete scoped count.
    /// Avoid a count (and its JSON scan) on every state notification.
    pub(crate) fn diagnostic_task_count(&self, view: &BootstrapView) -> Result<usize> {
        if view.image_page.next_tasks.is_none() {
            return Ok(view.tasks.len());
        }
        let active = view
            .connections
            .iter()
            .find(|r| Some(&r.id) == view.active_connection_id.as_ref())
            .ok_or_else(|| fail("connection_unavailable"))?;
        self.db.lock().map_err(|_| fail("database_unavailable"))?
            .query_row(
                "SELECT count(*) FROM records s JOIN records t ON t.kind='task' AND t.id=s.id AND t.scope=s.scope
                 WHERE s.kind='task-snapshot' AND s.scope=?1 AND json_extract(s.payload,'$.panel_origin')=?2",
                params![active.account_id,active.panel_origin], |row| row.get(0))
            .map_err(|_| fail("database_unavailable"))
    }

    pub(super) fn history_changed(&self, kind: &str) {
        if matches!(kind, "task" | "task-snapshot" | "image") {
            self.history
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .generation += 1;
        }
    }

    // Startup already identifies pending rows for crash recovery. Keep active
    // and retryable tasks visible even when they precede the first page.
    pub(super) fn track_task(&self, task: &TaskView) {
        let mut history = self.history.lock().unwrap_or_else(|e| e.into_inner());
        history.generation += 1;
        if task.local_save_available
            || matches!(
                task.state.as_str(),
                "queued" | "sending" | "waiting" | "saving"
            )
        {
            history.pending.insert(task.id.clone());
        } else {
            history.pending.remove(&task.id);
        }
    }

    pub(crate) fn bootstrap_snapshot(&self) -> Result<(Snapshot, ImageHistoryPage)> {
        let (control, page) = self.read_image_page(None)?;
        Ok((control.ok_or_else(|| fail("database_unavailable"))?, page))
    }

    pub(crate) fn image_history_page(
        &self,
        request: &ImagePageRequest,
    ) -> Result<ImageHistoryPage> {
        Ok(self.read_image_page(Some(request))?.1)
    }

    fn read_image_page(
        &self,
        request: Option<&ImagePageRequest>,
    ) -> Result<(Option<Snapshot>, ImageHistoryPage)> {
        let mut db = self.db.lock().map_err(|_| fail("database_unavailable"))?;
        let tx = db.transaction().map_err(|_| fail("database_unavailable"))?;
        let control = if request.is_none() {
            Some(Self::snapshot_in(&tx, SnapshotKind::Control)?)
        } else {
            None
        };
        let Some(scope) = Self::preview_scope_in(&tx)? else {
            return if request.is_some() {
                Err(fail("session_expired"))
            } else {
                Ok((control, ImageHistoryPage::default()))
            };
        };
        let mut page = ImageHistoryPage::default();
        let history = self
            .history
            .lock()
            .map_err(|_| fail("database_unavailable"))?;
        page.image_page.key =
            sha256(format!("image-page-v1/{}/{}", scope.token, history.generation).as_bytes());
        let mut before = i64::MAX;
        if let Some(request) = request {
            if request.key != page.image_page.key {
                return Err(fail("image_history_changed"));
            }
            before = request
                .cursor
                .parse()
                .ok()
                .filter(|n: &i64| *n > 0)
                .ok_or_else(|| fail("invalid_image_cursor"))?;
        }
        let mut related = if request.is_none() {
            history.pending.clone()
        } else {
            HashSet::new()
        };
        drop(history);
        // Page the streams independently: even a long run of failed tasks
        // must not push all saved images out of the first gallery page.
        if request.is_none_or(|r| matches!(r.kind, ImagePageKind::Tasks)) {
            (page.tasks, page.image_page.next_tasks) = read_page(
                &tx,
                &scope,
                before,
                "SELECT s.rowid,t.payload FROM records s CROSS JOIN records t
                 WHERE s.kind='task-snapshot' AND s.scope=?1 AND s.rowid<?3
                 AND json_extract(s.payload,'$.panel_origin')=?2
                 AND t.kind='task' AND t.id=s.id AND t.scope=s.scope
                 ORDER BY s.rowid DESC LIMIT ?4",
            )?;
        }
        if request.is_none_or(|r| matches!(r.kind, ImagePageKind::Images)) {
            (page.image_history, page.image_page.next_images) = read_page(&tx, &scope, before,
                "SELECT i.rowid,i.payload FROM records i CROSS JOIN records s CROSS JOIN records t
                 WHERE i.kind='image' AND i.scope=?1 AND i.rowid<?3
                 AND s.kind='task-snapshot' AND s.id=json_extract(i.payload,'$.task_id') AND s.scope=i.scope
                 AND json_extract(s.payload,'$.panel_origin')=?2
                 AND t.kind='task' AND t.id=s.id AND t.scope=s.scope
                 ORDER BY i.rowid DESC LIMIT ?4")?;
        }
        related.extend(page.image_history.iter().map(|image| image.task_id.clone()));
        for task in &page.tasks {
            related.remove(&task.id);
        }
        page.image_page.related_tasks = read_related(
            &tx,
            &scope,
            &related,
            "SELECT t.payload FROM json_each(?3) ids CROSS JOIN records s CROSS JOIN records t
             WHERE s.kind='task-snapshot' AND s.id=ids.value AND s.scope=?1
             AND json_extract(s.payload,'$.panel_origin')=?2
             AND t.kind='task' AND t.id=s.id AND t.scope=s.scope ORDER BY s.rowid DESC",
        )?;
        // Only actual local rows count as saved. The task may have staged
        // IDs without files, or have siblings on the opposite side of a page.
        let tasks = page.tasks.iter().chain(&page.image_page.related_tasks);
        let mut siblings: HashSet<_> = tasks
            .clone()
            .flat_map(|task| task.image_ids.iter().cloned())
            .collect();
        for image in &page.image_history {
            siblings.remove(&image.id);
        }
        page.image_page.related_images = read_related(&tx, &scope, &siblings,
            "SELECT i.payload FROM json_each(?3) ids CROSS JOIN records i CROSS JOIN records s
             WHERE i.kind='image' AND i.id=ids.value AND i.scope=?1
             AND s.kind='task-snapshot' AND s.id=json_extract(i.payload,'$.task_id') AND s.scope=i.scope
             AND json_extract(s.payload,'$.panel_origin')=?2 ORDER BY i.rowid DESC")?;
        tx.commit().map_err(|_| fail("database_unavailable"))?;
        drop(db);
        let owners: HashSet<_> = tasks
            .filter(|task| task.account_id == scope.account_id)
            .map(|task| &task.id)
            .collect();
        if owners.len() != page.tasks.len() + page.image_page.related_tasks.len() {
            return Err(fail("account_scope_mismatch"));
        }
        for image in page
            .image_history
            .iter_mut()
            .chain(&mut page.image_page.related_images)
        {
            if image.account_id != scope.account_id || !owners.contains(&image.task_id) {
                return Err(fail("account_scope_mismatch"));
            }
            let previews = self.root.join("previews");
            let animated =
                image.mime == "image/gif" && previews.join(format!("{}.gif", image.id)).is_file();
            image.preview_url = if animated || previews.join(format!("{}.png", image.id)).is_file()
            {
                media_preview_url_with_token(&image.id, &scope.token, animated).ok()
            } else {
                None
            };
        }
        Ok((control, page))
    }
}

fn read_page<T: DeserializeOwned>(
    tx: &Transaction<'_>,
    scope: &PreviewScope,
    before: i64,
    sql: &str,
) -> Result<(Vec<T>, Option<String>)> {
    let mut stmt = tx.prepare(sql).map_err(|_| fail("database_unavailable"))?;
    let mut rows = stmt
        .query(params![
            scope.account_id,
            scope.origin,
            before,
            PAGE_SIZE + 1
        ])
        .map_err(|_| fail("database_unavailable"))?;
    let mut items = Vec::new();
    let mut last = before;
    while let Some(row) = rows.next().map_err(|_| fail("database_unavailable"))? {
        if items.len() == PAGE_SIZE {
            return Ok((items, Some(last.to_string())));
        }
        last = row.get(0).map_err(|_| fail("database_unavailable"))?;
        let raw: String = row.get(1).map_err(|_| fail("database_unavailable"))?;
        items.push(serde_json::from_str(&raw).map_err(|_| fail("local_metadata_invalid"))?);
    }
    Ok((items, None))
}

fn read_related<T: DeserializeOwned>(
    tx: &Transaction<'_>,
    scope: &PreviewScope,
    ids: &HashSet<String>,
    sql: &str,
) -> Result<Vec<T>> {
    if ids.is_empty() {
        return Ok(vec![]);
    }
    let keys = serde_json::to_string(ids).map_err(|_| fail("serialization_failed"))?;
    let mut stmt = tx.prepare(sql).map_err(|_| fail("database_unavailable"))?;
    stmt.query_map(params![scope.account_id, scope.origin, keys], |row| {
        row.get::<_, String>(0)
    })
    .map_err(|_| fail("database_unavailable"))?
    .map(|raw| {
        serde_json::from_str(&raw.map_err(|_| fail("database_unavailable"))?)
            .map_err(|_| fail("local_metadata_invalid"))
    })
    .collect()
}
