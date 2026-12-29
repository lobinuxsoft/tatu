use std::time::Duration;

use tauri::{Emitter, Manager, State};

use crate::SharedState;
use crate::drm;
use crate::lookups::Lookups;

/// DRM info cache TTL: 30 days. DRM rarely changes after release.
const DRM_CACHE_TTL_SECS: u64 = 60 * 60 * 24 * 30;

/// Throttle between PCGamingWiki / Steam Store requests during bulk DRM sync.
const DRM_BULK_DELAY: Duration = Duration::from_secs(1);

/// A cached DrmInfo is considered stale if its TTL expired, if it is a
/// pre-feature record that predates the preservability classifier (detected
/// by the hint being empty while status was successfully classified), or if
/// it was classified as Unknown from Steam Store data alone (`source ==
/// "steam"`, meaning PCGamingWiki contributed nothing) — the common shape
/// every entry took while PCGW's August 2026 migration blocked anonymous
/// `cargoquery` outright (see `login_pcgw`). Worth a retry now that auth
/// exists, regardless of how "fresh" the cache thinks that non-answer is.
fn drm_cache_is_stale(cached: &drm::DrmInfo, now: u64) -> bool {
    if now.saturating_sub(cached.fetched_at) >= DRM_CACHE_TTL_SECS {
        return true;
    }
    if cached.preservability_hint.is_empty() && !matches!(cached.status, drm::DrmStatus::Unknown) {
        return true;
    }
    if matches!(cached.status, drm::DrmStatus::Unknown) && cached.source == "steam" {
        return true;
    }
    false
}

/// EGS cache entries get one extra reason to be stale: `Unknown` with
/// source `"none"` is a "no PCGW page" answer from before title variants
/// existed (it's now recorded with its own source label), so it deserves one
/// more try with the variants rather than waiting out the 30-day TTL.
fn egs_drm_cache_is_stale(cached: &drm::DrmInfo, now: u64) -> bool {
    drm_cache_is_stale(cached, now)
        || (matches!(cached.status, drm::DrmStatus::Unknown) && cached.source == "none")
}

#[tauri::command]
pub fn fetch_all_drm(app: tauri::AppHandle, state: State<'_, SharedState>) -> Result<(), String> {
    let s = state.lock().map_err(|e| e.to_string())?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let pending: Vec<u64> = s
        .games
        .iter()
        .filter(|g| {
            s.drm_cache
                .get(&g.id)
                .map(|cached| drm_cache_is_stale(cached, now))
                .unwrap_or(true)
        })
        .map(|g| g.id)
        .collect();
    let (pcgw_username, pcgw_bot_password) = (s.pcgw_username.clone(), s.pcgw_bot_password.clone());
    drop(s);

    let cancel = app.state::<Lookups>().begin();
    let app_clone = app.clone();
    std::thread::spawn(move || {
        // Logged in once for the whole bulk run — see `login_pcgw`'s own doc
        // comment for why per-game login would waste PCGW's rate-limit budget.
        // Done here, off the state lock and the main thread: a slow PCGW
        // used to hold every other command (and the UI) until it answered.
        let pcgw_agent = tatu_net::run(&cancel, move || {
            drm::login_pcgw(&pcgw_username, &pcgw_bot_password)
        })
        .ok()
        .flatten();
        let total = pending.len();
        for (i, app_id) in pending.into_iter().enumerate() {
            let agent = pcgw_agent.clone();
            // `Err` here is the user's Cancel, and leaves the request behind.
            let Ok(fetched) =
                tatu_net::run(&cancel, move || drm::fetch_drm_info(app_id, agent.as_ref()))
            else {
                break;
            };
            let info = match fetched {
                Ok(v) => v,
                Err(_) => {
                    let _ = app_clone.emit(
                        "drm_progress",
                        serde_json::json!({ "current": i + 1, "total": total }),
                    );
                    if cancel.sleep(DRM_BULK_DELAY).is_err() {
                        break;
                    }
                    continue;
                }
            };
            let state: tauri::State<'_, SharedState> = app_clone.state();
            if let Ok(mut s) = state.lock() {
                s.drm_cache.insert(app_id, info.clone());
                s.save();
            }
            let _ = app_clone.emit(
                "drm_progress",
                serde_json::json!({ "current": i + 1, "total": total, "app_id": app_id, "info": info }),
            );
            if cancel.sleep(DRM_BULK_DELAY).is_err() {
                break;
            }
        }
        let _ = app_clone.emit("drm_done", serde_json::json!({ "total": total }));
    });

    Ok(())
}

