mod image_inputs;
use crate::{
    dto::*,
    error::{Result, fail},
    identity::{HelperBinding, Installation},
};
use rusqlite::{Connection, OpenFlags, OptionalExtension, Transaction, params};
use serde::{Serialize, de::DeserializeOwned};
use std::collections::HashMap;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
};

pub struct Store {
    pub root: PathBuf,
    db: Mutex<Connection>,
    image_files: Mutex<()>,
}
pub struct Snapshot {
    records: Vec<(String, String, String, String)>,
    pub meta: HashMap<String, String>,
    pub revision: u64,
}
enum SnapshotKind {
    Full,
    Control,
    Activation,
}
const RETIRE_BACKUPS: &str = "migration/retire_configuration_backups/v1";
const SCOPED_LIST: &str =
    "SELECT payload FROM records WHERE kind=?1 AND scope=?2 ORDER BY rowid DESC";
pub struct PreviewScope {
    pub token: String,
    pub origin: String,
    pub account_id: String,
    pub installation_id: String,
    pub connection_id: String,
    pub connection_revision: u64,
}
pub fn preview_scope_token(
    nonce: &str,
    origin: &str,
    account_id: &str,
    installation_id: &str,
    connection_id: &str,
    revision: u64,
) -> String {
    crate::identity::sha256(format!("orbit-preview-v1\n{nonce}\n{origin}\n{account_id}\n{installation_id}\n{connection_id}\n{revision}\n").as_bytes())
}
impl Snapshot {
    #[cfg(test)]
    pub(crate) fn record_bytes(&self) -> usize {
        self.records.iter().map(|row| row.3.len()).sum()
    }
    pub fn get<T: DeserializeOwned>(&self, kind: &str, id: &str) -> Result<Option<T>> {
        self.records
            .iter()
            .find(|r| r.0 == kind && r.1 == id)
            .map(|r| serde_json::from_str(&r.3).map_err(|_| fail("local_metadata_invalid")))
            .transpose()
    }
    pub fn list<T: DeserializeOwned>(&self, kind: &str, scope: Option<&str>) -> Result<Vec<T>> {
        self.records
            .iter()
            .filter(|r| r.0 == kind && scope.is_none_or(|scope| r.2 == scope))
            .map(|r| serde_json::from_str(&r.3).map_err(|_| fail("local_metadata_invalid")))
            .collect()
    }
}
pub fn private_directory(path: &Path) -> Result<()> {
    if fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink() || !m.is_dir()) {
        return Err(fail("local_storage_unavailable"));
    }
    fs::create_dir_all(path)
        .inspect_err(|error| {
            eprintln!(
                "Orbit could not create a private directory ({}).",
                error.kind()
            )
        })
        .map_err(|_| fail("local_storage_unavailable"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))
            .map_err(|_| fail("local_storage_unavailable"))?;
    }
    #[cfg(windows)]
    windows_private_acl(path, true)?;
    Ok(())
}
pub fn private_file(path: &Path) -> Result<()> {
    if fs::symlink_metadata(path).is_ok_and(|m| !m.is_file() || m.file_type().is_symlink()) {
        return Err(fail("local_storage_unavailable"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))
            .map_err(|_| fail("local_storage_unavailable"))?;
    }
    #[cfg(windows)]
    windows_private_acl(path, false)?;
    let _ = path;
    Ok(())
}
#[cfg(windows)]
fn windows_private_acl(path: &Path, directory: bool) -> Result<()> {
    crate::windows_fs::make_private(path, directory).map_err(|_| fail("local_storage_unavailable"))
}
impl Store {
    pub fn open(root: &Path) -> Result<Self> {
        crate::update_recovery::ensure_ready(root)?;
        Self::open_inner(root, true)
    }
    pub(crate) fn open_for_update_validation(root: &Path) -> Result<Self> {
        crate::update_recovery::ensure_ready(root)?;
        Self::open_inner(root, false)
    }
    fn open_inner(root: &Path, recover_tasks: bool) -> Result<Self> {
        private_directory(root)?;
        for name in [
            "images",
            "previews",
            "inputs",
            "pending-save",
            "journals",
            "locks",
            "updates",
        ] {
            private_directory(&root.join(name))?;
        }
        let path = root.join("orbit.sqlite3");
        let mut db = Connection::open(&path).map_err(|_| fail("local_storage_unavailable"))?;
        let version: i64 = db
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(|_| fail("database_unavailable"))?;
        if version > 1 {
            return Err(fail("database_schema_newer"));
        }
        db.execute_batch("PRAGMA foreign_keys=ON; PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL; PRAGMA busy_timeout=5000;").map_err(|_| fail("database_unavailable"))?;
        if version == 0 {
            let tx = db.transaction().map_err(|_| fail("database_unavailable"))?;
            tx.execute_batch("CREATE TABLE records(kind TEXT NOT NULL,id TEXT NOT NULL,scope TEXT NOT NULL,payload TEXT NOT NULL CHECK(json_valid(payload)),PRIMARY KEY(kind,id)) STRICT; CREATE INDEX records_scope ON records(kind,scope); CREATE TABLE meta(key TEXT PRIMARY KEY,value TEXT NOT NULL) STRICT; PRAGMA user_version=1;").map_err(|_| fail("database_migration_failed"))?;
            tx.commit().map_err(|_| fail("database_migration_failed"))?;
        }
        image_inputs::initialize(&db)?;
        private_file(&path)?;
        for suffix in ["-wal", "-shm"] {
            let p = root.join(format!("orbit.sqlite3{suffix}"));
            if p.exists() {
                private_file(&p)?;
            }
        }
        let store = Self {
            root: root.to_path_buf(),
            db: Mutex::new(db),
            image_files: Mutex::new(()),
        };
        store
            .db
            .lock()
            .map_err(|_| fail("database_unavailable"))?
            .execute(
                "INSERT OR IGNORE INTO meta(key,value) VALUES('state_revision','1')",
                [],
            )
            .map_err(|_| fail("database_unavailable"))?;
        // Never replay a network task after a crash or process exit.
        for id in if recover_tasks {
            store.pending_task_ids(true)?
        } else {
            Vec::new()
        } {
            let mut task = store
                .get::<TaskView>("task", &id)?
                .ok_or_else(|| fail("task_unavailable"))?;
            let interrupted =
                ["queued", "sending", "waiting", "saving"].contains(&task.state.as_str());
            if !interrupted && !task.local_save_available {
                continue;
            }
            if interrupted {
                task.state = "unconfirmed".into();
                task.error = Some(fail("result_unconfirmed"));
            }
            // A failed save may have been retryable only from the previous process's memory.
            let mut snapshot =
                store.get::<crate::images::TaskSnapshot>("task-snapshot", &task.id)?;
            let available = if let Some(snapshot) = &mut snapshot {
                snapshot.task = task.clone();
                crate::images::local_material_available(&store, snapshot)?
            } else {
                false
            };
            if !interrupted && available == task.local_save_available {
                continue;
            }
            if task.local_save_available && !available {
                task.error = Some(fail("local_result_incomplete"));
            }
            task.local_save_available = available;
            if let Some(mut snapshot) = snapshot {
                snapshot.task = task;
                store.put_task(&snapshot)?;
            } else {
                store.put("task", &task.id, &task.account_id, &task)?;
            }
        }
        Ok(store)
    }
    pub fn open_readonly(root: &Path) -> Result<Self> {
        crate::update_recovery::ensure_ready(root)?;
        let path = root.join("orbit.sqlite3");
        for file in [root, path.as_path()] {
            let metadata = fs::symlink_metadata(file).map_err(|_| fail("binding_disabled"))?;
            if metadata.file_type().is_symlink()
                || (file == root && !metadata.is_dir())
                || (file == path.as_path() && !metadata.is_file())
            {
                return Err(fail("binding_disabled"));
            }
        }
        let db = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(|_| fail("binding_disabled"))?;
        let version: i64 = db
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(|_| fail("binding_disabled"))?;
        if version != 1 {
            return Err(fail("binding_disabled"));
        }
        Ok(Self {
            root: root.to_path_buf(),
            db: Mutex::new(db),
            image_files: Mutex::new(()),
        })
    }
    pub fn put<T: Serialize>(&self, kind: &str, id: &str, scope: &str, value: &T) -> Result<()> {
        let payload = serde_json::to_string(value).map_err(|_| fail("serialization_failed"))?;
        if payload.len()
            > if ["journal", "backup"].contains(&kind) {
                24 * 1024 * 1024
            } else {
                4 * 1024 * 1024
            }
        {
            return Err(fail("metadata_too_large"));
        }
        let mut db = self.db.lock().map_err(|_| fail("database_unavailable"))?;
        let tx = db.transaction().map_err(|_| fail("database_unavailable"))?;
        tx.execute("INSERT INTO records(kind,id,scope,payload) VALUES(?1,?2,?3,?4) ON CONFLICT(kind,id) DO UPDATE SET scope=excluded.scope,payload=excluded.payload",params![kind,id,scope,payload]).map_err(|_|fail("database_unavailable"))?;
        Self::advance(&tx)?;
        tx.commit().map_err(|_| fail("database_unavailable"))?;
        Ok(())
    }
    pub(crate) fn insert_inputs(&self, records: &[crate::images::InputRecord]) -> Result<()> {
        let mut db = self.db.lock().map_err(|_| fail("database_unavailable"))?;
        let tx = db.transaction().map_err(|_| fail("database_unavailable"))?;
        for record in records {
            image_inputs::claim_draft(&tx, &record.view.id)?;
            let payload =
                serde_json::to_string(record).map_err(|_| fail("serialization_failed"))?;
            if payload.len() > 4 * 1024 * 1024 {
                return Err(fail("metadata_too_large"));
            }
            tx.execute(
                "INSERT INTO records(kind,id,scope,payload) VALUES('input',?1,?2,?3)",
                params![record.view.id, record.account_id, payload],
            )
            .map_err(|_| fail("database_unavailable"))?;
        }
        Self::advance(&tx)?;
        tx.commit().map_err(|_| fail("database_unavailable"))
    }
    /// The public task and immutable scope snapshot always move together, including
    /// crash recovery and local-only save retries.
    pub fn put_task(&self, snapshot: &crate::images::TaskSnapshot) -> Result<()> {
        let task =
            serde_json::to_string(&snapshot.task).map_err(|_| fail("serialization_failed"))?;
        let payload = serde_json::to_string(snapshot).map_err(|_| fail("serialization_failed"))?;
        if task.len() > 4 * 1024 * 1024 || payload.len() > 4 * 1024 * 1024 {
            return Err(fail("metadata_too_large"));
        }
        let mut db = self.db.lock().map_err(|_| fail("database_unavailable"))?;
        let tx = db.transaction().map_err(|_| fail("database_unavailable"))?;
        for (kind, value) in [("task", &task), ("task-snapshot", &payload)] {
            tx.execute("INSERT INTO records(kind,id,scope,payload) VALUES(?1,?2,?3,?4) ON CONFLICT(kind,id) DO UPDATE SET scope=excluded.scope,payload=excluded.payload",params![kind,snapshot.task.id,snapshot.task.account_id,value]).map_err(|_|fail("database_unavailable"))?;
        }
        image_inputs::track_task(&tx, snapshot)?;
        Self::advance(&tx)?;
        tx.commit().map_err(|_| fail("database_unavailable"))
    }
    /// Merge authoritative facts into the current local snapshot in one transaction.
    /// A late GET cannot restore deleted images or rewind a completed local save.
    pub fn merge_task_facts(
        &self,
        expected: &crate::images::TaskSnapshot,
        facts: &crate::dto::TaskView,
    ) -> Result<crate::images::TaskSnapshot> {
        let mut db = self.db.lock().map_err(|_| fail("database_unavailable"))?;
        let tx = db.transaction().map_err(|_| fail("database_unavailable"))?;
        let raw: Option<String> = tx
            .query_row(
                "SELECT payload FROM records WHERE kind='task-snapshot' AND id=?1",
                params![expected.task.id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|_| fail("database_unavailable"))?;
        let mut current: crate::images::TaskSnapshot =
            serde_json::from_str(&raw.ok_or_else(|| fail("task_unavailable"))?)
                .map_err(|_| fail("local_metadata_invalid"))?;
        let mut a = serde_json::to_value(expected).map_err(|_| fail("serialization_failed"))?;
        let mut b = serde_json::to_value(&current).map_err(|_| fail("serialization_failed"))?;
        for value in [&mut a, &mut b] {
            let task = value["task"]
                .as_object_mut()
                .ok_or_else(|| fail("local_metadata_invalid"))?;
            for key in [
                "state",
                "result_state",
                "outcome",
                "charge_state",
                "charges",
                "image_ids",
                "local_save_available",
                "error",
            ] {
                task.remove(key);
            }
        }
        if a != b {
            return Err(fail("account_scope_mismatch"));
        }
        current.task.result_state = facts.result_state.clone();
        current.task.outcome = facts.outcome.clone();
        current.task.charge_state = facts.charge_state.clone();
        current.task.charges = facts.charges.clone();
        for (kind, payload) in [
            ("task", serde_json::to_string(&current.task)),
            ("task-snapshot", serde_json::to_string(&current)),
        ] {
            let payload = payload.map_err(|_| fail("serialization_failed"))?;
            tx.execute(
                "UPDATE records SET payload=?1 WHERE kind=?2 AND id=?3",
                params![payload, kind, current.task.id],
            )
            .map_err(|_| fail("database_unavailable"))?;
        }
        Self::advance(&tx)?;
        tx.commit().map_err(|_| fail("database_unavailable"))?;
        Ok(current)
    }
    /// Remove the retired feature's data without touching active switch/recovery journals.
    pub(crate) fn retire_configuration_backups(&self) -> Result<()> {
        let mut db = self.db.lock().map_err(|_| fail("database_unavailable"))?;
        let tx = db.transaction().map_err(|_| fail("database_unavailable"))?;
        // The cleanup and its versioned marker must either both commit or both retry.
        let completed: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM meta WHERE key=?1)",
                [RETIRE_BACKUPS],
                |row| row.get(0),
            )
            .map_err(|_| fail("database_unavailable"))?;
        if completed {
            return Ok(());
        }
        tx.execute("DELETE FROM records WHERE kind='backup'", [])
            .map_err(|_| fail("database_unavailable"))?;
        tx.execute(
            "DELETE FROM records WHERE kind='journal'
             AND COALESCE(json_extract(payload,'$.purpose'),'historical') IN ('historical','manual_backup','manual_restore')
             AND json_extract(payload,'$.phase') IN ('prepared','committed','restored')", [],
        ).map_err(|_| fail("database_unavailable"))?;
        tx.execute(
            "UPDATE records SET payload=json_remove(payload,'$.backup_retention_days','$.backup_max_groups')
             WHERE kind='settings' AND (json_type(payload,'$.backup_retention_days') IS NOT NULL OR json_type(payload,'$.backup_max_groups') IS NOT NULL)", [],
        ).map_err(|_| fail("database_unavailable"))?;
        tx.execute(
            "INSERT INTO meta(key,value) VALUES(?1,'1')",
            [RETIRE_BACKUPS],
        )
        .map_err(|_| fail("database_unavailable"))?;
        Self::advance(&tx)?;
        tx.commit().map_err(|_| fail("database_unavailable"))
    }
    pub fn commit_configuration(
        &self,
        journal: &crate::config::Journal,
        source: Option<&str>,
    ) -> Result<()> {
        use crate::config::JournalPurpose;
        let payload = serde_json::to_string(journal).map_err(|_| fail("serialization_failed"))?;
        if journal.phase != "committed" || payload.len() > 24 * 1024 * 1024 {
            return Err(fail("backup_invalid"));
        }
        let mut db = self.db.lock().map_err(|_| fail("database_unavailable"))?;
        let tx = db.transaction().map_err(|_| fail("database_unavailable"))?;
        tx.execute("INSERT INTO records(kind,id,scope,payload) VALUES('journal',?1,?2,?3) ON CONFLICT(kind,id) DO UPDATE SET scope=excluded.scope,payload=excluded.payload",params![journal.id,journal.account_id,payload]).map_err(|_|fail("database_unavailable"))?;
        if let Some(source) = source {
            let changed=tx.execute("UPDATE records SET payload=json_set(payload,'$.phase','restored') WHERE kind='journal' AND id=?1 AND scope=?2 AND json_extract(payload,'$.installation.id')=?3 AND json_extract(payload,'$.installation.origin')=?4",params![source,journal.account_id,journal.installation.id,journal.installation.origin]).map_err(|_|fail("database_unavailable"))?;
            if changed != 1 {
                return Err(fail("backup_invalid"));
            }
        }
        if journal.purpose != JournalPurpose::Historical {
            let state = if journal.purpose == JournalPurpose::Switch {
                "saved"
            } else {
                "not_configured"
            };
            tx.execute(
                "UPDATE records SET payload=json_set(payload,'$.configuration_state',?2,
                 '$.configuration_revision',NULL,'$.codex_route_revision',NULL,'$.claude_route_revision',NULL,'$.loaded_state','restart_required',
                 '$.connection_state','not_tested','$.loaded_evidence',NULL,'$.connection_evidence',NULL)
                 WHERE kind='client-state' AND id=?1",
                params![journal.client.as_str(), state],
            ).map_err(|_| fail("database_unavailable"))?;
        }
        if journal.purpose == JournalPurpose::Switch {
            tx.execute(
                "DELETE FROM records WHERE kind='journal' AND json_extract(payload,'$.client')=?1
                 AND ((json_extract(payload,'$.purpose')='switch' AND json_extract(payload,'$.phase')='restored')
                   OR (json_extract(payload,'$.purpose')='switch_restore' AND json_extract(payload,'$.phase')='committed'))",
                [journal.client.as_str()],
            ).map_err(|_| fail("database_unavailable"))?;
        }
        Self::advance(&tx)?;
        tx.commit().map_err(|_| fail("database_unavailable"))
    }
    pub fn get<T: DeserializeOwned>(&self, kind: &str, id: &str) -> Result<Option<T>> {
        let raw: Option<String> = self
            .db
            .lock()
            .map_err(|_| fail("database_unavailable"))?
            .query_row(
                "SELECT payload FROM records WHERE kind=?1 AND id=?2",
                params![kind, id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|_| fail("database_unavailable"))?;
        raw.map(|v| serde_json::from_str(&v).map_err(|_| fail("local_metadata_invalid")))
            .transpose()
    }
    pub fn list<T: DeserializeOwned>(&self, kind: &str, scope: Option<&str>) -> Result<Vec<T>> {
        let db = self.db.lock().map_err(|_| fail("database_unavailable"))?;
        let sql = if scope.is_some() {
            SCOPED_LIST
        } else {
            "SELECT payload FROM records WHERE kind=?1 ORDER BY rowid DESC"
        };
        let mut stmt = db.prepare(sql).map_err(|_| fail("database_unavailable"))?;
        let args = rusqlite::params_from_iter(std::iter::once(kind).chain(scope));
        let mut size = 0usize;
        let mut values = vec![];
        for row in stmt
            .query_map(args, |r| r.get::<_, String>(0))
            .map_err(|_| fail("database_unavailable"))?
        {
            let row = row.map_err(|_| fail("database_unavailable"))?;
            size = size
                .checked_add(row.len())
                .ok_or_else(|| fail("metadata_too_large"))?;
            if size > 64 * 1024 * 1024 {
                return Err(fail("metadata_too_large"));
            }
            values.push(serde_json::from_str(&row).map_err(|_| fail("local_metadata_invalid"))?);
        }
        Ok(values)
    }
    /// Process one typed row at a time, including histories beyond the list budget.
    /// The visitor runs under the connection lock and must not re-enter the store.
    pub(crate) fn visit_records<T: DeserializeOwned>(
        &self,
        kind: &str,
        mut visit: impl FnMut(T),
    ) -> Result<()> {
        let db = self.db.lock().map_err(|_| fail("database_unavailable"))?;
        let mut stmt = db
            .prepare("SELECT payload FROM records WHERE kind=?1")
            .map_err(|_| fail("database_unavailable"))?;
        let rows = stmt
            .query_map([kind], |row| row.get::<_, String>(0))
            .map_err(|_| fail("database_unavailable"))?;
        for row in rows {
            let payload = row.map_err(|_| fail("database_unavailable"))?;
            visit(serde_json::from_str(&payload).map_err(|_| fail("local_metadata_invalid"))?);
        }
        Ok(())
    }
    pub(crate) fn validate_records<T: DeserializeOwned>(&self, kind: &str) -> Result<()> {
        self.visit_records(kind, |_: T| {})
    }
    fn query_strings(&self, sql: &str, args: impl rusqlite::Params) -> Result<Vec<String>> {
        let db = self.db.lock().map_err(|_| fail("database_unavailable"))?;
        let mut stmt = db.prepare(sql).map_err(|_| fail("database_unavailable"))?;
        stmt.query_map(args, |row| row.get(0))
            .map_err(|_| fail("database_unavailable"))?
            .collect::<rusqlite::Result<_>>()
            .map_err(|_| fail("database_unavailable"))
    }
    /// Only pending identities cross the database boundary; load their bodies one at a time.
    pub(crate) fn pending_task_ids(&self, include_local_retries: bool) -> Result<Vec<String>> {
        self.query_strings(
            "SELECT id FROM records WHERE kind='task' AND (
               json_extract(payload,'$.state') IN ('queued','sending','waiting','saving')
               OR (?1 AND json_extract(payload,'$.local_save_available')=1)
             ) ORDER BY rowid DESC",
            [include_local_retries],
        )
    }
    pub(crate) fn unsettled_task_ids(
        &self,
        account: &str,
        connection: &str,
        origin: &str,
        installation: &str,
        after: &str,
        limit: usize,
    ) -> Result<Vec<String>> {
        self.query_strings(
            "SELECT id FROM records WHERE kind='task-snapshot' AND scope=?1 AND id>?5
             AND json_extract(payload,'$.task.connection_id')=?2
             AND json_extract(payload,'$.panel_origin')=?3
             AND json_extract(payload,'$.installation_id')=?4
             AND json_extract(payload,'$.task.request_id') IS NOT NULL
             AND json_extract(payload,'$.task.state') NOT IN ('queued','sending','waiting','saving')
             AND (json_extract(payload,'$.task.result_state')='unconfirmed'
                  OR json_extract(payload,'$.task.charge_state') IN ('unavailable','pending','reconciliation_pending','incomplete'))
             ORDER BY id LIMIT ?6",
            params![account, connection, origin, installation, after, limit],
        )
    }
    pub(crate) fn active_task_references(&self, account: &str) -> Result<Vec<String>> {
        self.query_strings(
            "SELECT DISTINCT json_extract(payload,'$.secret_reference') FROM records
             WHERE kind='task-snapshot' AND scope=?1
             AND json_extract(payload,'$.task.state') IN ('queued','sending','waiting','saving')",
            [account],
        )
    }
    pub(crate) fn owns_partial_preview(&self, scope: &PreviewScope, id: &str) -> Result<bool> {
        let db = self.db.lock().map_err(|_| fail("database_unavailable"))?;
        db.query_row(
            "SELECT EXISTS(SELECT 1 FROM records WHERE kind='task-snapshot' AND scope=?1
              AND json_extract(payload,'$.task.partial_preview.id')=?2
              AND json_extract(payload,'$.panel_origin')=?3
              AND json_extract(payload,'$.task.connection_id')=?4
              AND json_extract(payload,'$.task.connection_revision')=?5)",
            params![
                scope.account_id,
                id,
                scope.origin,
                scope.connection_id,
                scope.connection_revision
            ],
            |row| row.get(0),
        )
        .map_err(|_| fail("database_unavailable"))
    }
    fn advance(tx: &rusqlite::Transaction<'_>) -> Result<()> {
        tx.execute("UPDATE meta SET value=CAST(CAST(value AS INTEGER)+1 AS TEXT) WHERE key='state_revision'",[]).map_err(|_|fail("database_unavailable"))?;
        Ok(())
    }
    pub fn delete(&self, kind: &str, id: &str) -> Result<()> {
        let mut db = self.db.lock().map_err(|_| fail("database_unavailable"))?;
        let tx = db.transaction().map_err(|_| fail("database_unavailable"))?;
        tx.execute(
            "DELETE FROM records WHERE kind=?1 AND id=?2",
            params![kind, id],
        )
        .map_err(|_| fail("database_unavailable"))?;
        Self::advance(&tx)?;
        tx.commit().map_err(|_| fail("database_unavailable"))?;
        Ok(())
    }
    pub fn set_meta(&self, key: &str, value: &str) -> Result<()> {
        self.set_meta_batch(&[(key, value)])
    }
    pub(crate) fn set_meta_batch(&self, values: &[(&str, &str)]) -> Result<()> {
        self.set_meta_batch_at(None, values)
    }
    pub(crate) fn set_meta_batch_at(
        &self,
        revision: Option<&str>,
        values: &[(&str, &str)],
    ) -> Result<()> {
        if values.iter().any(|(key, _)| *key == "state_revision") {
            return Err(fail("invalid_metadata_key"));
        }
        let mut db = self.db.lock().map_err(|_| fail("database_unavailable"))?;
        let tx = db.transaction().map_err(|_| fail("database_unavailable"))?;
        if let Some(expected) = revision {
            let current: String = tx
                .query_row(
                    "SELECT value FROM meta WHERE key='state_revision'",
                    [],
                    |row| row.get(0),
                )
                .map_err(|_| fail("database_unavailable"))?;
            if current != expected {
                return Err(fail("vault_activation_conflict"));
            }
        }
        for (key, value) in values {
            tx.execute("INSERT INTO meta(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",params![key,value]).map_err(|_|fail("database_unavailable"))?;
        }
        Self::advance(&tx)?;
        tx.commit().map_err(|_| fail("database_unavailable"))?;
        Ok(())
    }
    pub fn snapshot(&self) -> Result<Snapshot> {
        self.read_snapshot(SnapshotKind::Full)
    }
    pub(crate) fn activation_snapshot(&self) -> Result<Snapshot> {
        self.read_snapshot(SnapshotKind::Activation)
    }
    pub(crate) fn control_snapshot(&self) -> Result<Snapshot> {
        self.read_snapshot(SnapshotKind::Control)
    }
    fn read_snapshot(&self, kind: SnapshotKind) -> Result<Snapshot> {
        let mut db = self.db.lock().map_err(|_| fail("database_unavailable"))?;
        let tx = db.transaction().map_err(|_| fail("database_unavailable"))?;
        let snapshot = Self::snapshot_in(&tx, kind)?;
        tx.commit().map_err(|_| fail("database_unavailable"))?;
        Ok(snapshot)
    }
    /// Read the complete, ordered UI history for the active account and origin
    /// in the same transaction as its identity and revision. Avoid copying the
    /// private task snapshots (including prompts and input metadata) into memory.
    pub(crate) fn bootstrap_snapshot(
        &self,
    ) -> Result<(Snapshot, Vec<TaskView>, Vec<HistoryImage>)> {
        let mut db = self.db.lock().map_err(|_| fail("database_unavailable"))?;
        let tx = db.transaction().map_err(|_| fail("database_unavailable"))?;
        let snapshot = Self::snapshot_in(&tx, SnapshotKind::Control)?;
        let actor: Option<(String, String)> = tx.query_row(
            "SELECT json_extract(payload,'$.view.account_id'),json_extract(payload,'$.view.panel_origin')
             FROM records WHERE kind='connection' AND id=(SELECT value FROM meta WHERE key='active_connection')
             AND json_extract(payload,'$.session_status') IN ('authenticated','refreshing')
             AND (json_extract(payload,'$.session_expires_at') IS NULL OR json_extract(payload,'$.session_expires_at')>?1)",
            [chrono::Utc::now().timestamp()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        ).optional().map_err(|_| fail("database_unavailable"))?;
        let mut tasks = Vec::new();
        let mut history = Vec::new();
        if let Some((account, origin)) = actor {
            let mut stmt = tx.prepare(
                "SELECT t.payload FROM records s JOIN records t ON t.kind='task' AND t.id=s.id AND t.scope=s.scope
                 WHERE s.kind='task-snapshot' AND s.scope=?1 AND json_extract(s.payload,'$.panel_origin')=?2
                 ORDER BY s.rowid DESC",
            ).map_err(|_| fail("database_unavailable"))?;
            let rows = stmt
                .query_map(params![account, origin], |row| row.get::<_, String>(0))
                .map_err(|_| fail("database_unavailable"))?;
            for row in rows {
                let payload = row.map_err(|_| fail("database_unavailable"))?;
                tasks.push(
                    serde_json::from_str(&payload).map_err(|_| fail("local_metadata_invalid"))?,
                );
            }
            let mut stmt = tx.prepare(
                "SELECT payload FROM records WHERE kind='image' AND scope=?1 ORDER BY rowid DESC"
            ).map_err(|_| fail("database_unavailable"))?;
            let rows = stmt
                .query_map([account], |row| row.get::<_, String>(0))
                .map_err(|_| fail("database_unavailable"))?;
            for row in rows {
                let payload = row.map_err(|_| fail("database_unavailable"))?;
                history.push(
                    serde_json::from_str(&payload).map_err(|_| fail("local_metadata_invalid"))?,
                );
            }
        }
        tx.commit().map_err(|_| fail("database_unavailable"))?;
        Ok((snapshot, tasks, history))
    }
    fn snapshot_in(tx: &Transaction<'_>, kind: SnapshotKind) -> Result<Snapshot> {
        let mut records = vec![];
        let mut size = 0usize;
        {
            let filter = match kind {
                SnapshotKind::Full => "kind IN ('connection','installation','account-cache','task','task-snapshot','image','journal','settings','client-state','client-activation','binding','authorization-pending')",
                SnapshotKind::Control => "kind IN ('connection','installation','journal','settings','client-state','client-activation','binding','authorization-pending')
                    OR (kind='account-cache' AND id=(SELECT value FROM meta WHERE key='active_connection'))",
                SnapshotKind::Activation => "kind='client-activation'
                    OR (kind='connection' AND id=(SELECT value FROM meta WHERE key='active_connection'))
                    OR (kind='binding' AND scope=(SELECT scope FROM records WHERE kind='connection' AND id=(SELECT value FROM meta WHERE key='active_connection')))",
            };
            let mut stmt=tx.prepare(&format!("SELECT kind,id,scope,CASE WHEN kind='journal' THEN json_remove(payload,'$.ciphertext') ELSE payload END FROM records WHERE {filter} ORDER BY rowid DESC")).map_err(|_|fail("database_unavailable"))?;
            for row in stmt
                .query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                    ))
                })
                .map_err(|_| fail("database_unavailable"))?
            {
                let row = row.map_err(|_| fail("database_unavailable"))?;
                size += row.3.len();
                if size > 64 * 1024 * 1024 {
                    return Err(fail("metadata_too_large"));
                }
                records.push(row);
            }
        }
        let mut meta = HashMap::new();
        {
            let mut stmt = tx
                .prepare("SELECT key,value FROM meta")
                .map_err(|_| fail("database_unavailable"))?;
            for row in stmt
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
                .map_err(|_| fail("database_unavailable"))?
            {
                let (k, v) = row.map_err(|_| fail("database_unavailable"))?;
                meta.insert(k, v);
            }
        }
        let revision = meta
            .get("state_revision")
            .and_then(|v| v.parse().ok())
            .ok_or_else(|| fail("local_metadata_invalid"))?;
        Ok(Snapshot {
            records,
            meta,
            revision,
        })
    }
    pub fn meta(&self, key: &str) -> Result<Option<String>> {
        self.db
            .lock()
            .map_err(|_| fail("database_unavailable"))?
            .query_row("SELECT value FROM meta WHERE key=?1", params![key], |r| {
                r.get(0)
            })
            .optional()
            .map_err(|_| fail("database_unavailable"))
    }
    pub fn installation(&self, origin: &str) -> Result<Option<Installation>> {
        self.get("installation", &crate::identity::sha256(origin.as_bytes()))
    }
    pub fn disable_bindings(&self, account: &str, origin: &str) -> Result<()> {
        for mut b in self.list::<HelperBinding>("binding", Some(account))? {
            if b.origin == origin {
                b.enabled = false;
                self.put("binding", &b.id, &b.account_id, &b)?;
            }
        }
        Ok(())
    }
    pub fn settings(&self) -> Result<SettingsView> {
        Ok(self.get("settings", "local")?.unwrap_or_default())
    }
    pub fn preview_scope(&self) -> Result<Option<PreviewScope>> {
        let mut db = self.db.lock().map_err(|_| fail("database_unavailable"))?;
        let tx = db.transaction().map_err(|_| fail("database_unavailable"))?;
        let raw:Option<String>=tx.query_row("SELECT r.payload FROM records r JOIN meta m ON m.key='active_connection' AND m.value=r.id WHERE r.kind='connection'",[],|r|r.get(0)).optional().map_err(|_|fail("database_unavailable"))?;
        let nonce: Option<String> = tx
            .query_row(
                "SELECT value FROM meta WHERE key='preview_runtime_nonce'",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(|_| fail("database_unavailable"))?;
        let Some(raw) = raw else {
            return Ok(None);
        };
        let Some(nonce) = nonce else {
            return Ok(None);
        };
        let record: serde_json::Value =
            serde_json::from_str(&raw).map_err(|_| fail("local_metadata_invalid"))?;
        let view = &record["view"];
        let field = |key: &str| {
            view[key]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .ok_or_else(|| fail("local_metadata_invalid"))
        };
        let origin = field("panel_origin")?;
        let account_id = field("account_id")?;
        let connection_id = field("id")?;
        let installation_id = record["installation_id"]
            .as_str()
            .ok_or_else(|| fail("local_metadata_invalid"))?
            .to_owned();
        let connection_revision = view["revision"]
            .as_u64()
            .ok_or_else(|| fail("local_metadata_invalid"))?;
        let forgetting: Option<String> = tx
            .query_row(
                "SELECT value FROM meta WHERE key=?1",
                params![format!("installation_forgetting/{installation_id}")],
                |r| r.get(0),
            )
            .optional()
            .map_err(|_| fail("database_unavailable"))?;
        if !matches!(
            record["session_status"].as_str(),
            Some("authenticated" | "refreshing")
        ) || forgetting.as_deref() == Some("1")
            || record["session_expires_at"]
                .as_i64()
                .is_none_or(|at| at <= chrono::Utc::now().timestamp())
        {
            return Ok(None);
        }
        tx.commit().map_err(|_| fail("database_unavailable"))?;
        let token = preview_scope_token(
            &nonce,
            &origin,
            &account_id,
            &installation_id,
            &connection_id,
            connection_revision,
        );
        Ok(Some(PreviewScope {
            token,
            origin,
            account_id,
            installation_id,
            connection_id,
            connection_revision,
        }))
    }
    pub fn consistent_backup(&self, target: &Path) -> Result<()> {
        let db = self.db.lock().map_err(|_| fail("database_unavailable"))?;
        db.backup("main", target, None)
            .map_err(|_| fail("database_backup_failed"))?;
        private_file(target)
    }
    pub fn image_files_lock(&self) -> Result<std::sync::MutexGuard<'_, ()>> {
        self.image_files
            .lock()
            .map_err(|_| fail("local_storage_unavailable"))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retiring_configuration_backups_preserves_active_switch_and_recovery_records() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        for (id, purpose, phase) in [
            ("history", "historical", "committed"),
            ("manual", "manual_backup", "committed"),
            ("manual-preview", "manual_restore", "prepared"),
            ("manual-pending", "manual_restore", "publishing"),
            ("recovery", "historical", "conflict"),
            ("switch", "switch", "committed"),
        ] {
            store
                .put(
                    "journal",
                    id,
                    "actor",
                    &serde_json::json!({
                        "purpose": purpose, "phase": phase, "ciphertext": "synthetic"
                    }),
                )
                .unwrap();
        }
        store
            .put(
                "backup",
                "old",
                "actor",
                &serde_json::json!({"retired": true}),
            )
            .unwrap();
        let mut settings = serde_json::to_value(SettingsView::default()).unwrap();
        settings["backup_retention_days"] = 30.into();
        settings["backup_max_groups"] = 5.into();
        store.put("settings", "local", "local", &settings).unwrap();
        store.retire_configuration_backups().unwrap();
        assert!(
            store
                .list::<serde_json::Value>("backup", None)
                .unwrap()
                .is_empty()
        );
        for id in ["history", "manual", "manual-preview"] {
            assert!(
                store
                    .get::<serde_json::Value>("journal", id)
                    .unwrap()
                    .is_none()
            );
        }
        for id in ["switch", "recovery", "manual-pending"] {
            assert!(
                store
                    .get::<serde_json::Value>("journal", id)
                    .unwrap()
                    .is_some()
            );
        }
        let settings = store
            .get::<serde_json::Value>("settings", "local")
            .unwrap()
            .unwrap();
        assert!(settings.get("backup_retention_days").is_none());
        assert!(settings.get("backup_max_groups").is_none());
    }
    #[test]
    fn backup_retirement_is_atomic_and_read_only_after_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        store.put("backup", "old", "actor", &true).unwrap();
        store
            .db
            .lock()
            .unwrap()
            .execute_batch(
                "CREATE TEMP TRIGGER fail_marker BEFORE INSERT ON meta
             BEGIN SELECT RAISE(ABORT, 'simulated interruption'); END;",
            )
            .unwrap();
        assert!(store.retire_configuration_backups().is_err());
        assert_eq!(store.get::<bool>("backup", "old").unwrap(), Some(true));
        assert!(store.meta(RETIRE_BACKUPS).unwrap().is_none());
        drop(store);
        let store = Store::open(dir.path()).unwrap();
        store.retire_configuration_backups().unwrap();
        assert_eq!(store.meta(RETIRE_BACKUPS).unwrap().as_deref(), Some("1"));
        assert!(store.get::<bool>("backup", "old").unwrap().is_none());
        let revision = store.meta("state_revision").unwrap();
        drop(store);
        let store = Store::open(dir.path()).unwrap();
        store
            .db
            .lock()
            .unwrap()
            .execute_batch("PRAGMA query_only=ON")
            .unwrap();
        store.retire_configuration_backups().unwrap();
        assert_eq!(store.meta("state_revision").unwrap(), revision);
    }
    #[test]
    fn scoped_list_uses_both_index_columns_and_preserves_newest_first() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        for (id, scope) in [("a", "A"), ("b", "B"), ("c", "A")] {
            store.put("example", id, scope, &id).unwrap();
        }
        assert_eq!(
            store.list::<String>("example", Some("A")).unwrap(),
            ["c", "a"]
        );
        assert_eq!(
            store.list::<String>("example", None).unwrap(),
            ["c", "b", "a"]
        );
        let plan = store
            .db
            .lock()
            .unwrap()
            .prepare(&format!("EXPLAIN QUERY PLAN {SCOPED_LIST}"))
            .unwrap()
            .query_map(["example", "A"], |row| row.get::<_, String>(3))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap()
            .join(" ");
        assert!(
            plan.contains("records_scope (kind=? AND scope=?)"),
            "{plan}"
        );
        assert!(!plan.contains("TEMP B-TREE"), "{plan}");
    }
    #[test]
    fn migration_and_scope_isolation_survive_reopen() {
        let dir = tempfile::tempdir().unwrap();
        {
            let s = Store::open(dir.path()).unwrap();
            s.put(
                "meta-test",
                "a",
                "account-a",
                &serde_json::json!({"safe":1}),
            )
            .unwrap();
            s.put(
                "meta-test",
                "b",
                "account-b",
                &serde_json::json!({"safe":2}),
            )
            .unwrap();
        }
        let s = Store::open(dir.path()).unwrap();
        assert_eq!(
            s.list::<serde_json::Value>("meta-test", Some("account-a"))
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            s.list::<serde_json::Value>("meta-test", None)
                .unwrap()
                .len(),
            2
        );
        let backup = dir.path().join("backup.sqlite3");
        s.consistent_backup(&backup).unwrap();
        assert!(backup.exists());
    }
    #[test]
    fn safety_enumeration_and_snapshot_never_silently_evict_old_identity_rows() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        store
            .put(
                "connection",
                "old",
                "actor",
                &serde_json::json!({"old_identity":true}),
            )
            .unwrap();
        {
            let mut db = store.db.lock().unwrap();
            let tx = db.transaction().unwrap();
            for n in 0..10001 {
                tx.execute(
                    "INSERT INTO records(kind,id,scope,payload) VALUES('task',?1,'actor','{}')",
                    params![n.to_string()],
                )
                .unwrap();
            }
            tx.commit().unwrap();
        }
        assert_eq!(
            store.list::<serde_json::Value>("task", None).unwrap().len(),
            10001
        );
        let snapshot = store.snapshot().unwrap();
        assert_eq!(
            snapshot
                .list::<serde_json::Value>("task", None)
                .unwrap()
                .len(),
            10001
        );
        assert!(
            snapshot
                .get::<serde_json::Value>("connection", "old")
                .unwrap()
                .is_some()
        );
    }
}
