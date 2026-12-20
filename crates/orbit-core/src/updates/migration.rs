//! Startup policy for the desktop data directory. Probe under the GUI lifetime
//! lock, before recovery can publish a working copy or Store can resume tasks.
use super::{
    CURRENT_VERSION, Http, Result, Store, UpdateChannel, compiled_trust, fail,
    releases::{BRIDGE, Releases, Version, line, number},
    version_parts,
};
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use std::{fs, path::Path};
use url::Url;

const LAST: &str = "last_completed_version";
const DATA: &str = "data_version";
const STATUS: &str = "migration_status";
const TARGET: &str = "migration_target_version";

#[derive(Debug, PartialEq)]
pub enum Blocked {
    Required { version: String, url: String },
    Unavailable,
    Newer,
    Invalid,
}

#[derive(Debug, PartialEq)]
enum Source {
    Fresh,
    Legacy(Option<Version>),
    Pending(Version),
    Completed(Version),
}

fn file_length(path: &Path) -> std::result::Result<Option<u64>, Blocked> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() && !meta.file_type().is_symlink() => Ok(Some(meta.len())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        _ => Err(Blocked::Invalid),
    }
}

fn inspect(root: &Path) -> std::result::Result<Source, Blocked> {
    let main = root.join("orbit.sqlite3");
    let wal = root.join("orbit.sqlite3-wal");
    let shm = root.join("orbit.sqlite3-shm");
    let wal_size = file_length(&wal)?;
    let shm_size = file_length(&shm)?;
    if file_length(&root.join("orbit.sqlite3-journal"))?.unwrap_or_default() > 0 {
        return Err(Blocked::Invalid);
    }
    if file_length(&main)?.is_none() {
        // A lost main file is not a first installation.
        if wal_size.is_some()
            || shm_size.is_some()
            || [
                "vault",
                ".vault-cutover",
                "updates/pending.json",
                "updates/registration.json",
                "bin",
            ]
            .iter()
            .any(|name| {
                !matches!(fs::symlink_metadata(root.join(name)),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound)
            })
        {
            return Err(Blocked::Invalid);
        }
        return Ok(Source::Fresh);
    }

    // Opening a WAL database with SQLITE_OPEN_READ_ONLY can create sidecars.
    // Use immutable only for a checkpointed file. An outstanding WAL must be
    // replayed on a private copy, never ignored or opened against the live DB.
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let snapshot;
    let db = if wal_size.unwrap_or_default() > 0 {
        snapshot = tempfile::tempdir_in(root).map_err(|_| Blocked::Invalid)?;
        crate::store::private_directory(snapshot.path()).map_err(|_| Blocked::Invalid)?;
        for name in ["orbit.sqlite3", "orbit.sqlite3-wal"] {
            fs::copy(root.join(name), snapshot.path().join(name)).map_err(|_| Blocked::Invalid)?;
        }
        Connection::open_with_flags(snapshot.path().join("orbit.sqlite3"), flags)
    } else {
        let mut uri = Url::from_file_path(&main).map_err(|_| Blocked::Invalid)?;
        uri.set_query(Some("immutable=1"));
        Connection::open_with_flags(uri.as_str(), flags | OpenFlags::SQLITE_OPEN_URI)
    }
    .map_err(|_| Blocked::Invalid)?;
    let schema: i64 = db
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .map_err(|_| Blocked::Invalid)?;
    if schema > 1 {
        return Err(Blocked::Newer);
    }
    if schema != 1 {
        return Err(Blocked::Invalid);
    }
    let read = |key: &str| {
        db.query_row("SELECT value FROM meta WHERE key=?1", [key], |r| {
            r.get::<_, String>(0)
        })
        .optional()
        .map_err(|_| Blocked::Invalid)
    };
    let parse = |s: &str| version_parts(s).map_err(|_| Blocked::Invalid);
    let prior = match (read(LAST)?, read(DATA)?) {
        (Some(version), Some(data)) => {
            let version = parse(&version)?;
            if line(version) != data || (version[0] != 0 && version < BRIDGE) {
                return Err(Blocked::Invalid);
            }
            Some(version)
        }
        (None, None) => None,
        _ => return Err(Blocked::Invalid),
    };
    let helper = read("helper_deployed_version")?
        .as_deref()
        .map(parse)
        .transpose()?;
    match (read(STATUS)?.as_deref(), read(TARGET)?, prior) {
        // A post-transition helper without *any* receipt indicates lost
        // metadata. Never send that installation back to an older bridge.
        (None, None, None) if helper.is_none_or(|version| version < BRIDGE) => {
            Ok(Source::Legacy(helper))
        }
        (Some("pending"), Some(target), previous) => {
            let target = parse(&target)?;
            if (target[0] != 0 && target < BRIDGE)
                || previous.is_some_and(|v| v > target)
                || helper.is_some_and(|v| v > target)
            {
                return Err(Blocked::Invalid);
            }
            Ok(Source::Pending(target))
        }
        (Some("completed"), target, Some(v))
            if target.as_deref().is_none_or(|t| t == number(v))
                && helper == Some(v)
                && read("helper_deployment_status")?.as_deref() == Some("ready")
                && read("vault_activation_v1")?.is_some() =>
        {
            Ok(Source::Completed(v))
        }
        _ => Err(Blocked::Invalid),
    }
}

