mod achievements;
mod android;
mod android_perf;
mod android_perf_insights;
mod busy;
mod cartridge;
mod commands;
mod disk;
mod drm;
mod egs_account;
mod egs_download;
mod gog_account;
mod gog_download;
mod hltb;
mod http;
mod installed;
mod inventory;
mod non_steam_lookup;
mod pc;
mod shortcuts;
mod state;
mod steam;

// Drops the Mono collector DLL into a Proton prefix — cheat path only.
#[cfg(unix)]
mod prereqs;

use std::sync::Mutex;

#[cfg(unix)]
use std::collections::HashMap;

#[cfg(unix)]
use cheat_runtime::FreezeRegistry;
#[cfg(unix)]
use commands::cheat_runtime_cmd::{ActiveCheats, FrameworkActor};

use state::AppState;
use tauri::{Manager, WebviewWindowBuilder};
use tauri_plugin_opener::OpenerExt;

pub type SharedState = Mutex<AppState>;

/// The tracker commands every platform gets, plus whatever the caller
/// appends. Written as a macro because `tauri::generate_handler!` needs the
/// literal path list — a `#[cfg]` inside its arguments is never expanded, and
/// keeping two full copies of the list is how they drift apart.
macro_rules! tracker_handler {
    ($($extra:path),* $(,)?) => {
        tauri::generate_handler![
            commands::state_cmd::get_state,
            commands::state_cmd::get_game_context,
            commands::state_cmd::get_settings,
            commands::state_cmd::save_settings,
            commands::state_cmd::save_completed,
            commands::state_cmd::save_completed_nonsteam,
            commands::state_cmd::save_completed_gog,
            commands::state_cmd::save_completed_egs,
            commands::sync_cmd::sync_steam,
            commands::sync_cmd::sync_nonsteam,
            commands::sync_cmd::fetch_details,
            commands::detail_cmd::get_game_details,
            commands::detail_cmd::get_game_achievements,
            commands::detail_cmd::get_game_cards,
            commands::detail_cmd::search_hltb,
            commands::drm_cmd::get_game_drm,
            commands::drm_cmd::fetch_all_drm,
            commands::drm_cmd::get_egs_game_drm,
            commands::drm_cmd::fetch_all_egs_drm,
            commands::gog_cmd::gog_login_url,
            commands::gog_cmd::gog_is_connected,
            commands::gog_cmd::gog_connect,
            commands::gog_cmd::gog_disconnect,
            commands::gog_cmd::fetch_gog_library,
            commands::gog_cmd::get_gog_game_context,
            commands::gog_cmd::fetch_gog_extra_details,
            commands::gog_cmd::gog_get_download_size,
            commands::gog_cmd::gog_download_game,
            commands::gog_cmd::gog_cancel_download,
            commands::egs_cmd::egs_login_url,
            commands::egs_cmd::egs_is_connected,
            commands::egs_cmd::egs_connect,
            commands::egs_cmd::egs_disconnect,
            commands::egs_cmd::fetch_egs_library,
            commands::egs_cmd::get_egs_game_context,
            commands::egs_cmd::fetch_egs_extra_details,
            commands::egs_cmd::egs_get_download_size,
            commands::egs_cmd::egs_download_game,
            commands::egs_cmd::egs_cancel_download,
            commands::collection_cmd::get_steam_favorites,
            commands::collection_cmd::list_steam_collections,
            commands::collection_cmd::import_completed_from_collection,
            commands::disk_cmd::scan_sizes,
            commands::disk_cmd::installed_games,
            commands::cartridge_cmd::list_removable_drives,
            commands::cartridge_cmd::has_cartridge_structure,
            commands::cartridge_cmd::is_registered_library,
            commands::cartridge_cmd::get_cartridge_usage,
            commands::cartridge_cmd::trigger_install,
            commands::cartridge_cmd::find_pending_cartridge,
            commands::cartridge_cmd::poll_install_status,
            commands::cartridge_cmd::inject_goldberg,
            commands::cartridge_cmd::fetch_cartridge_art,
            commands::cartridge_cmd::fetch_gog_cartridge_art,
            commands::cartridge_cmd::fetch_gog_cartridge_description,
            commands::cartridge_cmd::fetch_gog_cartridge_screenshots,
            commands::cartridge_cmd::fetch_gog_cartridge_trailer,
            commands::cartridge_cmd::fetch_cartridge_description,
            commands::cartridge_cmd::fetch_cartridge_screenshots,
            commands::cartridge_cmd::fetch_cartridge_trailer,
            commands::cartridge_cmd::bundle_linux_runtime,
            commands::cartridge_cmd::uninstall_from_cartridge,
            commands::cartridge_cmd::remove_from_cartridge,
            commands::cartridge_cmd::install_non_steam_to_cartridge,
            commands::cartridge_cmd::fetch_non_steam_cartridge_art,
            commands::cartridge_cmd::fetch_non_steam_cartridge_description,
            commands::cartridge_cmd::fetch_non_steam_cartridge_screenshots,
            commands::cartridge_cmd::fetch_non_steam_cartridge_trailer,
            commands::non_steam_cmd::set_non_steam_appid,
            commands::non_steam_cmd::get_non_steam_preview,
            commands::non_steam_cmd::set_non_steam_install_root,
            commands::non_steam_cmd::lookup_non_steam_data,
            commands::non_steam_cmd::set_non_steam_meta,
            commands::non_steam_cmd::pick_non_steam_folder,
            commands::artwork_cmd::get_artwork,
            commands::artwork_cmd::set_artwork,
            commands::artwork_cmd::pick_artwork_image,
            commands::artwork_cmd::artwork_local_preview,
            commands::artwork_cmd::steamgriddb_search,
            commands::artwork_cmd::steamgriddb_grids,
            commands::artwork_cmd::steamgriddb_heroes,
            commands::artwork_cmd::steamgriddb_logos,
            commands::artwork_cmd::steamgriddb_icons,
            commands::cartridge_cmd::list_cartridge_apps,
            commands::cartridge_cmd::list_all_cartridge_apps,
            commands::cartridge_cmd::reorder_cartridge_apps,
            commands::cartridge_cmd::install_launcher_binaries,
            commands::cartridge_cmd::refresh_cartridge_drm,
            commands::misc_cmd::detect_steam_id,
            commands::misc_cmd::cheats_supported,
            commands::misc_cmd::state_path,
            commands::window_cmd::open_detail_window,
            commands::window_cmd::detail_target,
            commands::android_cmd::android_game_folder,
            commands::android_cmd::android_list_devices,
            commands::android_cmd::android_set_adb_path,
            commands::android_cmd::android_download_adb,
            commands::android_cmd::android_send_game,
            commands::android_cmd::android_cancel_send,
            commands::android_cmd::gamenative_get_config,
            commands::android_cmd::gamenative_save_config,
            commands::pc_cmd::pc_detect,
            commands::pc_cmd::pc_set_target_dir,
            commands::pc_cmd::pc_pick_dll,
            commands::pc_cmd::pc_patch_revert,
            commands::pc_cmd::pc_patch_keep_current,
            commands::pc_cmd::pc_launch_sync,
            commands::pc_cmd::pc_set_proton_upgrade,
            commands::pc_cmd::optiscaler_prepare,
            commands::pc_cmd::pc_cancel_download,
            commands::pc_cmd::optiscaler_custom_options,
            commands::pc_cmd::optiscaler_install,
            commands::pc_cmd::optiscaler_revert,
            commands::pc_cmd::dlss_swap,
            commands::pc_cmd::runtime_update,
            commands::pc_cmd::optiscaler_settings,
            commands::pc_cmd::optiscaler_save_settings,
            commands::android_cmd::android_pair,
            commands::android_cmd::android_connect,
            commands::android_perf_cmd::open_perf_window,
            commands::android_perf_cmd::perf_target,
            commands::android_perf_cmd::perf_is_recording,
            commands::android_perf_cmd::perf_start,
            commands::android_perf_cmd::perf_stop,
            commands::android_perf_cmd::perf_probe,
            commands::android_perf_cmd::perf_list,
            commands::android_perf_cmd::perf_load,
            commands::android_perf_cmd::perf_insights,
            commands::android_perf_cmd::perf_update,
            commands::android_perf_cmd::perf_delete,
            commands::update_cmd::update_check,
            commands::update_cmd::update_install,
            $($extra),*
        ]
    };
}

