use serde::{Deserialize, Serialize};
use tatu_net::{agent, explain};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Game {
    pub id: u64,
    pub name: String,
    pub hours: f64,
    pub icon: String,
    /// Category: "" = game, "tool", "mp", "demo".
    pub tag: String,
    /// Genre tags from Steam store (e.g. "Action", "RPG").
    #[serde(default)]
    pub genres: Vec<String>,
    /// Total number of achievements, 0 if none.
    #[serde(default)]
    pub achievements: u32,
    /// Whether the game has Steam trading cards.
    #[serde(default)]
    pub has_cards: bool,
    /// Header image URL from Steam store.
    #[serde(default)]
    pub header_img: String,
    /// Metacritic score if available.
    #[serde(default)]
    pub metacritic: Option<u32>,
    /// Developer names.
    #[serde(default)]
    pub developers: Vec<String>,
    /// Publisher names.
    #[serde(default)]
    pub publishers: Vec<String>,
    /// Short description from Steam store.
    #[serde(default)]
    pub short_description: String,
}

/// Copies the store details (everything GetOwnedGames doesn't send) from
/// `from` onto `to`, when `from` has them. Name, hours and icon stay `to`'s.
pub fn carry_details(to: &mut Game, from: &Game) {
    if from.genres.is_empty() && from.header_img.is_empty() {
        return;
    }
    to.genres = from.genres.clone();
    to.achievements = from.achievements;
    to.has_cards = from.has_cards;
    to.header_img = from.header_img.clone();
    to.metacritic = from.metacritic;
    to.developers = from.developers.clone();
    to.publishers = from.publishers.clone();
    to.short_description = from.short_description.clone();
    if to.tag.is_empty() {
        to.tag = from.tag.clone();
    }
}

pub fn fetch_games(api_key: &str, steam_id: &str) -> Result<Vec<Game>, String> {
    if api_key.is_empty() || steam_id.is_empty() {
        return Err("Steam API Key y Steam ID son requeridos. Configuralos en Ajustes.".into());
    }

    let url = format!(
        "https://api.steampowered.com/IPlayerService/GetOwnedGames/v0001/\
         ?key={api_key}&steamid={steam_id}&format=json\
         &include_appinfo=true&include_played_free_games=true"
    );

    let body: serde_json::Value = agent()
        .get(&url)
        .call()
        .map_err(|e| explain("HTTP error", e))?
        .body_mut()
        .read_json()
        .map_err(|e| explain("JSON parse error", e))?;

    let raw_games = body
        .pointer("/response/games")
        .and_then(serde_json::Value::as_array)
        .ok_or("No games array in Steam response")?;

    let mut games: Vec<Game> = raw_games
        .iter()
        .filter_map(|g| {
            let id = g.get("appid").and_then(serde_json::Value::as_u64)?;
            let name = g
                .get("name")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("Unknown")
                .to_string();
            let minutes = g
                .get("playtime_forever")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(0);
            let hours = (minutes as f64 / 60.0 * 10.0).round() / 10.0;
            let icon = g
                .get("img_icon_url")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
                .to_string();
            let tag = classify(id, &name);
            Some(Game {
                id,
                name,
                hours,
                icon,
                tag,
                genres: vec![],
                achievements: 0,
                has_cards: false,
                header_img: String::new(),
                metacritic: None,
                developers: vec![],
                publishers: vec![],
                short_description: String::new(),
            })
        })
        .collect();

    games.sort_by_key(|g| g.name.to_lowercase());
    Ok(games)
}

/// Fetch details from the Steam Store API for a single game.
/// Returns true if details were successfully loaded.
pub fn fetch_single_detail(game: &mut Game) -> bool {
    let url = format!(
        "https://store.steampowered.com/api/appdetails?appids={}&l=english",
        game.id
    );

    let Ok(resp) = agent().get(&url).call() else {
        return false;
    };
    let Ok(body) = resp.into_body().read_json::<serde_json::Value>() else {
        return false;
    };

    let key = game.id.to_string();
    let Some(data) = body.get(&key).and_then(|v| v.get("data")) else {
        return false;
    };

    if let Some(arr) = data.get("genres").and_then(serde_json::Value::as_array) {
        game.genres = arr
            .iter()
            .filter_map(|g| {
                g.get("description")
                    .and_then(serde_json::Value::as_str)
                    .map(String::from)
            })
            .collect();
    }
    if let Some(total) = data
        .pointer("/achievements/total")
        .and_then(serde_json::Value::as_u64)
    {
        game.achievements = total as u32;
    }
    if let Some(cats) = data.get("categories").and_then(serde_json::Value::as_array) {
        game.has_cards = cats
            .iter()
            .any(|c| c.get("id").and_then(serde_json::Value::as_u64) == Some(29));
    }
    if let Some(img) = data.get("header_image").and_then(serde_json::Value::as_str) {
        game.header_img = img.to_string();
    }
    if let Some(score) = data
        .pointer("/metacritic/score")
        .and_then(serde_json::Value::as_u64)
    {
        game.metacritic = Some(score as u32);
    }
    if let Some(devs) = data.get("developers").and_then(serde_json::Value::as_array) {
        game.developers = devs
            .iter()
            .filter_map(|d| d.as_str().map(String::from))
            .collect();
    }
    if let Some(pubs) = data.get("publishers").and_then(serde_json::Value::as_array) {
        game.publishers = pubs
            .iter()
            .filter_map(|p| p.as_str().map(String::from))
            .collect();
    }
    if let Some(desc) = data
        .get("short_description")
        .and_then(serde_json::Value::as_str)
    {
        game.short_description = desc.to_string();
    }
    if game.tag.is_empty()
        && let Some(app_type) = data.get("type").and_then(serde_json::Value::as_str)
    {
        match app_type {
            "demo" | "mod" => game.tag = "demo".into(),
            _ => {}
        }
    }
    true
}

