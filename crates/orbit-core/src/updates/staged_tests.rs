use super::*;
use crate::network::RemoteResponse;
use releases::{Releases, number};
use serde_json::json;
use std::sync::{Arc, Mutex};

const REPO: &str = "/Owner/Orbit";

fn channel(http: &Http) -> UpdateChannel {
    UpdateChannel::new(
        http,
        "https://github.com/Owner/Orbit/releases/latest/download/latest.json",
    )
    .unwrap()
}

pub(super) fn api(tags: &[&str]) -> Http {
    let releases = tags
        .iter()
        .map(|v| json!({"tag_name":v, "prerelease":false,"draft":false}))
        .collect::<Vec<_>>();
    let http = Http::fixture();
    http.scripted(Arc::new(move |request| {
        assert_eq!(
            request.url,
            "https://api.github.com/repos/Owner/Orbit/releases?per_page=100&page=1"
        );
        let bytes = serde_json::to_vec(&releases).unwrap();
        Box::pin(async move {
            Ok(RemoteResponse {
                status: 200,
                request_id: None,
                bytes,
            })
        })
    }));
    http
}

#[tokio::test]
async fn published_lines_are_numeric_and_never_skipped() {
    let http = api(&[
        "v1.3.5",
        "v1.0.6",
        "v1.0.9",
        "v1.0.20",
        "v1.1.15",
        "v1.2.8",
        "v1.1.9",
        "v1.1.15",
        "v1.2.010",
        "v1.3.9-rc",
        "1.2.11",
    ]);
    let releases = Releases::fetch(&http, REPO).await.unwrap();
    let mut current = [1, 0, 6];
    for expected in ["1.0.20", "1.1.15", "1.2.8", "1.3.5"] {
        current = releases.next(current).unwrap().unwrap();
        assert_eq!(number(current), expected);
        assert_eq!(releases.intermediate(current), expected != "1.3.5");
    }
    assert_eq!(releases.next(current).unwrap(), None);
    assert!(releases.next([1, 3, 8]).is_err());
    let missing = api(&["v1.1.12", "v1.3.0"]);
    assert!(channel(&missing).step(&missing, [1, 1, 12]).await.is_err());
    let major = api(&["v1.9.2", "v2.0.0", "v2.0.11", "v2.1.0"]);
    assert_eq!(
        channel(&major)
            .step(&major, [1, 9, 2])
            .await
            .unwrap()
            .unwrap()
            .version,
        "2.0.11"
    );
}

#[tokio::test]
async fn pagination_checks_tail_and_ignores_drafts_previews_and_remote_urls() {
    let http = Http::fixture();
    let calls = Arc::new(Mutex::new(0));
    let index = calls.clone();
    http.scripted(Arc::new(move |request| {
        let mut page = index.lock().unwrap();
        *page += 1;
        assert_eq!(request.url,format!("https://api.github.com/repos/Owner/Orbit/releases?per_page=100&page={}", *page));
        assert!(request.body.is_empty());
        let rows = if *page == 1 {
            let mut rows = vec![json!({"tag_name":"v1.1.9","draft":false,"prerelease":false});97];
            rows.push(json!({"tag_name":"v1.1.91","draft":true,"prerelease":false}));
            rows.push(json!({"tag_name":"v1.1.92","draft":false,"prerelease":true}));
            rows.push(json!({"tag_name":"v1.2.5","draft":false,"prerelease":false}));
            rows
        } else {
            vec![json!({"tag_name":"v1.1.20","draft":false,"prerelease":false,"url":"https://bad.invalid/"})]
        };
        Box::pin(async move {Ok(RemoteResponse {status:200,request_id:None,bytes:serde_json::to_vec(&rows).unwrap()})})
    }));
    let step = channel(&http)
        .step(&http, [1, 1, 9])
        .await
        .unwrap()
        .unwrap();
    assert_eq!(*calls.lock().unwrap(), 2);
    assert_eq!(
        step.manifest.as_str(),
        "https://github.com/Owner/Orbit/releases/download/v1.1.20/latest.json"
    );
    assert!(step.intermediate);
}

#[tokio::test]
async fn missing_or_mismatched_tag_manifest_never_falls_through_to_latest() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let major = version_parts(CURRENT_VERSION).unwrap()[0] + 1;
    let current = [major, 1, 10];
    let chosen = format!("{major}.2.4");
    let skipped = format!("{major}.3.0");
    let http = api(&[
        &format!("v{}", number(current)),
        &format!("v{chosen}"),
        &format!("v{skipped}"),
    ]);
    let channel = channel(&http);
    let step = channel.step(&http, current).await.unwrap().unwrap();
    for (status, value) in [(404, &chosen), (200, &skipped), (200, &chosen)] {
        let version = value.clone();
        http.scripted(Arc::new(move |request| {
            assert_eq!(
                request.url,
                format!(
                    "https://github.com/Owner/Orbit/releases/download/v{major}.2.4/release.json"
                )
            );
            let wire: serde_json::Value =
                serde_json::from_str(include_str!("../../tests/fixtures/updater-wire.json"))
                    .unwrap();
            let file = if cfg!(windows) {
                "Orbit-setup.exe"
            } else {
                "Orbit.app.tar.gz"
            };
            let manifest = json!({"version":version, "platforms":{(target().unwrap()):{
                "url":format!("https://github.com/Owner/Orbit/releases/download/v{version}/{file}"),
                "signature":wire["signature"]}}});
            Box::pin(async move {
                Ok(RemoteResponse {
                    status,
                    request_id: None,
                    bytes: serde_json::to_vec(&manifest).unwrap(),
                })
            })
        }));
        let checked = check_step(&http, &store, &channel, &step, "synthetic").await;
        if status == 200 && value == &chosen {
            let view = checked.unwrap();
            assert_eq!(view.reason.as_deref(), Some("intermediate"));
            assert_eq!(view.version.as_ref(), Some(&chosen));
        } else {
            assert!(checked.is_err());
        }
        assert!(
            store
                .get::<Candidate>("update-candidate", &skipped)
                .unwrap()
                .is_none()
        );
    }
}

#[tokio::test]
async fn cached_steps_require_current_completion_and_fresh_approval() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let [a, b, c] = version_parts(CURRENT_VERSION).unwrap();
    let next = number([a, b, c + 1]);
    let http = api(&[&format!("v{CURRENT_VERSION}"), &format!("v{next}")]);
    let channel = channel(&http);
    assert_eq!(
        authorize_step(&channel, &http, &store, &next)
            .await
            .err()
            .unwrap()
            .code,
        "update_migration_pending"
    );
    store
        .set_meta_batch(&[
            ("helper_deployed_version", CURRENT_VERSION),
            ("helper_deployment_status", "ready"),
            ("helper_deployed_sha256", "hash"),
            ("vault_activation_v1", "active"),
        ])
        .unwrap();
    migration::finish(&store, true, "hash").unwrap();
    assert!(authorize_step(&channel, &http, &store, &next).await.is_ok());
    let newer = api(&[
        &format!("v{CURRENT_VERSION}"),
        &format!("v{}", number([a, b, c + 2])),
    ]);
    assert_eq!(
        authorize_step(&channel, &newer, &store, &next)
            .await
            .err()
            .unwrap()
            .code,
        "update_path_changed"
    );
}
