use super::{
    NativeVault, Vault, grants,
    protector::{Device, MAX_ENVELOPE, Protector},
};
use crate::{
    config::atomic_write,
    error::{PublicError, Result, fail},
    identity::{HelperBinding, sha256},
    store::{Store, private_directory, private_file},
};
use rand::{RngCore, rngs::OsRng};
use rusqlite::{Connection, OpenFlags, OptionalExtension, ffi, params};
use sha2::{Digest, Sha256};
use std::{
    fmt::Write,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use zeroize::Zeroizing;

const MARKER: &str = "device_vault_v1";
const KEY: &str = "vault.key";
const DB: &str = "vault.sqlite3";
const PURPOSE: &[u8] = b"io.powerbyte.orivelle.orbit/sqlcipher/v1";
#[cfg(test)]
mod tests;
pub(super) const MAX_SECRET: usize = 64 * 1024;

pub(super) fn unavailable<T>(_: T) -> PublicError {
    fail("vault_unavailable")
}

pub(super) fn random_key() -> Result<Zeroizing<[u8; 32]>> {
    let mut key = Zeroizing::new([0; 32]);
    OsRng.try_fill_bytes(&mut *key).map_err(unavailable)?;
    Ok(key)
}

fn validate_value(value: &[u8]) -> Result<()> {
    if value.is_empty() || value.len() > MAX_SECRET {
        return Err(fail("invalid_secret"));
    }
    Ok(())
}

fn known_reference(reference: &str) -> bool {
    let parts: Vec<_> = reference.split('/').collect();
    let hash = |s: &str| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit());
    let id = |s: &str| uuid::Uuid::parse_str(s).is_ok_and(|v| v.to_string() == s);
    match parts.as_slice() {
        ["installation", uid, "ed25519" | "backup"] | ["claude-map", uid] => id(uid),
        ["account", uid, account, "session"] => id(uid) && hash(account),
        ["inference", uid, account, revision] => id(uid) && hash(account) && hash(revision),
        ["inference", uid, account, revision, nonce] => {
            id(uid) && hash(account) && hash(revision) && id(nonce)
        }
        _ => false,
    }
}

fn check_reference(reference: &str) -> Result<()> {
    if !known_reference(reference) {
        return Err(fail("invalid_vault_reference"));
    }
    Ok(())
}

fn connect(path: &Path, key: &[u8]) -> Result<Connection> {
    if key.len() != 32 {
        return Err(fail("vault_unavailable"));
    }
    // No CREATE flag on open. Only initialization creates a private empty file.
    let db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_NOFOLLOW
            | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(unavailable)?;
    let mut raw = Zeroizing::new(String::with_capacity(67));
    raw.push_str("x'");
    for byte in key {
        write!(raw, "{byte:02x}").map_err(unavailable)?;
    }
    raw.push('\'');
    // sqlite3_key copies its input. Do not put key material into SQL strings,
    // traces, error messages or the ordinary metadata database.
    let rc = unsafe { ffi::sqlite3_key(db.handle(), raw.as_ptr().cast(), raw.len() as i32) };
    if rc != ffi::SQLITE_OK {
        return Err(fail("vault_unavailable"));
    }
    let version: String = db
        .query_row("PRAGMA cipher_version", [], |r| r.get(0))
        .map_err(unavailable)?;
    if version.is_empty() {
        return Err(fail("vault_unavailable"));
    }
    db.execute_batch("PRAGMA temp_store=MEMORY; PRAGMA secure_delete=ON; PRAGMA synchronous=FULL;")
        .map_err(unavailable)?;
    Ok(db)
}

