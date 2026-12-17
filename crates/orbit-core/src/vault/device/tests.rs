use super::*;
use crate::{
    dto::ClientKind,
    helper_artifact::binary_name,
    identity::{InferenceSecret, Installation, authorization_epoch_reference, uuid},
    vault::{FakeVault, GrantReader},
};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

// Opaque handles live only for the duration of a test. There is no production
// software key path. These tests still run the actual SQLCipher and grant code.
type HeldKey = ([u8; 32], Vec<u8>, Vec<u8>);
#[derive(Default)]
struct Hardware(Mutex<Vec<HeldKey>>);
impl Protector for Hardware {
    fn transform(&self, wrap: bool, scope: &[u8; 32], input: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
        let mut keys = self.0.lock().unwrap();
        if wrap {
            let handle = uuid().into_bytes();
            keys.push((*scope, handle.clone(), input.to_vec()));
            return Ok(Zeroizing::new(handle));
        }
        keys.iter()
            .find(|(s, handle, _)| s == scope && handle == input)
            .map(|(_, _, key)| Zeroizing::new(key.clone()))
            .ok_or_else(|| fail("vault_unavailable"))
    }
}

#[derive(Default)]
struct Legacy {
    items: FakeVault,
    accesses: AtomicUsize,
    deny: AtomicBool,
}
impl Vault for Legacy {
    fn get(&self, _: &str) -> Result<Zeroizing<Vec<u8>>> {
        panic!("expected exact optional read")
    }
    fn get_optional(&self, reference: &str) -> Result<Option<Zeroizing<Vec<u8>>>> {
        self.accesses.fetch_add(1, Ordering::SeqCst);
        if self.deny.load(Ordering::SeqCst) {
            return Err(fail("vault_unavailable"));
        }
        self.items.get_optional(reference)
    }
    fn put(&self, _: &str, _: &[u8]) -> Result<()> {
        panic!("legacy write")
    }
    fn delete(&self, reference: &str) -> Result<()> {
        if self.deny.load(Ordering::SeqCst) {
            return Err(fail("vault_unavailable"));
        }
        self.items.delete(reference)
    }
}

struct Fixture {
    store: Store,
    hardware: Arc<Hardware>,
    legacy: Arc<Legacy>,
    _tmp: tempfile::TempDir,
}
impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let store = Store::open(temp.path()).unwrap();
        private_directory(&store.root.join("bin")).unwrap();
        atomic_write(&store.root.join("bin").join(binary_name()), b"test-helper").unwrap();
        store
            .set_meta("helper_deployed_sha256", &sha256(b"test-helper"))
            .unwrap();
        Self {
            store,
            hardware: Arc::default(),
            legacy: Arc::default(),
            _tmp: temp,
        }
    }
    fn open(&self) -> Result<DeviceVault> {
        DeviceVault::with_backends(
            &self.store,
            sha256(b"test-helper"),
            self.hardware.clone(),
            self.legacy.clone(),
        )
    }
    fn activate(&self, bytes: &[u8], fault: &dyn Fn(&str) -> Result<()>) -> Result<Activation> {
        activation::exercise(
            &self.store,
            bytes,
            self.hardware.clone(),
            self.legacy.clone(),
            fault,
        )
    }
    fn existing(&self) -> Installation {
        let inst = Installation::create("https://synthetic.invalid", &self.legacy.items).unwrap();
        self.store
            .put(
                "installation",
                &sha256(inst.origin.as_bytes()),
                &inst.origin,
                &inst,
            )
            .unwrap();
        inst
    }
    fn helper(&self) -> Vec<u8> {
        fs::read(self.store.root.join("bin").join(binary_name())).unwrap()
    }

    fn assert_original(&self) {
        assert_eq!(self.helper(), b"test-helper");
        assert_eq!(
            self.store.meta("helper_deployed_sha256").unwrap(),
            Some(sha256(b"test-helper"))
        );
        assert_eq!(self.store.meta(MARKER).unwrap(), None);
        assert_eq!(self.store.meta("vault_activation_v1").unwrap(), None);
        assert!(!self.store.root.join("vault").exists());
        assert!(!self.store.root.join(".vault-cutover").exists());
    }
}

