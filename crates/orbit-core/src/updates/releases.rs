//! Only version numbers come from the public repository API. Never follow a
//! release's download URL, pagination link or redirect supplied by that API.
use super::{Http, Result, UpdateChannel, fail, version_parts};
use serde::Deserialize;
use std::{collections::BTreeSet, time::Duration};
use url::Url;

pub(super) type Version = [u64; 3];
pub(super) const BRIDGE: Version = [1, 1, 2];
pub(super) fn number([major, minor, patch]: Version) -> String {
    format!("{major}.{minor}.{patch}")
}
pub(super) fn line([major, minor, _]: Version) -> String {
    format!("{major}.{minor}")
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
}

#[derive(Default)]
pub(super) struct Releases(BTreeSet<Version>);

impl Releases {
    pub(super) async fn fetch(http: &Http, repo: &str) -> Result<Self> {
        tokio::time::timeout(Duration::from_secs(25), Self::pages(http, repo))
            .await
            .map_err(|_| fail("update_request_timeout"))?
    }

    async fn pages(http: &Http, repo: &str) -> Result<Self> {
        let mut stable = Self::default();
        for page in 1..=100 {
            let url = http.validate_url(&format!(
                "https://api.github.com/repos{repo}/releases?per_page=100&page={page}"
            ))?;
            let response = http
                .get_update(
                    url,
                    "application/vnd.github+json",
                    8 * 1024 * 1024,
                    Duration::from_secs(15),
                    |_, _| false,
                    None,
                )
                .await?;
            if response.status != 200 {
                return Err(fail("update_channel_unavailable"));
            }
            let rows: Vec<Release> = serde_json::from_slice(&response.bytes)
                .map_err(|_| fail("invalid_update_manifest"))?;
            let count = rows.len();
            if count > 100 {
                return Err(fail("invalid_update_manifest"));
            }
            for release in rows {
                if !release.draft
                    && !release.prerelease
                    && let Some(version) = release.tag_name.strip_prefix('v')
                    && let Ok(version) = version_parts(version)
                {
                    stable.0.insert(version);
                }
            }
            if count < 100 {
                return Ok(stable);
            }
        }
        // Never interpret a truncated set as evidence of the last patch.
        Err(fail("update_resource_limit"))
    }

    pub(super) fn last_patch(&self, [major, minor, _]: Version) -> Result<Version> {
        self.0
            .range([major, minor, 0]..=[major, minor, u64::MAX])
            .next_back()
            .copied()
            .ok_or_else(|| fail("update_path_unavailable"))
    }

    pub(super) fn contains(&self, version: Version) -> bool {
        self.0.contains(&version)
    }

    /// A missing intermediate minor must never turn into permission to skip it.
    pub(super) fn next(&self, current: Version) -> Result<Option<Version>> {
        let [major, minor, _] = current;
        let last = self.last_patch(current)?;
        if last > current {
            return Ok(Some(last));
        }
        if last != current {
            return Err(fail("update_path_unavailable"));
        }
        let Some(&first) = self.0.range([major, minor + 1, 0]..).next() else {
            return Ok(None);
        };
        if first[..2] != [major, minor + 1] && first[..2] != [major + 1, 0] {
            return Err(fail("update_path_unavailable"));
        }
        self.last_patch(first).map(Some)
    }

    pub(super) fn intermediate(&self, selected: Version) -> bool {
        self.0.last().is_some_and(|latest| *latest > selected)
    }
}

pub(super) struct Step {
    pub version: String,
    pub manifest: Url,
    pub intermediate: bool,
}

impl UpdateChannel {
    pub(super) fn repository(&self) -> Result<&str> {
        self.github_repository
            .as_deref()
            .ok_or_else(|| fail("invalid_update_channel"))
    }

    pub(super) async fn step(&self, http: &Http, current: Version) -> Result<Option<Step>> {
        let repo = self.repository()?;
        let releases = Releases::fetch(http, repo).await?;
        let Some(next) = releases.next(current)? else {
            return Ok(None);
        };
        // From 1.2 onwards the legacy latest.json continues to serve the last
        // 1.1 bridge. Modern clients always request the chosen tag explicitly.
        let name = if next >= [1, 2, 0] {
            "release.json"
        } else {
            "latest.json"
        };
        let version = number(next);
        Ok(Some(Step {
            manifest: http.validate_url(&format!(
                "https://github.com{repo}/releases/download/v{version}/{name}"
            ))?,
            version,
            intermediate: releases.intermediate(next),
        }))
    }
}
