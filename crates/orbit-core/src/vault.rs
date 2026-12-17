use crate::error::{Result, fail};
use std::sync::Mutex;
use zeroize::Zeroizing;

/// Credential services are independent of the desktop application identifier.
pub const CREDENTIAL_SERVICE: &str = "io.powerbyte.orivelle.orbit";
pub const LEGACY_CREDENTIAL_SERVICE: &str = "io.orivelle.orbit";

mod device;
mod grants;
mod protector;
pub use device::{Activation, DeviceVault};
pub use grants::GrantReader;

#[cfg(any(target_os = "macos", windows, test))]
mod entries;
#[cfg(all(test, target_os = "macos"))]
mod macos_mapping_access;
#[cfg(all(test, windows))]
mod windows_mapping_access;

/// Only native services and the narrowly scoped helper can access this trait.
pub trait Vault: Send + Sync {
    fn get(&self, reference: &str) -> Result<Zeroizing<Vec<u8>>>;
    /// Absence must be proven by the provider. Legacy adapters fail closed
    /// rather than interpreting a generic read error as a missing item.
    fn get_optional(&self, reference: &str) -> Result<Option<Zeroizing<Vec<u8>>>> {
        self.get(reference).map(Some)
    }
    fn put(&self, reference: &str, value: &[u8]) -> Result<()>;
    /// Create one new mapping token, with no generic put or overwrite fallback.
    /// Readers and legacy adapters do not acquire this capability implicitly.
    fn create_claude_mapping_secret(&self, _: &str, _: &[u8]) -> Result<()> {
        Err(fail("vault_unavailable"))
    }
    fn delete(&self, reference: &str) -> Result<()>;
    /// Called by the GUI before publishing an enabled binding. Test and
    /// legacy adapters already supply their own reader.
    fn prepare_helper(
        &self,
        _: &crate::store::Store,
        _: &crate::identity::HelperBinding,
    ) -> Result<()> {
        Ok(())
    }
}
/// Legacy OS credential adapter. Production code uses it only for migration
/// and cleanup of references discovered when the encrypted store was created.
pub struct NativeVault {
    lock: Mutex<()>,
    #[cfg(all(test, target_os = "macos"))]
    mapping_creator: Option<macos_mapping_access::MappingSecretCreator>,
    #[cfg(all(test, windows))]
    mapping_creator: Option<windows_mapping_access::MappingSecretCreator>,
}
impl Default for NativeVault {
    fn default() -> Self {
        Self {
            lock: Mutex::new(()),
            #[cfg(all(test, target_os = "macos"))]
            mapping_creator: None,
            #[cfg(all(test, windows))]
            mapping_creator: None,
        }
    }
}
#[cfg(test)]
impl NativeVault {
    #[cfg(windows)]
    pub fn with_claude_mapping_creator(root: std::path::PathBuf, helper_sha256: String) -> Self {
        Self {
            lock: Mutex::new(()),
            mapping_creator: Some(windows_mapping_access::MappingSecretCreator::new(
                root,
                helper_sha256,
            )),
        }
    }
    /// Inject immutable GUI deployment facts only. No OS or Keychain access is
    /// performed here; the helper's default vault has no creation capability.
    #[cfg(target_os = "macos")]
    pub fn with_claude_mapping_creator(root: std::path::PathBuf, helper_sha256: String) -> Self {
        Self {
            lock: Mutex::new(()),
            mapping_creator: Some(macos_mapping_access::MappingSecretCreator::new(
                root,
                helper_sha256,
            )),
        }
    }
}
impl Vault for NativeVault {
    fn get(&self, reference: &str) -> Result<Zeroizing<Vec<u8>>> {
        let _guard = self.lock.lock().map_err(|_| fail("vault_unavailable"))?;
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        {
            entries::Entries::native(reference)?.get()
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            let _ = reference;
            Err(fail("vault_unavailable"))
        }
    }
    fn get_optional(&self, reference: &str) -> Result<Option<Zeroizing<Vec<u8>>>> {
        let _guard = self.lock.lock().map_err(|_| fail("vault_unavailable"))?;
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        {
            entries::Entries::native(reference)?.get_optional()
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            let _ = reference;
            Err(fail("vault_unavailable"))
        }
    }
    fn put(&self, reference: &str, value: &[u8]) -> Result<()> {
        let _guard = self.lock.lock().map_err(|_| fail("vault_unavailable"))?;
        if value.is_empty() || value.len() > 64 * 1024 {
            return Err(fail("invalid_secret"));
        }
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        {
            entries::Entries::native(reference)?.put(value)
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            let _ = reference;
            Err(fail("vault_unavailable"))
        }
    }
    fn delete(&self, reference: &str) -> Result<()> {
        let _guard = self.lock.lock().map_err(|_| fail("vault_unavailable"))?;
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        {
            entries::Entries::native(reference)?.delete()
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            let _ = reference;
            Err(fail("vault_unavailable"))
        }
    }
    #[cfg(test)]
    fn create_claude_mapping_secret(&self, binding_id: &str, value: &[u8]) -> Result<()> {
        let _guard = self.lock.lock().map_err(|_| fail("vault_unavailable"))?;
        #[cfg(any(target_os = "macos", windows))]
        {
            self.mapping_creator
                .as_ref()
                .ok_or_else(|| fail("vault_unavailable"))?
                .create(binding_id, value)
        }
        #[cfg(not(any(target_os = "macos", windows)))]
        {
            let _ = (binding_id, value);
            Err(fail("vault_unavailable"))
        }
    }
}
#[derive(Default)]
pub struct DeniedVault;
impl Vault for DeniedVault {
    fn get(&self, _: &str) -> Result<Zeroizing<Vec<u8>>> {
        Err(fail("vault_unavailable"))
    }
    fn put(&self, _: &str, _: &[u8]) -> Result<()> {
        Err(fail("vault_unavailable"))
    }
    fn delete(&self, _: &str) -> Result<()> {
        Err(fail("vault_unavailable"))
    }
}
#[cfg(test)]
#[derive(Default)]
pub struct FakeVault {
    entries: Mutex<std::collections::HashMap<String, Zeroizing<Vec<u8>>>>,
}
#[cfg(test)]
impl Vault for FakeVault {
    fn get(&self, key: &str) -> Result<Zeroizing<Vec<u8>>> {
        self.entries
            .lock()
            .unwrap()
            .get(key)
            .cloned()
            .ok_or_else(|| fail("credential_missing"))
    }
    fn get_optional(&self, key: &str) -> Result<Option<Zeroizing<Vec<u8>>>> {
        let value = self.entries.lock().unwrap().get(key).cloned();
        if value.as_ref().is_some_and(|bytes| bytes.is_empty()) {
            return Err(fail("credential_missing"));
        }
        Ok(value)
    }
    fn put(&self, key: &str, value: &[u8]) -> Result<()> {
        self.entries
            .lock()
            .unwrap()
            .insert(key.into(), Zeroizing::new(value.to_vec()));
        Ok(())
    }
    fn create_claude_mapping_secret(&self, binding_id: &str, value: &[u8]) -> Result<()> {
        let id = uuid::Uuid::parse_str(binding_id).map_err(|_| fail("invalid_identifier"))?;
        if id.to_string() != binding_id {
            return Err(fail("invalid_identifier"));
        }
        if value.is_empty() || value.len() > 64 * 1024 {
            return Err(fail("invalid_secret"));
        }
        let key = format!("claude-map/{binding_id}");
        let mut entries = self.entries.lock().unwrap();
        if entries.contains_key(&key) {
            return Err(fail("vault_unavailable"));
        }
        entries.insert(key, Zeroizing::new(value.to_vec()));
        Ok(())
    }
    fn delete(&self, key: &str) -> Result<()> {
        self.entries.lock().unwrap().remove(key);
        Ok(())
    }
}
