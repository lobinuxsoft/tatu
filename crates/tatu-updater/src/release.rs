use std::time::Duration;

use serde::Deserialize;

use crate::{Result, UpdateError, Version};

/// The repository Tatu updates from. Hardcoded on purpose: where updates come
/// from is never something a config file or the network gets to change.
pub const REPO: &str = "lobinuxsoft/tatu";

/// Name of the checksum file `release.yml` uploads next to every asset.
pub const CHECKSUMS_ASSET: &str = "checksums-sha256.txt";

/// The bits of a GitHub release the updater cares about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub tag: String,
    pub version: Version,
    /// The release's page, for "Ver novedades".
    pub html_url: String,
    /// The release notes (Markdown), as written by release-please.
    pub notes: String,
    pub assets: Vec<Asset>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
}

impl Release {
    /// The asset called `name`, or the error the UI shows when a release was
    /// published without it.
    pub fn asset(&self, name: &str) -> Result<&Asset> {
        self.assets
            .iter()
            .find(|a| a.name == name)
            .ok_or_else(|| UpdateError::MissingAsset {
                tag: self.tag.clone(),
                asset: name.to_string(),
            })
    }

    /// Whether the asset called `name` and the checksum file are both up.
    /// `release.yml` uploads them a few minutes *after* release-please
    /// publishes the release, so a brand-new release can be "latest" while
    /// still empty — it is only offered once this is true.
    pub fn has_asset(&self, name: &str) -> bool {
        self.asset(name).is_ok() && self.asset(CHECKSUMS_ASSET).is_ok()
    }

    /// Whether `<name>.minisig` is up too — releases from before signing
    /// existed (or built without the key in CI) have none.
    pub fn is_signed(&self, name: &str) -> bool {
        self.asset(&format!("{name}.minisig")).is_ok()
    }

    /// Whether this release is newer than `current`.
    pub fn is_newer_than(&self, current: Version) -> bool {
        self.version > current
    }
}

#[derive(Deserialize)]
struct RawRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<RawAsset>,
}

#[derive(Deserialize)]
struct RawAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
}

/// Parses the JSON of `GET /repos/{REPO}/releases/latest`.
///
/// Every asset URL has to point at this repository's own release downloads on
/// github.com — anything else is dropped, so a surprising API answer can never
/// make the updater fetch a binary from somewhere else.
pub fn parse_release(json: &str) -> Result<Release> {
    let raw: RawRelease =
        serde_json::from_str(json).map_err(|e| UpdateError::BadRelease(e.to_string()))?;
    if raw.draft || raw.prerelease {
        return Err(UpdateError::BadRelease(format!(
            "{} es un borrador o una pre-release",
            raw.tag_name
        )));
    }
    let version = Version::parse(&raw.tag_name).ok_or_else(|| {
        UpdateError::BadRelease(format!("el tag {} no es una versión", raw.tag_name))
    })?;
    let prefix = format!(
        "https://github.com/{REPO}/releases/download/{}/",
        raw.tag_name
    );
    let assets = raw
        .assets
        .into_iter()
        .filter(|a| {
            a.browser_download_url
                .strip_prefix(&prefix)
                .is_some_and(|rest| rest == a.name)
        })
        .map(|a| Asset {
            name: a.name,
            url: a.browser_download_url,
            size: a.size,
        })
        .collect();
    Ok(Release {
        tag: raw.tag_name,
        version,
        html_url: raw.html_url,
        notes: raw.body.unwrap_or_default(),
        assets,
    })
}

/// An agent fit for both the API call and a ~170 MB download. Only silence
/// ends a call: 60 s without a connection, an answer or data, starting over
/// with every read, so a slow download goes on while data keeps arriving
/// (it used to have no limit at all once the body started).
pub fn agent(user_agent: &str) -> ureq::Agent {
    ureq::Agent::config_builder()
        .user_agent(user_agent)
        .timeout_connect(Some(Duration::from_secs(60)))
        .timeout_per_read(Some(Duration::from_secs(60)))
        .build()
        .new_agent()
}