/// Fetch details from the Steam Store API for a batch of app IDs.
/// Steam rate-limits to ~200 requests per 5 minutes, so we sleep between calls.
/// `on_progress` is called after each game with (current, total). Cancelled,
/// it leaves in `games` what it had got to.
pub fn fetch_details_for(
    games: &mut [Game],
    cancel: &tatu_net::Cancel,
    on_progress: impl Fn(usize, usize),
) {
    let total = games.len();
    for (i, game) in games.iter_mut().enumerate() {
        if !game.genres.is_empty() {
            on_progress(i + 1, total);
            continue;
        }

        let mut detailed = game.clone();
        let Ok(detailed) = tatu_net::run(cancel, move || {
            fetch_single_detail(&mut detailed);
            detailed
        }) else {
            return;
        };
        *game = detailed;
        on_progress(i + 1, total);
        if cancel.sleep(std::time::Duration::from_millis(300)).is_err() {
            return;
        }
    }
}

fn classify(id: u64, name: &str) -> String {
    const TOOLS: &[u64] = &[
        365670, 431730, 404790, 431960, 993090, 920490, 235900, 943760, 1105890, 1364390, 382110,
        590830,
    ];
    if TOOLS.contains(&id) {
        return "tool".into();
    }

    const DEMO_IDS: &[u64] = &[3362820, 3413760, 3333090, 3448280, 950670, 3470630, 1902490];
    if DEMO_IDS.contains(&id) {
        return "demo".into();
    }
    let nl = name.to_lowercase();
    for w in [
        "playtest",
        "trial version",
        "playable teaser",
        "friend's pass",
    ] {
        if nl.contains(w) {
            return "demo".into();
        }
    }
    if nl.contains(" demo") && !nl.contains("demon") && !nl.contains("demol") {
        return "demo".into();
    }

    const MP: &[u64] = &[
        730, 320, 360, 291550, 945360, 582660, 706220, 373680, 306130, 230410, 1085660, 744900,
        2139460, 1623660, 222520, 466240, 739630, 760160, 3097560, 844870, 1273710, 557180,
        1236300, 952070, 921590, 950700, 943150, 286160, 2141910, 1604030, 550, 493520, 359320,
        1203620, 728880, 976310, 1448840, 1403370, 582010, 2246340, 1335200, 588430, 322170,
        1722860,
    ];
    if MP.contains(&id) {
        return "mp".into();
    }

    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bare(id: u64, name: &str) -> Game {
        Game {
            id,
            name: name.into(),
            hours: 1.0,
            icon: String::new(),
            tag: String::new(),
            genres: vec![],
            achievements: 0,
            has_cards: false,
            header_img: String::new(),
            metacritic: None,
            developers: vec![],
            publishers: vec![],
            short_description: String::new(),
        }
    }

    #[test]
    fn carry_details_keeps_store_fields_and_fresh_playtime() {
        let mut old = bare(10, "Old name");
        old.genres = vec!["RPG".into()];
        old.achievements = 42;
        old.header_img = "h.jpg".into();
        old.tag = "demo".into();
        let mut fresh = bare(10, "New name");
        fresh.hours = 9.5;
        carry_details(&mut fresh, &old);
        assert_eq!(fresh.genres, vec!["RPG".to_string()]);
        assert_eq!(fresh.achievements, 42);
        assert_eq!(fresh.header_img, "h.jpg");
        assert_eq!(fresh.tag, "demo");
        assert_eq!(fresh.name, "New name");
        assert!((fresh.hours - 9.5).abs() < f64::EPSILON);
    }

    #[test]
    fn carry_details_ignores_a_game_without_details() {
        let old = bare(10, "Old");
        let mut fresh = bare(10, "New");
        fresh.tag = "tool".into();
        carry_details(&mut fresh, &old);
        assert_eq!(fresh.tag, "tool");
        assert!(fresh.genres.is_empty());
    }
}
