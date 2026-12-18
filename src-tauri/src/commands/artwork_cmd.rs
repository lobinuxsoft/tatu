// Manual SteamGridDB art override (#328) — one shared map on `AppState`
// (`state.artwork`, keyed by id), so the SAME picker tab works for Steam,
// GOG, and Non-Steam entries alike (id namespaces don't formally collide,
// see `CartridgeApp::source`'s own doc comment for the same reasoning).

use tauri::{AppHandle, State};
use tauri_plugin_dialog::DialogExt;

use crate::SharedState;
use crate::cartridge;
use crate::shortcuts::ArtworkSelection;

#[tauri::command]
pub fn get_artwork(
    state: State<'_, SharedState>,
    id: u64,
) -> Result<Option<ArtworkSelection>, String> {
    let s = state.lock().map_err(|e| e.to_string())?;
    Ok(s.artwork.get(&id).cloned())
}

/// Consumed later by #236's cartridge copy to cache the chosen files, same
/// "Tatu prepares, launcher consumes" split every other cartridge asset
/// already follows. An empty selection removes the entry entirely rather
/// than storing a useless all-blank one.
///
/// A slot holding a local image (#373) is copied into Tatu's own
/// `custom-art/<id>/` first and the slot rewritten to that copy — the
/// returned selection is what actually got stored, so the picker shows the
/// same paths a reopen would.
///
/// Async so copying a large picture never blocks the UI thread a sync
/// command runs on.
#[tauri::command]
pub async fn set_artwork(
    state: State<'_, SharedState>,
    id: u64,
    artwork: ArtworkSelection,
) -> Result<ArtworkSelection, String> {
    let artwork = tokio::task::spawn_blocking(move || {
        let mut artwork = artwork;
        cartridge::store_custom_art(&cartridge::custom_art_root(), id, &mut artwork)
            .map(|()| artwork)
    })
    .await
    .map_err(|e| format!("Task error: {e}"))??;
    let mut s = state.lock().map_err(|e| e.to_string())?;
    if artwork.is_empty() {
        s.artwork.remove(&id);
    } else {
        s.artwork.insert(id, artwork.clone());
    }
    s.save();
    Ok(artwork)
}

/// Native file picker for own art (#373): a PNG/JPG/WEBP from the user's
/// disk, for a game SteamGridDB has nothing for. Async for the same reason
/// as `pick_non_steam_folder` — the blocking dialog must only block this
/// command's own task.
#[tauri::command]
pub async fn pick_artwork_image(app: AppHandle) -> Option<String> {
    app.dialog()
        .file()
        // GTK's filter is case-sensitive: without the upper-case variants a
        // camera's `IMG_0001.JPG` wouldn't even show up in the dialog.
        .add_filter(
            "Imagen",
            &["png", "jpg", "jpeg", "webp", "PNG", "JPG", "JPEG", "WEBP"],
        )
        .blocking_pick_file()?
        .into_path()
        .ok()
        .map(|p| p.to_string_lossy().into_owned())
}

/// Preview of a local pick for the picker's selected row — the webview
/// can't load a file from disk by path, so it gets a `data:` URL.
#[tauri::command]
pub async fn artwork_local_preview(path: String) -> Result<String, String> {
    tokio::task::spawn_blocking(move || cartridge::preview_data_url(std::path::Path::new(&path)))
        .await
        .map_err(|e| format!("Task error: {e}"))?
}

fn api_key(state: &State<'_, SharedState>) -> Result<String, String> {
    let s = state.lock().map_err(|e| e.to_string())?;
    Ok(s.steamgriddb_api_key.clone())
}

#[tauri::command]
pub async fn steamgriddb_search(
    state: State<'_, SharedState>,
    term: String,
) -> Result<Vec<cartridge::ArtSearchResult>, String> {
    cartridge::search_games(api_key(&state)?, term).await
}

#[tauri::command]
pub async fn steamgriddb_grids(
    state: State<'_, SharedState>,
    game_id: i32,
    page: i32,
    filters: cartridge::ArtFilters,
) -> Result<Vec<cartridge::ArtImage>, String> {
    cartridge::fetch_grids(api_key(&state)?, game_id, page, filters).await
}

#[tauri::command]
pub async fn steamgriddb_heroes(
    state: State<'_, SharedState>,
    game_id: i32,
    page: i32,
    filters: cartridge::ArtFilters,
) -> Result<Vec<cartridge::ArtImage>, String> {
    cartridge::fetch_heroes(api_key(&state)?, game_id, page, filters).await
}

#[tauri::command]
pub async fn steamgriddb_logos(
    state: State<'_, SharedState>,
    game_id: i32,
    page: i32,
    filters: cartridge::ArtFilters,
) -> Result<Vec<cartridge::ArtImage>, String> {
    cartridge::fetch_logos(api_key(&state)?, game_id, page, filters).await
}

#[tauri::command]
pub async fn steamgriddb_icons(
    state: State<'_, SharedState>,
    game_id: i32,
    page: i32,
    filters: cartridge::ArtFilters,
) -> Result<Vec<cartridge::ArtImage>, String> {
    cartridge::fetch_icons(api_key(&state)?, game_id, page, filters).await
}
