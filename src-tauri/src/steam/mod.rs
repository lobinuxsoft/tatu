mod collections;
mod games;
mod install;

// Cross-platform: cartridge Goldberg injection (#206/#207) needs to pick a
// game's main .exe on whichever OS Tatu itself is running on.
pub(crate) mod exe_pick;

// Edits a game's Steam launch options — WINEDLLOVERRIDES for OptiScaler,
// GE-Proton's upgrade switches for the PC tab. No meaning on native Windows.
#[cfg(unix)]
mod launch_options;

pub use collections::{
    SteamCollection, find_steam_collection_by_name, get_steam_favorites, list_steam_collections,
};
pub(crate) use exe_pick::pick_main_exe_in;
pub use games::{Game, carry_details, fetch_details_for, fetch_games, fetch_single_detail};
pub use install::detect_steam_id;
pub(crate) use install::{find_install_path, library_paths, steam_install_dir};
#[cfg(unix)]
pub(crate) use launch_options::{
    AddOverride, LaunchOptError, add_override, compat_tool, current_account, force_proton_compat,
    get_env, override_mode, read_app_launch_options, remove_override, set_env,
    stop_steam_for_config_edit, update_app_launch_options,
};
