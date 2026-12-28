use crate::steam;

#[tauri::command]
pub fn detect_steam_id() -> Option<String> {
    steam::detect_steam_id()
}

/// Absolute path of `state.json`, so the UI can show where the user's data
/// (including their API key) is kept without guessing the platform.
#[tauri::command]
pub fn state_path() -> String {
    crate::state::AppState::display_path()
}
