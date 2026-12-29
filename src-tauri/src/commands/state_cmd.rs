use std::collections::HashSet;

use tauri::State;

use super::window_cmd::DetailSource;
use crate::SharedState;
use crate::state::AppState;

#[tauri::command]
pub fn get_state(state: State<'_, SharedState>) -> Result<serde_json::Value, String> {
    let s = state.lock().map_err(|e| e.to_string())?;
    // Build achievement progress summary from cache.
    let ach_progress: std::collections::HashMap<u64, (usize, usize)> = s
        .achievement_cache
        .iter()
        .map(|(&app_id, cached)| {
            let unlocked = cached.achievements.iter().filter(|a| a.achieved).count();
            let total = cached.achievements.len();
            (app_id, (unlocked, total))
        })
        .collect();

    Ok(serde_json::json!({
        "games": s.games,
        "completed": s.completed,
        "completed_nonsteam": s.completed_nonsteam,
        "last_sync": s.last_sync,
        "non_steam": s.non_steam,
        "steam_api_key": s.steam_api_key,
        "steam_id": s.steam_id,
        "steamgriddb_api_key": s.steamgriddb_api_key,
        "pcgw_username": s.pcgw_username,
        "pcgw_bot_password": s.pcgw_bot_password,
        "ach_progress": ach_progress,
        "hltb_cache": s.hltb_cache,
        "drm_cache": s.drm_cache,
        "egs_drm_cache": s.egs_drm_cache,
        "size_cache": s.size_cache,
        "gog_connected": s.gog_tokens.is_some(),
        "gog_library": s.gog_library,
        "completed_gog": s.completed_gog,
        "egs_connected": s.egs_tokens.is_some(),
        "egs_library": s.egs_library,
        "completed_egs": s.completed_egs,
    }))
}

/// Everything the detail window (#187, its own OS window/process) actually
/// needs to open on one game — not the whole library. It used to call
/// `get_state` just like the main window, which meant serializing and
/// shipping every game plus the full DRM/HLTB/achievement/size caches
/// (2.8MB+ for a 540-game library, live-measured) over IPC just to render
/// one game's header before its own panels start their own targeted
/// fetches. That's the entire reason opening a game felt like a hang: a
/// blank window for however long that transfer took, with no spinner.
#[tauri::command]
pub fn get_game_context(
    app_id: u64,
    state: State<'_, SharedState>,
) -> Result<serde_json::Value, String> {
    let s = state.lock().map_err(|e| e.to_string())?;
    let game = s.games.iter().find(|g| g.id == app_id);
    let non_steam_game = s.non_steam.iter().find(|g| g.id == app_id);
    let drm_info = s.drm_cache.get(&app_id);

    Ok(serde_json::json!({
        "game": game,
        "non_steam_game": non_steam_game,
        "drm_info": drm_info,
    }))
}

#[tauri::command]
pub fn save_settings(
    steam_api_key: String,
    steam_id: String,
    steamgriddb_api_key: String,
    pcgw_username: String,
    pcgw_bot_password: String,
    state: State<'_, SharedState>,
) -> Result<(), String> {
    let mut s = state.lock().map_err(|e| e.to_string())?;
    s.steam_api_key = steam_api_key;
    s.steam_id = steam_id;
    s.steamgriddb_api_key = steamgriddb_api_key;
    s.pcgw_username = pcgw_username;
    s.pcgw_bot_password = pcgw_bot_password;
    s.save();
    Ok(())
}

/// The four stores' ids share no namespace, so each keeps its own set.
fn completed_set(s: &mut AppState, source: DetailSource) -> &mut HashSet<u64> {
    match source {
        DetailSource::Steam => &mut s.completed,
        DetailSource::NonSteam => &mut s.completed_nonsteam,
        DetailSource::Gog => &mut s.completed_gog,
        DetailSource::Egs => &mut s.completed_egs,
    }
}

#[tauri::command]
pub fn is_completed(
    app_id: u64,
    source: DetailSource,
    state: State<'_, SharedState>,
) -> Result<bool, String> {
    let mut s = state.lock().map_err(|e| e.to_string())?;
    Ok(completed_set(&mut s, source).contains(&app_id))
}

/// Marks one game, never the whole list: the library and the detail window
/// can both do it, and neither may overwrite what the other just saved.
#[tauri::command]
pub fn set_completed(
    app_id: u64,
    source: DetailSource,
    completed: bool,
    state: State<'_, SharedState>,
) -> Result<(), String> {
    let mut s = state.lock().map_err(|e| e.to_string())?;
    let set = completed_set(&mut s, source);
    let changed = if completed {
        set.insert(app_id)
    } else {
        set.remove(&app_id)
    };
    if changed {
        s.save();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completed_sets_do_not_mix_stores() {
        let mut s = AppState::default();
        for source in [
            DetailSource::Steam,
            DetailSource::NonSteam,
            DetailSource::Gog,
            DetailSource::Egs,
        ] {
            assert!(completed_set(&mut s, source).insert(7));
        }
        completed_set(&mut s, DetailSource::Gog).remove(&7);
        assert!(s.completed.contains(&7));
        assert!(s.completed_nonsteam.contains(&7));
        assert!(s.completed_gog.is_empty());
        assert!(s.completed_egs.contains(&7));
    }
}
