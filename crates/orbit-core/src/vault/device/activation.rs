//! Single-writer startup transaction. The GUI owns the runtime lock and the
//! helper lock covers recovery and publication, not OS prompts. The metadata commit
//! decides which generation wins after a crash, never a file's timestamp.
use super::*;
use crate::{
    helper_artifact::{self, MAX_HELPER_BYTES, binary_name},
    identity::uuid,
    images::bounded_read,
    updates::exclusive_helper_lock,
};
use serde::{Deserialize, Serialize};

const GENERATION: &str = "vault_activation_v1";
const WORK: &str = ".vault-cutover";
const PLAN: &str = "plan.json";
const HELPER_HASH: &str = "helper_deployed_sha256";

pub struct Activation {
    pub vault: Arc<dyn Vault>,
    pub helper_hash: Option<String>,
    pub ready: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    id: String,
    prior_generation: Option<String>,
    prior_helper: Option<String>,
    prior_key: Option<String>,
    helper: String,
    key: String,
}

fn sync(dir: &Path) -> Result<()> {
    #[cfg(unix)]
    fs::File::open(dir)
        .and_then(|f| f.sync_all())
        .map_err(unavailable)?;
    let _ = dir;
    Ok(())
}

fn rename(from: &Path, to: &Path) -> Result<()> {
    fs::rename(from, to).map_err(unavailable)?;
    sync(to.parent().ok_or_else(|| fail("vault_unavailable"))?)?;
    sync(from.parent().ok_or_else(|| fail("vault_unavailable"))?)
}

fn exists(path: &Path, directory: bool) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(m) if (directory && m.is_dir()) || (!directory && m.is_file()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        _ => Err(fail("vault_unavailable")),
    }
}

fn digest(path: &Path, max: u64) -> Result<Option<String>> {
    if !exists(path, false)? {
        return Ok(None);
    }
    Ok(Some(sha256(&bounded_read(path, max).map_err(unavailable)?)))
}

fn key_digest(dir: &Path) -> Result<Option<String>> {
    if !exists(dir, true)? {
        return Ok(None);
    }
    let key = digest(&dir.join(KEY), MAX_ENVELOPE as u64)?;
    if key.is_none() || !exists(&dir.join(DB), false)? {
        return Err(fail("vault_unavailable"));
    }
    Ok(key)
}

fn require_match(actual: Option<String>, expected: Option<&str>) -> Result<()> {
    if actual.as_deref() != expected {
        return Err(fail("vault_activation_conflict"));
    }
    Ok(())
}

fn retire(root: &Path) -> Result<()> {
    // Keep the plan intact until the whole directory leaves the recovery path.
    let trash = tempfile::tempdir_in(root).map_err(unavailable)?;
    rename(&root.join(WORK), &trash.path().join("finished"))
}

fn recover(store: &Store) -> Result<()> {
    let root = &store.root;
    let work = root.join(WORK);
    if !exists(&work, true)? {
        return Ok(());
    }
    let plan: Plan =
        serde_json::from_slice(&bounded_read(&work.join(PLAN), 4096).map_err(unavailable)?)
            .map_err(unavailable)?;
    crate::identity::validate_uuid(&plan.id)?;
    let live = root.join("vault");
    let helper = root.join("bin").join(binary_name());
    let generation = store.meta(GENERATION)?;
    if generation.as_deref() == Some(&plan.id) {
        require_match(store.meta(MARKER)?, Some(&plan.key))?;
        require_match(key_digest(&live)?, Some(&plan.key))?;
        require_match(digest(&helper, MAX_HELPER_BYTES)?, Some(&plan.helper))?;
    } else {
        require_match(generation, plan.prior_generation.as_deref())?;
        // Only undo our own writes. A different executable or key is a
        // conflict, not permission to overwrite a third party's replacement.
        let current = digest(&helper, MAX_HELPER_BYTES)?;
        if current != plan.prior_helper {
            require_match(current, Some(&plan.helper))?;
            if let Some(old) = &plan.prior_helper {
                let saved = work.join("previous-helper");
                require_match(digest(&saved, MAX_HELPER_BYTES)?, Some(old))?;
                rename(&saved, &helper)?;
            } else {
                rename(&helper, &work.join("candidate-helper"))?;
            }
        }
        let candidate = work.join("vault");
        let prior = work.join("previous-vault");
        if !exists(&candidate, true)? {
            require_match(key_digest(&live)?, Some(&plan.key))?;
            rename(&live, &candidate)?;
        }
        if exists(&prior, true)? {
            require_match(key_digest(&prior)?, plan.prior_key.as_deref())?;
            if exists(&live, true)? {
                return Err(fail("vault_activation_conflict"));
            }
            rename(&prior, &live)?;
        }
        require_match(key_digest(&live)?, plan.prior_key.as_deref())?;
        require_match(
            digest(&helper, MAX_HELPER_BYTES)?,
            plan.prior_helper.as_deref(),
        )?;
    }
    retire(root)
}

