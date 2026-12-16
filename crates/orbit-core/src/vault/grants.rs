//! Independently sealed helper grants. No helper read path needs the SQLCipher
//! key, the desktop vault, or access to either legacy credential provider.
use super::{
    Vault,
    device::{DeviceVault, MAX_SECRET, random_key, unavailable},
    protector::{Device, MAX_ENVELOPE, Protector},
};
use crate::{
    claude_mapping::{MappingRecord, binding_digest, mapped_helper_token, unmapped_helper_token},
    config::atomic_write,
    dto::ClientKind,
    error::{Result, fail},
    helper_artifact::{MAX_HELPER_BYTES, binary_name},
    identity::{HelperBinding, sha256, validate_uuid},
    images::bounded_read,
    store::Store,
    updates::exclusive_helper_lock,
};
use chacha20poly1305::{
    KeyInit, XChaCha20Poly1305, XNonce,
    aead::{Aead, Payload},
};
use rand::{RngCore, rngs::OsRng};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};
use zeroize::Zeroizing;

const HEADER: &[u8] = b"ORBG\x01";
const LIMIT: u64 = (MAX_SECRET + MAX_ENVELOPE + 64) as u64;

pub struct GrantReader {
    path: PathBuf,
    reference: String,
    scope: [u8; 32],
    protector: Arc<dyn Protector>,
}

impl GrantReader {
    pub fn for_binding(root: &Path, binding: &HelperBinding, mapped: bool) -> Result<Self> {
        Self::new(root, binding, mapped, Arc::new(Device))
    }
    pub(super) fn new(
        root: &Path,
        binding: &HelperBinding,
        mapped: bool,
        protector: Arc<dyn Protector>,
    ) -> Result<Self> {
        validate_uuid(&binding.id)?;
        if !binding.enabled
            || !binding.secret_reference.starts_with("inference/")
            || (mapped && binding.client != ClientKind::Claude)
        {
            return Err(fail("binding_disabled"));
        }
        let reference = if mapped {
            format!("claude-map/{}", binding.id)
        } else {
            binding.secret_reference.clone()
        };
        let scope = Sha256::digest(
            format!(
                "io.powerbyte.orivelle.orbit/grant/v1/{mapped}/{}",
                binding_digest(binding)?
            )
            .as_bytes(),
        )
        .into();
        let name = format!(
            "{}-{}-{}.grant",
            sha256(binding.secret_reference.as_bytes()),
            binding.id,
            if mapped { "map" } else { "direct" }
        );
        Ok(Self {
            path: root.join("vault/grants").join(name),
            reference,
            scope,
            protector,
        })
    }
    fn seal(&self, value: &[u8]) -> Result<Vec<u8>> {
        let key = random_key()?;
        let envelope = self
            .protector
            .transform(true, &self.scope, key.as_slice())?;
        let mut nonce = [0; 24];
        OsRng.try_fill_bytes(&mut nonce).map_err(unavailable)?;
        let cipher = XChaCha20Poly1305::new_from_slice(key.as_slice()).map_err(unavailable)?;
        let encrypted = cipher
            .encrypt(
                XNonce::from_slice(&nonce),
                Payload {
                    msg: value,
                    aad: &self.scope,
                },
            )
            .map_err(unavailable)?;
        let len = u16::try_from(envelope.len())
            .map_err(unavailable)?
            .to_be_bytes();
        Ok([HEADER, &len, &nonce, &envelope, &encrypted].concat())
    }
    fn open(&self, bytes: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
        let body = bytes
            .strip_prefix(HEADER)
            .ok_or_else(|| fail("credential_missing"))?;
        if body.len() < 26 {
            return Err(fail("credential_missing"));
        }
        let n = u16::from_be_bytes([body[0], body[1]]) as usize;
        if n == 0
            || n > MAX_ENVELOPE
            || body.len() <= 26 + n + 16
            || body.len() > 26 + n + 16 + MAX_SECRET
        {
            return Err(fail("credential_missing"));
        }
        let key = self
            .protector
            .transform(false, &self.scope, &body[26..26 + n])?;
        let cipher = XChaCha20Poly1305::new_from_slice(&key).map_err(unavailable)?;
        let value = cipher
            .decrypt(
                XNonce::from_slice(&body[2..26]),
                Payload {
                    msg: &body[26 + n..],
                    aad: &self.scope,
                },
            )
            .map_err(|_| fail("credential_missing"))?;
        Ok(Zeroizing::new(value))
    }
}

impl Vault for GrantReader {
    fn get(&self, reference: &str) -> Result<Zeroizing<Vec<u8>>> {
        if reference != self.reference {
            return Err(fail("binding_disabled"));
        }
        self.open(&bounded_read(&self.path, LIMIT).map_err(|_| fail("credential_missing"))?)
    }
    fn put(&self, _: &str, _: &[u8]) -> Result<()> {
        Err(fail("binding_disabled"))
    }
    fn delete(&self, _: &str) -> Result<()> {
        Err(fail("binding_disabled"))
    }
}

