//! Epic-specific pieces of the DRM lookup: turning an Epic store title into
//! the PCGamingWiki page it most likely lives under, and describing why no
//! answer was possible when PCGW couldn't be asked at all.
//!
//! Epic titles often differ from PCGW page names by a trademark sign, a
//! curly apostrophe or an edition suffix ("Control Ultimate Edition" vs
//! "Control"), and sometimes by spelling ("ABZU" vs "Abzû"). The variants
//! below cover the mechanical differences; spelling differences are left to
//! PCGW's own redirects, which `sources::resolve_pcgw_title` follows. No
//! fuzzy search: a variant only counts when PCGW has a page (or a curated
//! redirect) under exactly that name.

use std::collections::{HashMap, HashSet};

use super::types::{DrmInfo, DrmStatus, Preservability};

/// Why the Epic DRM lookup couldn't reach an answer. Unlike "PCGW has no
/// page for this game", none of these is a fact about the game, so the
/// result built from them is shown but never cached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EpicDrmUnavailable {
    /// No PCGamingWiki bot credentials saved in settings.
    NoCredentials,
    /// Credentials saved, but the login didn't succeed.
    LoginFailed,
    /// Logged in, but the DRM query itself failed.
    RequestFailed,
}

/// `source` value marking a result built by `epic_drm_unavailable`, so the
/// panel can say "Sin datos" instead of classifying anything.
pub const UNAVAILABLE_SOURCE: &str = "unavailable";

/// `source` value for "PCGW was asked and has no page under any variant".
pub const NO_PAGE_SOURCE: &str = "pcgamingwiki_no_page";

pub fn epic_drm_unavailable(reason: EpicDrmUnavailable, fetched_at: u64) -> DrmInfo {
    let explanation = match reason {
        EpicDrmUnavailable::NoCredentials => {
            "Para ver el DRM de los juegos de Epic hace falta tu usuario y bot password de \
             PCGamingWiki. Cargalos en Configuración."
        }
        EpicDrmUnavailable::LoginFailed => {
            "No se pudo iniciar sesión en PCGamingWiki. Revisá el usuario y el bot password \
             en Configuración."
        }
        EpicDrmUnavailable::RequestFailed => {
            "PCGamingWiki no respondió. Se vuelve a consultar la próxima vez que abras el juego."
        }
    };
    DrmInfo {
        status: DrmStatus::Unknown,
        notes: String::new(),
        source: UNAVAILABLE_SOURCE.into(),
        fetched_at,
        affects_copy: false,
        explanation: explanation.into(),
        preservability: Preservability::Unknown,
        preservability_hint: String::new(),
        stores: Vec::new(),
        removed_drm: Vec::new(),
    }
}

/// Qualifiers that, followed by "Edition", name a store bundle rather than
/// a different game. Checked as whole trailing words, in this order, so a
/// longer phrase must come before any shorter one it ends with.
const EDITION_QUALIFIERS: &[&str] = &[
    "game of the year",
    "goty",
    "standard",
    "digital deluxe",
    "deluxe",
    "ultimate",
    "complete",
    "definitive",
    "gold",
    "enhanced",
    "special",
    "premium",
    "anniversary",
    "collector's",
];

/// Candidate PCGW page titles for an Epic title, most literal first. The
/// first one PCGW actually has a page for wins.
pub fn title_variants(title: &str) -> Vec<String> {
    let original = title.trim().to_string();
    let cleaned = clean_title(&original);
    let base = strip_edition(&cleaned);

    let mut seen = HashSet::new();
    [original, cleaned, base]
        .into_iter()
        // `|` separates titles in the MediaWiki query and can't be in a
        // page name anyway; `"` would break the Cargo `where` clause.
        .filter(|t| !t.is_empty() && !t.contains('|') && !t.contains('"'))
        .filter(|t| seen.insert(t.clone()))
        .collect()
}