struct Migration<'a> {
    store: &'a Store,
    bytes: &'a [u8],
    hash: &'a str,
    protector: Arc<dyn Protector>,
    legacy: Arc<dyn Vault>,
    checkpoint: &'a dyn Fn(&str) -> Result<()>,
}

impl DeviceVault {
    /// The caller holds the GUI runtime lock. The embedded bytes and expected
    /// hash come from the same signed GUI build, never from an IPC argument.
    pub fn activate(store: &Store, bytes: &[u8], hash: &str) -> Result<Activation> {
        Self::activate_with_legacy(store, bytes, hash, Arc::new(NativeVault::default()))
    }

    pub(crate) fn activate_with_legacy(
        store: &Store,
        bytes: &[u8],
        hash: &str,
        legacy: Arc<dyn Vault>,
    ) -> Result<Activation> {
        helper_artifact::validate_embedded(bytes, hash, env!("CARGO_PKG_VERSION"))?;
        Migration {
            store,
            bytes,
            hash,
            protector: Arc::new(Device),
            legacy,
            checkpoint: &|_| Ok(()),
        }
        .run()
    }
}

impl Migration<'_> {
    fn open(&self, root: &Path, key: &str, helper_hash: &str) -> Result<DeviceVault> {
        let dir = root.join("vault");
        if !exists(&dir, true)? {
            return Err(fail("vault_unavailable"));
        }
        private_directory(&dir)?;
        let (db, _) = open_existing(&dir, Some(key), self.protector.as_ref())?;
        Ok(DeviceVault {
            root: root.to_owned(),
            helper_hash: helper_hash.to_owned(),
            protector: self.protector.clone(),
            legacy: self.legacy.clone(),
            db: Mutex::new(db),
        })
    }

    fn run(&self) -> Result<Activation> {
        let store = self.store;
        let root = &store.root;
        let bin = root.join("bin");
        private_directory(&bin)?;
        if exists(&root.join(WORK), true)? {
            let _lock = exclusive_helper_lock(root)?;
            recover(store)?;
        }
        let prior_helper = digest(&bin.join(binary_name()), MAX_HELPER_BYTES)?;
        let prior_key = key_digest(&root.join("vault"))?;
        let previous = store.meta(GENERATION)?;
        let marker = store.meta(MARKER)?;
        if marker.is_some() || previous.is_some() {
            require_match(prior_key.clone(), marker.as_deref())?;
            if prior_key.is_none() {
                return Err(fail("vault_unavailable"));
            }
        }
        let trusted = store
            .meta(HELPER_HASH)?
            .filter(|hash| Some(hash) == prior_helper.as_ref());
        if previous.is_some()
            && trusted.as_deref() == Some(self.hash)
            && store.meta("helper_deployed_version")?.as_deref() == Some(env!("CARGO_PKG_VERSION"))
            && let Some(key) = &prior_key
        {
            let vault = self.open(root, key, self.hash)?;
            if vault.grants_present(store)? {
                return Ok(self.active(vault));
            }
        }
        // Keep the old executable callable during all legacy reads. Once
        // acquired, hold the exclusive lock through commit or rollback.
        let mut lock = None;
        match self.install(
            prior_helper.as_deref(),
            prior_key.as_deref(),
            previous,
            &mut lock,
        ) {
            Ok(vault) => Ok(self.active(vault)),
            Err(error) => {
                if lock.is_some() {
                    recover(store)?;
                }
                // Never fall back from a registered device vault to the OS
                // store. Only an original legacy installation can keep using it.
                let vault: Arc<dyn Vault> = match prior_key {
                    Some(key) => {
                        Arc::new(self.open(root, &key, trusted.as_deref().unwrap_or(""))?)
                    }
                    None if !crate::service::legacy_vault_references(store)?.is_empty() => {
                        self.legacy.clone()
                    }
                    None => return Err(error),
                };
                eprintln!("Orbit credential migration deferred: {}", error.code);
                Ok(Activation {
                    vault,
                    helper_hash: trusted,
                    ready: false,
                })
            }
        }
    }

    fn active(&self, vault: DeviceVault) -> Activation {
        Activation {
            vault: Arc::new(vault),
            helper_hash: Some(self.hash.into()),
            ready: true,
        }
    }

    fn stage_vault(&self, stage: &Path, prior_key: Option<&str>) -> Result<String> {
        let dir = stage.join("vault");
        if let Some(key) = prior_key {
            // No other writer can exist. Recover any hot rollback journal,
            // then close SQLite before copying the two encrypted files.
            let prior = self.open(&self.store.root, key, self.hash)?;
            let db = prior.db.into_inner().map_err(unavailable)?;
            let mode: String = db
                .query_row("PRAGMA journal_mode", [], |r| r.get(0))
                .map_err(unavailable)?;
            if !mode.eq_ignore_ascii_case("delete") {
                return Err(fail("vault_unavailable"));
            }
            db.close().map_err(unavailable)?;
            private_directory(&dir)?;
            for name in [KEY, DB] {
                let target = dir.join(name);
                fs::copy(self.store.root.join("vault").join(name), &target).map_err(unavailable)?;
                private_file(&target)?;
                fs::OpenOptions::new()
                    .write(true)
                    .open(&target)
                    .and_then(|f| f.sync_all())
                    .map_err(unavailable)?;
            }
        } else {
            initialize(self.store, &dir, self.protector.as_ref())?;
        }
        private_directory(&dir.join("grants"))?;
        let key = key_digest(&dir)?.ok_or_else(|| fail("vault_unavailable"))?;
        let vault = self.open(stage, &key, self.hash)?;
        let pending = {
            let db = vault.db.lock().map_err(unavailable)?;
            let mut stmt = db.prepare("SELECT reference FROM secrets WHERE legacy=1 AND deleted=0 AND value IS NULL ORDER BY reference").map_err(unavailable)?;
            stmt.query_map([], |r| r.get::<_, String>(0))
                .map_err(unavailable)?
                .collect::<rusqlite::Result<Vec<_>>>()
                .map_err(unavailable)?
        };
        let mut proofs = Vec::new();
        for reference in pending {
            if let Some(value) = vault.get_optional(&reference)? {
                proofs.push((reference, Sha256::digest(value.as_slice())));
            }
        }
        drop(vault);
        (self.checkpoint)("imported")?;
        // Reopen from the persisted envelope, not a key cached by the writer.
        let vault = self.open(stage, &key, self.hash)?;
        for (reference, expected) in proofs {
            if Sha256::digest(vault.get(&reference)?.as_slice()) != expected {
                return Err(fail("vault_unavailable"));
            }
        }
        crate::service::validate_migrated_credentials(self.store, &vault)?;
        vault.stage_grants(self.store)?;
        drop(vault);
        sync(&dir)?;
        (self.checkpoint)("grants_verified")?;
        Ok(key)
    }

    fn install(
        &self,
        prior_helper: Option<&str>,
        prior_key: Option<&str>,
        prior_generation: Option<String>,
        lock: &mut Option<fs::File>,
    ) -> Result<DeviceVault> {
        let store = self.store;
        let revision = store
            .meta("state_revision")?
            .ok_or_else(|| fail("database_unavailable"))?;
        let root = &store.root;
        let live = root.join("vault");
        let helper = root.join("bin").join(binary_name());
        let stage = tempfile::Builder::new()
            .prefix(".vault-stage-")
            .tempdir_in(root)
            .map_err(unavailable)?;
        private_directory(stage.path())?;
        helper_artifact::stage(
            &stage.path().join("candidate-helper"),
            self.bytes,
            self.hash,
        )?;
        if let Some(hash) = prior_helper
            && hash != self.hash
        {
            let old = bounded_read(&helper, MAX_HELPER_BYTES).map_err(unavailable)?;
            helper_artifact::stage(&stage.path().join("previous-helper"), &old, hash)?;
        }
        let key = self.stage_vault(stage.path(), prior_key)?;
        let plan = Plan {
            id: uuid(),
            prior_generation,
            prior_helper: prior_helper.map(str::to_owned),
            prior_key: prior_key.map(str::to_owned),
            helper: self.hash.into(),
            key,
        };
        atomic_write(
            &stage.path().join(PLAN),
            &serde_json::to_vec(&plan).map_err(unavailable)?,
        )?;
        let work = root.join(WORK);
        *lock = Some(exclusive_helper_lock(root)?);
        if store.meta("state_revision")?.as_deref() != Some(&revision) || exists(&work, true)? {
            return Err(fail("vault_activation_conflict"));
        }
        rename(stage.path(), &work)?;
        (self.checkpoint)("prepared")?;
        require_match(key_digest(&live)?, prior_key)?;
        require_match(digest(&helper, MAX_HELPER_BYTES)?, prior_helper)?;
        if prior_key.is_some() {
            rename(&live, &work.join("previous-vault"))?;
            (self.checkpoint)("prior_saved")?;
        }
        rename(&work.join("vault"), &live)?;
        (self.checkpoint)("vault_published")?;
        let vault = self.open(root, &plan.key, self.hash)?;
        if prior_helper != Some(self.hash) {
            require_match(
                digest(&work.join("candidate-helper"), MAX_HELPER_BYTES)?,
                Some(self.hash),
            )?;
            rename(&work.join("candidate-helper"), &helper)?;
        }
        require_match(digest(&helper, MAX_HELPER_BYTES)?, Some(self.hash))?;
        (self.checkpoint)("helper_replaced")?;
        store.set_meta_batch_at(
            Some(&revision),
            &[
                (MARKER, &plan.key),
                (GENERATION, &plan.id),
                (HELPER_HASH, self.hash),
                ("helper_deployed_version", env!("CARGO_PKG_VERSION")),
                ("helper_contract_version", "1"),
                ("helper_deployment_status", "ready"),
            ],
        )?;
        // Only housekeeping remains. On interruption recover() recognizes
        // the committed generation and never restores an old authorization.
        if (self.checkpoint)("committed").is_ok() {
            let _ = retire(root);
        }
        Ok(vault)
    }
}

#[cfg(test)]
pub(super) fn exercise(
    store: &Store,
    bytes: &[u8],
    protector: Arc<dyn Protector>,
    legacy: Arc<dyn Vault>,
    checkpoint: &dyn Fn(&str) -> Result<()>,
) -> Result<Activation> {
    Migration {
        store,
        bytes,
        hash: &sha256(bytes),
        protector,
        legacy,
        checkpoint,
    }
    .run()
}
