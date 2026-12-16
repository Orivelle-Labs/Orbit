use super::{CREDENTIAL_SERVICE, LEGACY_CREDENTIAL_SERVICE};
use crate::error::{Result, fail};
use keyring_core::{Entry, Error, api::CredentialStoreApi};
use std::collections::HashMap;
use zeroize::Zeroizing;

/// Two exact service names for a single reference. Building an entry does not
/// read its secret. The helper shares this lookup and must never migrate on read.
pub(super) struct Entries {
    current: Entry,
    legacy: Entry,
}

impl Entries {
    #[cfg(any(target_os = "macos", windows))]
    pub(super) fn native(reference: &str) -> Result<Self> {
        #[cfg(target_os = "macos")]
        let store = apple_native_keyring_store::keychain::Store::new();
        #[cfg(windows)]
        let store = windows_native_keyring_store::Store::new();
        let store = store.map_err(|_| fail("vault_unavailable"))?;
        #[cfg(target_os = "macos")]
        let modifiers = HashMap::new();
        #[cfg(windows)]
        let modifiers = HashMap::from([("persistence", "Local")]);
        Self::build(store.as_ref(), reference, &modifiers)
    }

    fn build(
        store: &dyn CredentialStoreApi,
        reference: &str,
        modifiers: &HashMap<&str, &str>,
    ) -> Result<Self> {
        if reference.is_empty() || reference.len() > 240 || reference.chars().any(char::is_control)
        {
            return Err(fail("invalid_vault_reference"));
        }
        let entry = |service| {
            store
                .build(service, reference, Some(modifiers))
                .map_err(|_| fail("vault_unavailable"))
        };
        Ok(Self {
            current: entry(CREDENTIAL_SERVICE)?,
            legacy: entry(LEGACY_CREDENTIAL_SERVICE)?,
        })
    }

    pub(super) fn get_optional(&self) -> Result<Option<Zeroizing<Vec<u8>>>> {
        for entry in [&self.current, &self.legacy] {
            match entry.get_secret() {
                Ok(value) if value.is_empty() => return Err(fail("credential_missing")),
                Ok(value) => return Ok(Some(Zeroizing::new(value))),
                Err(Error::NoEntry) => continue,
                Err(_) => return Err(fail("vault_unavailable")),
            }
        }
        Ok(None)
    }

    pub(super) fn get(&self) -> Result<Zeroizing<Vec<u8>>> {
        // Preserve the required-read error contract after deciding on fallback.
        match self.get_optional() {
            Ok(Some(value)) => Ok(value),
            _ => Err(fail("credential_missing")),
        }
    }

    pub(super) fn put(&self, value: &[u8]) -> Result<()> {
        self.current
            .set_secret(value)
            .map_err(|_| fail("vault_unavailable"))
    }

    pub(super) fn delete(&self) -> Result<()> {
        // Never expose an older value if cleanup fails partway through.
        for entry in [&self.legacy, &self.current] {
            match entry.delete_credential() {
                Ok(()) | Err(Error::NoEntry) => {}
                Err(_) => return Err(fail("vault_unavailable")),
            }
        }
        Ok(())
    }

    /// Called under the deployment lock before creating a Claude mapping.
    pub(super) fn require_unused(&self) -> Result<()> {
        match self.get_optional() {
            Ok(None) => Ok(()),
            _ => Err(fail("vault_unavailable")),
        }
    }

