use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tatu_net::{Agent, Cancel, NetError, explain};

use crate::downloads::blocking;
use crate::shortcuts::ArtworkSelection;

#[derive(Debug, Deserialize)]
struct GridsResponse {
    success: bool,
    #[serde(default)]
    data: Vec<GridImage>,
}

#[derive(Debug, Deserialize)]
struct GridImage {
    url: String,
    /// Only read by the GOG auto-pick (#209), to tell a portrait capsule
    /// from a wide banner inside one `/grids/...` response.
    #[serde(default)]
    width: u32,
    #[serde(default)]
    height: u32,
}

#[derive(Debug, Deserialize)]
struct SteamGridDbSearch {
    success: bool,
    #[serde(default)]
    data: Vec<SteamGridDbSearchResult>,
}

#[derive(Debug, Deserialize)]
struct SteamGridDbSearchResult {
    id: u64,
}

#[derive(Debug, Deserialize)]
struct AppDetailsEntry {
    success: bool,
    data: Option<AppDetailsData>,
}

#[derive(Debug, Deserialize)]
struct AppDetailsData {
    /// Only read by the live preview (#328) — confirming the store's own
    /// title for the id the user just typed is the fastest way to catch a
    /// wrong AppID, before description/art even load.
    #[serde(default)]
    name: String,
    #[serde(default)]
    short_description: String,
    #[serde(default)]
    movies: Vec<Movie>,
    #[serde(default)]
    screenshots: Vec<Screenshot>,
}

#[derive(Debug, Deserialize)]
struct Movie {
    /// HLS master playlist — Steam stopped serving flat mp4/webm files for
    /// trailers at some point; verified live against the real API (#212)
    /// before writing this. `ffmpeg` ingests the manifest URL directly, no
    /// separate segment-by-segment download needed.
    hls_h264: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Screenshot {
    /// The 1920x1080 original — same file the launcher's gallery (#213)
    /// both thumbnails and enlarges, so there's no separate smaller
    /// `path_thumbnail` variant to bother caching too.
    path_full: String,
}

/// Caches this app's top SteamGridDB cover art at `assets/<app_id>/grid.<ext>`
/// on the cartridge (#205). The launcher (#204) only ever reads this local
/// file, never SteamGridDB directly — the destination machine may be offline
/// when it runs.
///
/// No art found for this app is not an error: the install this is attached
/// to already succeeded, and an empty `assets/<app_id>/` just means the
/// launcher falls back to no cover art for that entry.
///
/// Always re-fetched, unlike the trailer below — a cheap request, worth
/// paying every time "Preparar launcher" re-runs so a cartridge picks up a
/// better cover art SteamGridDB gets later, rather than being stuck with
/// whatever was cached the first time forever.
pub async fn fetch_cartridge_art(
    api_key: String,
    mount_point: PathBuf,
    app_id: u64,
    cancel: Cancel,
) -> Result<(), String> {
    blocking(cancel, move |cancel| {
        fetch_cartridge_art_sync(&api_key, &mount_point, app_id, cancel)
    })
    .await
}

fn fetch_cartridge_art_sync(
    api_key: &str,
    mount_point: &Path,
    app_id: u64,
    cancel: &Cancel,
) -> Result<(), String> {
    if api_key.is_empty() {
        return Err("No SteamGridDB API key configured".to_string());
    }
    let agent = tatu_net::agent();

    let grids: GridsResponse = agent
        .get(format!(
            "https://www.steamgriddb.com/api/v2/grids/steam/{app_id}"
        ))
        .header("Authorization", &format!("Bearer {api_key}"))
        .call()
        .map_err(|e| explain("SteamGridDB request failed", e))?
        .into_body()
        .read_json()
        .map_err(|e| explain("SteamGridDB response parse failed", e))?;

    save_first_grid_image(cancel, mount_point, app_id, grids)
}

/// SteamGridDB art for a GOG game, every slot a Steam shortcut can show
/// (#209): portrait capsule, wide banner, hero, logo, plus the icon (cached
/// for a later shortcut-icon step, not applied by the launcher yet). A GOG
/// game never gets a real Steam library entry, only the Non-Steam shortcut
/// the launcher creates — with the old portrait-only auto-pick that
/// shortcut showed an empty banner, hero and logo in Steam unless the user
/// had picked art by hand. Tries `find_steam_appid_by_title` first and uses
/// SteamGridDB's `/<kind>/steam/{id}` lookups when a confirmed Steam match
/// exists — real per-appid art beats a fuzzy title search. Only falls back
/// to SteamGridDB's own `/search/autocomplete` (first result trusted, same
/// "good enough without a confirmed exact match" level
/// `drm::gog::confirmed_on_gog` already accepts elsewhere in this
/// codebase) and `/<kind>/game/{id}` when no Steam listing was found.
///
/// Static picks only: an animated one can run tens of MB per slot, and the
/// launcher's own card can't decode it anyway. A manual pick (#328) still
/// wins over all of this — see `commands::fetch_gog_cartridge_art`.
pub async fn fetch_gog_cartridge_art(
    api_key: String,
    mount_point: PathBuf,
    app_id: u64,
    title: String,
    cancel: Cancel,
) -> Result<(), String> {
    blocking(cancel, move |cancel| {
        fetch_gog_cartridge_art_sync(&api_key, &mount_point, app_id, &title, cancel)
    })
    .await
}

/// Where a GOG game's art lives on SteamGridDB.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SgdbTarget {
    /// A confirmed Steam listing — `/<kind>/steam/{appid}`.
    Steam(u64),
    /// SteamGridDB's own game id from a title search — `/<kind>/game/{id}`.
    Game(u64),
}