/// Drops trademark signs and turns typographic punctuation into the plain
/// ASCII PCGW uses in page names.
fn clean_title(title: &str) -> String {
    let mapped: String = title
        .chars()
        .filter(|c| !matches!(c, '™' | '®' | '©'))
        .map(|c| match c {
            '\u{2018}' | '\u{2019}' => '\'',
            '\u{201C}' | '\u{201D}' => '"',
            '\u{2013}' | '\u{2014}' => '-',
            other => other,
        })
        .collect();
    mapped.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// "Control Ultimate Edition", "X - Deluxe Edition" and "X: GOTY Edition"
/// all become the base title. Anything else is returned unchanged, so a
/// real title that merely ends in "Edition" isn't cut.
fn strip_edition(title: &str) -> String {
    let lower = title.to_lowercase();
    let Some(rest) = lower.strip_suffix(" edition") else {
        return title.to_string();
    };
    let mut rest = rest.to_string();
    let mut stripped_any = false;
    loop {
        let before = rest.len();
        for q in EDITION_QUALIFIERS {
            if let Some(r) = rest.strip_suffix(q)
                && (r.is_empty() || r.ends_with(' ') || r.ends_with('-') || r.ends_with(':'))
            {
                rest = r.trim_end().to_string();
                stripped_any = true;
                break;
            }
        }
        if rest.len() == before {
            break;
        }
    }
    if !stripped_any {
        return title.to_string();
    }
    let rest = rest.trim_end_matches([' ', '-', ':']);
    // Everything cut is ASCII, so the same number of chars comes off the
    // end of the original; counting from the end keeps that true even if
    // lowercasing changed the length of something earlier in the title.
    let removed = lower.chars().count() - rest.chars().count();
    let keep = title.chars().count().saturating_sub(removed);
    title
        .chars()
        .take(keep)
        .collect::<String>()
        .trim()
        .to_string()
}

/// Picks the first variant PCGW has a page for, from an `action=query
/// &titles=...&redirects=1` answer: follows the title normalization
/// (first-letter case, underscores) and redirects PCGW reports, then checks
/// the target page isn't marked missing. Handles both `formatversion` 1
/// (pages as an object) and 2 (pages as an array).
pub fn pick_resolved_title(variants: &[String], body: &serde_json::Value) -> Option<String> {
    let query = body.get("query")?;
    let pairs = |key: &str| -> HashMap<String, String> {
        query
            .get(key)
            .and_then(|v| v.as_array())
            .map(|list| {
                list.iter()
                    .filter_map(|p| {
                        Some((
                            p.get("from")?.as_str()?.to_string(),
                            p.get("to")?.as_str()?.to_string(),
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    let normalized = pairs("normalized");
    let redirects = pairs("redirects");

    let pages: Vec<&serde_json::Value> = match query.get("pages") {
        Some(serde_json::Value::Array(list)) => list.iter().collect(),
        Some(serde_json::Value::Object(map)) => map.values().collect(),
        _ => Vec::new(),
    };
    let existing: HashSet<&str> = pages
        .iter()
        .filter(|p| p.get("missing").is_none() && p.get("invalid").is_none())
        .filter_map(|p| p.get("title")?.as_str())
        .collect();

    variants.iter().find_map(|variant| {
        let mut title = normalized
            .get(variant)
            .cloned()
            .unwrap_or_else(|| variant.clone());
        // A few hops at most; guards against a redirect loop.
        for _ in 0..3 {
            match redirects.get(&title) {
                Some(next) => title = next.clone(),
                None => break,
            }
        }
        existing.contains(title.as_str()).then_some(title)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn v(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn plain_title_is_its_only_variant() {
        assert_eq!(title_variants("  ABZU "), v(&["ABZU"]));
    }

    #[test]
    fn trademark_and_curly_punctuation_are_cleaned() {
        assert_eq!(
            title_variants("Assassin’s Creed® Origins"),
            v(&["Assassin’s Creed® Origins", "Assassin's Creed Origins"])
        );
    }

    #[test]
    fn edition_suffixes_are_dropped() {
        assert_eq!(
            title_variants("Control Ultimate Edition"),
            v(&["Control Ultimate Edition", "Control"])
        );
        assert_eq!(
            title_variants("Borderlands 3 - Deluxe Edition"),
            v(&["Borderlands 3 - Deluxe Edition", "Borderlands 3"])
        );
        assert_eq!(
            title_variants("The Witcher 3: Wild Hunt – Game of the Year Edition"),
            v(&[
                "The Witcher 3: Wild Hunt – Game of the Year Edition",
                "The Witcher 3: Wild Hunt - Game of the Year Edition",
                "The Witcher 3: Wild Hunt",
            ])
        );
        assert_eq!(
            title_variants("Hades Digital Deluxe Edition"),
            v(&["Hades Digital Deluxe Edition", "Hades"])
        );
        assert_eq!(
            title_variants("Tomb Raider GOTY Edition"),
            v(&["Tomb Raider GOTY Edition", "Tomb Raider"])
        );
    }

    #[test]
    fn a_title_that_only_ends_in_edition_is_kept() {
        assert_eq!(title_variants("Some Edition"), v(&["Some Edition"]));
        assert_eq!(title_variants("Deluxe Edition"), v(&["Deluxe Edition"]));
    }

    #[test]
    fn titles_that_would_break_the_query_are_skipped() {
        assert!(title_variants("A|B").is_empty());
        assert!(title_variants("").is_empty());
    }

    #[test]
    fn follows_normalization_and_redirects_v2() {
        let body = json!({"query": {
            "normalized": [{"fromencoded": false, "from": "aBZU", "to": "ABZU"}],
            "redirects": [{"from": "ABZU", "to": "Abzû"}],
            "pages": [{"pageid": 1, "ns": 0, "title": "Abzû"}]
        }});
        assert_eq!(
            pick_resolved_title(&v(&["aBZU"]), &body).as_deref(),
            Some("Abzû")
        );
    }

    #[test]
    fn first_existing_variant_wins_v1() {
        let body = json!({"query": {
            "pages": {
                "-1": {"ns": 0, "title": "Control Ultimate Edition", "missing": ""},
                "42": {"pageid": 42, "ns": 0, "title": "Control"}
            }
        }});
        assert_eq!(
            pick_resolved_title(&v(&["Control Ultimate Edition", "Control"]), &body).as_deref(),
            Some("Control")
        );
    }

    #[test]
    fn nothing_when_every_variant_is_missing() {
        let body = json!({"query": {
            "pages": [{"ns": 0, "title": "Nope", "missing": true}]
        }});
        assert_eq!(pick_resolved_title(&v(&["Nope"]), &body), None);
        assert_eq!(pick_resolved_title(&v(&["Nope"]), &json!({})), None);
    }

    #[test]
    fn unavailable_results_say_why_and_classify_nothing() {
        for reason in [
            EpicDrmUnavailable::NoCredentials,
            EpicDrmUnavailable::LoginFailed,
            EpicDrmUnavailable::RequestFailed,
        ] {
            let info = epic_drm_unavailable(reason, 7);
            assert_eq!(info.status, DrmStatus::Unknown);
            assert_eq!(info.source, UNAVAILABLE_SOURCE);
            assert!(!info.affects_copy);
            assert!(!info.explanation.is_empty());
            assert_eq!(info.fetched_at, 7);
        }
        assert!(
            epic_drm_unavailable(EpicDrmUnavailable::NoCredentials, 0)
                .explanation
                .contains("Configuración")
        );
    }
}
