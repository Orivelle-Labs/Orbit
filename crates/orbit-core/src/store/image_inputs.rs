use super::*;
use crate::images::{InputRecord, TaskSnapshot};
use std::{collections::HashSet, io::ErrorKind};

/// Drafts belong to this webview session. Task ownership is rebuilt from the
/// durable snapshots once, then updated in the same transaction as each task.
/// A TEMP table leaves the on-disk schema and rollback copies unchanged.
pub(super) fn initialize(db: &Connection) -> Result<()> {
    db.execute_batch(
        "CREATE TEMP TABLE input_owners(
             input_id TEXT NOT NULL, owner TEXT NOT NULL,
             PRIMARY KEY(input_id,owner)
         ) WITHOUT ROWID;
         CREATE INDEX temp.input_owner_tasks ON input_owners(owner);
         CREATE TEMP VIEW retained_task_inputs AS
             SELECT json_extract(material.value,'$.view.id') AS input_id, t.id AS owner
             FROM records t, json_each(json_insert(
                 coalesce(json_extract(t.payload,'$.inputs'),'[]'),
                 '$[#]',json_extract(t.payload,'$.mask'),
                 '$[#]',json_extract(t.payload,'$.markup')
             )) material
             WHERE t.kind='task-snapshot' AND material.type='object' AND (
                 json_extract(t.payload,'$.task.state') IN ('queued','sending','waiting','saving')
                 OR json_extract(t.payload,'$.task.local_save_available')=1
                 OR EXISTS (
                     SELECT 1 FROM json_each(t.payload,'$.task.image_ids') saved
                     JOIN records h ON h.kind='image' AND h.id=saved.value
                     WHERE json_extract(h.payload,'$.task_id')=t.id
                 )
             );",
    )
    .map_err(|_| fail("database_unavailable"))
}

pub(super) fn claim_draft(tx: &Transaction<'_>, id: &str) -> Result<()> {
    tx.execute("INSERT INTO input_owners VALUES(?1,'draft')", [id])
        .map_err(|_| fail("database_unavailable"))?;
    Ok(())
}

pub(super) fn track_task(tx: &Transaction<'_>, snapshot: &TaskSnapshot) -> Result<()> {
    if snapshot.materials().next().is_none() {
        return Ok(());
    }
    let task = &snapshot.task;
    tx.execute("DELETE FROM input_owners WHERE owner=?1", [&task.id])
        .map_err(|_| fail("database_unavailable"))?;
    // Staging can assign output IDs before any history file is saved. Only
    // actual history rows or a live/retryable task retain the original inputs.
    tx.execute(
        "INSERT OR IGNORE INTO input_owners SELECT * FROM retained_task_inputs WHERE owner=?1",
        [&task.id],
    )
    .map_err(|_| fail("database_unavailable"))?;
    Ok(())
}

impl Store {
    /// Called once by the running application, after interrupted saves were
    /// checked. Update validation and the read-only helper never collect files.
    pub(crate) fn recover_image_inputs(&self) -> Result<()> {
        let _files = self.image_files_lock()?;
        let root = self.root.join("inputs");
        check_directory(&root)?;
        let ids = self.query_strings("SELECT id FROM records WHERE kind='input'", [])?;
        let mut entries = fs::read_dir(&root)
            .map_err(|_| fail("local_storage_unavailable"))?
            .peekable();
        if ids.is_empty() && entries.peek().is_none() {
            return Ok(());
        }
        self.db
            .lock()
            .map_err(|_| fail("database_unavailable"))?
            .execute(
                "INSERT OR IGNORE INTO input_owners SELECT * FROM retained_task_inputs",
                [],
            )
            .map_err(|_| fail("database_unavailable"))?;
        // A process can stop after the file was copied but before the input
        // transaction committed. Only the importer owns UUID-v4 raster names.
        let known: HashSet<_> = ids.iter().map(String::as_str).collect();
        for entry in entries {
            let entry = entry.map_err(|_| fail("local_storage_unavailable"))?;
            let name = entry.file_name();
            if let Some(name) = name.to_str()
                && let Some((id, _)) = name.split_once('.')
                && !known.contains(id)
                && owned_name(id, name)
                && self.unclaimed(id)?
                && let Err(error) = self.remove_input_files(id, name)
            {
                eprintln!("Orbit abandoned image cleanup: {}", error.code);
            }
        }
        // A locked file must not block startup or postpone unrelated cleanup.
        for id in self.query_strings(
            "SELECT id FROM records WHERE kind='input'
             AND NOT EXISTS(SELECT 1 FROM input_owners WHERE input_id=records.id)",
            [],
        )? {
            if let Err(error) = self.collect_input(&id) {
                eprintln!("Orbit image input cleanup: {}", error.code);
            }
        }
        Ok(())
    }