#[test]
fn long_task_history_migrates_each_reference_once_and_retries_after_denial() {
    let f = Fixture::new();
    let inst = f.existing();
    let reference = format!(
        "inference/{}/{}/{}",
        inst.id,
        sha256(b"actor"),
        sha256(b"revision")
    );
    f.legacy.items.put(&reference, b"history-only").unwrap();
    let snapshot = serde_json::json!({
        "task": {
            "id": uuid(), "account_id": "actor", "connection_id": uuid(), "connection_revision": 1,
            "credential_revision": sha256(b"revision"), "node_id": "node", "kind": "generation",
            "requested_model": "image", "prompt": "a".repeat(crate::images::MAX_PROMPT_BYTES),
            "parameters": {}, "state": "completed", "result_state": "confirmed",
            "charge_state": "charged", "charges": [], "image_ids": []
        },
        "panel_origin": inst.origin, "edge_base_url": "https://synthetic.invalid",
        "provider_id": "openai", "installation_id": inst.id, "secret_reference": reference,
        "model_revision": "one", "maximum_request_bytes": 1024, "maximum_results": 1, "inputs": []
    });
    let payload = snapshot.to_string();
    serde_json::from_str::<crate::images::TaskSnapshot>(&payload).unwrap();
    assert!(payload.len() * 2049 > 64 * 1024 * 1024);
    let db = Connection::open(f.store.root.join("orbit.sqlite3")).unwrap();
    db.execute(
        "WITH RECURSIVE ids(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM ids WHERE n<2049)
         INSERT INTO records SELECT 'task-snapshot',cast(n AS TEXT),'actor',
         json_set(?1,'$.task.id',cast(n AS TEXT)) FROM ids",
        [&payload],
    )
    .unwrap();
    drop(db);
    f.legacy.deny.store(true, Ordering::SeqCst);
    assert!(!f.activate(b"upgrade", &|_| Ok(())).unwrap().ready);
    f.assert_original();
    f.legacy.deny.store(false, Ordering::SeqCst);
    f.legacy.accesses.store(0, Ordering::SeqCst);
    let activated = f.activate(b"upgrade", &|_| Ok(())).unwrap();
    assert!(activated.ready);
    assert_eq!(
        activated.vault.get(&reference).unwrap().as_slice(),
        b"history-only"
    );
    assert_eq!(f.legacy.accesses.load(Ordering::SeqCst), 3);
}

#[test]
fn fresh_database_is_encrypted_and_never_looks_up_new_references() {
    let f = Fixture::new();
    f.legacy.deny.store(true, Ordering::SeqCst);
    let vault = f.open().unwrap();
    let inst = Installation::create("https://synthetic.invalid", &vault).unwrap();
    let key = format!("account/{}/{}/session", inst.id, sha256(b"account"));
    let value = b"distinctive-test-session-should-never-be-on-disk";
    assert!(vault.get_optional(&key).unwrap().is_none());
    vault.put(&key, value).unwrap();
    drop(vault);
    let db = f.store.root.join("vault/vault.sqlite3");
    let bytes = fs::read(&db).unwrap();
    assert!(!bytes.starts_with(b"SQLite format 3"));
    assert!(!bytes.windows(value.len()).any(|w| w == value));
    assert!(
        connect(&db, &[9; 32])
            .and_then(|db| db
                .query_row("SELECT count(*) FROM secrets", [], |r| r.get::<_, i64>(0))
                .map_err(unavailable))
            .is_err()
    );
    let reopened = f.open().unwrap();
    assert_eq!(reopened.get(&key).unwrap().as_slice(), value);
    reopened.delete(&key).unwrap();
    assert!(reopened.get_optional(&key).unwrap().is_none());
    assert_eq!(f.legacy.accesses.load(Ordering::SeqCst), 0);
}

#[test]
fn denied_migration_retries_then_uses_only_sqlcipher_and_tombstones_failed_cleanup() {
    let f = Fixture::new();
    let key = f.existing().backup_reference;
    let expected = f.legacy.items.get(&key).unwrap();
    let vault = f.open().unwrap();
    assert_eq!(f.legacy.accesses.load(Ordering::SeqCst), 0);
    f.legacy.deny.store(true, Ordering::SeqCst);
    assert_eq!(
        vault.get_optional(&key).unwrap_err().code,
        "vault_unavailable"
    );
    f.legacy.deny.store(false, Ordering::SeqCst);
    assert_eq!(vault.get(&key).unwrap(), expected);
    drop(vault);
    f.legacy.items.put(&key, b"stale").unwrap();
    f.legacy.deny.store(true, Ordering::SeqCst);
    let vault = f.open().unwrap();
    assert_eq!(vault.get(&key).unwrap(), expected);
    assert!(vault.delete(&key).is_err());
    drop(vault);
    let restarted = f.open().unwrap();
    assert!(restarted.get_optional(&key).unwrap().is_none());
    f.legacy.deny.store(false, Ordering::SeqCst);
    restarted.delete(&key).unwrap();
    assert!(f.legacy.items.get_optional(&key).unwrap().is_none());
    assert_eq!(f.legacy.accesses.load(Ordering::SeqCst), 2);
}

