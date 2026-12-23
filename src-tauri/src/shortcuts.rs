use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct NonSteamGame {
    pub id: u64,
    pub name: String,
    pub exe: String,
    pub icon: String,
    pub last_played: u64,
    /// Steam's own "Start In" folder for this shortcut — the closest thing
    /// to an install root a non-Steam entry has, since there's no manifest
    /// to read it from. Used by #236's cartridge copy to know what to copy
    /// (the whole folder, not just the exe's own directory, which may not
    /// hold the game's other files).
    #[serde(default)]
    pub start_dir: String,
    /// User-assigned, not read from `shortcuts.vdf` (Steam has no concept of
    /// this for a shortcut) — set once in the detail window (#328) so a
    /// DRM-free copy that also happens to be sold on Steam can reuse Steam's
    /// own store data (description, screenshots) and SteamGridDB art instead
    /// of shipping with nothing. `sync_nonsteam` re-parses the whole file on
    /// every "Leer shortcuts.vdf" click, so this has to be merged back in by
    /// `id` afterward or it would be wiped on the next sync.
    #[serde(default)]
    pub steam_app_id: Option<u64>,
    /// User-corrected install root (#236, live feedback: `start_dir` above
    /// is Steam's own "Start In", which for a lot of real games is just the
    /// exe's OWN folder — e.g. an Unreal Engine game's
    /// `<Root>/<Game>/Binaries/Win64/`, not `<Root>/<Game>/` — copying only
    /// that leaves every sibling folder (`Content/`, `Engine/`, ...) behind.
    /// `None` means trust `start_dir` as-is; same merge-by-id-across-resync
    /// treatment as `steam_app_id` above.
    #[serde(default)]
    pub install_root_override: Option<String>,
    /// Description, genres and hours the user filled in or confirmed in the
    /// detail window (#186) — `shortcuts.vdf` carries none of these. Same
    /// merge-by-id-across-resync treatment as `steam_app_id` above.
    #[serde(default)]
    pub meta: NonSteamMeta,
}

/// What a shortcut is missing compared to a Steam game (#186). Nothing here
/// is ever written without the user seeing it first: "Buscar datos" only
/// pre-fills the form, and only "Guardar datos" stores it.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct NonSteamMeta {
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub genres: Vec<String>,
    /// Hours played, typed by the user — Steam's own playtime for a
    /// shortcut is not something Tatu reads.
    #[serde(default)]
    pub hours: Option<f64>,
    /// HowLongToBeat durations, kept here rather than in
    /// `AppState::hltb_cache`, which is keyed by Steam appid.
    #[serde(default)]
    pub hltb: Option<crate::hltb::HltbResult>,
}

/// Longest description kept: Steam's own short descriptions are well under
/// this, and it keeps a pasted wall of text out of state.json.
const MAX_DESCRIPTION_CHARS: usize = 4000;
const MAX_GENRES: usize = 12;
const MAX_GENRE_CHARS: usize = 40;
/// A little over 11 years of play — anything above is a typo.
const MAX_HOURS: f64 = 100_000.0;

impl NonSteamMeta {
    /// Trims what the form sends: blank and repeated genres dropped, hours
    /// that are negative, not a number or absurd turned into "not set".
    pub fn cleaned(self) -> Self {
        let description: String = self
            .description
            .trim()
            .chars()
            .take(MAX_DESCRIPTION_CHARS)
            .collect();
        let mut genres: Vec<String> = Vec::new();
        for genre in self.genres {
            let genre: String = genre.trim().chars().take(MAX_GENRE_CHARS).collect();
            let genre = genre.trim().to_string();
            if genre.is_empty() || genres.iter().any(|g| g.eq_ignore_ascii_case(&genre)) {
                continue;
            }
            genres.push(genre);
            if genres.len() == MAX_GENRES {
                break;
            }
        }
        let hours = self
            .hours
            .filter(|h| h.is_finite() && *h >= 0.0 && *h <= MAX_HOURS)
            .map(|h| (h * 10.0).round() / 10.0);
        Self {
            description,
            genres,
            hours,
            hltb: self.hltb,
        }
    }
}

impl NonSteamGame {
    /// The folder #236's cartridge copy actually reads from — the user's
    /// correction if they set one, `start_dir` otherwise.
    pub fn install_root(&self) -> &str {
        self.install_root_override
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(&self.start_dir)
    }
}