fn open_existing(
    dir: &Path,
    marker: Option<&str>,
    protector: &dyn Protector,
) -> Result<(Connection, String)> {
    for name in [KEY, DB] {
        let file = dir.join(name);
        let meta = fs::symlink_metadata(&file).map_err(unavailable)?;
        if !meta.is_file() || meta.len() == 0 {
            return Err(fail("vault_unavailable"));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if meta.nlink() != 1 {
                return Err(fail("vault_unavailable"));
            }
        }
        private_file(&file)?;
    }
    let envelope =
        crate::images::bounded_read(&dir.join(KEY), MAX_ENVELOPE as u64).map_err(unavailable)?;
    let digest = sha256(&envelope);
    if marker.is_some_and(|m| m != digest) {
        return Err(fail("vault_unavailable"));
    }
    let key = protector.transform(false, &Sha256::digest(PURPOSE).into(), &envelope)?;
    let db = connect(&dir.join(DB), &key)?;
    let version: i64 = db
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .map_err(unavailable)?;
    if version != 1 {
        return Err(fail("vault_unavailable"));
    }
    db.prepare("SELECT value, legacy, deleted FROM secrets WHERE reference=?1")
        .map_err(unavailable)?;
    Ok((db, digest))
}

fn initialize(store: &Store, dir: &Path, protector: &dyn Protector) -> Result<()> {
    let pending = crate::service::legacy_vault_references(store)?;
    let stage = tempfile::Builder::new()
        .prefix(".vault-")
        .tempdir_in(&store.root)
        .map_err(unavailable)?;
    private_directory(stage.path())?;
    let key = random_key()?;
    let sealed = protector.transform(true, &Sha256::digest(PURPOSE).into(), key.as_slice())?;
    atomic_write(&stage.path().join(KEY), &sealed)?;
    let path = stage.path().join(DB);
    fs::File::create_new(&path).map_err(unavailable)?;
    private_file(&path)?;
    {
        let mut db = connect(&path, key.as_slice())?;
        let tx = db.transaction().map_err(unavailable)?;
        tx.execute_batch(
            "CREATE TABLE secrets (
            reference TEXT PRIMARY KEY NOT NULL, value BLOB,
            legacy INTEGER NOT NULL DEFAULT 0, deleted INTEGER NOT NULL DEFAULT 0,
            CHECK (value IS NOT NULL OR legacy=1 OR deleted=1)
        ) WITHOUT ROWID; PRAGMA user_version=1;",
        )
        .map_err(unavailable)?;
        for reference in pending.iter().filter(|r| known_reference(r)) {
            tx.execute(
                "INSERT INTO secrets(reference, legacy) VALUES (?1,1)",
                [reference],
            )
            .map_err(unavailable)?;
        }
        tx.commit().map_err(unavailable)?;
    }
    // Verify a fresh hardware unwrap and an authenticated page read before
    // publishing either file. A torn initialization cannot replace old data.
    drop(open_existing(stage.path(), None, protector)?);
    fs::rename(stage.path(), dir).map_err(unavailable)?;
    #[cfg(unix)]
    fs::File::open(&store.root)
        .and_then(|f| f.sync_all())
        .map_err(unavailable)?;
    Ok(())
}

pub struct DeviceVault {
    pub(super) root: PathBuf,
    pub(super) helper_hash: String,
    pub(super) protector: Arc<dyn Protector>,
    legacy: Arc<dyn Vault>,
    db: Mutex<Connection>,
}

impl DeviceVault {
    pub fn open(store: &Store, helper_hash: String) -> Result<Self> {
        Self::open_with_legacy(store, helper_hash, Arc::new(NativeVault::default()))
    }
    pub(crate) fn open_with_legacy(
        store: &Store,
        helper_hash: String,
        legacy: Arc<dyn Vault>,
    ) -> Result<Self> {
        Self::with_backends(store, helper_hash, Arc::new(Device), legacy)
    }
    fn with_backends(
        store: &Store,
        helper_hash: String,
        protector: Arc<dyn Protector>,
        legacy: Arc<dyn Vault>,
    ) -> Result<Self> {
        let marker = store.meta(MARKER)?;
        let dir = store.root.join("vault");
        match fs::symlink_metadata(&dir) {
            Ok(m) if m.is_dir() => private_directory(&dir)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && marker.is_none() => {
                initialize(store, &dir, protector.as_ref())?
            }
            _ => return Err(fail("vault_unavailable")),
        }
        let (db, digest) = open_existing(&dir, marker.as_deref(), protector.as_ref())?;
        if marker.is_none() {
            store.set_meta(MARKER, &digest)?;
        }
        private_directory(&dir.join("grants"))?;
        let vault = Self {
            root: store.root.clone(),
            helper_hash,
            protector,
            legacy,
            db: Mutex::new(db),
        };
        vault.reconcile_helpers(store)?;
        Ok(vault)
    }