fn is_mapped(store: &Store, binding: &HelperBinding) -> Result<bool> {
    Ok(binding.client == ClientKind::Claude
        && store
            .get::<MappingRecord>("claude-mapping", &binding.id)?
            .is_some())
}

impl DeviceVault {
    pub(super) fn publish_helper(&self, store: &Store, binding: &HelperBinding) -> Result<()> {
        let reader = GrantReader::new(
            &self.root,
            binding,
            is_mapped(store, binding)?,
            self.protector.clone(),
        )?;
        let value = self.get(&reader.reference)?;
        let _lock = exclusive_helper_lock(&self.root)?;
        let helper = self.root.join("bin").join(binary_name());
        #[cfg(windows)]
        let _helper = crate::windows_fs::lock_installed_file(&helper)?;
        let bytes =
            bounded_read(&helper, MAX_HELPER_BYTES).map_err(|_| fail("helper_artifact_invalid"))?;
        if sha256(&bytes) != self.helper_hash {
            return Err(fail("helper_artifact_invalid"));
        }
        self.write_verified_grant(binding, &reader, &value)
    }

    fn write_verified_grant(
        &self,
        binding: &HelperBinding,
        reader: &GrantReader,
        value: &[u8],
    ) -> Result<()> {
        let packet = reader.seal(value)?;
        self.commit_grant(&binding.secret_reference, &reader.reference, value, || {
            atomic_write(&reader.path, &packet)?;
            if reader.get(&reader.reference)?.as_slice() != value {
                return Err(fail("vault_unavailable"));
            }
            Ok(())
        })
    }

    /// A disabled or retired binding is not part of the cutover. An error
    /// reading an otherwise live grant, however, must abort the entire batch.
    fn active_grants(&self, store: &Store) -> Result<Vec<(HelperBinding, GrantReader, bool)>> {
        use crate::identity::{authorization_epoch_reference, credential_disabled_reference};
        let mut active = Vec::new();
        let now = chrono::Utc::now().timestamp();
        for b in store.list::<HelperBinding>("binding", None)? {
            if !b.enabled
                || b.expires_at.is_some_and(|at| at <= now)
                || store
                    .meta(&credential_disabled_reference(&b.secret_reference))?
                    .as_deref()
                    == Some("1")
                || store
                    .meta(&format!("installation_forgetting/{}", b.installation_id))?
                    .as_deref()
                    == Some("1")
                || store
                    .meta(&authorization_epoch_reference(
                        &b.origin,
                        &b.installation_id,
                        &b.account_id,
                    ))?
                    .and_then(|s| s.parse::<u64>().ok())
                    != Some(b.authorization_epoch)
            {
                continue;
            }
            let mapped = is_mapped(store, &b)?;
            let reader = GrantReader::new(&self.root, &b, mapped, self.protector.clone())?;
            active.push((b, reader, mapped));
        }
        Ok(active)
    }

    pub(super) fn grants_present(&self, store: &Store) -> Result<bool> {
        Ok(self.active_grants(store)?.iter().all(|(_, reader, _)| {
            fs::symlink_metadata(&reader.path)
                .is_ok_and(|m| m.is_file() && m.len() > 0 && m.len() <= LIMIT)
        }))
    }

    /// Only the unpublished candidate directory is writable here. The old
    /// executable remains available until every grant has passed readback.
    pub(super) fn stage_grants(&self, store: &Store) -> Result<()> {
        for (b, reader, mapped) in self.active_grants(store)? {
            let now = chrono::Utc::now().timestamp();
            if store
                .installation(&b.origin)?
                .is_none_or(|i| i.id != b.installation_id)
            {
                return Err(fail("binding_disabled"));
            }
            if mapped {
                crate::identity::bound_helper_token(&b, b.client, &b.id, store, self, now)?;
                mapped_helper_token(&b.id, store, self, now)?;
            } else {
                unmapped_helper_token(&b, b.client, &b.id, store, self, now)?;
            }
            let value = self.get(&reader.reference)?;
            self.write_verified_grant(&b, &reader, &value)?;
        }
        Ok(())
    }
}

pub(super) fn remove(root: &Path, reference: &str) -> Result<()> {
    let mapped = reference.strip_prefix("claude-map/");
    if mapped.is_none() && !reference.starts_with("inference/") {
        return Ok(());
    }
    let prefix = format!("{}-", sha256(reference.as_bytes()));
    for entry in fs::read_dir(root.join("vault/grants")).map_err(unavailable)? {
        let entry = entry.map_err(unavailable)?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if name.ends_with(".grant")
            && (name.starts_with(&prefix)
                || mapped.is_some_and(|id| name.ends_with(&format!("-{id}-map.grant"))))
        {
            fs::remove_file(entry.path()).map_err(unavailable)?;
        }
    }
    Ok(())
}