impl SgdbTarget {
    fn url(self, kind: &str) -> String {
        let (platform, id) = match self {
            SgdbTarget::Steam(id) => ("steam", id),
            SgdbTarget::Game(id) => ("game", id),
        };
        format!(
            "https://www.steamgriddb.com/api/v2/{kind}/{platform}/{id}?types=static&nsfw=false&humor=false"
        )
    }
}

fn fetch_gog_cartridge_art_sync(
    api_key: &str,
    mount_point: &Path,
    app_id: u64,
    title: &str,
    cancel: &Cancel,
) -> Result<(), String> {
    if api_key.is_empty() {
        return Err("No SteamGridDB API key configured".to_string());
    }
    let agent = tatu_net::agent();

    let target = match find_steam_appid_by_title(agent, title) {
        Some(steam_app_id) => SgdbTarget::Steam(steam_app_id),
        None => {
            let search: SteamGridDbSearch = agent
                .get(format!(
                    "https://www.steamgriddb.com/api/v2/search/autocomplete/{}",
                    urlencoding::encode(title)
                ))
                .header("Authorization", &format!("Bearer {api_key}"))
                .call()
                .map_err(|e| explain("SteamGridDB search failed", e))?
                .into_body()
                .read_json()
                .map_err(|e| explain("SteamGridDB search response parse failed", e))?;
            if !search.success {
                return Err("SteamGridDB reported an unsuccessful search".to_string());
            }
            let Some(matched) = search.data.first() else {
                return Ok(());
            };
            SgdbTarget::Game(matched.id)
        }
    };

    // The grids call decides whether there's anything at all (same as the
    // old portrait-only pick); hero/logo/icon are extras — one of them
    // failing still leaves the rest worth writing.
    let grids = fetch_sgdb_images(agent, api_key, &target.url("grids"))?;
    let mut errors = Vec::new();
    let mut extra = |kind: &str| -> Vec<GridImage> {
        fetch_sgdb_images(agent, api_key, &target.url(kind)).unwrap_or_else(|e| {
            errors.push(e);
            Vec::new()
        })
    };
    let heroes = extra("heroes");
    let logos = extra("logos");
    let icons = extra("icons");

    let mut selection = pick_auto_artwork(&grids, &heroes, &logos, &icons);
    if let SgdbTarget::Game(id) = target {
        selection.griddb_game_id = i32::try_from(id).unwrap_or(0);
    }
    if selection.is_empty() {
        return Ok(());
    }

    let dir = mount_point.join("assets").join(app_id.to_string());
    errors.extend(super::artwork_search::save_selected_artwork_sync(
        &dir, api_key, &selection, cancel,
    ));
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("; "))
    }
}

fn fetch_sgdb_images(agent: &Agent, api_key: &str, url: &str) -> Result<Vec<GridImage>, String> {
    let response: GridsResponse = agent
        .get(url)
        .header("Authorization", &format!("Bearer {api_key}"))
        .call()
        .map_err(|e| explain("SteamGridDB request failed", e))?
        .into_body()
        .read_json()
        .map_err(|e| explain("SteamGridDB response parse failed", e))?;
    if !response.success {
        return Err("SteamGridDB reported an unsuccessful request".to_string());
    }
    Ok(response.data)
}

/// First result of each kind, in SteamGridDB's own ranking. `/grids` mixes
/// both orientations in one list (same split capydeploy's capsule/wide tabs
/// do client-side): the portrait slot takes the first taller-than-wide
/// image, the banner slot the first wider-than-tall one. With no portrait
/// at all the first grid of any shape still fills `grid` — the launcher's
/// own card then shows something, same as the old single-grid auto-pick.
fn pick_auto_artwork(
    grids: &[GridImage],
    heroes: &[GridImage],
    logos: &[GridImage],
    icons: &[GridImage],
) -> ArtworkSelection {
    let first_url =
        |images: &[GridImage]| images.first().map(|i| i.url.clone()).unwrap_or_default();
    let grid_portrait = grids
        .iter()
        .find(|g| g.height > g.width)
        .or_else(|| grids.first())
        .map(|g| g.url.clone())
        .unwrap_or_default();
    let grid_landscape = grids
        .iter()
        .find(|g| g.width > g.height && g.url != grid_portrait)
        .map(|g| g.url.clone())
        .unwrap_or_default();
    ArtworkSelection {
        griddb_game_id: 0,
        grid_portrait,
        grid_landscape,
        hero: first_url(heroes),
        logo: first_url(logos),
        icon: first_url(icons),
    }
}