#[test]
fn lost_or_damaged_files_never_trigger_reinitialization() {
    let f = Fixture::new();
    drop(f.open().unwrap());
    let dir = f.store.root.join("vault");
    for name in [KEY, DB] {
        let file = dir.join(name);
        let data = fs::read(&file).unwrap();
        fs::remove_file(&file).unwrap();
        assert!(f.open().is_err() && !file.exists());
        fs::write(&file, b"damaged").unwrap();
        assert!(f.open().is_err());
        assert_eq!(fs::read(&file).unwrap(), b"damaged");
        fs::write(&file, data).unwrap();
    }
    fs::rename(&dir, f.store.root.join("saved")).unwrap();
    assert!(f.open().is_err() && !dir.exists());
}

#[test]
fn mapped_grant_cannot_read_real_inference_and_creation_is_exclusive() {
    let f = Fixture::new();
    let vault = f.open().unwrap();
    let mut binding = make_binding(&f.existing());
    binding.client = ClientKind::Claude;
    let key = format!("claude-map/{}", binding.id);
    vault
        .create_claude_mapping_secret(&binding.id, b"local")
        .unwrap();
    assert!(
        vault
            .create_claude_mapping_secret(&binding.id, b"other")
            .is_err()
    );
    assert!(vault.put(&key, b"other").is_err());
    assert_eq!(vault.get(&key).unwrap().as_slice(), b"local");
    let reader = GrantReader::new(&f.store.root, &binding, true, f.hardware.clone()).unwrap();
    assert_eq!(
        reader.get(&binding.secret_reference).unwrap_err().code,
        "binding_disabled"
    );
    assert!(reader.put(&key, b"other").is_err());
    assert!(reader.delete(&key).is_err());
}

fn make_binding(inst: &Installation) -> HelperBinding {
    let revision = sha256(b"rev");
    HelperBinding {
        id: uuid(),
        client: ClientKind::Codex,
        origin: inst.origin.clone(),
        installation_id: inst.id.clone(),
        account_id: "test".into(),
        provider_id: "openai".into(),
        secret_reference: format!("inference/{}/{}/{}", inst.id, sha256(b"test"), revision),
        credential_revision: revision,
        enabled: true,
        expires_at: None,
        authorization_epoch: 3,
    }
}

#[test]
fn late_grant_publication_cannot_recreate_a_replaced_or_revoked_grant() {
    let f = Fixture::new();
    let binding = make_binding(&f.existing());
    let vault = f.open().unwrap();
    let inference = &binding.secret_reference;
    let mapping = format!("claude-map/{}", binding.id);
    vault.put(inference, b"initial").unwrap();
    vault
        .create_claude_mapping_secret(&binding.id, b"local")
        .unwrap();
    let initial = vault.get(inference).unwrap();
    let local = vault.get(&mapping).unwrap();
    let late = |key: &str, bytes: &[u8]| {
        let result = vault.commit_grant(inference, key, bytes, || panic!("late publication"));
        assert_eq!(result.unwrap_err().code, "binding_disabled");
    };
    vault.put(inference, b"replaced").unwrap();
    late(inference, &initial);
    vault.delete(inference).unwrap();
    late(inference, b"replaced");
    late(&mapping, &local);
}

#[test]
fn denied_or_missing_legacy_credential_keeps_the_helper_and_retries_current_data() {
    let f = Fixture::new();
    let inst = f.existing();
    f.legacy.deny.store(true, Ordering::SeqCst);
    let denied = f.activate(b"upgrade", &|_| Ok(())).unwrap();
    assert!(!denied.ready);
    assert_eq!(denied.helper_hash, Some(sha256(b"test-helper")));
    f.assert_original();
    f.legacy.deny.store(false, Ordering::SeqCst);
    f.legacy.items.delete(&inst.backup_reference).unwrap();
    assert!(!f.activate(b"upgrade", &|_| Ok(())).unwrap().ready);
    f.assert_original();
    f.legacy
        .items
        .put(&inst.backup_reference, &[42; 32])
        .unwrap();
    assert_eq!(
        denied
            .vault
            .get_optional(&inst.backup_reference)
            .unwrap()
            .unwrap()
            .as_slice(),
        &[42; 32]
    );
    let retried = f.activate(b"upgrade", &|_| Ok(())).unwrap();
    assert!(retried.ready);
    assert_eq!(f.helper(), b"upgrade");
    assert_eq!(
        retried
            .vault
            .get(&inst.backup_reference)
            .unwrap()
            .as_slice(),
        &[42; 32]
    );
    assert!(f.legacy.items.get(&inst.signing_reference).is_ok());
    let reads = f.legacy.accesses.load(Ordering::SeqCst);
    drop(retried);
    f.legacy.deny.store(true, Ordering::SeqCst);
    assert!(
        f.activate(b"upgrade", &|_| panic!("already activated"))
            .unwrap()
            .ready
    );
    assert_eq!(f.legacy.accesses.load(Ordering::SeqCst), reads);
}

