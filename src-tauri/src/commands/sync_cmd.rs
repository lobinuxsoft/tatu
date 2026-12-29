use tauri::{Emitter, Manager, State};

use crate::SharedState;
use crate::lookups::Lookups;
use crate::shortcuts::{self, NonSteamGame};
use crate::steam::{self, Game};

#[tauri::command]
pub async fn sync_steam(app: tauri::AppHandle) -> Result<Vec<Game>, String> {
    // Runs off the main thread: a sync command blocks every window.
    let handle = app;
    tauri::async_runtime::spawn_blocking(move || -> Result<Vec<Game>, String> {
        let state: tauri::State<'_, SharedState> = handle.state();
        let s = state.lock().map_err(|e| e.to_string())?;
        let key = s.steam_api_key.clone();
        let id = s.steam_id.clone();
        drop(s);

        let mut games = steam::fetch_games(&key, &id)?;
        let mut s = state.lock().map_err(|e| e.to_string())?;
        // GetOwnedGames carries no store details. Keep the ones already
        // fetched (genres, achievements, description...) so a sync doesn't
        // send every game back through "Cargar Detalles".
        let known: std::collections::HashMap<u64, &Game> =
            s.games.iter().map(|g| (g.id, g)).collect();
        for game in &mut games {
            if let Some(old) = known.get(&game.id) {
                steam::carry_details(game, old);
            }
        }
        s.games = games.clone();
        s.last_sync = Some(now_epoch());
        s.save();
        Ok(games)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn sync_nonsteam(app: tauri::AppHandle) -> Result<Vec<NonSteamGame>, String> {
    // Runs off the main thread: a sync command blocks every window.
    let handle = app;
    tauri::async_runtime::spawn_blocking(move || -> Result<Vec<NonSteamGame>, String> {
        let state: tauri::State<'_, SharedState> = handle.state();
        // Parse shortcuts.vdf without holding the state lock.
        let steam_id = state.lock().map_err(|e| e.to_string())?.steam_id.clone();
        let mut games = shortcuts::parse_shortcuts(&steam_id)?;
        let mut s = state.lock().map_err(|e| e.to_string())?;
        // `steam_app_id`/`install_root_override`/`meta` (#328/#236/#186) have no home in
        // `shortcuts.vdf` — a fresh parse would otherwise wipe out whatever the
        // user already corrected in the detail window. Carried over by
        // shortcut id, the one thing both the old and the freshly-read entry
        // agree on.
        for game in &mut games {
            if let Some(existing) = s.non_steam.iter().find(|g| g.id == game.id) {
                game.steam_app_id = existing.steam_app_id;
                game.install_root_override = existing.install_root_override.clone();
                game.meta = existing.meta.clone();
            }
        }
        s.non_steam = games.clone();
        s.save();
        Ok(games)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn fetch_details(app: tauri::AppHandle, state: State<'_, SharedState>) -> Result<(), String> {
    let s = state.lock().map_err(|e| e.to_string())?;
    let mut games = s.games.clone();
    drop(s);

    let cancel = app.state::<Lookups>().begin();
    let app_clone = app.clone();
    std::thread::spawn(move || {
        steam::fetch_details_for(&mut games, &cancel, |current, total| {
            let _ = app_clone.emit(
                "detail_progress",
                serde_json::json!({ "current": current, "total": total }),
            );
        });

        let state: tauri::State<'_, SharedState> = app_clone.state();
        if let Ok(mut s) = state.lock() {
            // Copy only the details back: `games` is a snapshot from before
            // the run, and a sync in the meantime may have added or removed
            // games.
            let fetched: std::collections::HashMap<u64, Game> =
                games.into_iter().map(|g| (g.id, g)).collect();
            for game in &mut s.games {
                if let Some(new) = fetched.get(&game.id) {
                    steam::carry_details(game, new);
                }
            }
            s.save();
            let _ = app_clone.emit("details_done", serde_json::json!({ "games": &s.games }));
        }
    });

    Ok(())
}

fn now_epoch() -> String {
    let dur = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    format!("{}", dur.as_secs())
}
