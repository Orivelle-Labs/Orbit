//! Opt-in native test. All inputs, keys and deployed binaries are scoped to a
//! temporary directory next to the project-built helper. No legacy items exist.
#![cfg(any(target_os = "macos", windows))]

use orbit_core::{
    dto::ClientKind,
    helper_artifact::deploy_embedded,
    identity::{
        HelperBinding, InferenceSecret, Installation, authorization_epoch_reference, sha256, uuid,
    },
    store::Store,
    vault::{DeviceVault, Vault},
};
use std::{fs, path::PathBuf, process::Command};

#[test]
#[ignore = "requires Secure Enclave or DPAPI and ORBIT_BUNDLED_HELPER_PATH"]
fn device_round_trip_and_standalone_helper() {
    let source = PathBuf::from(std::env::var_os("ORBIT_BUNDLED_HELPER_PATH").unwrap())
        .canonicalize()
        .unwrap();
    let project = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    assert!(source.starts_with(&project));
    let tmp = tempfile::tempdir_in(source.parent().unwrap()).unwrap();
    let root = tmp.path();
    let bytes = fs::read(&source).unwrap();
    let hash = sha256(&bytes);
    let store = Store::open(root).unwrap();
    let exe = deploy_embedded(&store, &bytes, &hash, env!("CARGO_PKG_VERSION")).unwrap();
    let vault = DeviceVault::open(&store, hash.clone()).unwrap();
    let installation = Installation::create("https://orbit-test.invalid", &vault).unwrap();
    store
        .put(
            "installation",
            &sha256(installation.origin.as_bytes()),
            &installation.origin,
            &installation,
        )
        .unwrap();
    let account = "synthetic";
    let revision = sha256(b"test revision");
    let reference = format!(
        "inference/{}/{}/{}",
        installation.id,
        sha256(account.as_bytes()),
        revision
    );
    let epoch = authorization_epoch_reference(&installation.origin, &installation.id, account);
    store.set_meta(&epoch, "7").unwrap();
    let binding = HelperBinding {
        id: uuid(),
        client: ClientKind::Codex,
        origin: installation.origin.clone(),
        account_id: account.into(),
        installation_id: installation.id.clone(),
        provider_id: "openai".into(),
        credential_revision: revision.clone(),
        secret_reference: reference.clone(),
        enabled: true,
        expires_at: None,
        authorization_epoch: 7,
    };
    let secret = InferenceSecret {
        origin: binding.origin.clone(),
        account_id: account.into(),
        installation_id: installation.id.clone(),
        provider_id: binding.provider_id.clone(),
        credential_revision: revision,
        token: format!("orv_sk_{}", uuid()),
        expires_at: None,
        authorization_epoch: 7,
    };
    let value = serde_json::to_vec(&secret).unwrap();
    vault.put(&reference, &value).unwrap();
    vault.prepare_helper(&store, &binding).unwrap();
    store
        .put("binding", &binding.id, account, &binding)
        .unwrap();
    drop(vault);
    drop(store);

    // No open GUI, no inherited key and deliberately no desktop key file
    // available while the independent helper is being exercised.
    let key = root.join("vault/vault.key");
    let moved = root.join("held-for-test");
    fs::rename(&key, &moved).unwrap();
    let invoke = |mode: &str| {
        Command::new(&exe)
            .args([mode, &binding.id])
            .output()
            .unwrap()
    };
    let output = invoke("codex");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.stdout, format!("{}\n", secret.token).as_bytes());
    let wrong_mode = invoke("claude-map");
    assert!(!wrong_mode.status.success() && wrong_mode.stdout.is_empty());
    let store = Store::open(root).unwrap();
    // Optional upgrade check. Replace the executable while the desktop key
    // is still unavailable. No reissue of the original grant is possible.
    let hash = if let Some(replacement) = std::env::var_os("ORBIT_REPLACEMENT_HELPER_PATH") {
        let replacement = PathBuf::from(replacement).canonicalize().unwrap();
        assert!(replacement.starts_with(&project));
        let bytes = fs::read(replacement).unwrap();
        let updated = sha256(&bytes);
        assert_ne!(updated, hash);
        deploy_embedded(&store, &bytes, &updated, env!("CARGO_PKG_VERSION")).unwrap();
        let upgraded = invoke("codex");
        assert!(
            upgraded.status.success(),
            "{}",
            String::from_utf8_lossy(&upgraded.stderr)
        );
        assert_eq!(upgraded.stdout, output.stdout);
        updated
    } else {
        hash
    };
    assert!(DeviceVault::open(&store, hash.clone()).is_err());
    fs::rename(&moved, &key).unwrap();
    let vault = DeviceVault::open(&store, hash).unwrap();
    assert_eq!(vault.get(&reference).unwrap().as_slice(), value);
    assert_eq!(vault.get(&installation.backup_reference).unwrap().len(), 32);
    store.set_meta(&epoch, "8").unwrap();
    let revoked = invoke("codex");
    assert!(!revoked.status.success() && revoked.stdout.is_empty());
    vault.delete(&reference).unwrap();
    assert_eq!(fs::read_dir(root.join("vault/grants")).unwrap().count(), 0);
    assert!(vault.get_optional(&reference).unwrap().is_none());
}
