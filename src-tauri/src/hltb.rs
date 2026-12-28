use std::sync::{Mutex, PoisonError};

use regex::Regex;
use serde::{Deserialize, Serialize};
use tatu_net::{agent, explain};

const BASE_URL: &str = "https://howlongtobeat.com";
const USER_AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64; rv:128.0) Gecko/20100101 Firefox/128.0";
/// Auth token TTL: 10 minutes.
const AUTH_TTL_SECS: u64 = 600;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HltbResult {
    pub game_id: u64,
    pub game_name: String,
    /// Main story duration in hours.
    pub main_hours: f64,
    /// Main + extras duration in hours.
    pub extra_hours: f64,
    /// Completionist duration in hours.
    pub completionist_hours: f64,
    /// Review score (0-100).
    pub review_score: u32,
}

struct AuthInfo {
    endpoint: String,
    token: String,
    key: String,
    value: String,
    fetched_at: u64,
}

static AUTH_CACHE: Mutex<Option<AuthInfo>> = Mutex::new(None);

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Discover the current search endpoint by parsing HLTB's JS bundles.
fn discover_endpoint() -> Result<String, String> {
    let html = agent()
        .get(BASE_URL)
        .header("User-Agent", USER_AGENT)
        .call()
        .map_err(|e| explain("HLTB homepage fetch failed", e))?
        .body_mut()
        .read_to_string()
        .map_err(|e| explain("HLTB read error", e))?;

    let script_re = Regex::new(r#"src="(/_next/static/chunks/[^"]+\.js)""#)
        .map_err(|e| format!("HLTB script pattern: {e}"))?;
    let fetch_re = Regex::new(
        r#"fetch\s*\(\s*["']/api/([a-zA-Z0-9_]+)[^"']*["']\s*,\s*\{[^}]*method:\s*["']POST"#,
    )
    .map_err(|e| format!("HLTB fetch pattern: {e}"))?;

    for cap in script_re.captures_iter(&html) {
        let script_path = &cap[1];
        let url = format!("{}{}", BASE_URL, script_path);
        let Ok(resp) = agent().get(&url).header("User-Agent", USER_AGENT).call() else {
            continue;
        };
        let Ok(js) = resp.into_body().read_to_string() else {
            continue;
        };
        if let Some(m) = fetch_re.captures(&js) {
            return Ok(format!("/api/{}", &m[1]));
        }
    }

    Ok("/api/find".to_string())
}

/// Fetch the auth token from the init endpoint.
fn fetch_auth_fresh(endpoint: &str) -> Result<AuthInfo, String> {
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();

    let init_url = format!("{}{}/init?t={}", BASE_URL, endpoint, ts);
    let json: serde_json::Value = agent()
        .get(&init_url)
        .header("User-Agent", USER_AGENT)
        .header("Referer", BASE_URL)
        .call()
        .map_err(|e| explain("HLTB init failed", e))?
        .body_mut()
        .read_json()
        .map_err(|e| explain("HLTB init parse error", e))?;

    let token = json
        .get("token")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .to_string();
    let mut key = String::new();
    let mut value = String::new();
    if let Some(obj) = json.as_object() {
        for (k, v) in obj {
            let lower = k.to_lowercase();
            if lower.contains("key") {
                key = v.as_str().unwrap_or("").to_string();
            } else if lower.contains("val") {
                value = v.as_str().unwrap_or("").to_string();
            }
        }
    }

    Ok(AuthInfo {
        endpoint: endpoint.to_string(),
        token,
        key,
        value,
        fetched_at: now_secs(),
    })
}

/// Get cached auth or fetch a fresh one.
fn get_auth() -> Result<(String, String, String, String, String), String> {
    {
        let cache = AUTH_CACHE.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(ref auth) = *cache
            && now_secs().saturating_sub(auth.fetched_at) < AUTH_TTL_SECS
        {
            return Ok((
                auth.endpoint.clone(),
                auth.token.clone(),
                auth.key.clone(),
                auth.value.clone(),
                format!("{}{}", BASE_URL, auth.endpoint),
            ));
        }
    }

    let endpoint = discover_endpoint()?;
    let auth = fetch_auth_fresh(&endpoint)?;
    let result = (
        auth.endpoint.clone(),
        auth.token.clone(),
        auth.key.clone(),
        auth.value.clone(),
        format!("{}{}", BASE_URL, auth.endpoint),
    );

    let mut cache = AUTH_CACHE.lock().unwrap_or_else(PoisonError::into_inner);
    *cache = Some(auth);

    Ok(result)
}

/// A store title the way HowLongToBeat writes it: without "™" and the like,
/// which it doesn't have and would match nothing.
fn plain_title(name: &str) -> String {
    name.replace(['™', '®', '©'], " ")
}

/// Search HowLongToBeat for a game by name.
pub fn search(game_name: &str) -> Result<Vec<HltbResult>, String> {
    let (_endpoint, token, key, value, search_url) = get_auth()?;
    let title = plain_title(game_name);
    let terms: Vec<&str> = title.split_whitespace().collect();

    let mut payload = serde_json::json!({
        "searchType": "games",
        "searchTerms": terms,
        "searchPage": 1,
        "size": 5,
        "searchOptions": {
            "games": {
                "userId": 0,
                "platform": "",
                "sortCategory": "popular",
                "rangeCategory": "main",
                "rangeTime": { "min": 0, "max": 0 },
                "gameplay": { "perspective": "", "flow": "", "genre": "", "difficulty": "" },
                "rangeYear": { "min": "", "max": "" },
                "modifier": ""
            },
            "users": { "sortCategory": "postcount" },
            "lists": { "sortCategory": "follows" },
            "filter": "",
            "sort": 0,
            "randomizer": 0
        },
        "useCache": true
    });

    if !key.is_empty()
        && let Some(fields) = payload.as_object_mut()
    {
        fields.insert(key.clone(), serde_json::Value::String(value.clone()));
    }

    let resp: serde_json::Value = agent()
        .post(&search_url)
        .header("Content-Type", "application/json")
        .header("User-Agent", USER_AGENT)
        .header("Referer", BASE_URL)
        .header("Origin", BASE_URL)
        .header("x-auth-token", &token)
        .header("x-hp-key", &key)
        .header("x-hp-val", &value)
        .send_json(&payload)
        .map_err(|e| explain("HLTB search failed", e))?
        .body_mut()
        .read_json()
        .map_err(|e| explain("HLTB search parse error", e))?;

    let data = resp
        .get("data")
        .and_then(serde_json::Value::as_array)
        .ok_or("No data in HLTB response")?;

    let results: Vec<HltbResult> = data
        .iter()
        .filter_map(|g| {
            let game_id = g.get("game_id").and_then(serde_json::Value::as_u64)?;
            let game_name = g
                .get("game_name")
                .and_then(serde_json::Value::as_str)?
                .to_string();
            let to_hours = |v: &serde_json::Value| {
                let secs = v.as_f64().unwrap_or(0.0);
                (secs / 3600.0 * 10.0).round() / 10.0
            };
            Some(HltbResult {
                game_id,
                game_name,
                main_hours: to_hours(&g["comp_main"]),
                extra_hours: to_hours(&g["comp_plus"]),
                completionist_hours: to_hours(&g["comp_100"]),
                review_score: g
                    .get("review_score")
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or(0) as u32,
            })
        })
        .collect();

    Ok(results)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_title_drops_trademark_signs() {
        let title = plain_title("NieR:Automata™");
        assert_eq!(
            title.split_whitespace().collect::<Vec<_>>(),
            ["NieR:Automata"]
        );
    }
}
