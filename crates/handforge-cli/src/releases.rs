//! GitHub Releases discovery and downloads for content bundles
//! (GitHub REST API over rustls). The release list is fetched without
//! credentials unless `GITHUB_TOKEN` or `GH_TOKEN` is set, which lifts the
//! low unauthenticated rate limit shared by everyone behind one address.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;
use std::time::Duration;

use handforge_content::bundle::parse_version;
use serde::Deserialize;
use ureq::Agent;

/// Overrides the GitHub API base URL (tests use a local fixture server).
pub const API_ENV: &str = "HANDFORGE_GITHUB_API";

pub fn api_base() -> String {
    std::env::var(API_ENV)
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "https://api.github.com".to_string())
        .trim_end_matches('/')
        .to_string()
}

/// The token sent with release-list requests, if the environment has one.
fn api_token() -> Option<String> {
    ["GITHUB_TOKEN", "GH_TOKEN"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .map(|v| v.trim().to_string())
        .find(|v| !v.is_empty())
}

fn agent() -> Agent {
    Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(120)))
        .user_agent(format!("handforge/{}", env!("CARGO_PKG_VERSION")))
        .build()
        .new_agent()
}

#[derive(Debug, Deserialize)]
struct ApiRelease {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<ApiAsset>,
}

#[derive(Debug, Deserialize)]
struct ApiAsset {
    name: String,
    browser_download_url: String,
}

/// A published content release.
#[derive(Debug, Clone)]
pub struct Release {
    pub version: String,
    parsed: (u64, u64, u64),
    /// Asset name → download URL.
    pub assets: BTreeMap<String, String>,
}

/// Content releases (`content-v<semver>` tags, not drafts or prereleases) of
/// `repo`, newest first.
pub fn list(repo: &str) -> Result<Vec<Release>, String> {
    let url = format!("{}/repos/{repo}/releases?per_page=100", api_base());
    let mut req = agent()
        .get(&url)
        .header("Accept", "application/vnd.github+json");
    let token = api_token();
    if let Some(t) = &token {
        req = req.header("Authorization", format!("Bearer {t}"));
    }
    let mut resp = req.call().map_err(|e| {
        let hint = match (&e, &token) {
            (ureq::Error::StatusCode(403 | 429), None) => {
                "; GitHub may be rate-limiting unauthenticated requests from this address: \
                 try again later, or set GITHUB_TOKEN"
            }
            _ => "",
        };
        format!("cannot list releases of {repo} ({url}): {e}{hint}")
    })?;
    let text = resp
        .body_mut()
        .with_config()
        .limit(16 * 1024 * 1024)
        .read_to_string()
        .map_err(|e| format!("cannot read the release list of {repo}: {e}"))?;
    let releases: Vec<ApiRelease> = serde_json::from_str(&text)
        .map_err(|e| format!("unexpected release list from {url}: {e}"))?;
    let mut out: Vec<Release> = releases
        .into_iter()
        .filter(|r| !r.draft && !r.prerelease && r.tag_name.starts_with("content-v"))
        .filter_map(|r| {
            let parsed = parse_version(&r.tag_name)?;
            Some(Release {
                version: format!("{}.{}.{}", parsed.0, parsed.1, parsed.2),
                parsed,
                assets: r
                    .assets
                    .into_iter()
                    .map(|a| (a.name, a.browser_download_url))
                    .collect(),
            })
        })
        .collect();
    out.sort_by_key(|r| std::cmp::Reverse(r.parsed));
    Ok(out)
}

/// Downloads a small asset into memory (at most 1 MiB).
pub fn get_small(url: &str) -> Result<Vec<u8>, String> {
    agent()
        .get(url)
        .call()
        .map_err(|e| format!("cannot download {url}: {e}"))?
        .body_mut()
        .with_config()
        .limit(1024 * 1024)
        .read_to_vec()
        .map_err(|e| format!("cannot download {url}: {e}"))
}

/// Streams an asset to `dest`.
pub fn download(url: &str, dest: &Path) -> Result<(), String> {
    let resp = agent()
        .get(url)
        .call()
        .map_err(|e| format!("cannot download {url}: {e}"))?;
    let mut reader = resp.into_body().into_reader();
    let mut file = std::fs::File::create(dest)
        .map_err(|e| format!("cannot create {}: {e}", dest.display()))?;
    std::io::copy(&mut reader, &mut file).map_err(|e| format!("cannot download {url}: {e}"))?;
    file.flush().map_err(|e| e.to_string())?;
    file.sync_all().map_err(|e| e.to_string())
}
