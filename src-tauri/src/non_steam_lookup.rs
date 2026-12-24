//! "Buscar datos" for a non-Steam shortcut (#186): description and genres
//! from Steam's public store API, durations from HowLongToBeat.
//!
//! Nothing here writes to state. The result only pre-fills the detail
//! window's form; the user checks it and saves it themselves, because a
//! wrong match would otherwise put another game's data in their library
//! without them noticing.
//!
//! Matching a free-text shortcut name is the hard part, so the Steam side
//! only accepts an exact normalized-title match (same rule the Epic ficha's
//! Steam fallback uses) unless the user already set a `steam_app_id`.
//! PCGamingWiki is not used: it answers every request with a Cloudflare
//! challenge (#345).

use serde::Serialize;

use crate::gog_account::{normalize_title, strip_html_tags};
use crate::hltb::{self, HltbResult};

const USER_AGENT: &str = "Tatu (https://github.com/lobinuxsoft/tatu)";

/// What the lookup found, for the form to show. Every field can be empty:
/// a miss on one source never hides what the other one found.
#[derive(Debug, Clone, Serialize, Default, PartialEq)]
pub struct NonSteamLookup {
    /// The Steam app the data came from — the one the user already set, or
    /// the exact-name match the search found.
    pub steam_app_id: Option<u64>,
    /// Steam's own name for that app, so the user can tell whether it is
    /// the right game.
    pub steam_name: Option<String>,
    pub description: String,
    pub genres: Vec<String>,
    pub hltb: Option<HltbResult>,
    /// Why a source came back empty, in the user's language, when it did.
    pub notes: Vec<String>,
}

fn agent() -> ureq::Agent {
    ureq::Agent::new_with_config(
        ureq::config::Config::builder()
            .timeout_connect(Some(crate::http::IDLE))
            .timeout_per_read(Some(crate::http::IDLE))
            .build(),
    )
}

fn fetch_json(agent: &ureq::Agent, url: &str) -> Result<serde_json::Value, String> {
    agent
        .get(url)
        .header("User-Agent", USER_AGENT)
        .call()
        .map_err(|e| e.to_string())?
        .body_mut()
        .read_json::<serde_json::Value>()
        .map_err(|e| e.to_string())
}

/// Runs both lookups. Blocking: call it from `spawn_blocking`.
pub fn lookup(name: &str, steam_app_id: Option<u64>) -> NonSteamLookup {
    let agent = agent();
    let mut out = NonSteamLookup::default();

    let app_id = match steam_app_id {
        Some(id) => Some(id),
        None => match fetch_json(
            &agent,
            &format!(
                "https://store.steampowered.com/api/storesearch/?term={}&cc=us&l=english",
                urlencoding::encode(name)
            ),
        ) {
            Ok(search) => {
                let found = exact_store_match(&search, name);
                if found.is_none() {
                    out.notes
                        .push("Steam no tiene un juego con ese nombre exacto.".to_string());
                }
                found
            }
            Err(e) => {
                out.notes.push(format!("No pude buscar en Steam: {e}"));
                None
            }
        },
    };

    if let Some(app_id) = app_id {
        match fetch_json(
            &agent,
            &format!("https://store.steampowered.com/api/appdetails?appids={app_id}&l=english"),
        ) {
            Ok(details) => match parse_app_details(&details, app_id) {
                Some(found) => {
                    out.steam_app_id = Some(app_id);
                    out.steam_name = found.name;
                    out.description = found.description;
                    out.genres = found.genres;
                }
                None => out
                    .notes
                    .push(format!("Steam no devolvió datos para el AppID {app_id}.")),
            },
            Err(e) => out
                .notes
                .push(format!("No pude leer la ficha de Steam: {e}")),
        }
    }

    // Steam's own spelling is usually what HowLongToBeat lists too, so it
    // goes first; the shortcut's name is the fallback.
    let hltb_name = out.steam_name.clone().unwrap_or_else(|| name.to_string());
    match hltb::search(&hltb_name) {
        Ok(results) => {
            out.hltb = best_hltb_match(results, &hltb_name);
            if out.hltb.is_none() {
                out.notes
                    .push("HowLongToBeat no encontró ese juego.".to_string());
            }
        }
        Err(e) => out
            .notes
            .push(format!("No pude consultar HowLongToBeat: {e}")),
    }

    out
}