/// One artwork slot per shortcut Steam actually renders in its own library
/// grid — ported from `capydeploy`'s `ArtworkSelector.svelte` (same author,
/// same SteamGridDB API, intentionally the same 5-slot shape). Empty string
/// means "not picked", not "picked and blank" — a partial pick (say, just a
/// portrait capsule) is a completely normal, valid selection.
///
/// Lives in `AppState::artwork` (a `HashMap<u64, ArtworkSelection>`), keyed
/// by whatever id the source itself uses (Steam appid, GOG product id, or a
/// Non-Steam shortcut id — #328 applies to all three), NOT as a field on
/// `Game`/`GogOwnedGame`/`NonSteamGame` — those three get wholesale
/// replaced on every sync, which would mean re-deriving the same
/// preserve-by-id merge `sync_nonsteam` already needs for `steam_app_id`
/// three separate times over.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct ArtworkSelection {
    #[serde(default)]
    pub griddb_game_id: i32,
    #[serde(default)]
    pub grid_portrait: String,
    #[serde(default)]
    pub grid_landscape: String,
    #[serde(default)]
    pub hero: String,
    #[serde(default)]
    pub logo: String,
    #[serde(default)]
    pub icon: String,
}

impl ArtworkSelection {
    pub fn is_empty(&self) -> bool {
        self.grid_portrait.is_empty()
            && self.grid_landscape.is_empty()
            && self.hero.is_empty()
            && self.logo.is_empty()
            && self.icon.is_empty()
    }
}

/// Parse Steam's binary shortcuts.vdf to extract non-Steam game entries.
/// `steam_id` (SteamID64, empty if not configured) picks whose shortcuts —
/// see `shortcuts_path`.
pub fn parse_shortcuts(steam_id: &str) -> Result<Vec<NonSteamGame>, String> {
    let path = shortcuts_path(steam_id).ok_or("Could not find shortcuts.vdf")?;
    let data = std::fs::read(&path).map_err(|e| format!("Failed to read shortcuts.vdf: {e}"))?;

    let mut games = Vec::new();
    let mut i = 0;
    let len = data.len();

    // Each entry starts after a section opener (0x00 + index + 0x00).
    // We scan for AppName fields and collect surrounding fields.
    while i < len {
        // Look for AppName key (0x01 "AppName" 0x00 value 0x00).
        if i + 9 < len && data.get(i) == Some(&0x01) {
            let key = read_cstring(&data, i + 1);
            if let Some((key_str, after_key)) = key
                && (key_str == "AppName" || key_str == "appname")
                && let Some((name, after_val)) = read_cstring(&data, after_key)
            {
                // Found a game entry. Now scan nearby bytes for other fields.
                let search_start = i.saturating_sub(200);
                let search_end = (after_val + 500).min(len);
                let region = data.get(search_start..search_end).unwrap_or_default();

                let appid = find_int_field(region, "appid").unwrap_or(0) as u64;
                let exe = unquote(find_string_field(region, "Exe").unwrap_or_default());
                let icon = find_string_field(region, "icon").unwrap_or_default();
                let last_played = find_int_field(region, "LastPlayTime").unwrap_or(0) as u64;
                let start_dir = unquote(find_string_field(region, "StartDir").unwrap_or_default());

                if !name.is_empty() {
                    games.push(NonSteamGame {
                        id: appid,
                        name,
                        exe,
                        icon,
                        last_played,
                        start_dir,
                        steam_app_id: None,
                        install_root_override: None,
                        meta: NonSteamMeta::default(),
                    });
                }

                i = after_val;
                continue;
            }
        }
        i += 1;
    }

    games.sort_by_key(|g| g.name.to_lowercase());
    Ok(games)
}

/// Steam's own "Add a Non-Steam Game" dialog wraps `Exe` (and sometimes
/// `StartDir`) in literal double-quote characters INSIDE the VDF string
/// value itself — confirmed live against a real `shortcuts.vdf` (Janken.exe:
/// the stored string is `"/home/.../Janken.exe"`, quotes and all). Entries
/// written by other tools (EmuDeck, manual edits) don't quote at all, so
/// this only strips a matching leading+trailing pair, never partial quoting.
fn unquote(s: String) -> String {
    s.strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .map(str::to_string)
        .unwrap_or(s)
}

fn shortcuts_path(steam_id: &str) -> Option<PathBuf> {
    // Was hardcoded to ~/.local/share/Steam; going through the shared
    // resolver is what makes non-Steam shortcuts work on Windows and on the
    // ~/.steam/steam layout alike.
    let userdata = crate::steam::steam_install_dir()?.join("userdata");

    // `userdata/<account id>` belongs to one Steam account each. Taking the
    // first folder `read_dir` returned used to decide whose shortcuts Tatu
    // showed — live feedback: an old account's empty shortcuts.vdf
    // (`1930431060` sorts before `49007254`) hid every real one. The account
    // Tatu tracks wins; the one logged in most recently if none is set yet.
    let steam_id = if steam_id.is_empty() {
        crate::steam::detect_steam_id().unwrap_or_default()
    } else {
        steam_id.to_string()
    };
    if let Some(account) = account_id(&steam_id) {
        let path = userdata
            .join(account.to_string())
            .join("config/shortcuts.vdf");
        if path.exists() {
            return Some(path);
        }
    }

    // Unknown account (or it has no shortcuts file): the most recently
    // written one is the account actually being used.
    std::fs::read_dir(&userdata)
        .ok()?
        .flatten()
        .map(|entry| entry.path().join("config/shortcuts.vdf"))
        .filter_map(|path| Some((path.metadata().ok()?.modified().ok()?, path)))
        .max_by_key(|(modified, _)| *modified)
        .map(|(_, path)| path)
}

