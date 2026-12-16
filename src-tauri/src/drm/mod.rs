mod classify;
mod epic;
mod gog;
mod hints;
mod sources;
mod types;
mod vendors;

// find_install_path is cross-platform now (steam::install), but the probe
// itself hasn't been exercised on Windows — same story as
// cartridge::format/symlinks. Windows keeps relying on the network sources
// alone until it is.
#[cfg(unix)]
mod probe;

pub use epic::{EpicDrmUnavailable, epic_drm_unavailable};
pub use types::{DrmInfo, DrmStatus, Preservability};

use classify::{RawDrm, merge, merge_epic};
use gog::upgrade_if_on_gog;
#[cfg(unix)]
use probe::upgrade_from_installed_files;
pub use sources::login_pcgw;
use sources::{
    fetch_from_pcgamingwiki, fetch_from_pcgamingwiki_by_title, fetch_from_steam, resolve_pcgw_title,
};

/// Fetch DRM information for a Steam app ID, querying Steam Store and
/// PCGamingWiki and merging the results with a Steam-copy-centric heuristic.
/// `pcgw_agent` is `None` when the user hasn't set up PCGamingWiki
/// credentials yet (see `login_pcgw`) — PCGW is skipped rather than
/// treated as an error, same as any other source that comes back empty.
pub fn fetch_drm_info(app_id: u64, pcgw_agent: Option<&ureq::Agent>) -> Result<DrmInfo, String> {
    let mut raw = RawDrm::default();
    let mut steam_name = None;

    if let Some(steam) = fetch_from_steam(app_id) {
        raw.steam_drm_notice = steam.drm_notice;
        raw.steam_account_notice = steam.account_notice;
        raw.steam_store_ok = true;
        steam_name = steam.name;
    }

    if let Some(agent) = pcgw_agent
        && let Some(pcgw) = fetch_from_pcgamingwiki(agent, app_id)
    {
        raw.pcgw_stores = pcgw.stores;
        raw.pcgw_uses = pcgw.uses;
        raw.pcgw_removed = pcgw.removed;
        raw.pcgw_retail = pcgw.retail;
        raw.pcgw_has_entry = pcgw.has_entry;
        raw.pcgw_ok = true;
    }

    if !raw.steam_store_ok && !raw.pcgw_ok {
        return Err("Both Steam Store and PCGamingWiki requests failed".into());
    }

    let info = merge(raw, now_secs());
    // A network Unknown isn't necessarily a dead end — if the game is
    // already installed locally, its own files can settle it (#238).
    #[cfg(unix)]
    let info = upgrade_from_installed_files(app_id, info);
    // Still Unknown? PCGamingWiki not having an entry says nothing about
    // whether the game is actually sold DRM-free on GOG — ask GOG's own
    // catalog directly (#237).
    let info = match steam_name {
        Some(name) => upgrade_if_on_gog(&name, info),
        None => info,
    };
    Ok(info)
}

/// Logs into PCGamingWiki for the Epic DRM lookup, telling apart "no
/// credentials saved" from "the login didn't work" so the panel can say
/// which one to fix.
pub fn pcgw_session(username: &str, bot_password: &str) -> Result<ureq::Agent, EpicDrmUnavailable> {
    if username.trim().is_empty() || bot_password.is_empty() {
        return Err(EpicDrmUnavailable::NoCredentials);
    }
    login_pcgw(username, bot_password).ok_or(EpicDrmUnavailable::LoginFailed)
}

/// Fetch DRM information for an EGS game's own release, by title (#345) —
/// EGS games have no Steam AppID to query Steam Store or PCGW's
/// `Steam_AppID`-keyed lookup with, so this only ever talks to PCGamingWiki,
/// keyed by the wiki page title.
///
/// The Epic title is first matched to a PCGW page through
/// `epic::title_variants` and PCGW's own redirects (so "Control Ultimate
/// Edition" finds "Control"). If that lookup fails or finds nothing, the
/// original title is still queried directly, same as before variants
/// existed, so this can only find more pages than it used to, never fewer.
/// A game PCGW has no page for comes back as `Unknown` with
/// `epic::NO_PAGE_SOURCE`; only a failed DRM query is an error.
pub fn fetch_epic_drm_info(
    title: &str,
    agent: &ureq::Agent,
) -> Result<DrmInfo, EpicDrmUnavailable> {
    let variants = epic::title_variants(title);
    let page = resolve_pcgw_title(agent, &variants)
        .flatten()
        .unwrap_or_else(|| title.trim().to_string());

    let pcgw =
        fetch_from_pcgamingwiki_by_title(agent, &page).ok_or(EpicDrmUnavailable::RequestFailed)?;

    let has_entry = pcgw.has_entry;
    let raw = RawDrm {
        pcgw_stores: pcgw.stores,
        pcgw_uses: pcgw.uses,
        pcgw_removed: pcgw.removed,
        pcgw_retail: pcgw.retail,
        pcgw_has_entry: has_entry,
        pcgw_ok: true,
        ..RawDrm::default()
    };
    let mut info = merge_epic(raw, now_secs());
    if !has_entry {
        info.source = epic::NO_PAGE_SOURCE.into();
    }
    Ok(info)
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Real PCGamingWiki query against a real page title, reusing Tatu's
    /// own stored bot credentials from `state.json` — same file
    /// `AppState::path()` resolves. `#[ignore]` because it depends on real,
    /// live network access and a configured PCGW bot password (#345).
    ///
    /// Exists specifically to verify the by-title Cargo query works at all
    /// — `fetch_from_pcgamingwiki_by_title` is a new query shape untested
    /// against the real API before this (the existing Steam path only ever
    /// queried by AppID). A raw `curl` probe of the same login flow hit a
    /// Cloudflare JS challenge (curl's TLS/HTTP fingerprint gets flagged as
    /// a bot); going through the real `ureq`-based agent this module
    /// already uses successfully for Steam's own DRM classification is the
    /// actual code path that matters, not a hand-rolled curl script.
    #[test]
    #[ignore]
    fn fetches_epic_drm_for_a_real_title() {
        let home = std::env::var("HOME").expect("HOME not set");
        let state_path = format!("{home}/.config/backlog-tracker/state.json");
        let state_json = std::fs::read_to_string(&state_path)
            .unwrap_or_else(|e| panic!("cannot read {state_path}: {e}"));
        let state: serde_json::Value =
            serde_json::from_str(&state_json).expect("state.json is not valid JSON");
        let username = state["pcgw_username"].as_str().expect(
            "no pcgw_username in state.json — configure PCGamingWiki bot credentials first",
        );
        let password = state["pcgw_bot_password"]
            .as_str()
            .expect("no pcgw_bot_password in state.json");

        let agent = login_pcgw(username, password).expect("PCGW login failed");

        // Batman: Arkham Knight — a real owned EGS game (per #345's own
        // live session), DRM-free on every store per PCGamingWiki.
        let pcgw = fetch_from_pcgamingwiki_by_title(&agent, "Batman: Arkham Knight")
            .expect("fetch_from_pcgamingwiki_by_title returned nothing");
        assert!(
            pcgw.has_entry,
            "expected a PCGW entry for Batman: Arkham Knight"
        );
        assert!(
            pcgw.stores
                .iter()
                .any(|s| s.to_lowercase().contains("epic")),
            "expected an Epic Games row in Stores, got {:?}",
            pcgw.stores
        );

        let info = fetch_epic_drm_info("Batman: Arkham Knight", &agent)
            .expect("fetch_epic_drm_info failed");
        assert_ne!(
            info.status,
            DrmStatus::Unknown,
            "expected a real classification, not Unknown"
        );
    }
}