/// The app's icon at the sizes the desktop's icon theme gets, written there
/// on start (see `tatu_updater::desktop`).
#[cfg(target_os = "linux")]
const APP_ICONS: &[(u32, &[u8])] = &[
    (32, include_bytes!("../icons/32x32.png")),
    (128, include_bytes!("../icons/128x128.png")),
    (256, include_bytes!("../icons/256x256.png")),
    (512, include_bytes!("../icons/512x512.png")),
];

pub fn run() {
    let app_state = AppState::load();

    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .manage(Mutex::new(app_state))
        .manage(commands::window_cmd::DetailTarget::default())
        .manage(commands::gog_cmd::GogDownloadCancel::default())
        .manage(commands::egs_cmd::EgsDownloadCancel::default())
        .manage(commands::android_cmd::AndroidSendCancel::default())
        .manage(std::sync::Arc::new(commands::pc_cmd::Downloads::default()))
        .manage(commands::pc_cmd::PcBusy::default())
        .manage(commands::android_perf_cmd::PerfTarget::default())
        .manage(commands::android_perf_cmd::PerfRecorder::default())
        .manage(commands::update_cmd::UpdateBusy::default())
        .manage(busy::LongTasks::default());

    #[cfg(unix)]
    let builder = {
        let active_cheats: ActiveCheats = Mutex::new(HashMap::new());

        // One-shot migration of any legacy cheat-core JSON to the manifest format
        // consumed by `cheat-runtime`. Idempotent: existing manifests are skipped.
        match cheat_runtime::migrate_default_dirs() {
            Ok(report) if !report.migrated.is_empty() || !report.unsupported.is_empty() => {
                eprintln!(
                    "[cheat-runtime migrate] migrated={:?} skipped={:?} unsupported={:?}",
                    report.migrated, report.skipped, report.unsupported
                );
            }
            Ok(_) => {}
            Err(e) => eprintln!("[cheat-runtime migrate] failed: {e}"),
        }

        // Post-#134: `.ct` files in `cheat-tables/<appid>/` are parsed on
        // demand by `load_manifests_for` (no more JSON sidecars), so the
        // startup auto-import pass was removed. Per-file parse failures now
        // surface at list time via the loader's stderr log + the import
        // command's validation toast.

        builder
            .manage(FreezeRegistry::new())
            .manage(active_cheats)
            .manage(FrameworkActor::spawn())
            .invoke_handler(tracker_handler![
                commands::ce_cmd::ce_install_status,
                commands::ce_cmd::ce_install_trigger,
                commands::ce_cmd::ce_list_tables_for_game,
                commands::ce_cmd::ce_open_for_game,
                commands::cheat_runtime_cmd::features::cheat_runtime_list_features,
                commands::cheat_runtime_cmd::toggles::cheat_runtime_enable,
                commands::cheat_runtime_cmd::toggles::cheat_runtime_disable,
                commands::cheat_runtime_cmd::orphans::cheat_runtime_orphans_list,
                commands::cheat_runtime_cmd::orphans::cheat_runtime_orphans_restore,
                commands::cheat_runtime_cmd::orphans::cheat_runtime_orphans_dismiss,
                commands::cheat_runtime_cmd::values::cheat_runtime_value_read,
                commands::cheat_runtime_cmd::values::cheat_runtime_value_write,
                commands::cheat_runtime_cmd::values::cheat_runtime_value_freeze,
                commands::cheat_runtime_cmd::import::cheat_runtime_import_ct,
                commands::cheat_runtime_cmd::import::cheat_runtime_remove_ct,
                commands::cheat_runtime_cmd::prereqs::cheat_runtime_prereqs_check,
                commands::cheat_runtime_cmd::prereqs::cheat_runtime_prereqs_install,
                commands::cheat_runtime_cmd::prereqs::cheat_runtime_install_mono_collector,
                commands::cheat_runtime_cmd::prereqs::cheat_runtime_set_winhttp_override,
                commands::cheat_search_cmd::open_fearless_search,
                commands::cartridge_cmd::format_as_cartridge,
                commands::cartridge_cmd::mount_cartridge,
                commands::cartridge_cmd::ensure_symlinks,
                commands::cartridge_cmd::force_proton_compat,
            ])
    };

    // No cheat commands are registered here at all, so a stale frontend that
    // still asks for one gets a hard invoke error instead of a toggle that
    // pretends to work.
    #[cfg(not(unix))]
    let builder = builder.invoke_handler(tracker_handler![]);

    let result = builder
        // Closing the performance window stops its recording: nothing else
        // would ever stop that sampler thread (the session still gets saved).
        .on_window_event(|window, event| {
            if window.label() == commands::android_perf_cmd::PERF_LABEL
                && matches!(event, tauri::WindowEvent::Destroyed)
            {
                window
                    .state::<commands::android_perf_cmd::PerfRecorder>()
                    .stop();
            }
        })
        .setup(|app| {
            // Whatever a previous self-update left parked (the old .exe on
            // Windows can only go once it stopped running).
            let install = tatu_updater::InstallKind::current();
            tatu_updater::cleanup_leftovers(&install);
            // The menu entries that start this very AppImage get the window's
            // class and the app's icon, and the icon itself goes into the
            // user's icon theme (refreshed when an update brings a new one),
            // so the title bar and task bar show Tatu and not an empty icon.
            #[cfg(target_os = "linux")]
            {
                let repaired = tatu_updater::desktop::repair_menu_entries(&install, APP_ICONS);
                for entry in repaired.entries {
                    eprintln!("[desktop] menu entry updated: {}", entry.display());
                }
                for icon in repaired.icons {
                    eprintln!("[desktop] icon installed: {}", icon.display());
                }
            }

            // The window is declared with `"create": false` in tauri.conf.json so
            // it can be built here with a navigation guard attached. Without it a
            // single external link strands the user: the webview navigates away
            // from the app and there is no back button and no address bar, so the
            // only way out is killing the process.
            let config = app
                .config()
                .app
                .windows
                .first()
                .cloned()
                .ok_or("tauri.conf.json declares no window")?;

            let handle = app.handle().clone();
            WebviewWindowBuilder::from_config(app.handle(), &config)?
                .on_navigation(move |url| {
                    if is_app_url(url) {
                        return true;
                    }
                    // Anything pointing outside the app belongs in the user's
                    // browser. Returning false keeps the webview where it is.
                    if let Err(e) = handle.opener().open_url(url.as_str(), None::<&str>) {
                        eprintln!("[opener] failed to open {url}: {e}");
                    }
                    false
                })
                .build()?;

            Ok(())
        })
        .run(tauri::generate_context!());
    // Only reached when Tauri can't start or its event loop fails: there is
    // no window left to show an error in, so say why on the way out instead
    // of a panic's backtrace.
    if let Err(e) = result {
        eprintln!("[tatu] could not run the app: {e}");
        std::process::exit(1);
    }
}