/// Asks GitHub for the latest published release (drafts and pre-releases are
/// never "latest"). Unauthenticated: one call per app start is far below the
/// API's 60-per-hour anonymous limit.
pub fn fetch_latest(agent: &ureq::Agent) -> Result<Release> {
    let body = agent
        .get(format!(
            "https://api.github.com/repos/{REPO}/releases/latest"
        ))
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| UpdateError::Network(e.to_string()))?
        .into_body()
        .read_to_string()
        .map_err(|e| UpdateError::Network(e.to_string()))?;
    parse_release(&body)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json_with(tag: &str, prerelease: bool) -> String {
        format!(
            r###"{{
              "tag_name": "{tag}",
              "html_url": "https://github.com/lobinuxsoft/tatu/releases/tag/{tag}",
              "body": "## Features\n* algo",
              "draft": false,
              "prerelease": {prerelease},
              "assets": [
                {{"name": "Tatu.AppImage", "size": 10,
                  "browser_download_url": "https://github.com/lobinuxsoft/tatu/releases/download/{tag}/Tatu.AppImage"}},
                {{"name": "checksums-sha256.txt", "size": 275,
                  "browser_download_url": "https://github.com/lobinuxsoft/tatu/releases/download/{tag}/checksums-sha256.txt"}},
                {{"name": "evil.zip", "size": 1,
                  "browser_download_url": "https://example.com/evil.zip"}},
                {{"name": "renamed.zip", "size": 1,
                  "browser_download_url": "https://github.com/lobinuxsoft/tatu/releases/download/{tag}/other.zip"}},
                {{"name": "old.zip", "size": 1,
                  "browser_download_url": "https://github.com/lobinuxsoft/tatu/releases/download/v0.1.0/old.zip"}}
              ]
            }}"###
        )
    }

    fn json(tag: &str) -> String {
        json_with(tag, false)
    }

    #[test]
    fn parses_a_real_shaped_release() {
        let r = parse_release(&json("v0.20.0")).unwrap();
        assert_eq!(r.tag, "v0.20.0");
        assert_eq!(r.version, Version::parse("0.20.0").unwrap());
        assert!(r.notes.contains("Features"));
        assert_eq!(r.asset("Tatu.AppImage").unwrap().size, 10);
        assert!(r.asset(CHECKSUMS_ASSET).is_ok());
        assert!(r.has_asset("Tatu.AppImage"));
        assert!(!r.has_asset("tatu-tracker-linux-amd64.tar.gz"));
        assert!(r.is_newer_than(Version::parse("0.19.2").unwrap()));
        assert!(!r.is_newer_than(Version::parse("0.20.0").unwrap()));
    }

    #[test]
    fn drops_assets_hosted_anywhere_else() {
        let r = parse_release(&json("v0.20.0")).unwrap();
        let names: Vec<_> = r.assets.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["Tatu.AppImage", CHECKSUMS_ASSET]);
        assert!(matches!(
            r.asset("evil.zip"),
            Err(UpdateError::MissingAsset { .. })
        ));
    }

    #[test]
    fn refuses_prereleases_and_bad_tags() {
        let err = parse_release(&json_with("v0.20.0", true)).unwrap_err();
        assert!(err.to_string().contains("pre-release"), "{err}");
        assert!(parse_release(&json("nightly")).is_err());
        assert!(parse_release("not json").is_err());
    }

    /// Hits the real GitHub API: `cargo test -p tatu-updater -- --ignored`.
    /// Checks the latest published release has every asset this crate
    /// installs from, each with a checksum line.
    #[test]
    #[ignore = "needs network"]
    fn real_latest_release_is_installable() {
        let agent = agent("tatu-updater-test");
        let r = fetch_latest(&agent).unwrap();
        let sums_url = &r.asset(CHECKSUMS_ASSET).unwrap().url;
        let sums = agent
            .get(sums_url)
            .call()
            .unwrap()
            .into_body()
            .read_to_string()
            .unwrap();
        let sums = crate::parse_checksums(&sums);
        for name in [
            "Tatu.AppImage",
            "tatu-tracker-linux-amd64.tar.gz",
            "tatu-tracker-windows-amd64.zip",
        ] {
            assert!(r.has_asset(name), "{} lacks {name}", r.tag);
            assert!(
                sums.contains_key(name),
                "{} has no checksum for {name}",
                r.tag
            );
        }
    }
}