/// The `storesearch` item whose name matches `title` once both are
/// normalized — never just the first result, which for a short or common
/// name is often a different game.
fn exact_store_match(search: &serde_json::Value, title: &str) -> Option<u64> {
    let target = normalize_title(title);
    if target.is_empty() {
        return None;
    }
    search
        .get("items")?
        .as_array()?
        .iter()
        .find(|item| {
            item.get("name")
                .and_then(|v| v.as_str())
                .is_some_and(|name| normalize_title(name) == target)
        })?
        .get("id")?
        .as_u64()
}

#[derive(Debug, PartialEq)]
struct AppDetails {
    name: Option<String>,
    description: String,
    genres: Vec<String>,
}

/// Name, plain-text short description and genre names out of an
/// `appdetails` answer; `None` when Steam says there is nothing there.
fn parse_app_details(body: &serde_json::Value, app_id: u64) -> Option<AppDetails> {
    let entry = body.get(app_id.to_string())?;
    if entry.get("success").and_then(|v| v.as_bool()) != Some(true) {
        return None;
    }
    let data = entry.get("data")?;
    let name = data
        .get("name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(str::to_string);
    let description = data
        .get("short_description")
        .and_then(|v| v.as_str())
        .map(strip_html_tags)
        .unwrap_or_default();
    let genres = data
        .get("genres")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|g| g.get("description")?.as_str())
                .map(str::trim)
                .filter(|g| !g.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    Some(AppDetails {
        name,
        description,
        genres,
    })
}

/// An exact normalized-name match if HowLongToBeat has one, otherwise its
/// first (most popular) result, the same pick the Steam tab makes. The user
/// sees the matched name before saving.
fn best_hltb_match(results: Vec<HltbResult>, title: &str) -> Option<HltbResult> {
    let target = normalize_title(title);
    let exact = results
        .iter()
        .position(|r| !target.is_empty() && normalize_title(&r.game_name) == target);
    results.into_iter().nth(exact.unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn hltb(name: &str) -> HltbResult {
        HltbResult {
            game_id: 1,
            game_name: name.to_string(),
            main_hours: 10.0,
            extra_hours: 15.0,
            completionist_hours: 30.0,
            review_score: 80,
        }
    }

    #[test]
    fn store_match_is_exact_not_first() {
        let search = json!({"items": [
            {"id": 10, "name": "Hades II"},
            {"id": 20, "name": "Hades"},
        ]});
        assert_eq!(exact_store_match(&search, "HADES"), Some(20));
        assert_eq!(exact_store_match(&search, "Hade"), None);
        assert_eq!(exact_store_match(&search, "!!!"), None);
        assert_eq!(exact_store_match(&json!({}), "Hades"), None);
    }

    #[test]
    fn app_details_strips_html_and_reads_genres() {
        let body = json!({"42": {"success": true, "data": {
            "name": " ABZÛ ",
            "short_description": "Dive <b>deep</b> &amp; swim",
            "genres": [{"id": "1", "description": "Adventure"}, {"id": "2", "description": " "}, {"id": "3"}]
        }}});
        assert_eq!(
            parse_app_details(&body, 42),
            Some(AppDetails {
                name: Some("ABZÛ".to_string()),
                description: "Dive deep & swim".to_string(),
                genres: vec!["Adventure".to_string()],
            })
        );
    }

    #[test]
    fn app_details_none_when_steam_has_nothing() {
        assert_eq!(
            parse_app_details(&json!({"42": {"success": false}}), 42),
            None
        );
        assert_eq!(
            parse_app_details(&json!({"7": {"success": true, "data": {}}}), 42),
            None
        );
        assert_eq!(parse_app_details(&json!([]), 42), None);
    }

    #[test]
    fn hltb_prefers_exact_name_then_first() {
        let picked = best_hltb_match(vec![hltb("Celeste 64"), hltb("Celeste")], "celeste");
        assert_eq!(picked.map(|r| r.game_name), Some("Celeste".to_string()));
        let picked = best_hltb_match(vec![hltb("Celeste 64"), hltb("Celeste Classic")], "Celeste");
        assert_eq!(picked.map(|r| r.game_name), Some("Celeste 64".to_string()));
        assert_eq!(best_hltb_match(vec![], "Celeste"), None);
    }
}