#[test]
fn failure_before_or_after_helper_replacement_restores_the_entire_legacy_installation() {
    for point in [
        "imported",
        "grants_verified",
        "prepared",
        "vault_published",
        "helper_replaced",
    ] {
        let f = Fixture::new();
        let inst = f.existing();
        let before = f.legacy.items.get(&inst.backup_reference).unwrap();
        let prior = f
            .activate(b"upgrade", &|stage| {
                if stage == "grants_verified" {
                    assert_eq!(f.helper(), b"test-helper");
                    assert!(crate::updates::exclusive_helper_lock(&f.store.root).is_ok());
                }
                if stage == "helper_replaced" {
                    assert_eq!(f.helper(), b"upgrade");
                    assert!(crate::updates::exclusive_helper_lock(&f.store.root).is_err());
                }
                if stage == point {
                    return Err(fail("synthetic_failure"));
                }
                Ok(())
            })
            .unwrap();
        assert!(!prior.ready, "{point}");
        f.assert_original();
        assert_eq!(
            prior
                .vault
                .get_optional(&inst.backup_reference)
                .unwrap()
                .unwrap(),
            before
        );
        assert!(f.activate(b"upgrade", &|_| Ok(())).unwrap().ready);
    }
}

#[test]
fn interrupted_cutover_recovers_by_generation_before_automatic_retry() {
    for point in [
        "prepared",
        "prior_saved",
        "vault_published",
        "helper_replaced",
        "committed",
    ] {
        let f = Fixture::new();
        let inst = f.existing();
        let first = f.activate(b"first", &|_| Ok(())).unwrap();
        assert!(first.ready);
        first.vault.put(&inst.backup_reference, &[91; 32]).unwrap();
        drop(first);
        f.legacy.deny.store(true, Ordering::SeqCst);
        let old_id = f.store.meta("vault_activation_v1").unwrap().unwrap();
        let old_db = fs::read(f.store.root.join("vault/vault.sqlite3")).unwrap();
        let crash = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = f.activate(b"second", &|stage| {
                if stage == point {
                    panic!("synthetic crash at {point}");
                }
                Ok(())
            });
        }));
        assert!(crash.is_err(), "{point}");
        assert!(f.store.root.join(".vault-cutover/plan.json").exists());
        let reopened = Store::open(&f.store.root).unwrap();
        let retried = activation::exercise(
            &reopened,
            b"second",
            f.hardware.clone(),
            f.legacy.clone(),
            &|stage| {
                assert_ne!(
                    point, "committed",
                    "a committed migration cannot be replayed"
                );
                if stage == "imported" {
                    assert_eq!(f.helper(), b"first");
                    assert_eq!(
                        reopened.meta("vault_activation_v1").unwrap().as_ref(),
                        Some(&old_id)
                    );
                    assert_eq!(
                        fs::read(f.store.root.join("vault/vault.sqlite3")).unwrap(),
                        old_db
                    );
                }
                Ok(())
            },
        )
        .unwrap();
        assert!(retried.ready);
        assert_eq!(f.helper(), b"second");
        assert!(!f.store.root.join(".vault-cutover").exists());
        assert_eq!(
            retried
                .vault
                .get(&inst.backup_reference)
                .unwrap()
                .as_slice(),
            &[91; 32]
        );
        assert_ne!(
            reopened.meta("vault_activation_v1").unwrap().unwrap(),
            old_id
        );
    }
}

#[test]
fn a_late_metadata_change_rolls_back_cutover_without_undoing_the_change() {
    let f = Fixture::new();
    f.existing();
    let activation = f
        .activate(b"upgrade", &|stage| {
            if stage == "helper_replaced" {
                f.store.set_meta("test_revocation", "persist")?;
            }
            Ok(())
        })
        .unwrap();
    assert!(!activation.ready);
    assert_eq!(
        f.store.meta("test_revocation").unwrap().as_deref(),
        Some("persist")
    );
    f.assert_original();
}