/// Whether `url` is the app's own frontend rather than somewhere on the web.
///
/// Tauri serves the bundled assets over a custom protocol whose exact shape
/// differs per platform (`tauri://localhost`, `http://tauri.localhost` on
/// Windows), and `cargo tauri dev` serves over plain localhost — so the check
/// is on scheme and host, never on a single hardcoded origin.
fn is_app_url(url: &tauri::Url) -> bool {
    match url.scheme() {
        "http" | "https" => matches!(
            url.host_str(),
            Some("localhost" | "tauri.localhost" | "127.0.0.1" | "[::1]")
        ),
        // Internal schemes the webview uses for its own bookkeeping. `about:blank`
        // in particular is what a fresh webview starts on.
        "tauri" | "asset" | "ipc" | "about" | "blob" | "data" => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::is_app_url;

    /// The window's app id (set in main.rs) has to be Tauri's identifier,
    /// which is also the menu entry's file name.
    #[test]
    fn window_app_id_is_the_bundle_identifier() {
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).expect("tauri.conf.json");
        assert_eq!(
            conf["identifier"].as_str(),
            Some(tatu_updater::desktop::APP_ID)
        );
    }

    fn url(s: &str) -> tauri::Url {
        s.parse().expect("test url")
    }

    #[test]
    fn app_origins_are_allowed() {
        for s in [
            "tauri://localhost/index.html",
            "http://tauri.localhost/",
            "https://tauri.localhost/index.html",
            "http://localhost:1420/",
            "http://127.0.0.1:1420/",
            "about:blank",
        ] {
            assert!(is_app_url(&url(s)), "{s} should be treated as the app");
        }
    }

    #[test]
    fn the_web_is_refused() {
        for s in [
            "https://steamcommunity.com/dev/apikey",
            "http://steamcommunity.com/dev/apikey",
            "https://www.gog.com/en/games",
            "https://localhost.evil.com/",
        ] {
            assert!(!is_app_url(&url(s)), "{s} should not navigate in-app");
        }
    }

    /// The A-Z jump list renders `<a href="#g-A">`, which resolves against the
    /// app origin. Refusing it would break in-page navigation.
    #[test]
    fn in_page_anchors_stay() {
        assert!(is_app_url(&url("http://tauri.localhost/#g-A")));
    }
}