    #[cfg(any(windows, test))]
    pub(super) fn create_windows_mapping(&self, value: &[u8]) -> Result<()> {
        self.require_unused()?;
        self.put(value)?;
        // Read back the exact item just written, without the compatibility path.
        let readback = Zeroizing::new(
            self.current
                .get_secret()
                .map_err(|_| fail("vault_unavailable"))?,
        );
        if readback.as_slice() != value {
            return Err(fail("vault_unavailable"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use keyring_core::mock;

    fn fixture(reference: &str) -> Entries {
        let store = mock::Store::new().unwrap();
        Entries::build(store.as_ref(), reference, &HashMap::new()).unwrap()
    }

    fn deny_next(entry: &Entry) {
        let cred = entry.as_any().downcast_ref::<mock::Cred>().unwrap();
        cred.set_error(Error::NoStorageAccess("denied".into()));
    }

    #[test]
    fn legacy_reads_are_side_effect_free_and_writes_only_target_the_new_service() {
        let store = mock::Store::new().unwrap();
        let reference = "account/install/account/session";
        let old = store.build("io.orivelle.orbit", reference, None).unwrap();
        let new = store
            .build("io.powerbyte.orivelle.orbit", reference, None)
            .unwrap();
        let entries = Entries::build(store.as_ref(), reference, &HashMap::new()).unwrap();
        assert!(entries.get_optional().unwrap().is_none());
        assert_eq!(entries.get().unwrap_err().code, "credential_missing");
        old.set_secret(b"old").unwrap();
        assert_eq!(entries.get().unwrap().as_slice(), b"old");
        assert!(matches!(new.get_secret(), Err(Error::NoEntry)));
        entries.put(b"new").unwrap();
        assert_eq!(new.get_secret().unwrap(), b"new");
        assert_eq!(old.get_secret().unwrap(), b"old");
        deny_next(&old);
        assert_eq!(entries.get().unwrap().as_slice(), b"new");
        assert!(matches!(old.get_secret(), Err(Error::NoStorageAccess(_))));
    }

    #[test]
    fn denied_or_empty_current_value_never_falls_back_or_permits_creation() {
        let entries = fixture("claude-map/binding");
        entries.legacy.set_secret(b"old").unwrap();
        deny_next(&entries.current);
        assert_eq!(
            entries.get_optional().unwrap_err().code,
            "vault_unavailable"
        );
        deny_next(&entries.current);
        assert_eq!(entries.get().unwrap_err().code, "credential_missing");
        entries.current.set_secret(b"").unwrap();
        assert_eq!(
            entries.get_optional().unwrap_err().code,
            "credential_missing"
        );
        assert!(entries.require_unused().is_err());
        assert!(entries.get().is_err());
    }

    #[test]
    fn failed_writes_and_partial_cleanup_cannot_promote_the_legacy_value() {
        let entries = fixture("inference/install/account/revision");
        entries.legacy.set_secret(b"old").unwrap();
        deny_next(&entries.current);
        assert_eq!(entries.put(b"new").unwrap_err().code, "vault_unavailable");
        assert_eq!(entries.get().unwrap().as_slice(), b"old");
        entries.put(b"new").unwrap();
        deny_next(&entries.legacy);
        assert!(entries.delete().is_err());
        assert_eq!(entries.get().unwrap().as_slice(), b"new");
        deny_next(&entries.current);
        assert!(entries.delete().is_err());
        assert!(matches!(entries.legacy.get_secret(), Err(Error::NoEntry)));
        assert_eq!(entries.get().unwrap().as_slice(), b"new");
        entries.delete().unwrap();
        entries.delete().unwrap();
        assert!(entries.get_optional().unwrap().is_none());
    }

    #[test]
    fn mapping_creation_requires_both_names_to_be_absent() {
        let entries = fixture("claude-map/binding");
        deny_next(&entries.legacy);
        assert!(entries.create_windows_mapping(b"new").is_err());
        entries.legacy.set_secret(b"old").unwrap();
        assert!(entries.create_windows_mapping(b"new").is_err());
        assert!(matches!(entries.current.get_secret(), Err(Error::NoEntry)));
        assert_eq!(entries.get_optional().unwrap().unwrap().as_slice(), b"old");
        entries.delete().unwrap();
        entries.create_windows_mapping(b"new").unwrap();
        assert!(entries.create_windows_mapping(b"other").is_err());
        assert_eq!(entries.current.get_secret().unwrap(), b"new");
        assert!(matches!(entries.legacy.get_secret(), Err(Error::NoEntry)));
    }
}