#[tauri::command]
pub async fn get_game_drm(
    app_id: u64,
    state: State<'_, SharedState>,
) -> Result<drm::DrmInfo, String> {
    let (pcgw_username, pcgw_bot_password) = {
        let s = state.lock().map_err(|e| e.to_string())?;
        if let Some(cached) = s.drm_cache.get(&app_id) {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            if !drm_cache_is_stale(cached, now) {
                return Ok(cached.clone());
            }
        }
        (s.pcgw_username.clone(), s.pcgw_bot_password.clone())
    };

    let info = tokio::task::spawn_blocking(move || {
        let pcgw_agent = drm::login_pcgw(&pcgw_username, &pcgw_bot_password);
        drm::fetch_drm_info(app_id, pcgw_agent.as_ref())
    })
    .await
    .map_err(|e| e.to_string())??;

    let mut s = state.lock().map_err(|e| e.to_string())?;
    s.drm_cache.insert(app_id, info.clone());
    s.save();
    Ok(info)
}

/// Same shape as `fetch_all_drm`, but for the EGS tab (#345) — queries
/// PCGamingWiki by title (`drm::fetch_epic_drm_info`) instead of by Steam
/// AppID, since EGS games have none, and writes into `egs_drm_cache`.
#[tauri::command]
pub fn fetch_all_egs_drm(
    app: tauri::AppHandle,
    state: State<'_, SharedState>,
) -> Result<(), String> {
    let s = state.lock().map_err(|e| e.to_string())?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let pending: Vec<(u64, String)> = s
        .egs_library
        .iter()
        .filter(|g| {
            s.egs_drm_cache
                .get(&g.id)
                .map(|cached| egs_drm_cache_is_stale(cached, now))
                .unwrap_or(true)
        })
        .map(|g| (g.id, g.title.clone()))
        .collect();
    let (pcgw_username, pcgw_bot_password) = (s.pcgw_username.clone(), s.pcgw_bot_password.clone());
    drop(s);

    let cancel = app.state::<Lookups>().begin();
    let app_clone = app.clone();
    std::thread::spawn(move || {
        // Off the state lock and the main thread, as in `fetch_all_drm`.
        let total = pending.len();
        let Ok(pcgw_session) = tatu_net::run(&cancel, move || {
            drm::pcgw_session(&pcgw_username, &pcgw_bot_password)
        }) else {
            let _ = app_clone.emit("egs_drm_done", serde_json::json!({ "total": 0 }));
            return;
        };
        for (i, (app_id, title)) in pending.into_iter().enumerate() {
            let session = pcgw_session.clone();
            let Ok(fetched) = tatu_net::run(&cancel, move || {
                session.and_then(|agent| drm::fetch_epic_drm_info(&title, &agent))
            }) else {
                break;
            };
            // Nothing learned about the game when PCGW couldn't be asked,
            // so nothing is cached; the game is simply retried next run.
            let info = match fetched {
                Ok(v) => v,
                Err(_) => {
                    let _ = app_clone.emit(
                        "egs_drm_progress",
                        serde_json::json!({ "current": i + 1, "total": total }),
                    );
                    if cancel.sleep(DRM_BULK_DELAY).is_err() {
                        break;
                    }
                    continue;
                }
            };
            let state: tauri::State<'_, SharedState> = app_clone.state();
            if let Ok(mut s) = state.lock() {
                s.egs_drm_cache.insert(app_id, info.clone());
                s.save();
            }
            let _ = app_clone.emit(
                "egs_drm_progress",
                serde_json::json!({ "current": i + 1, "total": total, "app_id": app_id, "info": info }),
            );
            if cancel.sleep(DRM_BULK_DELAY).is_err() {
                break;
            }
        }
        let _ = app_clone.emit("egs_drm_done", serde_json::json!({ "total": total }));
    });

    Ok(())
}

#[tauri::command]
pub async fn get_egs_game_drm(
    app_id: u64,
    title: String,
    state: State<'_, SharedState>,
) -> Result<drm::DrmInfo, String> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let (pcgw_username, pcgw_bot_password) = {
        let s = state.lock().map_err(|e| e.to_string())?;
        if let Some(cached) = s.egs_drm_cache.get(&app_id)
            && !egs_drm_cache_is_stale(cached, now)
        {
            return Ok(cached.clone());
        }
        (s.pcgw_username.clone(), s.pcgw_bot_password.clone())
    };

    let fetched = tokio::task::spawn_blocking(move || {
        drm::pcgw_session(&pcgw_username, &pcgw_bot_password)
            .and_then(|agent| drm::fetch_epic_drm_info(&title, &agent))
    })
    .await
    .map_err(|e| e.to_string())?;

    // When PCGW couldn't be asked (no credentials, failed login, failed
    // request), say why instead of failing, and don't cache it: it isn't
    // a fact about the game, and the next open should try again.
    let info = match fetched {
        Ok(info) => info,
        Err(reason) => return Ok(drm::epic_drm_unavailable(reason, now)),
    };

    let mut s = state.lock().map_err(|e| e.to_string())?;
    s.egs_drm_cache.insert(app_id, info.clone());
    s.save();
    Ok(info)
}