fn local(source: &Source, running: Version) -> std::result::Result<bool, Blocked> {
    match source {
        Source::Fresh => Ok(true),
        Source::Legacy(Some(v)) | Source::Pending(v) | Source::Completed(v) if *v > running => {
            Err(Blocked::Newer)
        }
        // Released 1.0.x and 1.1.0/1.1.1 cannot write completion records.
        // Only the transition line may consume such stores.
        Source::Legacy(_) => Ok(running[..2] == BRIDGE[..2] || running[0] == 0),
        Source::Pending(v) => Ok(*v == running),
        Source::Completed(v) => Ok(v[..2] == running[..2]),
    }
}

fn required(source: Source, running: Version, releases: &Releases) -> Result<Option<Version>> {
    let step = match source {
        Source::Legacy(Some(v)) if v[..2] == [1, 0] && releases.last_patch(v)? > v => {
            releases.last_patch(v)?
        }
        Source::Legacy(_) => {
            let bridge = releases.last_patch(BRIDGE)?;
            if bridge < BRIDGE {
                return Err(fail("update_path_unavailable"));
            }
            bridge
        }
        Source::Pending(target) => {
            if !releases.contains(target) {
                return Err(fail("update_path_unavailable"));
            }
            target
        }
        Source::Completed(version) => {
            let next = releases
                .next(version)?
                .ok_or_else(|| fail("update_path_unavailable"))?;
            // A manual installer may use any published patch of the adjacent
            // line, but only after the previous line's final patch completed.
            if next[..2] == running[..2] && releases.contains(running) {
                return Ok(None);
            }
            next
        }
        Source::Fresh => return Ok(None),
    };
    Ok(Some(step))
}

pub async fn preflight(root: &Path) -> std::result::Result<(), Blocked> {
    // A torn publication can temporarily have no main file. These phases
    // can only roll back and require a restart, never publish an upgrade.
    if crate::update_recovery::rollback_pending(root).map_err(|_| Blocked::Invalid)? {
        return Ok(());
    }
    let running = version_parts(CURRENT_VERSION).map_err(|_| Blocked::Invalid)?;
    let source = inspect(root)?;
    if local(&source, running)? {
        return Ok(());
    }
    let trust = compiled_trust().ok_or(Blocked::Unavailable)?;
    let http = Http::new().map_err(|_| Blocked::Unavailable)?;
    let channel = UpdateChannel::new(&http, trust.endpoint).map_err(|_| Blocked::Unavailable)?;
    let repo = channel.repository().map_err(|_| Blocked::Unavailable)?;
    verify_step(&http, repo, source, running).await
}

