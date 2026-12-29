use std::path::{Path, PathBuf};
use std::sync::Arc;

use tauri::path::BaseDirectory;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_opener::OpenerExt;

use crate::SharedState;
use crate::cartridge::{self, RemovableDrive};
use crate::downloads::Downloads;
use crate::drm;

#[tauri::command]
pub async fn list_removable_drives() -> Result<Vec<RemovableDrive>, String> {
    cartridge::list_removable_drives().await
}

#[tauri::command]
pub fn has_cartridge_structure(mount_point: String) -> bool {
    cartridge::has_cartridge_structure(Path::new(&mount_point))
}

/// Every app already recorded on this cartridge — feeds the "Gestionar
/// cartucho" screen, independent of any one game's install flow.
#[tauri::command]
pub async fn list_cartridge_apps(
    mount_point: String,
) -> Result<Vec<cartridge::CartridgeApp>, String> {
    // Runs off the main thread: a sync command blocks every window.
    tauri::async_runtime::spawn_blocking(move || -> Result<Vec<cartridge::CartridgeApp>, String> {
        let path = Path::new(&mount_point);
        // Reconciles the marker against Steam's own manifests first (#244) — a
        // game installed directly through Steam, rather than this app's own
        // per-game flow, never touched the marker at all otherwise.
        cartridge::sync_marker_with_installed_apps(path)?;
        cartridge::list_apps(path)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Every app recorded on any removable drive that's currently a valid
/// cartridge (#270) — feeds a badge in the main Steam/GOG library tabs so
/// browsing them shows what's already been copied over, without a trip to
/// the Cartucho tab. Scoped to drives plugged in right now: Tatu has no
/// standing registry of cartridges it's seen before, and remembering across
/// sessions would need one — deferred until a real need for it shows up.
#[tauri::command]
pub async fn list_all_cartridge_apps() -> Vec<cartridge::CartridgeApp> {
    let drives = cartridge::list_removable_drives().await.unwrap_or_default();
    let mut apps = Vec::new();
    for drive in drives {
        let Some(mount_point) = drive.mount_point else {
            continue;
        };
        let path = Path::new(&mount_point);
        if cartridge::has_cartridge_structure(path)
            && let Ok(mut found) = cartridge::list_apps(path)
        {
            apps.append(&mut found);
        }
    }
    apps
}

/// Persist a new display order for the cartridge's app list (#272) — the
/// launcher just iterates `apps` as-is, so this is the whole feature; `order`
/// is the full list of app_ids in the order the Cartucho tab wants them
/// shown from now on.
#[tauri::command]
pub fn reorder_cartridge_apps(mount_point: String, order: Vec<u64>) -> Result<(), String> {
    cartridge::reorder_apps(Path::new(&mount_point), &order)
}

/// The apps "Preparar launcher" covered the last time it finished, so the
/// Cartucho tab can say which ones were added since. `None` when the
/// cartridge doesn't know: never prepared, or prepared by an older Tatu.
#[tauri::command]
pub fn cartridge_prepared(mount_point: String) -> Option<Vec<u64>> {
    cartridge::prepared_apps(Path::new(&mount_point))
}

/// Called at the end of a "Preparar launcher" run that wasn't cancelled.
#[tauri::command]
pub fn mark_cartridge_prepared(mount_point: String, app_ids: Vec<u64>) -> Result<(), String> {
    cartridge::mark_prepared(Path::new(&mount_point), app_ids)
}

#[tauri::command]
pub fn is_registered_library(mount_point: String) -> bool {
    cartridge::is_registered_library(Path::new(&mount_point))
}

/// Disk usage breakdown (#228) for the Cartucho tab's bar chart — total/free
/// space plus the launcher (combined) and each installed game's own total.
/// `spawn_blocking`d: summing every file under `steamapps/common/` walks a
/// real directory tree, same I/O-on-a-slow-drive concern `scan_sizes`
/// upstream already has for the main tracker.
#[tauri::command]
pub async fn get_cartridge_usage(mount_point: String) -> Result<cartridge::CartridgeUsage, String> {
    tokio::task::spawn_blocking(move || cartridge::usage(Path::new(&mount_point)))
        .await
        .map_err(|e| format!("Task error: {e}"))?
}

/// Opens `steam://install/<app_id>` — refused outright if the active
/// account doesn't own the app, so Steam never gets a chance to silently
/// swap the install for a purchase page instead.
#[tauri::command]
pub fn trigger_install(
    app: AppHandle,
    state: State<'_, SharedState>,
    app_id: u64,
) -> Result<(), String> {
    let owned = {
        let s = state.lock().map_err(|e| e.to_string())?;
        s.games.iter().any(|g| g.id == app_id)
    };
    if !owned {
        return Err(format!(
            "App {app_id} is not in the active Steam account's owned games — refusing to install"
        ));
    }

    app.opener()
        .open_url(cartridge::install_url(app_id), None::<&str>)
        .map_err(|e| e.to_string())
}

/// Finds a currently-connected cartridge already tracking `app_id`'s
/// install (in progress or finished) — lets the UI resume watching it
/// straight away instead of making the user click back through the drive
/// picker if the modal (or Tatu itself) was closed mid-install.
#[tauri::command]
pub async fn find_pending_cartridge(app_id: u64) -> Result<Option<String>, String> {
    cartridge::find_pending_cartridge(app_id).await
}

/// Polls the cartridge's `appmanifest_<app_id>.acf` for Steam's own
/// "fully installed" flag, recording the app on the #193 marker (with its
/// already-classified DRM preservability) the moment it flips.
#[tauri::command]
pub async fn poll_install_status(
    app: tauri::AppHandle,
    app_id: u64,
    mount_point: String,
) -> Result<bool, String> {
    // Runs off the main thread: a sync command blocks every window.
    let handle = app;
    tauri::async_runtime::spawn_blocking(move || -> Result<bool, String> {
        let state: tauri::State<'_, SharedState> = handle.state();
        let (name, preservability) = {
            let s = state.lock().map_err(|e| e.to_string())?;
            let name = s
                .games
                .iter()
                .find(|g| g.id == app_id)
                .map(|g| g.name.clone())
                .unwrap_or_default();
            let preservability = s
                .drm_cache
                .get(&app_id)
                .map(|info| info.preservability.clone())
                .unwrap_or_default();
            (name, preservability)
        };

        cartridge::poll_install_status(app_id, Path::new(&mount_point), &name, preservability)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Swaps in the vendored Goldberg emulator for an `Easy`-classified app
/// already recorded on the cartridge by #195. Templates ship as Tauri
/// resources (`vendor/goldberg/`) rather than compiled into the binary —
/// see #199.
#[tauri::command]
pub async fn inject_goldberg(
    app: AppHandle,
    app_id: u64,
    mount_point: String,
) -> Result<(), String> {
    // Runs off the main thread: a sync command blocks every window.
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || -> Result<(), String> {
        let state: tauri::State<'_, SharedState> = handle.state();
        let (preservability, steam_id) = {
            let s = state.lock().map_err(|e| e.to_string())?;
            let preservability = s
                .drm_cache
                .get(&app_id)
                .map(|info| info.preservability.clone())
                .unwrap_or_default();
            (preservability, s.steam_id.clone())
        };

        let template_x86 = app
            .path()
            .resolve("vendor/goldberg/x86/steam_api.dll", BaseDirectory::Resource)
            .map_err(|e| e.to_string())?;
        let template_x64 = app
            .path()
            .resolve(
                "vendor/goldberg/x64/steam_api64.dll",
                BaseDirectory::Resource,
            )
            .map_err(|e| e.to_string())?;
        cartridge::inject_goldberg(
            Path::new(&mount_point),
            app_id,
            preservability,
            &template_x86,
            &template_x64,
            &steam_id,
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Re-classifies every app already on this cartridge and injects Goldberg
/// for any that newly resolve to Easy — part of "Preparar launcher" (#238),
/// covering the whole cartridge automatically instead of needing a manual
/// per-game trigger. Also refreshes the main library's own DRM cache for
/// each app touched, so "Desconocido" in the Steam tab gets fixed too, not
/// just the cartridge marker.
#[tauri::command]
pub async fn refresh_cartridge_drm(
    app: AppHandle,
    mount_point: String,
) -> Result<Vec<cartridge::PrepareDrmResult>, String> {
    // Runs off the main thread: a sync command blocks every window.
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(
        move || -> Result<Vec<cartridge::PrepareDrmResult>, String> {
            let state: tauri::State<'_, SharedState> = handle.state();
            let template_x86 = app
                .path()
                .resolve("vendor/goldberg/x86/steam_api.dll", BaseDirectory::Resource)
                .map_err(|e| e.to_string())?;
            let template_x64 = app
                .path()
                .resolve(
                    "vendor/goldberg/x64/steam_api64.dll",
                    BaseDirectory::Resource,
                )
                .map_err(|e| e.to_string())?;
            let (pcgw_username, pcgw_bot_password, steam_id) = {
                let s = state.lock().map_err(|e| e.to_string())?;
                (
                    s.pcgw_username.clone(),
                    s.pcgw_bot_password.clone(),
                    s.steam_id.clone(),
                )
            };
            // Logged in after the lock is released: two HTTP calls to PCGW must not
            // hold every other command waiting.
            let pcgw_agent = drm::login_pcgw(&pcgw_username, &pcgw_bot_password);
            let results = cartridge::refresh_drm_and_inject(
                Path::new(&mount_point),
                &template_x86,
                &template_x64,
                pcgw_agent.as_ref(),
                &steam_id,
            )?;

            let mut s = state.lock().map_err(|e| e.to_string())?;
            for result in &results {
                if let Some(info) = &result.drm_info {
                    s.drm_cache.insert(result.app_id, info.clone());
                }
            }
            s.save();

            Ok(results)
        },
    )
    .await
    .map_err(|e| e.to_string())?
}

/// Caches this app's SteamGridDB cover art onto the cartridge (#205). Best
/// effort: the caller treats a failure here as a warning, never a reason to
/// undo an install that already succeeded.
#[tauri::command]
pub async fn fetch_cartridge_art(
    downloads: State<'_, Arc<Downloads>>,
    state: State<'_, SharedState>,
    app_id: u64,
    mount_point: String,
    cancel_token: String,
) -> Result<(), String> {
    let download = downloads.claim(&cancel_token)?;
    let (api_key, manual) = {
        let s = state.lock().map_err(|e| e.to_string())?;
        (
            s.steamgriddb_api_key.clone(),
            s.artwork.get(&app_id).cloned(),
        )
    };
    // A manual pick (#328) wins over the single-grid auto-pick — the whole
    // point of picking is that it actually lands on the cartridge, not just
    // in the detail window's preview.
    if let Some(artwork) = manual {
        return cartridge::save_selected_artwork(
            api_key,
            PathBuf::from(mount_point),
            app_id,
            artwork,
            download.cancel.clone(),
        )
        .await;
    }
    cartridge::fetch_cartridge_art(
        api_key,
        PathBuf::from(mount_point),
        app_id,
        download.cancel.clone(),
    )
    .await
}

/// Same as `fetch_cartridge_art`, for a GOG app — no Steam appid to key
/// SteamGridDB off, so `title` (the name already known from `gog_library`)
/// drives a title search instead. See `cartridge::fetch_gog_cartridge_art`.
#[tauri::command]
pub async fn fetch_gog_cartridge_art(
    downloads: State<'_, Arc<Downloads>>,
    state: State<'_, SharedState>,
    app_id: u64,
    title: String,
    mount_point: String,
    cancel_token: String,
) -> Result<(), String> {
    let download = downloads.claim(&cancel_token)?;
    let (api_key, manual) = {
        let s = state.lock().map_err(|e| e.to_string())?;
        (
            s.steamgriddb_api_key.clone(),
            s.artwork.get(&app_id).cloned(),
        )
    };
    if let Some(artwork) = manual {
        return cartridge::save_selected_artwork(
            api_key,
            PathBuf::from(mount_point),
            app_id,
            artwork,
            download.cancel.clone(),
        )
        .await;
    }
    cartridge::fetch_gog_cartridge_art(
        api_key,
        PathBuf::from(mount_point),
        app_id,
        title,
        download.cancel.clone(),
    )
    .await
}

/// Caches this app's short Steam store description onto the cartridge
/// (#205), for the launcher's info panel (#204). Public endpoint, no API
/// key. Same best-effort treatment as `fetch_cartridge_art`.
#[tauri::command]
pub async fn fetch_cartridge_description(
    downloads: State<'_, Arc<Downloads>>,
    app_id: u64,
    mount_point: String,
    cancel_token: String,
) -> Result<(), String> {
    let download = downloads.claim(&cancel_token)?;
    cartridge::fetch_cartridge_description(
        PathBuf::from(mount_point),
        app_id,
        download.cancel.clone(),
    )
    .await
}

/// Same as `fetch_cartridge_description`, for a GOG app matched to a Steam
/// listing by title. See `cartridge::fetch_gog_cartridge_description`.
#[tauri::command]
pub async fn fetch_gog_cartridge_description(
    downloads: State<'_, Arc<Downloads>>,
    app_id: u64,
    title: String,
    mount_point: String,
    cancel_token: String,
) -> Result<(), String> {
    let download = downloads.claim(&cancel_token)?;
    cartridge::fetch_gog_cartridge_description(
        PathBuf::from(mount_point),
        app_id,
        title,
        download.cancel.clone(),
    )
    .await
}

/// Caches this app's Steam store screenshots onto the cartridge (#213's
/// Tatu-side half — the launcher's gallery UI already shipped in #211,
/// with nothing to actually show until this exists).
#[tauri::command]
pub async fn fetch_cartridge_screenshots(
    downloads: State<'_, Arc<Downloads>>,
    app_id: u64,
    mount_point: String,
    cancel_token: String,
) -> Result<(), String> {
    let download = downloads.claim(&cancel_token)?;
    cartridge::fetch_cartridge_screenshots(
        PathBuf::from(mount_point),
        app_id,
        download.cancel.clone(),
    )
    .await
}

/// Same as `fetch_cartridge_screenshots`, for a GOG app matched to a Steam
/// listing by title. See `cartridge::fetch_gog_cartridge_screenshots`.
#[tauri::command]
pub async fn fetch_gog_cartridge_screenshots(
    downloads: State<'_, Arc<Downloads>>,
    app_id: u64,
    title: String,
    mount_point: String,
    cancel_token: String,
) -> Result<(), String> {
    let download = downloads.claim(&cancel_token)?;
    cartridge::fetch_gog_cartridge_screenshots(
        PathBuf::from(mount_point),
        app_id,
        title,
        download.cancel.clone(),
    )
    .await
}

/// Caches this app's Steam trailer, transcoded to `.ogv`, onto the
/// cartridge (#212). Opt-in — only called when the Cartucho tab's
/// "Preparar launcher" step has the trailer toggle checked, unlike art and
/// description above which always run.
#[tauri::command]
pub async fn fetch_cartridge_trailer(
    downloads: State<'_, Arc<Downloads>>,
    app_id: u64,
    mount_point: String,
    cancel_token: String,
) -> Result<(), String> {
    let download = downloads.claim(&cancel_token)?;
    cartridge::fetch_cartridge_trailer(PathBuf::from(mount_point), app_id, download.cancel.clone())
        .await
}

/// Same as `fetch_cartridge_trailer`, for a GOG app matched to a Steam
/// listing by title. See `cartridge::fetch_gog_cartridge_trailer`.
#[tauri::command]
pub async fn fetch_gog_cartridge_trailer(
    downloads: State<'_, Arc<Downloads>>,
    app_id: u64,
    title: String,
    mount_point: String,
    cancel_token: String,
) -> Result<(), String> {
    let download = downloads.claim(&cancel_token)?;
    cartridge::fetch_gog_cartridge_trailer(
        PathBuf::from(mount_point),
        app_id,
        title,
        download.cancel.clone(),
    )
    .await
}

/// Bundles the shared umu-run + Proton + Steam Linux Runtime files onto the
/// cartridge (#206) — only needed once an "Easy" (Goldberg-patched) game
/// exists on it, so this is called right alongside `inject_goldberg`. A
/// no-op copy after the first call for a given cartridge; the real fetch
/// happens at most once per Tatu install, cached outside the cartridge.
#[tauri::command]
pub async fn bundle_linux_runtime(
    downloads: State<'_, Arc<Downloads>>,
    mount_point: String,
    busy: State<'_, crate::busy::LongTasks>,
    cancel_token: String,
) -> Result<(), String> {
    let mut download = downloads.claim(&cancel_token)?;
    download.reserve(&["el runtime de Proton"])?;
    let _busy = busy.begin();
    cartridge::bundle_linux_runtime(PathBuf::from(mount_point), download.cancel.clone()).await
}

/// Copies both the Linux and Windows launcher binaries onto the cartridge
/// root (#204's remaining gap). `spawn_blocking`d: this is ~180MB of copy
/// onto whatever drive is plugged in, and #217 already found a slow/stuck
/// USB stick can stall a sync file op long enough to freeze all of Tatu's
/// IPC if it isn't pushed off the async runtime's worker thread.
#[tauri::command]
pub async fn install_launcher_binaries(
    app: AppHandle,
    mount_point: String,
    busy: State<'_, crate::busy::LongTasks>,
) -> Result<(), String> {
    let _busy = busy.begin();
    let linux_binary = app
        .path()
        .resolve(
            "vendor/launcher/linux/tatu-launcher",
            BaseDirectory::Resource,
        )
        .map_err(|e| e.to_string())?;
    let windows_binary = app
        .path()
        .resolve(
            "vendor/launcher/windows/tatu-launcher.exe",
            BaseDirectory::Resource,
        )
        .map_err(|e| e.to_string())?;

    tokio::task::spawn_blocking(move || {
        cartridge::install_launcher_binaries(
            Path::new(&mount_point),
            &linux_binary,
            &windows_binary,
        )
    })
    .await
    .map_err(|e| format!("Task error: {e}"))?
}

// No verified non-elevated, silent format API on Windows yet (#194) —
// gated off there rather than shipped on a guess.
#[cfg(unix)]
#[tauri::command]
pub async fn format_as_cartridge(
    device: String,
    expected_label: String,
    expected_bytes: u64,
    busy: State<'_, crate::busy::LongTasks>,
) -> Result<(), String> {
    let _busy = busy.begin();
    cartridge::format_as_cartridge(&device, &expected_label, expected_bytes).await
}

/// Mounts an already-formatted cartridge that shows up unmounted — a drive
/// reconnected after its first format, or one the desktop's own automounter
/// never picked up. Windows drives are always mounted with a letter, so
/// this has no meaning there (same gate as `format_as_cartridge`).
#[cfg(unix)]
#[tauri::command]
pub async fn mount_cartridge(device: String) -> Result<String, String> {
    cartridge::mount_cartridge(&device).await
}

/// Exempts this cartridge's NTFS device from udisks2's default
/// `windows_names` mount option, which otherwise blocks the `:` in
/// Proton's own `dosdevices/c:` symlink — every Proton launch (Steam-native
/// or the standalone launcher) fails to create its wineprefix without this.
/// Idempotent per device UUID; part of "Preparar launcher" so both new and
/// already-formatted cartridges get it.
#[cfg(unix)]
#[tauri::command]
pub async fn ensure_symlinks(mount_point: String) -> Result<cartridge::SymlinksOutcome, String> {
    cartridge::ensure_symlinks(Path::new(&mount_point)).await
}

/// Forces `app_id` onto Proton in Steam's own `config.vdf` — needed when
/// Steam installed the app's native Linux build onto the cartridge instead
/// of the Windows one it actually needs (#206). Requires Steam closed, same
/// constraint every edit of a game's launch options has, for the same reason
/// (Steam rewrites its own config files on exit).
#[cfg(unix)]
#[tauri::command]
pub async fn force_proton_compat(app_id: u64) -> Result<(), String> {
    // Runs off the main thread: a sync command blocks every window.
    tauri::async_runtime::spawn_blocking(move || -> Result<(), String> {
        // Closes Steam itself rather than asking the user to do it by hand
        // (confusing live, 2026-08-29) — Tatu already knows exactly why this
        // needs Steam closed, so it just does it. Relaunches on its own the
        // moment `trigger_install` opens the next `steam://` URI.
        crate::steam::stop_steam_for_config_edit().map_err(|e| e.to_string())?;
        crate::steam::force_proton_compat(&app_id.to_string()).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Removes one game's files and marker entry from the cartridge (#382).
/// `spawn_blocking`d: deleting a game folder on a USB drive is slow I/O.
#[tauri::command]
pub async fn remove_from_cartridge(app_id: u64, mount_point: String) -> Result<(), String> {
    tokio::task::spawn_blocking(move || {
        cartridge::remove_from_cartridge(Path::new(&mount_point), app_id)
    })
    .await
    .map_err(|e| format!("Task error: {e}"))?
}

/// Copies a non-Steam game's whole install folder onto the cartridge
/// (#236) — `non_steam_id` is the shortcut id from `state.non_steam`
/// (#186's `sync_nonsteam`), not a Steam appid. `spawn_blocking`d: a real
/// game folder is plain synchronous file I/O, same reasoning as
/// `get_cartridge_usage`'s own tree walk.
/// Emits `non_steam_copy_progress` (`{current, total}`, bytes) as the copy
/// runs — live feedback: a copy that finishes in under a second for a
/// small game and one that's still running for a large one looked
/// identical (a static spinner) with no way to tell a fast success from a
/// stuck one. Throttled the same way `run_gog_download`'s own progress
/// already is (5/s, always emits the very last update).
#[tauri::command]
pub async fn install_non_steam_to_cartridge(
    app: AppHandle,
    state: State<'_, SharedState>,
    non_steam_id: u64,
    mount_point: String,
    busy: State<'_, crate::busy::LongTasks>,
) -> Result<cartridge::CartridgeApp, String> {
    let _busy = busy.begin();
    let game = {
        let s = state.lock().map_err(|e| e.to_string())?;
        s.non_steam
            .iter()
            .find(|g| g.id == non_steam_id)
            .cloned()
            .ok_or_else(|| format!("Juego Non-Steam {non_steam_id} no encontrado"))?
    };
    tokio::task::spawn_blocking(move || {
        let total = cartridge::install_size(&game);
        let mut done = 0u64;
        let mut last_emit = std::time::Instant::now() - std::time::Duration::from_secs(1);
        cartridge::add_non_steam_app(Path::new(&mount_point), &game, |bytes| {
            done += bytes;
            let is_last = done >= total;
            if is_last || last_emit.elapsed() >= std::time::Duration::from_millis(200) {
                last_emit = std::time::Instant::now();
                let _ = app.emit(
                    "non_steam_copy_progress",
                    serde_json::json!({ "current": done, "total": total }),
                );
            }
        })
    })
    .await
    .map_err(|e| format!("Task error: {e}"))?
}

/// Same job as `fetch_cartridge_art`, for a non-Steam shortcut (#236) —
/// `non_steam_id` (not a real Steam appid) keys `state.artwork`/
/// `state.non_steam`, same lookup `install_non_steam_to_cartridge` already
/// does. Called from "Preparar launcher", not from the one-time copy step —
/// see `add_non_steam_app`'s own doc comment for why the two were split.
#[tauri::command]
pub async fn fetch_non_steam_cartridge_art(
    downloads: State<'_, Arc<Downloads>>,
    state: State<'_, SharedState>,
    non_steam_id: u64,
    mount_point: String,
    cancel_token: String,
) -> Result<(), String> {
    let download = downloads.claim(&cancel_token)?;
    let (api_key, manual) = {
        let s = state.lock().map_err(|e| e.to_string())?;
        (
            s.steamgriddb_api_key.clone(),
            s.artwork.get(&non_steam_id).cloned(),
        )
    };
    let Some(artwork) = manual else {
        return Ok(());
    };
    cartridge::save_selected_artwork(
        api_key,
        PathBuf::from(mount_point),
        non_steam_id,
        artwork,
        download.cancel.clone(),
    )
    .await
}

/// Same as `fetch_cartridge_description`, for a non-Steam shortcut with a
/// user-assigned real Steam appid (#236/#327) — `steam_app_id` is what
/// actually drives the store lookup, `non_steam_id` only picks the folder
/// this gets cached into (`assets/<non_steam_id>/`, same as `fetch_
/// non_steam_cartridge_art`).
#[tauri::command]
pub async fn fetch_non_steam_cartridge_description(
    downloads: State<'_, Arc<Downloads>>,
    state: State<'_, SharedState>,
    non_steam_id: u64,
    mount_point: String,
    cancel_token: String,
) -> Result<(), String> {
    let download = downloads.claim(&cancel_token)?;
    let steam_app_id = {
        let s = state.lock().map_err(|e| e.to_string())?;
        s.non_steam
            .iter()
            .find(|g| g.id == non_steam_id)
            .and_then(|g| g.steam_app_id)
    };
    let Some(steam_app_id) = steam_app_id else {
        return Ok(());
    };
    cartridge::fetch_non_steam_cartridge_description(
        PathBuf::from(mount_point),
        non_steam_id,
        steam_app_id,
        download.cancel.clone(),
    )
    .await
}

/// Same as `fetch_cartridge_screenshots`, for a non-Steam shortcut — see
/// `fetch_non_steam_cartridge_description` for the id split.
#[tauri::command]
pub async fn fetch_non_steam_cartridge_screenshots(
    downloads: State<'_, Arc<Downloads>>,
    state: State<'_, SharedState>,
    non_steam_id: u64,
    mount_point: String,
    cancel_token: String,
) -> Result<(), String> {
    let download = downloads.claim(&cancel_token)?;
    let steam_app_id = {
        let s = state.lock().map_err(|e| e.to_string())?;
        s.non_steam
            .iter()
            .find(|g| g.id == non_steam_id)
            .and_then(|g| g.steam_app_id)
    };
    let Some(steam_app_id) = steam_app_id else {
        return Ok(());
    };
    cartridge::fetch_non_steam_cartridge_screenshots(
        PathBuf::from(mount_point),
        non_steam_id,
        steam_app_id,
        download.cancel.clone(),
    )
    .await
}

/// Same as `fetch_cartridge_trailer`, for a non-Steam shortcut — see
/// `fetch_non_steam_cartridge_description` for the id split. Opt-in, same
/// as the Steam/GOG variants: only called when "Preparar launcher"'s
/// trailer toggle is checked.
#[tauri::command]
pub async fn fetch_non_steam_cartridge_trailer(
    downloads: State<'_, Arc<Downloads>>,
    state: State<'_, SharedState>,
    non_steam_id: u64,
    mount_point: String,
    cancel_token: String,
) -> Result<(), String> {
    let download = downloads.claim(&cancel_token)?;
    let steam_app_id = {
        let s = state.lock().map_err(|e| e.to_string())?;
        s.non_steam
            .iter()
            .find(|g| g.id == non_steam_id)
            .and_then(|g| g.steam_app_id)
    };
    let Some(steam_app_id) = steam_app_id else {
        return Ok(());
    };
    cartridge::fetch_non_steam_cartridge_trailer(
        PathBuf::from(mount_point),
        non_steam_id,
        steam_app_id,
        download.cancel.clone(),
    )
    .await
}
