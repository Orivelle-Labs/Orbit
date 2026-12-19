//! Limit reuse of the two strict signature checks to one synchronous local
//! transaction. The configuration receipt alone does not cover the bundle.
use crate::error::{Result, fail};
use std::{
    cell::RefCell,
    fs,
    marker::PhantomData,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    rc::Rc,
};

type Stamp = (u64, u64, u32, u64, i64, i64, i64, i64);

fn stamp(m: &fs::Metadata) -> Stamp {
    (
        m.dev(),
        m.ino(),
        m.mode(),
        m.len(),
        m.mtime(),
        m.mtime_nsec(),
        m.ctime(),
        m.ctime_nsec(),
    )
}

struct Bundle {
    revision: String,
    entries: Vec<(PathBuf, Stamp)>,
}

impl Bundle {
    // Include directories (additions/removals), nested executables, resources
    // and links. Never traverse symlinks. Fall back to normal codesign on an
    // unreadable, unusually large or externally linked installation.
    fn observe(root: &Path, revision: &str) -> Option<Self> {
        const LIMIT: usize = 32_768;
        let mut pending = vec![root.to_owned()];
        let mut entries = Vec::new();
        while let Some(path) = pending.pop() {
            let metadata = fs::symlink_metadata(&path).ok()?;
            if metadata.is_dir() {
                for child in fs::read_dir(&path).ok()? {
                    if entries.len() + pending.len() + 1 >= LIMIT {
                        return None;
                    }
                    pending.push(child.ok()?.path());
                }
            } else if metadata.is_symlink() {
                if !path.canonicalize().ok()?.starts_with(root) {
                    return None;
                }
            } else if !metadata.is_file() {
                return None;
            }
            entries.push((path, stamp(&metadata)));
        }
        Some(Self {
            revision: revision.into(),
            entries,
        })
    }

    fn check(&self, root: &Path, revision: &str) -> Result<()> {
        if self.revision != revision
            || self.entries.first().is_none_or(|(path, _)| path != root)
            || !self.entries.iter().all(|(path, expected)| {
                fs::symlink_metadata(path).is_ok_and(|m| stamp(&m) == *expected)
            })
        {
            return Err(fail("codex_configuration_target_changed"));
        }
        Ok(())
    }
}

enum Verification {
    Inactive,
    Active(Option<Bundle>),
}

thread_local! {
    static VERIFICATION: RefCell<Verification> = const { RefCell::new(Verification::Inactive) };
}

pub(crate) struct InstallationVerificationScope {
    outermost: bool,
    _thread: PhantomData<Rc<()>>,
}

impl InstallationVerificationScope {
    pub(crate) fn enter() -> Self {
        let outermost = VERIFICATION.with_borrow_mut(|state| {
            if matches!(state, Verification::Active(_)) {
                return false;
            }
            *state = Verification::Active(None);
            true
        });
        Self {
            outermost,
            _thread: PhantomData,
        }
    }

    pub(super) fn verify(
        app: &str,
        revision: &str,
        verify_signatures: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        let root = Path::new(app);
        VERIFICATION.with_borrow_mut(|state| {
            let Verification::Active(slot) = state else {
                return verify_signatures();
            };
            if let Some(bundle) = slot {
                return bundle.check(root, revision);
            }
            let before = Bundle::observe(root, revision);
            verify_signatures()?;
            if let Some(bundle) = before {
                bundle.check(root, revision)?;
                *slot = Some(bundle);
            }
            Ok(())
        })
    }
}

impl Drop for InstallationVerificationScope {
    fn drop(&mut self) {
        if self.outermost {
            VERIFICATION.with_borrow_mut(|state| *state = Verification::Inactive);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn signature_reuse_is_local_to_one_unchanged_transaction() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().to_str().unwrap();
        let calls = Cell::new(0);
        let verify = || {
            InstallationVerificationScope::verify(app, "v1", || {
                calls.set(calls.get() + 1);
                Ok(())
            })
        };
        verify().unwrap();
        verify().unwrap();
        assert_eq!(calls.get(), 2);
        {
            let _transaction = InstallationVerificationScope::enter();
            verify().unwrap();
            let _nested = InstallationVerificationScope::enter();
            verify().unwrap();
            assert_eq!(calls.get(), 3);
            assert!(InstallationVerificationScope::verify(app, "v2", || Ok(())).is_err());
        }
        let _next = InstallationVerificationScope::enter();
        verify().unwrap();
        assert_eq!(calls.get(), 4);
    }

    #[test]
    fn detects_changes_to_other_signed_resources_and_never_reuses_a_failed_check() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().to_str().unwrap();
        let resources = dir.path().join("Resources");
        fs::create_dir(&resources).unwrap();
        let resource = resources.join("asset");
        fs::write(&resource, "original").unwrap();
        let _transaction = InstallationVerificationScope::enter();
        let verify =
            |check: fn() -> Result<()>| InstallationVerificationScope::verify(app, "v1", check);
        assert!(verify(|| Err(fail("synthetic_failure"))).is_err());
        let changed = InstallationVerificationScope::verify(app, "v1", || {
            fs::write(&resource, "during verification").unwrap();
            Ok(())
        });
        assert_eq!(
            changed.unwrap_err().code,
            "codex_configuration_target_changed"
        );
        verify(|| Ok(())).unwrap();
        fs::write(&resource, "after verification").unwrap();
        assert_eq!(
            verify(|| Ok(())).unwrap_err().code,
            "codex_configuration_target_changed"
        );
    }

    #[test]
    fn external_links_require_fresh_signatures_and_new_entries_invalidate_the_bundle() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("desktop.app");
        fs::create_dir(&root).unwrap();
        let link = root.join("external");
        std::os::unix::fs::symlink(dir.path(), &link).unwrap();
        let _transaction = InstallationVerificationScope::enter();
        let app = root.to_str().unwrap();
        InstallationVerificationScope::verify(app, "v1", || Ok(())).unwrap();
        let err = InstallationVerificationScope::verify(app, "v1", || Err(fail("recheck")));
        assert_eq!(err.unwrap_err().code, "recheck");
        fs::remove_file(link).unwrap();
        InstallationVerificationScope::verify(app, "v1", || Ok(())).unwrap();
        fs::write(root.join("new"), "extra").unwrap();
        let changed = InstallationVerificationScope::verify(app, "v1", || Ok(()));
        assert_eq!(
            changed.unwrap_err().code,
            "codex_configuration_target_changed"
        );
    }
}