/// A SteamID64's low 32 bits — the account id Steam names `userdata/`
/// folders after.
fn account_id(steam_id: &str) -> Option<u64> {
    steam_id.parse::<u64>().ok().map(|id| id & 0xFFFF_FFFF)
}

/// Read a null-terminated C string starting at `pos`.
/// Returns (string, position_after_null).
fn read_cstring(data: &[u8], pos: usize) -> Option<(String, usize)> {
    let rest = data.get(pos..)?;
    let end = rest.iter().position(|&b| b == 0)?;
    let s = String::from_utf8_lossy(rest.get(..end)?).to_string();
    Some((s, pos + end + 1))
}

/// Find a string field (type 0x01) with the given key name in a region.
fn find_string_field(region: &[u8], key: &str) -> Option<String> {
    let key_bytes = key.as_bytes();
    for i in 0..region.len().saturating_sub(key_bytes.len() + 3) {
        let Some(rest) = region.get(i..) else { break };
        if let Some(after_type) = rest.strip_prefix(&[0x01])
            && after_type.starts_with(key_bytes)
            && after_type.get(key_bytes.len()) == Some(&0x00)
        {
            return read_cstring(region, i + 1 + key_bytes.len() + 1).map(|(s, _)| s);
        }
    }
    None
}

/// Find an int32 field (type 0x02) with the given key name in a region.
fn find_int_field(region: &[u8], key: &str) -> Option<u32> {
    let key_bytes = key.as_bytes();
    for i in 0..region.len().saturating_sub(key_bytes.len() + 6) {
        let Some(rest) = region.get(i..) else { break };
        if let Some(after_type) = rest.strip_prefix(&[0x02])
            && let Some(after_key) = after_type.strip_prefix(key_bytes)
            && let Some(value) = after_key.strip_prefix(&[0x00])
            && let Some(bytes) = value.first_chunk::<4>()
        {
            return Some(u32::from_le_bytes(*bytes));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unquote_strips_a_matching_pair() {
        assert_eq!(
            unquote("\"/home/x/game.exe\"".to_string()),
            "/home/x/game.exe"
        );
    }

    #[test]
    fn unquote_leaves_an_unquoted_path_alone() {
        assert_eq!(unquote("/home/x/game.exe".to_string()), "/home/x/game.exe");
    }

    #[test]
    fn account_id_is_the_userdata_folder_name() {
        assert_eq!(account_id("76561198009272982"), Some(49007254));
        assert_eq!(account_id(""), None);
    }

    #[test]
    fn unquote_leaves_a_lone_leading_quote_alone() {
        // No matching trailing quote — not a quoted string, don't touch it.
        assert_eq!(
            unquote("\"/home/x/game.exe".to_string()),
            "\"/home/x/game.exe"
        );
    }

    #[test]
    fn meta_cleaned_trims_and_drops_junk() {
        let meta = NonSteamMeta {
            description: "  Una aventura.  ".to_string(),
            genres: vec![
                " Action ".to_string(),
                "".to_string(),
                "action".to_string(),
                "Indie".to_string(),
            ],
            hours: Some(12.345),
            hltb: None,
        }
        .cleaned();
        assert_eq!(meta.description, "Una aventura.");
        assert_eq!(meta.genres, vec!["Action".to_string(), "Indie".to_string()]);
        assert_eq!(meta.hours, Some(12.3));
    }

    #[test]
    fn meta_cleaned_rejects_impossible_hours() {
        for bad in [-1.0, f64::NAN, f64::INFINITY, 1e9] {
            let meta = NonSteamMeta {
                hours: Some(bad),
                ..Default::default()
            };
            assert_eq!(meta.cleaned().hours, None);
        }
    }

    #[test]
    fn meta_cleaned_caps_genre_count_and_length() {
        let meta = NonSteamMeta {
            genres: (0..50)
                .map(|i| format!("g{i}{}", "x".repeat(100)))
                .collect(),
            ..Default::default()
        }
        .cleaned();
        assert_eq!(meta.genres.len(), MAX_GENRES);
        assert!(
            meta.genres
                .iter()
                .all(|g| g.chars().count() <= MAX_GENRE_CHARS)
        );
    }

    #[test]
    fn old_state_without_meta_still_loads() {
        let game: NonSteamGame =
            serde_json::from_str(r#"{"id":1,"name":"X","exe":"","icon":"","last_played":0}"#)
                .unwrap();
        assert_eq!(game.meta, NonSteamMeta::default());
    }
}