/// Downloads and saves the first grid image in `grids` to
/// `assets/<app_id>/grid.<ext>`, if any — no match is not an error (see
/// `fetch_cartridge_art`'s own doc comment).
fn save_first_grid_image(
    cancel: &Cancel,
    mount_point: &Path,
    app_id: u64,
    grids: GridsResponse,
) -> Result<(), String> {
    if !grids.success {
        return Err("SteamGridDB reported an unsuccessful request".to_string());
    }
    let Some(image) = grids.data.first() else {
        return Ok(());
    };

    let ext = extension_of(&image.url);
    let bytes =
        fetch_image(cancel, &image.url).map_err(|e| explain("Cover art download failed", e))?;

    let dir = mount_point.join("assets").join(app_id.to_string());
    fs::create_dir_all(&dir).map_err(|e| format!("Cannot create {}: {e}", dir.display()))?;
    // A re-fetch can land a different extension than last time (SteamGridDB
    // switches formats between calls) — remove any stale grid.* first so
    // exactly one ever exists, never an orphaned old file sitting next to
    // the new one that the launcher might pick by extension order instead.
    remove_grid_art(&dir);
    fs::write(dir.join(format!("grid.{ext}")), bytes)
        .map_err(|e| format!("Cannot write grid art: {e}"))
}

/// One cover or screenshot. 10 MB is far past any real one.
fn fetch_image(cancel: &Cancel, url: &str) -> Result<Vec<u8>, NetError> {
    tatu_net::fetch(cancel, 10 << 20, tatu_net::get(tatu_net::agent(), url))
}