async fn verify_step(
    http: &Http,
    repo: &str,
    source: Source,
    running: Version,
) -> std::result::Result<(), Blocked> {
    let releases = Releases::fetch(http, repo)
        .await
        .map_err(|_| Blocked::Unavailable)?;
    if let Some(step) = required(source, running, &releases).map_err(|_| Blocked::Unavailable)? {
        let version = number(step);
        return Err(Blocked::Required {
            url: format!("https://github.com{repo}/releases/tag/v{version}"),
            version,
        });
    }
    Ok(())
}

pub(super) fn completed(store: &Store, version: &str) -> Result<bool> {
    Ok(store.meta(STATUS)?.as_deref() == Some("completed")
        && store.meta(LAST)?.as_deref() == Some(version)
        && store.meta(DATA)?.as_deref() == Some(&line(version_parts(version)?))
        && store.meta("helper_deployed_version")?.as_deref() == Some(version)
        && store.meta("helper_deployment_status")?.as_deref() == Some("ready")
        && store.meta("vault_activation_v1")?.is_some())
}

pub(crate) fn begin(store: &Store, version: &str) -> Result<()> {
    if !completed(store, version)? && store.meta(TARGET)?.as_deref() != Some(version) {
        store.set_meta_batch(&[(TARGET, version), (STATUS, "pending")])?;
    }
    Ok(())
}

/// Called only after Service construction, vault/target helper activation and
/// any update journal commit. Fallback credentials must not authorize a hop.
pub fn finish(store: &Store, ready: bool, helper_hash: &str) -> Result<()> {
    record(store, CURRENT_VERSION, ready, helper_hash)
}