    pub(crate) fn release_drafts(
        &self,
        account: &str,
        connection: &str,
        ids: &[String],
    ) -> Result<()> {
        let _files = self.image_files_lock()?;
        // Validate the entire batch before dropping any ownership. A late UI
        // response can release the previous account's own IDs after a switch.
        for id in ids {
            crate::identity::validate_uuid(id)?;
            if let Some(input) = self.get::<InputRecord>("input", id)?
                && (input.account_id != account
                    || input.connection_id != connection
                    || input.view.id != *id)
            {
                return Err(fail("input_scope_mismatch"));
            }
        }
        self.release_drafts_locked(ids)
    }

    pub(crate) fn release_all_drafts(&self) -> Result<()> {
        let _files = self.image_files_lock()?;
        let ids =
            self.query_strings("SELECT input_id FROM input_owners WHERE owner='draft'", [])?;
        self.release_drafts_locked(&ids)
    }

    fn release_drafts_locked(&self, ids: &[String]) -> Result<()> {
        if ids.is_empty() {
            return Ok(());
        }
        {
            let mut db = self.db.lock().map_err(|_| fail("database_unavailable"))?;
            let tx = db.transaction().map_err(|_| fail("database_unavailable"))?;
            for id in ids {
                tx.execute(
                    "DELETE FROM input_owners WHERE input_id=?1 AND owner='draft'",
                    [id],
                )
                .map_err(|_| fail("database_unavailable"))?;
            }
            tx.commit().map_err(|_| fail("database_unavailable"))?;
        }
        // A locked file must not prevent independent items from being freed.
        let mut result = Ok(());
        for id in ids {
            result = result.and(self.collect_input(id));
        }
        result
    }

    pub(crate) fn collect_task_inputs(&self, snapshot: &TaskSnapshot) -> Result<()> {
        if snapshot.materials().next().is_none()
            || snapshot.task.local_save_available
            || matches!(
                snapshot.task.state.as_str(),
                "queued" | "sending" | "waiting" | "saving"
            )
        {
            return Ok(());
        }
        let _files = self.image_files_lock()?;
        for input in snapshot.materials() {
            self.collect_input(&input.view.id)?;
        }
        Ok(())
    }

    fn unclaimed(&self, id: &str) -> Result<bool> {
        self.db
            .lock()
            .map_err(|_| fail("database_unavailable"))?
            .query_row(
                "SELECT NOT EXISTS(SELECT 1 FROM input_owners WHERE input_id=?1)
                AND NOT EXISTS(SELECT 1 FROM records WHERE kind='image' AND id=?1)",
                [id],
                |row| row.get(0),
            )
            .map_err(|_| fail("database_unavailable"))
    }

    fn collect_input(&self, id: &str) -> Result<()> {
        if self.unclaimed(id)?
            && let Some(input) = self.get::<InputRecord>("input", id)?
        {
            if input.view.id != id || !owned_name(id, &input.file_name) {
                return Err(fail("local_metadata_invalid"));
            }
            // Keep metadata until both deletions succeed, so a failed deletion
            // or an interruption is retried on the next launch.
            self.remove_input_files(id, &input.file_name)?;
            self.delete("input", id)?;
        }
        Ok(())
    }

    fn remove_input_files(&self, id: &str, name: &str) -> Result<()> {
        let previews = self.root.join("previews");
        let inputs = self.root.join("inputs");
        check_directory(&previews)?;
        check_directory(&inputs)?;
        for path in [previews.join(format!("{id}.png")), inputs.join(name)] {
            match fs::symlink_metadata(&path) {
                Ok(meta) if meta.is_file() => {
                    fs::remove_file(path).map_err(|_| fail("local_delete_failed"))?;
                }
                Err(e) if e.kind() == ErrorKind::NotFound => {}
                _ => return Err(fail("local_delete_failed")),
            }
        }
        Ok(())
    }
}

fn owned_name(id: &str, name: &str) -> bool {
    uuid::Uuid::parse_str(id).is_ok_and(|v| v.get_version_num() == 4 && v.to_string() == id)
        && name
            .split_once('.')
            .is_some_and(|(stem, ext)| stem == id && matches!(ext, "png" | "jpg" | "webp"))
}

fn check_directory(path: &Path) -> Result<()> {
    if fs::symlink_metadata(path).is_ok_and(|m| m.is_dir()) {
        return Ok(());
    }
    Err(fail("local_storage_unavailable"))
}