/// Deletes any existing `grid.*` file in `dir`, if present.
fn remove_grid_art(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.filter_map(Result::ok) {
        let is_grid = entry
            .file_name()
            .to_str()
            .is_some_and(|name| name.starts_with("grid."));
        if is_grid {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// GETs and parses `appdetails` for `steam_app_id`, returning `None` for
/// "nothing here" the same way every caller below already treated it
/// (missing key, `success: false`, or absent `data`) — shared by every
/// Steam-appdetails-backed asset fetch, native Steam or GOG-via-Steam-match
/// alike, so the request/parse shape only lives in one place.
fn fetch_appdetails(agent: &Agent, steam_app_id: u64) -> Result<Option<AppDetailsData>, String> {
    let mut response: HashMap<String, AppDetailsEntry> = agent
        .get(format!(
            "https://store.steampowered.com/api/appdetails?appids={steam_app_id}"
        ))
        .call()
        .map_err(|e| explain("Steam appdetails request failed", e))?
        .into_body()
        .read_json()
        .map_err(|e| explain("Steam appdetails response parse failed", e))?;
    Ok(response
        .remove(&steam_app_id.to_string())
        .and_then(|entry| entry.success.then_some(entry.data).flatten()))
}

/// What the detail window shows for a non-Steam entry once the user
/// assigns it a `steam_app_id` (#328) — a live look at what that id
/// actually resolves to, before it's ever baked into a cartridge. Not the
/// same job as `fetch_cartridge_description`/`fetch_cartridge_art` above:
/// those cache bytes to disk for the launcher to read later; this returns
/// data straight to the UI so a wrong id shows the wrong game immediately
/// instead of only surfacing once a cartridge is prepared.
#[derive(Debug, Clone, Serialize)]
pub struct LiveSteamPreview {
    pub name: Option<String>,
    pub description: String,
    pub screenshot_urls: Vec<String>,
    pub grid_url: Option<String>,
}

/// `steamgriddb_api_key` empty just means `grid_url` comes back `None` —
/// unlike `fetch_cartridge_art_sync`'s hard refusal, a missing key here
/// shouldn't block the description/screenshots half of the same panel.
pub async fn fetch_live_steam_preview(
    steamgriddb_api_key: String,
    steam_app_id: u64,
) -> Result<LiveSteamPreview, String> {
    tokio::task::spawn_blocking(move || {
        let agent = tatu_net::agent();
        let details = fetch_appdetails(agent, steam_app_id)?;
        let grid_url = if steamgriddb_api_key.is_empty() {
            None
        } else {
            fetch_grid_url_sync(agent, &steamgriddb_api_key, steam_app_id)
        };
        Ok(LiveSteamPreview {
            name: details
                .as_ref()
                .map(|d| d.name.clone())
                .filter(|n| !n.is_empty()),
            description: details
                .as_ref()
                .map(|d| d.short_description.clone())
                .unwrap_or_default(),
            screenshot_urls: details
                .map(|d| d.screenshots.into_iter().map(|s| s.path_full).collect())
                .unwrap_or_default(),
            grid_url,
        })
    })
    .await
    .map_err(|e| format!("Task error: {e}"))?
}

/// Same `/grids/steam/{id}` lookup `fetch_cartridge_art_sync` uses, minus
/// the download+disk-write — just the URL, for immediate display. No match
/// (or a request failure) is `None`, not an error: the description half of
/// the preview is still worth showing on its own.
fn fetch_grid_url_sync(agent: &Agent, api_key: &str, steam_app_id: u64) -> Option<String> {
    let grids: GridsResponse = agent
        .get(format!(
            "https://www.steamgriddb.com/api/v2/grids/steam/{steam_app_id}"
        ))
        .header("Authorization", &format!("Bearer {api_key}"))
        .call()
        .ok()?
        .into_body()
        .read_json()
        .ok()?;
    if !grids.success {
        return None;
    }
    grids.data.into_iter().next().map(|g| g.url)
}

/// Resolves `title` to a Steam appid via Steam's own (public,
/// unauthenticated) store search — lets a GOG title that also happens to be
/// sold on Steam (live case, 2026-08-30: "Leap of Love") reuse the much
/// richer Steam pipeline (description, screenshots, trailer, real
/// per-appid cover art) instead of being stuck with nothing but a
/// title-searched SteamGridDB cover. Only an EXACT normalized-title match
/// is trusted — same rigor `gog_account::fetch_genres_developers_publishers`
/// already applies to its own cross-catalog title search, for the same
/// reason: the first "similar" result is not good enough, a wrong appid
/// would cache a completely different game's art under this one.
fn find_steam_appid_by_title(agent: &Agent, title: &str) -> Option<u64> {
    #[derive(Deserialize)]
    struct SearchResponse {
        #[serde(default)]
        items: Vec<SearchItem>,
    }
    #[derive(Deserialize)]
    struct SearchItem {
        id: u64,
        name: String,
    }

    let url = format!(
        "https://store.steampowered.com/api/storesearch/?term={}&cc=us&l=english",
        urlencoding::encode(title)
    );
    let response: SearchResponse = agent.get(&url).call().ok()?.into_body().read_json().ok()?;

    let target = crate::gog_account::normalize_title(title);
    response
        .items
        .into_iter()
        .find(|item| crate::gog_account::normalize_title(&item.name) == target)
        .map(|item| item.id)
}

/// Caches this app's short store description at
/// `assets/<app_id>/description.txt` on the cartridge — the carousel's info
/// panel (#204) reads this local file, same offline-first reasoning as the
/// cover art above. Steam's `appdetails` endpoint is public, no API key.
/// Always re-fetched, same "cheap enough to just redo it" reasoning as the
/// cover art.
pub async fn fetch_cartridge_description(
    mount_point: PathBuf,
    app_id: u64,
    cancel: Cancel,
) -> Result<(), String> {
    blocking(cancel, move |cancel| {
        fetch_cartridge_description_sync(&mount_point, app_id, app_id, cancel)
    })
    .await
}

/// Same as `fetch_cartridge_description`, for a GOG app matched to a Steam
/// listing by title (see `find_steam_appid_by_title`) — `Ok(())` with
/// nothing written when no match exists, same "not an error" treatment as
/// no description found on a real Steam app.
pub async fn fetch_gog_cartridge_description(
    mount_point: PathBuf,
    app_id: u64,
    title: String,
    cancel: Cancel,
) -> Result<(), String> {
    blocking(cancel, move |cancel| {
        let agent = tatu_net::agent();
        let Some(steam_app_id) = find_steam_appid_by_title(agent, &title) else {
            return Ok(());
        };
        fetch_cartridge_description_sync(&mount_point, app_id, steam_app_id, cancel)
    })
    .await
}

/// Same as `fetch_cartridge_description`, for a non-Steam shortcut (#236) —
/// unlike the GOG variant above, the Steam appid is already known (the user
/// assigned it directly, #327) so there's no title search: `asset_app_id`
/// (the shortcut id) only picks the cache folder, `steam_app_id` drives the
/// lookup.
pub async fn fetch_non_steam_cartridge_description(
    mount_point: PathBuf,
    asset_app_id: u64,
    steam_app_id: u64,
    cancel: Cancel,
) -> Result<(), String> {
    blocking(cancel, move |cancel| {
        fetch_cartridge_description_sync(&mount_point, asset_app_id, steam_app_id, cancel)
    })
    .await
}

pub(crate) fn fetch_cartridge_description_sync(
    mount_point: &Path,
    asset_app_id: u64,
    steam_app_id: u64,
    cancel: &Cancel,
) -> Result<(), String> {
    let agent = tatu_net::agent();
    let Some(description) = fetch_appdetails(agent, steam_app_id)?
        .map(|d| d.short_description)
        .filter(|d| !d.is_empty())
    else {
        return Ok(());
    };

    cancel.check()?;
    let dir = mount_point.join("assets").join(asset_app_id.to_string());
    fs::create_dir_all(&dir).map_err(|e| format!("Cannot create {}: {e}", dir.display()))?;
    fs::write(dir.join("description.txt"), description)
        .map_err(|e| format!("Cannot write description: {e}"))
}

/// Caches this app's Steam store screenshots at
/// `assets/<app_id>/screenshots/<n>.jpg` (#213) — the launcher's gallery
/// only ever reads whatever files already sit in that folder, same
/// "Tatu prepares, launcher consumes" split every asset here follows.
///
/// Idempotent, unlike art/description above: a released game's screenshot
/// set essentially never changes, and re-downloading every one of them
/// (often a dozen-plus, unlike a single grid image) on every "Preparar
/// launcher" click would add up as a cartridge's library grows.
pub async fn fetch_cartridge_screenshots(
    mount_point: PathBuf,
    app_id: u64,
    cancel: Cancel,
) -> Result<(), String> {
    blocking(cancel, move |cancel| {
        fetch_cartridge_screenshots_sync(&mount_point, app_id, app_id, cancel)
    })
    .await
}

/// Same as `fetch_cartridge_screenshots`, for a GOG app matched to a Steam
/// listing by title — see `fetch_gog_cartridge_description`.
pub async fn fetch_gog_cartridge_screenshots(
    mount_point: PathBuf,
    app_id: u64,
    title: String,
    cancel: Cancel,
) -> Result<(), String> {
    blocking(cancel, move |cancel| {
        let agent = tatu_net::agent();
        let Some(steam_app_id) = find_steam_appid_by_title(agent, &title) else {
            return Ok(());
        };
        fetch_cartridge_screenshots_sync(&mount_point, app_id, steam_app_id, cancel)
    })
    .await
}

/// Same as `fetch_non_steam_cartridge_description`, for screenshots.
pub async fn fetch_non_steam_cartridge_screenshots(
    mount_point: PathBuf,
    asset_app_id: u64,
    steam_app_id: u64,
    cancel: Cancel,
) -> Result<(), String> {
    blocking(cancel, move |cancel| {
        fetch_cartridge_screenshots_sync(&mount_point, asset_app_id, steam_app_id, cancel)
    })
    .await
}

pub(crate) fn fetch_cartridge_screenshots_sync(
    mount_point: &Path,
    asset_app_id: u64,
    steam_app_id: u64,
    cancel: &Cancel,
) -> Result<(), String> {
    let dir = mount_point
        .join("assets")
        .join(asset_app_id.to_string())
        .join("screenshots");
    if fs::read_dir(&dir).is_ok_and(|mut entries| entries.next().is_some()) {
        return Ok(());
    }

    let agent = tatu_net::agent();
    let screenshots = fetch_appdetails(agent, steam_app_id)?
        .map(|d| d.screenshots)
        .unwrap_or_default();
    if screenshots.is_empty() {
        return Ok(());
    }

    cancel.check()?;
    fs::create_dir_all(&dir).map_err(|e| format!("Cannot create {}: {e}", dir.display()))?;
    let result = screenshots.iter().enumerate().try_for_each(|(i, shot)| {
        let bytes = fetch_image(cancel, &shot.path_full)
            .map_err(|e| explain(&format!("Screenshot {i} download failed"), e))?;
        fs::write(dir.join(format!("{i:02}.jpg")), bytes)
            .map_err(|e| format!("Cannot write screenshot {i}: {e}"))
    });
    // A folder with some of them counts as done next time (see above), so an
    // interrupted set must not stay.
    if result.is_err() {
        let _ = fs::remove_dir_all(&dir);
    }
    result
}

/// Caches this app's Steam store trailer, transcoded to Ogg Theora
/// (`assets/<app_id>/trailer.ogv`) — the only video format Godot 4 ships
/// native playback for (WebM support was dropped in the 4.0 rewrite, MP4
/// was never supported). **Opt-in**, unlike the two fetches above: a
/// trailer runs 10-100+ MB, real cartridge storage cost cover art and
/// descriptions never had — the caller (the Cartucho tab's "Preparar
/// launcher" step) only calls this when the user asks for trailers too.
///
/// No trailer listed, or `ffmpeg` missing from the machine running Tatu,
/// is not fatal to the batch this runs in: the launcher (#204) already
/// falls back to a cached screenshot or the blurred cover art when this
/// file is absent.
pub async fn fetch_cartridge_trailer(
    mount_point: PathBuf,
    app_id: u64,
    cancel: Cancel,
) -> Result<(), String> {
    blocking(cancel, move |cancel| {
        fetch_cartridge_trailer_sync(&mount_point, app_id, app_id, cancel)
    })
    .await
}

/// Same as `fetch_cartridge_trailer`, for a GOG app matched to a Steam
/// listing by title — see `fetch_gog_cartridge_description`.
pub async fn fetch_gog_cartridge_trailer(
    mount_point: PathBuf,
    app_id: u64,
    title: String,
    cancel: Cancel,
) -> Result<(), String> {
    blocking(cancel, move |cancel| {
        let agent = tatu_net::agent();
        let Some(steam_app_id) = find_steam_appid_by_title(agent, &title) else {
            return Ok(());
        };
        fetch_cartridge_trailer_sync(&mount_point, app_id, steam_app_id, cancel)
    })
    .await
}

/// Same as `fetch_non_steam_cartridge_description`, for the trailer — see
/// that function's doc comment for the `asset_app_id`/`steam_app_id` split.
pub async fn fetch_non_steam_cartridge_trailer(
    mount_point: PathBuf,
    asset_app_id: u64,
    steam_app_id: u64,
    cancel: Cancel,
) -> Result<(), String> {
    blocking(cancel, move |cancel| {
        fetch_cartridge_trailer_sync(&mount_point, asset_app_id, steam_app_id, cancel)
    })
    .await
}

fn fetch_cartridge_trailer_sync(
    mount_point: &Path,
    asset_app_id: u64,
    steam_app_id: u64,
    cancel: &Cancel,
) -> Result<(), String> {
    let dir = mount_point.join("assets").join(asset_app_id.to_string());
    let dest = dir.join("trailer.ogv");
    if dest.is_file() {
        return Ok(());
    }

    let agent = tatu_net::agent();
    let Some(master_url) = fetch_appdetails(agent, steam_app_id)?
        .and_then(|d| d.movies.into_iter().find_map(|m| m.hls_h264))
    else {
        return Ok(());
    };

    // Feeding ffmpeg the master playlist directly — the natural first
    // attempt — actually produced a corrupt-looking trailer (glitchy in a
    // plain video player, nothing to do with Godot's own playback):
    // confirmed live (#212) as `ffmpeg` reading multiple video renditions
    // plus a separately-grouped audio track off the same ambiguous master
    // and interleaving them ("Packet corrupt", "Invalid NAL unit size").
    // Resolving one concrete ~480p rendition's own video+audio
    // sub-playlists first sidesteps that entirely, and is a real quality
    // win too — Steam's own 480p encode beats re-encoding-and-downscaling
    // a larger one ourselves. 480p rather than 720p (#259): Godot's Theora
    // decoder is software-only and this plays behind the launcher's own
    // shader-heavy UI on the same frame budget, but the bigger cost turned
    // out to be upstream of decoding entirely — `VideoStreamPlayer.play()`
    // opening a 60-90MB file synchronously froze the whole UI for several
    // seconds on a slow cartridge (confirmed live: CrossCode's 720p trailer
    // alone ran 89MB). Cutting the source resolution in half brings that
    // open cost down by roughly the same fraction the pixel count does.
    let playlist = agent
        .get(&master_url)
        .call()
        .map_err(|e| explain("HLS master playlist request failed", e))?
        .into_body()
        .read_to_string()
        .map_err(|e| explain("HLS master playlist read failed", e))?;
    let Some((video_url, audio_url)) = pick_hls_rendition(&master_url, &playlist) else {
        return Ok(());
    };

    if Command::new("ffmpeg").arg("-version").output().is_err() {
        return Err("ffmpeg not found on this system — install it to cache trailers".to_string());
    }

    cancel.check()?;
    fs::create_dir_all(&dir).map_err(|e| format!("Cannot create {}: {e}", dir.display()))?;
    // ffmpeg picks its output muxer from the file extension unless told
    // otherwise — the atomic-write `.part` suffix (same pattern runtime.rs
    // already uses for its own downloads) hides the real `.ogv` extension
    // from that guess, so `-f ogg` says so explicitly instead. `fps=30`
    // caps decode cost further: the source runs ~60fps despite the
    // playlist's own FRAME-RATE=30 metadata tag (also confirmed live),
    // more than a background loop behind the UI needs. `scale` is a safety
    // net, not the primary size cut (#259 already picks a ~480p source
    // rendition above) — it only engages if a title's HLS manifest offers
    // nothing at or under 720p, so the fallback-to-smallest branch in
    // `pick_hls_rendition` doesn't still hand ffmpeg a huge frame; `-2`
    // keeps the width even (required by most video codecs) while `min(...)`
    // never upscales a source that's already smaller than 480p.
    let part = dir.join("trailer.ogv.part");
    let mut ffmpeg = Command::new("ffmpeg");
    ffmpeg
        .args([
            "-y",
            "-i",
            &video_url,
            "-i",
            &audio_url,
            "-map",
            "0:v:0",
            "-map",
            "1:a:0",
            "-vf",
            "scale=-2:'min(ih,480)',fps=30",
            "-c:v",
            "libtheora",
            "-qscale:v",
            "6",
            "-c:a",
            "libvorbis",
            "-qscale:a",
            "4",
            "-f",
            "ogg",
        ])
        .arg(&part);
    let output = run_until_cancelled(&mut ffmpeg, cancel).inspect_err(|_| {
        let _ = fs::remove_file(&part);
    })?;
    if !output.status.success() {
        let _ = fs::remove_file(&part);
        let stderr = String::from_utf8_lossy(&output.stderr);
        let tail: String = stderr.lines().rev().take(5).collect::<Vec<_>>().join(" | ");
        return Err(format!("ffmpeg failed: {tail}"));
    }
    fs::rename(&part, &dest).map_err(|e| format!("Cannot finalize trailer file: {e}"))
}

/// `command` to its end, or killed on `cancel`: ffmpeg does its own
/// downloading, so this is what cancels it.
fn run_until_cancelled(command: &mut Command, cancel: &Cancel) -> Result<Output, String> {
    let failed = |e: std::io::Error| format!("Failed to run ffmpeg: {e}");
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(failed)?;
    // Drained on the side: a full pipe would stop ffmpeg.
    let stderr = child.stderr.take();
    let log = std::thread::spawn(move || {
        let mut log = Vec::new();
        if let Some(mut stderr) = stderr {
            let _ = stderr.read_to_end(&mut log);
        }
        log
    });
    let status = loop {
        if let Some(status) = child.try_wait().map_err(failed)? {
            break status;
        }
        if let Err(e) = cancel.sleep(Duration::from_millis(200)) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(e.into());
        }
    };
    Ok(Output {
        status,
        stdout: Vec::new(),
        stderr: log.join().unwrap_or_default(),
    })
}

/// Resolves a modest-quality (largest rendition at or under 480p, falling
/// back to the smallest available if none qualifies) rendition from an HLS
/// master playlist to direct video and (separately grouped) audio
/// sub-playlist URLs, both carrying the master's own query string — Steam's
/// CDN paths are structured so relative sub-playlist filenames sit right
/// next to the master's own.
fn pick_hls_rendition(master_url: &str, playlist: &str) -> Option<(String, String)> {
    let base = &master_url[..master_url.rfind('/')?];
    let query = master_url.find('?').map(|i| &master_url[i..]).unwrap_or("");

    let audio_file = playlist
        .lines()
        .find(|line| line.starts_with("#EXT-X-MEDIA:TYPE=AUDIO"))
        .and_then(|line| extract_quoted_attr(line, "URI"))?;

    let lines: Vec<&str> = playlist.lines().collect();
    let mut renditions: Vec<(u32, &str)> = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let Some(height) = line
            .strip_prefix("#EXT-X-STREAM-INF:")
            .and_then(extract_resolution_height)
        else {
            continue;
        };
        let Some(&file) = lines.get(i + 1).filter(|f| !f.starts_with('#')) else {
            continue;
        };
        renditions.push((height, file));
    }
    let video_file = renditions
        .iter()
        .filter(|(height, _)| *height <= 480)
        .max_by_key(|(height, _)| *height)
        .or_else(|| renditions.iter().min_by_key(|(height, _)| *height))
        .map(|(_, file)| *file)?;

    let join = |file: &str| format!("{base}/{file}{query}");
    Some((join(video_file), join(audio_file)))
}

/// The value of a `KEY="value"` attribute inside an HLS tag line.
fn extract_quoted_attr<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let needle = format!("{key}=\"");
    let start = line.find(&needle)? + needle.len();
    let rest = &line[start..];
    rest.get(..rest.find('"')?)
}