    /// Hardware operations run outside the connection lock. Serialize the
    /// final write with revocation so a late seal cannot recreate a grant.
    pub(super) fn commit_grant(
        &self,
        inference: &str,
        reference: &str,
        value: &[u8],
        publish: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        let db = self.db.lock().map_err(unavailable)?;
        let current: bool = db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM secrets WHERE reference=?1 AND deleted=0 AND value=?2)
                 AND EXISTS(SELECT 1 FROM secrets WHERE reference=?3 AND deleted=0)",
                params![reference, value, inference],
                |row| row.get(0),
            )
            .map_err(unavailable)?;
        if !current {
            return Err(fail("binding_disabled"));
        }
        publish()
    }
}

impl Vault for DeviceVault {
    fn get(&self, reference: &str) -> Result<Zeroizing<Vec<u8>>> {
        self.get_optional(reference)?
            .ok_or_else(|| fail("credential_missing"))
    }
    fn get_optional(&self, reference: &str) -> Result<Option<Zeroizing<Vec<u8>>>> {
        check_reference(reference)?;
        let db = self.db.lock().map_err(unavailable)?;
        let row = db
            .query_row(
                "SELECT value FROM secrets WHERE reference=?1 AND deleted=0",
                [reference],
                |r| r.get::<_, Option<Vec<u8>>>(0),
            )
            .optional()
            .map_err(unavailable)?;
        match row {
            None => Ok(None),
            Some(Some(value)) => Ok(Some(Zeroizing::new(value))),
            // Only rows in the initial migration set can be live with a NULL
            // value. A provider error leaves the row pending for a later retry.
            Some(None) => {
                let value = self.legacy.get_optional(reference)?;
                if let Some(bytes) = &value {
                    validate_value(bytes)?;
                    db.execute(
                        "UPDATE secrets SET value=?2 WHERE reference=?1",
                        params![reference, bytes.as_slice()],
                    )
                    .map_err(unavailable)?;
                } else {
                    db.execute("DELETE FROM secrets WHERE reference=?1", [reference])
                        .map_err(unavailable)?;
                }
                Ok(value)
            }
        }
    }
    fn put(&self, reference: &str, value: &[u8]) -> Result<()> {
        check_reference(reference)?;
        validate_value(value)?;
        if reference.starts_with("claude-map/") {
            return Err(fail("invalid_vault_reference"));
        }
        let db = self.db.lock().map_err(unavailable)?;
        db.execute(
            "INSERT INTO secrets(reference,value) VALUES(?1,?2)
            ON CONFLICT(reference) DO UPDATE SET value=excluded.value, deleted=0",
            params![reference, value],
        )
        .map_err(unavailable)?;
        Ok(())
    }
    fn create_claude_mapping_secret(&self, id: &str, value: &[u8]) -> Result<()> {
        validate_value(value)?;
        let reference = format!("claude-map/{id}");
        check_reference(&reference)?;
        let db = self.db.lock().map_err(unavailable)?;
        db.execute(
            "INSERT INTO secrets(reference,value) VALUES(?1,?2)",
            params![reference, value],
        )
        .map_err(unavailable)?;
        Ok(())
    }
    fn delete(&self, reference: &str) -> Result<()> {
        check_reference(reference)?;
        let db = self.db.lock().map_err(unavailable)?;
        // Persist denial before attempting external cleanup, including on retry.
        let legacy = db
            .query_row(
                "UPDATE secrets SET value=NULL, deleted=1 WHERE reference=?1 RETURNING legacy",
                [reference],
                |r| r.get::<_, bool>(0),
            )
            .optional()
            .map_err(unavailable)?;
        grants::remove(&self.root, reference)?;
        if legacy == Some(true) {
            self.legacy.delete(reference)?;
        }
        db.execute("DELETE FROM secrets WHERE reference=?1", [reference])
            .map_err(unavailable)?;
        Ok(())
    }
    fn prepare_helper(&self, store: &Store, binding: &HelperBinding) -> Result<()> {
        self.publish_helper(store, binding)
    }
}