#[test]
fn a_partial_encrypted_vault_never_falls_back_to_stale_legacy_values() {
    let f = Fixture::new();
    let inst = f.existing();
    let partial = f.open().unwrap();
    partial.put(&inst.backup_reference, &[57; 32]).unwrap();
    drop(partial);
    f.legacy.deny.store(true, Ordering::SeqCst);
    let previous = f.activate(b"upgrade", &|_| Ok(())).unwrap();
    assert!(!previous.ready);
    assert_eq!(
        previous
            .vault
            .get(&inst.backup_reference)
            .unwrap()
            .as_slice(),
        &[57; 32]
    );
    drop(previous);
    f.legacy.deny.store(false, Ordering::SeqCst);
    let next = f.activate(b"upgrade", &|_| Ok(())).unwrap();
    assert!(next.ready);
    assert_eq!(
        next.vault.get(&inst.backup_reference).unwrap().as_slice(),
        &[57; 32]
    );
    drop(next);
    fs::remove_file(f.store.root.join("vault/vault.key")).unwrap();
    assert!(f.activate(b"another", &|_| Ok(())).is_err());
    assert_eq!(f.helper(), b"upgrade");
}

#[test]
fn an_invalid_active_grant_blocks_the_switch_but_retired_grants_do_not() {
    let f = Fixture::new();
    let b = make_binding(&f.existing());
    f.store.put("binding", &b.id, &b.account_id, &b).unwrap();
    let epoch = authorization_epoch_reference(&b.origin, &b.installation_id, &b.account_id);
    f.store.set_meta(&epoch, "3").unwrap();
    f.legacy
        .items
        .put(&b.secret_reference, b"malformed")
        .unwrap();
    assert!(!f.activate(b"upgrade", &|_| Ok(())).unwrap().ready);
    f.assert_original();
    f.store.set_meta(&epoch, "4").unwrap();
    assert!(f.activate(b"upgrade", &|_| Ok(())).unwrap().ready);
    assert_eq!(
        fs::read_dir(f.store.root.join("vault/grants"))
            .unwrap()
            .count(),
        0
    );
}

#[test]
fn active_legacy_binding_migrates_into_a_scoped_tamper_evident_grant() {
    let f = Fixture::new();
    let inst = f.existing();
    let b = make_binding(&inst);
    let value = serde_json::to_vec(&InferenceSecret {
        origin: inst.origin.clone(),
        installation_id: inst.id.clone(),
        account_id: b.account_id.clone(),
        provider_id: b.provider_id.clone(),
        credential_revision: b.credential_revision.clone(),
        token: "orv_sk_synthetic".into(),
        expires_at: None,
        authorization_epoch: 3,
    })
    .unwrap();
    let reference = &b.secret_reference;
    f.legacy.items.put(reference, &value).unwrap();
    f.store.put("binding", &b.id, &b.account_id, &b).unwrap();
    f.store
        .set_meta(
            &authorization_epoch_reference(&b.origin, &inst.id, &b.account_id),
            "3",
        )
        .unwrap();
    let deployment = f.activate(b"test-helper", &|_| Ok(())).unwrap();
    assert!(deployment.ready);
    let vault = deployment.vault;
    let reader = |b| GrantReader::new(&f.store.root, b, false, f.hardware.clone()).unwrap();
    assert_eq!(reader(&b).get(reference).unwrap().as_slice(), value);
    assert!(reader(&b).get(&inst.signing_reference).is_err());
    let mut changed = b.clone();
    changed.authorization_epoch += 1;
    assert!(reader(&changed).get(reference).is_err());
    let path = fs::read_dir(f.store.root.join("vault/grants"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let mut bytes = fs::read(&path).unwrap();
    assert!(!bytes.windows(b"orv_sk_".len()).any(|w| w == b"orv_sk_"));
    *bytes.last_mut().unwrap() ^= 1;
    fs::write(&path, bytes).unwrap();
    assert!(reader(&b).get(reference).is_err());
    fs::write(f.store.root.join("bin").join(binary_name()), b"replaced").unwrap();
    assert_eq!(
        vault.prepare_helper(&f.store, &b).unwrap_err().code,
        "helper_artifact_invalid"
    );
    vault.delete(reference).unwrap();
    assert!(!path.exists());
    drop(vault);
    assert!(f.open().unwrap().get_optional(reference).unwrap().is_none());
    assert!(!path.exists());
}