/// The height out of a `RESOLUTION=WxH` attribute inside an `#EXT-X-STREAM-INF` tag.
fn extract_resolution_height(attrs: &str) -> Option<u32> {
    let start = attrs.find("RESOLUTION=")? + "RESOLUTION=".len();
    let rest = &attrs[start..];
    let end = rest.find(',').unwrap_or(rest.len());
    rest[..end].split_once('x')?.1.parse().ok()
}

/// The file extension off a SteamGridDB image URL, falling back to `png` —
/// every format the API actually serves (png/jpg/webp) round-trips through
/// this fine, and a wrong guess here only costs a mislabeled-but-still-valid
/// image file, never a crash.
fn extension_of(url: &str) -> String {
    url.rsplit('.')
        .next()
        .filter(|ext| ext.len() <= 4 && ext.chars().all(|c| c.is_ascii_alphanumeric()))
        .unwrap_or("png")
        .to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn img(url: &str, width: u32, height: u32) -> GridImage {
        GridImage {
            url: url.to_string(),
            width,
            height,
        }
    }

    #[test]
    fn gog_auto_pick_splits_portrait_and_banner_from_one_grid_list() {
        let grids = [
            img("wide.png", 920, 430),
            img("tall.png", 600, 900),
            img("wide2.png", 460, 215),
        ];
        let sel = pick_auto_artwork(
            &grids,
            &[img("hero.png", 1920, 620)],
            &[img("logo.png", 800, 300)],
            &[img("icon.png", 256, 256)],
        );
        assert_eq!(sel.grid_portrait, "tall.png");
        assert_eq!(sel.grid_landscape, "wide.png");
        assert_eq!(sel.hero, "hero.png");
        assert_eq!(sel.logo, "logo.png");
        assert_eq!(sel.icon, "icon.png");
    }

    #[test]
    fn gog_auto_pick_without_a_portrait_keeps_the_first_grid_for_the_card() {
        let grids = [img("wide.png", 920, 430)];
        let sel = pick_auto_artwork(&grids, &[], &[], &[]);
        assert_eq!(sel.grid_portrait, "wide.png");
        assert_eq!(sel.grid_landscape, "");
        assert!(sel.hero.is_empty() && sel.logo.is_empty() && sel.icon.is_empty());
    }

    #[test]
    fn gog_auto_pick_with_nothing_found_is_empty() {
        assert!(pick_auto_artwork(&[], &[], &[], &[]).is_empty());
    }

    #[test]
    fn gog_art_urls_ask_for_static_images_on_the_right_platform() {
        assert_eq!(
            SgdbTarget::Steam(70).url("heroes"),
            "https://www.steamgriddb.com/api/v2/heroes/steam/70?types=static&nsfw=false&humor=false"
        );
        assert_eq!(
            SgdbTarget::Game(5).url("grids"),
            "https://www.steamgriddb.com/api/v2/grids/game/5?types=static&nsfw=false&humor=false"
        );
    }

    #[test]
    fn gog_art_without_api_key_is_refused_before_any_request() {
        let dir = tempfile::tempdir().unwrap();
        let err = fetch_gog_cartridge_art_sync("", dir.path(), 1, "x", &Cancel::new()).unwrap_err();
        assert!(err.contains("No SteamGridDB API key"));
    }

    #[test]
    fn extension_is_read_from_the_url() {
        assert_eq!(
            extension_of("https://cdn2.steamgriddb.com/grid/abc.png"),
            "png"
        );
        assert_eq!(
            extension_of("https://cdn2.steamgriddb.com/grid/abc.jpeg"),
            "jpeg"
        );
    }

    #[test]
    fn a_url_with_no_recognizable_extension_falls_back_to_png() {
        assert_eq!(extension_of("https://cdn2.steamgriddb.com/grid/abc"), "png");
        assert_eq!(
            extension_of("https://cdn2.steamgriddb.com/grid/abc.verylongstuff"),
            "png"
        );
    }

    #[test]
    fn missing_api_key_is_refused_before_any_request() {
        let dir = tempfile::tempdir().unwrap();
        let err = fetch_cartridge_art_sync("", dir.path(), 1, &Cancel::new()).unwrap_err();
        assert!(err.contains("No SteamGridDB API key"));
    }

    #[test]
    fn an_already_cached_trailer_is_left_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let app_dir = dir.path().join("assets").join("1");
        fs::create_dir_all(&app_dir).unwrap();
        fs::write(app_dir.join("trailer.ogv"), b"already here").unwrap();

        fetch_cartridge_trailer_sync(dir.path(), 1, 1, &Cancel::new()).unwrap();

        assert_eq!(
            fs::read(app_dir.join("trailer.ogv")).unwrap(),
            b"already here"
        );
    }

    #[test]
    fn an_already_populated_screenshots_dir_is_left_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let shots_dir = dir.path().join("assets").join("1").join("screenshots");
        fs::create_dir_all(&shots_dir).unwrap();
        fs::write(shots_dir.join("00.jpg"), b"already here").unwrap();

        fetch_cartridge_screenshots_sync(dir.path(), 1, 1, &Cancel::new()).unwrap();

        let entries: Vec<_> = fs::read_dir(&shots_dir).unwrap().collect();
        assert_eq!(entries.len(), 1);
    }

    // Real playlist pulled live from Steam's CDN for Alabaster Dawn
    // (appid 3110760) while investigating #212's corrupt-trailer bug —
    // not a hand-written fixture, so a future format change would show up
    // here instead of only in production.
    const REAL_MASTER_PLAYLIST: &str = "#EXTM3U\n\
#EXT-X-VERSION:7\n\
#EXT-X-INDEPENDENT-SEGMENTS\n\
#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"audio\",NAME=\"Default\",AUTOSELECT=YES,DEFAULT=YES,URI=\"hls_264_4_audio.m3u8\"\n\
#EXT-X-STREAM-INF:BANDWIDTH=5800000,CODECS=\"avc1.640029,mp4a.40.2\",RESOLUTION=1920x1080,FRAME-RATE=30,AUDIO=\"audio\"\n\
hls_264_0_video.m3u8\n\
#EXT-X-STREAM-INF:BANDWIDTH=2600000,CODECS=\"avc1.640029,mp4a.40.2\",RESOLUTION=1280x720,FRAME-RATE=30,AUDIO=\"audio\"\n\
hls_264_1_video.m3u8\n\
#EXT-X-STREAM-INF:BANDWIDTH=1400000,CODECS=\"avc1.640029,mp4a.40.2\",RESOLUTION=854x480,FRAME-RATE=30,AUDIO=\"audio\"\n\
hls_264_2_video.m3u8\n\
#EXT-X-STREAM-INF:BANDWIDTH=1000000,CODECS=\"avc1.640029,mp4a.40.2\",RESOLUTION=640x360,FRAME-RATE=30,AUDIO=\"audio\"\n\
hls_264_3_video.m3u8\n";

    #[test]
    fn picks_the_480p_rendition_over_720p_and_1080p() {
        let master = "https://video.example/store_trailers/3110760/x/hls_264_master.m3u8?t=123";
        let (video, audio) = pick_hls_rendition(master, REAL_MASTER_PLAYLIST).unwrap();
        assert_eq!(
            video,
            "https://video.example/store_trailers/3110760/x/hls_264_2_video.m3u8?t=123"
        );
        assert_eq!(
            audio,
            "https://video.example/store_trailers/3110760/x/hls_264_4_audio.m3u8?t=123"
        );
    }

    #[test]
    fn falls_back_to_the_smallest_rendition_when_none_is_480p_or_under() {
        let master = "https://video.example/x/master.m3u8";
        let playlist = "#EXTM3U\n\
#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"audio\",URI=\"audio.m3u8\"\n\
#EXT-X-STREAM-INF:BANDWIDTH=1,RESOLUTION=2560x1440,AUDIO=\"audio\"\n\
v0.m3u8\n\
#EXT-X-STREAM-INF:BANDWIDTH=2,RESOLUTION=1920x1080,AUDIO=\"audio\"\n\
v1.m3u8\n";
        let (video, _) = pick_hls_rendition(master, playlist).unwrap();
        assert_eq!(video, "https://video.example/x/v1.m3u8");
    }

    #[cfg(unix)]
    #[test]
    fn cancel_kills_the_program_it_is_waiting_for() {
        let cancel = Cancel::new();
        let button = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            button.cancel();
        });
        let started = std::time::Instant::now();
        let got = run_until_cancelled(Command::new("sleep").arg("20"), &cancel);
        assert_eq!(got.unwrap_err(), "Descarga cancelada");
        assert!(started.elapsed() < Duration::from_secs(5));

        let done = run_until_cancelled(
            Command::new("sh").args(["-c", "echo why >&2; exit 3"]),
            &Cancel::new(),
        )
        .unwrap();
        assert_eq!(done.status.code(), Some(3));
        assert_eq!(done.stderr, b"why\n");
    }
}