fn record(store: &Store, version: &str, ready: bool, helper_hash: &str) -> Result<()> {
    if !ready {
        if store.meta(STATUS)?.as_deref() != Some("pending") {
            store.set_meta_batch(&[(TARGET, version), (STATUS, "pending")])?;
        }
        return Ok(());
    }
    if store.meta("helper_deployed_sha256")?.as_deref() != Some(helper_hash)
        || store.meta("helper_deployed_version")?.as_deref() != Some(version)
        || store.meta("helper_deployment_status")?.as_deref() != Some("ready")
        || store.meta("vault_activation_v1")?.is_none()
    {
        return Err(fail("update_migration_pending"));
    }
    if !completed(store, version)? {
        store.set_meta_batch(&[
            (LAST, version),
            (DATA, &line(version_parts(version)?)),
            (TARGET, version),
            (STATUS, "completed"),
        ])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::staged_tests::api;
    use super::*;
    use std::sync::Arc;

    const REPO: &str = "/Owner/Orbit";

    fn activate(store: &Store, version: &str) {
        store
            .set_meta_batch(&[
                ("helper_deployed_version", version),
                ("helper_deployment_status", "ready"),
                ("helper_deployed_sha256", "expected"),
                ("vault_activation_v1", "active"),
            ])
            .unwrap();
    }

    fn files(root: &Path) -> Vec<Option<Vec<u8>>> {
        [
            "orbit.sqlite3",
            "orbit.sqlite3-wal",
            "orbit.sqlite3-shm",
            "vault/vault.sqlite3",
            "bin/helper",
        ]
        .iter()
        .map(|name| fs::read(root.join(name)).ok())
        .collect()
    }

    #[tokio::test]
    async fn fresh_install_and_interrupted_first_activation_need_no_network() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        preflight(root).await.unwrap();
        assert!(fs::read_dir(root).unwrap().next().is_none());
        let store = Store::open_for_startup(root).unwrap();
        assert_eq!(store.meta(STATUS).unwrap().as_deref(), Some("pending"));
        assert_eq!(store.meta(LAST).unwrap(), None);
        drop(store);
        let before = files(root);
        preflight(root).await.unwrap();
        assert_eq!(files(root), before);
        let store = Store::open_for_startup(root).unwrap();
        activate(&store, CURRENT_VERSION);
        finish(&store, true, "expected").unwrap();
        let revision = store.meta("state_revision").unwrap();
        finish(&store, true, "expected").unwrap();
        assert_eq!(store.meta("state_revision").unwrap(), revision);
        assert!(completed(&store, CURRENT_VERSION).unwrap());
        drop(store);
        preflight(root).await.unwrap();
    }

    #[tokio::test]
    async fn pending_or_failed_activation_never_grants_the_next_hop() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        begin(&store, "1.1.10").unwrap();
        activate(&store, "1.1.10");
        record(&store, "1.1.10", true, "expected").unwrap();
        begin(&store, "1.2.8").unwrap();
        assert!(record(&store, "1.2.8", true, "expected").is_err());
        record(&store, "1.2.8", false, "expected").unwrap();
        assert_eq!(store.meta(LAST).unwrap().as_deref(), Some("1.1.10"));
        assert!(!completed(&store, "1.1.10").unwrap());
        assert!(!completed(&store, "1.2.8").unwrap());
        let prior = inspect(dir.path()).unwrap();
        assert_eq!(prior, Source::Pending([1, 2, 8]));
        assert!(local(&prior, [1, 2, 8]).unwrap());
        assert_eq!(local(&prior, [1, 2, 7]), Err(Blocked::Newer));
        assert!(!local(&prior, [1, 3, 0]).unwrap());
        assert_eq!(
            verify_step(&api(&["v1.2.8", "v1.3.0"]), REPO, prior, [1, 3, 0]).await,
            Err(Blocked::Required {
                version: "1.2.8".into(),
                url: "https://github.com/Owner/Orbit/releases/tag/v1.2.8".into()
            })
        );
        activate(&store, "1.2.8");
        assert!(record(&store, "1.2.8", true, "different").is_err());
        record(&store, "1.2.8", true, "expected").unwrap();
        assert!(completed(&store, "1.2.8").unwrap());
        assert_eq!(store.meta(DATA).unwrap().as_deref(), Some("1.2"));
    }

    #[tokio::test]
    async fn manual_skip_reads_uncheckpointed_wal_without_touching_the_live_family() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let store = Store::open(root).unwrap();
        activate(&store, "1.1.9");
        record(&store, "1.1.9", true, "expected").unwrap();
        store.put("sentinel", "one", "local", &"keep").unwrap();
        for name in ["bin", "vault"] {
            fs::create_dir(root.join(name)).unwrap();
        }
        for name in ["bin/helper", "vault/vault.sqlite3"] {
            fs::write(root.join(name), "preserve").unwrap();
        }
        let before = files(root);
        assert!(!before[1].as_deref().unwrap().is_empty());
        let source = inspect(root).unwrap();
        assert_eq!(source, Source::Completed([1, 1, 9]));
        assert!(!local(&source, [1, 3, 5]).unwrap());
        let releases = api(&["v1.1.9", "v1.1.15", "v1.2.8", "v1.3.5"]);
        assert_eq!(
            verify_step(&releases, REPO, source, [1, 3, 5]).await,
            Err(Blocked::Required {
                version: "1.1.15".into(),
                url: "https://github.com/Owner/Orbit/releases/tag/v1.1.15".into()
            })
        );
        assert_eq!(files(root), before);
        assert_eq!(
            store.get::<String>("sentinel", "one").unwrap().unwrap(),
            "keep"
        );
        drop(store);
        let closed = files(root);
        assert_eq!(inspect(root).unwrap(), Source::Completed([1, 1, 9]));
        assert_eq!(files(root), closed);
    }

    #[tokio::test]
    async fn only_adjacent_published_releases_follow_a_completed_final_patch() {
        let http = api(&["v1.0.20", "v1.1.1", "v1.1.15", "v1.2.0", "v1.2.8", "v1.3.5"]);
        let releases = Releases::fetch(&http, REPO).await.unwrap();
        let last = || Source::Completed([1, 1, 15]);
        assert!(local(&last(), [1, 1, 15]).unwrap());
        assert!(local(&last(), [1, 1, 16]).unwrap());
        assert_eq!(local(&last(), [1, 1, 14]), Err(Blocked::Newer));
        assert_eq!(required(last(), [1, 2, 0], &releases).unwrap(), None);
        assert_eq!(required(last(), [1, 2, 8], &releases).unwrap(), None);
        assert_eq!(
            required(last(), [1, 3, 5], &releases).unwrap(),
            Some([1, 2, 8])
        );
        assert_eq!(
            required(last(), [1, 2, 7], &releases).unwrap(),
            Some([1, 2, 8])
        );
        assert_eq!(
            required(Source::Completed([1, 1, 9]), [1, 2, 8], &releases).unwrap(),
            Some([1, 1, 15])
        );
        assert_eq!(
            required(Source::Legacy(Some([1, 0, 6])), [1, 3, 5], &releases).unwrap(),
            Some([1, 0, 20])
        );
        for helper in [None, Some([1, 0, 20]), Some([1, 1, 1])] {
            let old = Source::Legacy(helper);
            assert!(local(&old, [1, 1, 2]).unwrap());
            assert!(!local(&old, [1, 2, 0]).unwrap());
            assert_eq!(
                required(old, [1, 2, 0], &releases).unwrap(),
                Some([1, 1, 15])
            );
        }
        let old = Releases::fetch(&api(&["v1.1.1", "v1.2.0"]), REPO)
            .await
            .unwrap();
        assert!(required(Source::Legacy(None), [1, 2, 0], &old).is_err());
    }

    #[tokio::test]
    async fn unavailable_catalog_or_partial_page_cannot_authorize_a_crossing() {
        for status in [403, 429, 500, 200] {
            let http = Http::fixture();
            http.scripted(Arc::new(move |request| {
                let first = request.url.ends_with("page=1");
                let body = if first {
                    serde_json::to_vec(&vec![
                        serde_json::json!({"tag_name":"v1.1.5","prerelease":false,"draft":false});
                        100
                    ])
                    .unwrap()
                } else {
                    b"[{}]".to_vec()
                };
                Box::pin(async move {
                    Ok(crate::network::RemoteResponse {
                        status: if first { 200 } else { status },
                        request_id: None,
                        bytes: body,
                    })
                })
            }));
            assert_eq!(
                verify_step(&http, REPO, Source::Completed([1, 1, 5]), [1, 2, 0]).await,
                Err(Blocked::Unavailable)
            );
        }
    }

    #[test]
    fn inconsistent_markers_or_newer_schema_are_not_legacy_or_fresh() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let store = Store::open(root).unwrap();
        assert_eq!(inspect(root).unwrap(), Source::Legacy(None));
        store.set_meta("helper_deployed_version", "1.1.1").unwrap();
        assert_eq!(inspect(root).unwrap(), Source::Legacy(Some([1, 1, 1])));
        store.set_meta("helper_deployed_version", "1.2.5").unwrap();
        assert_eq!(inspect(root), Err(Blocked::Invalid));
        store.set_meta(STATUS, "completed").unwrap();
        assert_eq!(inspect(root), Err(Blocked::Invalid));
        activate(&store, "1.1.12");
        record(&store, "1.1.12", true, "expected").unwrap();
        store.set_meta(DATA, "1.0").unwrap();
        assert_eq!(inspect(root), Err(Blocked::Invalid));
        drop(store);
        Connection::open(root.join("orbit.sqlite3"))
            .unwrap()
            .execute_batch("PRAGMA user_version=2")
            .unwrap();
        assert_eq!(inspect(root), Err(Blocked::Newer));
        let lost = tempfile::tempdir().unwrap();
        fs::create_dir(lost.path().join("vault")).unwrap();
        assert_eq!(inspect(lost.path()), Err(Blocked::Invalid));
    }
}
