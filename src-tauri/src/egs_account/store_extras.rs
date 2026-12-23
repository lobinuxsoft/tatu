//! Description, screenshots and trailer for the EGS detail window (#347).
//!
//! The catalog API the library sync already uses (`resolve_details`) has
//! none of these — its `description` is the title again and it carries no
//! media at all. Two public, unauthenticated sources fill the gap, fetched
//! lazily only when the detail window opens (same pattern as GOG's
//! `fetch_extra_details`), never during the bulk library sync:
//!
//! 1. Epic's own storefront content API, the one that used to render
//!    `store.epicgames.com/p/{slug}`. It is keyed by URL slug, not by
//!    namespace — the blocker #347 describes. `/api/content/productmapping`
//!    is Epic's own namespace→slug table, the same one the `epicstore_api`
//!    Python client exposes as `get_product_mapping()`. Games published
//!    only on Epic's newer store may have no entry there or a page that
//!    answers 404; both are treated as "nothing from Epic", never guessed.
//! 2. Steam, when the same title is also sold there — matched on the exact
//!    normalized title only (same rule `gog_account` and the cartridge
//!    asset pipeline already apply to cross-store title matches), so an
//!    unrelated game sharing a word never lends its media.
//!
//! Epic's storefront GraphQL (`store.epicgames.com/graphql`) would also
//! resolve slugs and trailers, but sits behind a browser challenge, so it
//! isn't used.
//!
//! Trailers don't play inside Tatu: Steam serves them only as HLS
//! playlists and Epic's video files need that same GraphQL. The detail
//! window shows the trailer's thumbnail and opens the store page in the
//! system browser instead.

use std::collections::HashMap;
use std::sync::Mutex;

use serde::Serialize;

use super::agent;
use crate::gog_account::normalize_title;

const STORE_CONTENT_HOST: &str = "store-content.ak.epicgames.com";
/// English, same as every other store source Tatu reads (Steam's
/// `appdetails` uses `l=english`, GOG its default), so a game's description
/// doesn't change language depending on which store answered.
const STORE_LOCALE: &str = "en-US";
/// Enough to browse; a few store pages list 30+ images.
const MAX_SCREENSHOTS: usize = 20;

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct EgsExtraDetails {
    pub description: Option<String>,
    pub screenshot_urls: Vec<String>,
    pub trailer: Option<EgsTrailer>,
    /// Store names whose data ended up on screen, in display order — shown
    /// under the gallery so a Steam title match is never mistaken for
    /// Epic's own page.
    pub sources: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct EgsTrailer {
    pub thumbnail_url: Option<String>,
    /// Store page that plays it, opened in the system browser.
    pub page_url: String,
}

/// What Epic's storefront page yielded, before merging with Steam.
#[derive(Debug, Default, PartialEq, Eq)]
struct EpicMedia {
    description: Option<String>,
    screenshot_urls: Vec<String>,
    /// Poster of the first video in the page's carousel, when it has one —
    /// `Some(None)` means "there is a video, but no poster image".
    video_poster: Option<Option<String>>,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct SteamMedia {
    app_id: u64,
    description: Option<String>,
    screenshot_urls: Vec<String>,
    trailer_thumbnail: Option<Option<String>>,
}

pub fn fetch_extra_details(namespace: &str, title: &str) -> EgsExtraDetails {
    let epic = epic_slug(namespace).and_then(|slug| {
        let product = fetch_json(&format!(
            "https://{STORE_CONTENT_HOST}/api/{STORE_LOCALE}/content/products/{}",
            urlencoding::encode(&slug)
        ))?;
        Some((slug, parse_epic_product(&product, title)))
    });
    let steam = steam_media(title);
    merge(epic, steam)
}

fn merge(epic: Option<(String, EpicMedia)>, steam: Option<SteamMedia>) -> EgsExtraDetails {
    let mut out = EgsExtraDetails::default();
    let mut used_epic = false;
    let mut used_steam = false;

    if let Some((_, media)) = &epic {
        if media.description.is_some() {
            out.description = media.description.clone();
            used_epic = true;
        }
        if !media.screenshot_urls.is_empty() {
            out.screenshot_urls = media.screenshot_urls.clone();
            used_epic = true;
        }
    }
    if let Some(steam) = &steam {
        if out.description.is_none() && steam.description.is_some() {
            out.description = steam.description.clone();
            used_steam = true;
        }
        if out.screenshot_urls.is_empty() && !steam.screenshot_urls.is_empty() {
            out.screenshot_urls = steam.screenshot_urls.clone();
            used_steam = true;
        }
    }

    // Epic's own trailer first (it's this game's own store page), Steam's
    // when Epic's page has no video.
    out.trailer = match (&epic, &steam) {
        (Some((slug, media)), _) if media.video_poster.is_some() => {
            used_epic = true;
            Some(EgsTrailer {
                thumbnail_url: media.video_poster.clone().flatten(),
                page_url: format!("https://store.epicgames.com/p/{slug}"),
            })
        }
        (_, Some(steam)) if steam.trailer_thumbnail.is_some() => {
            used_steam = true;
            Some(EgsTrailer {
                thumbnail_url: steam.trailer_thumbnail.clone().flatten(),
                page_url: format!("https://store.steampowered.com/app/{}/", steam.app_id),
            })
        }
        _ => None,
    };

    if used_epic {
        out.sources.push("Epic Games Store".to_string());
    }
    if used_steam {
        out.sources.push("Steam".to_string());
    }
    out
}

/// Epic's whole namespace→slug table is one request of a few hundred KB,
/// so it is fetched once per run and reused for every detail window. Only
/// a successful fetch is cached — a network blip retries next time.
fn epic_slug(namespace: &str) -> Option<String> {
    static MAPPING: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);

    let mut cached = MAPPING.lock().ok()?;
    if cached.is_none() {
        let body = fetch_json(&format!(
            "https://{STORE_CONTENT_HOST}/api/content/productmapping"
        ))?;
        *cached = Some(parse_mapping(&body));
    }
    cached.as_ref()?.get(namespace).cloned()
}

fn parse_mapping(body: &serde_json::Value) -> HashMap<String, String> {
    body.as_object()
        .map(|map| {
            map.iter()
                .filter_map(|(ns, slug)| {
                    let slug = slug.as_str()?.trim();
                    (!slug.is_empty()).then(|| (ns.clone(), slug.to_string()))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The product document holds one entry per store page (`productHome`,
/// add-on pages, ...). `data.about` carries the prose (Markdown), and the
/// images live in `data.gallery.galleryImages` and `data.carousel.items`.
/// Read defensively: any missing piece just leaves that field empty.
fn parse_epic_product(product: &serde_json::Value, title: &str) -> EpicMedia {
    let mut out = EpicMedia::default();
    let Some(pages) = product.get("pages").and_then(|v| v.as_array()) else {
        return out;
    };
    let home = pages
        .iter()
        .find(|p| p.get("type").and_then(|v| v.as_str()) == Some("productHome"))
        .or_else(|| pages.first());
    let Some(data) = home.and_then(|p| p.get("data")) else {
        return out;
    };

    let about = data.get("about");
    out.description = ["description", "shortDescription"]
        .iter()
        .filter_map(|key| about?.get(*key)?.as_str())
        .map(markdown_to_plain)
        .find_map(|text| super::real_description(Some(&text), title));

    let mut shots: Vec<String> = Vec::new();
    let mut push = |url: Option<&str>| {
        if let Some(url) = url.map(str::trim).filter(|u| u.starts_with("https://"))
            && !shots.iter().any(|s| s == url)
        {
            shots.push(url.to_string());
        }
    };

    if let Some(gallery) = data
        .get("gallery")
        .and_then(|g| g.get("galleryImages"))
        .and_then(|v| v.as_array())
    {
        for img in gallery {
            push(img.get("src").and_then(|v| v.as_str()));
        }
    }
    if let Some(items) = data
        .get("carousel")
        .and_then(|c| c.get("items"))
        .and_then(|v| v.as_array())
    {
        for item in items {
            let image = item
                .get("image")
                .and_then(|i| i.get("src"))
                .and_then(|v| v.as_str());
            let is_video = item.get("type").and_then(|v| v.as_str()) == Some("video")
                || item.get("video").is_some_and(|v| v.is_object());
            if is_video {
                if out.video_poster.is_none() {
                    out.video_poster = Some(
                        image
                            .filter(|u| u.starts_with("https://"))
                            .map(str::to_string),
                    );
                }
            } else {
                push(image);
            }
        }
    }
    shots.truncate(MAX_SCREENSHOTS);
    out.screenshot_urls = shots;
    out
}

fn steam_media(title: &str) -> Option<SteamMedia> {
    let search = fetch_json(&format!(
        "https://store.steampowered.com/api/storesearch/?term={}&cc=us&l=english",
        urlencoding::encode(title)
    ))?;
    let app_id = steam_match(&search, title)?;
    let details = fetch_json(&format!(
        "https://store.steampowered.com/api/appdetails?appids={app_id}&l=english"
    ))?;
    let data = details
        .get(app_id.to_string())
        .filter(|e| e.get("success").and_then(|v| v.as_bool()) == Some(true))?
        .get("data")?;
    Some(parse_steam_details(app_id, data, title))
}

/// Exact normalized-title match only, see the module docs.
fn steam_match(search: &serde_json::Value, title: &str) -> Option<u64> {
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

fn parse_steam_details(app_id: u64, data: &serde_json::Value, title: &str) -> SteamMedia {
    let description = data
        .get("short_description")
        .and_then(|v| v.as_str())
        .map(strip_html)
        .and_then(|text| super::real_description(Some(&text), title));
    let mut screenshot_urls: Vec<String> = data
        .get("screenshots")
        .and_then(|v| v.as_array())
        .map(|shots| {
            shots
                .iter()
                .filter_map(|s| s.get("path_full")?.as_str())
                .filter(|u| u.starts_with("https://"))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    screenshot_urls.truncate(MAX_SCREENSHOTS);
    let trailer_thumbnail = data
        .get("movies")
        .and_then(|v| v.as_array())
        .and_then(|movies| movies.first())
        .map(|movie| {
            movie
                .get("thumbnail")
                .and_then(|v| v.as_str())
                .filter(|u| u.starts_with("https://"))
                .map(str::to_string)
        });
    SteamMedia {
        app_id,
        description,
        screenshot_urls,
        trailer_thumbnail,
    }
}

fn fetch_json(url: &str) -> Option<serde_json::Value> {
    agent()
        .get(url)
        .header("User-Agent", "Tatu (https://github.com/lobinuxsoft/tatu)")
        .call()
        .ok()?
        .body_mut()
        .read_json::<serde_json::Value>()
        .ok()
}

/// Epic's `about.description` is Markdown, sometimes with inline images and
/// a stray HTML tag. The detail window shows plain text (never fetched
/// markup through `innerHTML`), so: images dropped, links reduced to their
/// text, heading/quote markers and bold/underline markers removed, HTML
/// tags stripped, blank lines collapsed.
fn markdown_to_plain(md: &str) -> String {
    let mut text = String::with_capacity(md.len());
    let chars: Vec<char> = md.chars().collect();
    let mut i = 0;
    while let Some(&c) = chars.get(i) {
        let is_image = c == '!' && chars.get(i + 1) == Some(&'[');
        if is_image || c == '[' {
            let open = if is_image { i + 1 } else { i };
            if let Some((label, end)) = link_at(&chars, open) {
                if !is_image {
                    text.push_str(&label);
                }
                i = end;
                continue;
            }
        }
        text.push(c);
        i += 1;
    }
    let text = text.replace("**", "").replace("__", "");

    let lines: Vec<String> = strip_html(&text)
        .lines()
        .map(|line| {
            let line = line.trim();
            let line = line.trim_start_matches('#').trim_start_matches('>').trim();
            if line.chars().all(|c| matches!(c, '-' | '*' | '_')) {
                String::new()
            } else {
                line.to_string()
            }
        })
        .filter(|l| !l.is_empty())
        .collect();
    lines.join("\n\n")
}

/// `[label](target)` starting at `chars[open] == '['` → the label and the
/// index just past `)`. `None` if it isn't a well-formed link, in which
/// case the brackets are kept as plain text.
fn link_at(chars: &[char], open: usize) -> Option<(String, usize)> {
    let close = open + chars.get(open..)?.iter().position(|&c| c == ']')?;
    if chars.get(close + 1) != Some(&'(') {
        return None;
    }
    let paren = close + 1 + chars.get(close + 1..)?.iter().position(|&c| c == ')')?;
    let label: String = chars.get(open + 1..close)?.iter().collect();
    Some((label, paren + 1))
}

/// Same tag stripping as `gog_account`'s own description cleanup, plus the
/// entities Steam's `short_description` uses.
fn strip_html(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    for c in html.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
        .trim()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn abzu_product() -> serde_json::Value {
        json!({
            "_title": "ABZU",
            "pages": [
                { "type": "addon", "data": { "about": { "description": "Not this one" } } },
                {
                    "type": "productHome",
                    "data": {
                        "about": {
                            "description": "# ABZÛ\n\n![banner](https://cdn2.unrealengine.com/banner.jpg)\n\n**ABZÛ** is a beautiful underwater adventure.\n\nSee the [official site](https://example.com) for more.\n\n---",
                            "shortDescription": "Short text"
                        },
                        "gallery": { "galleryImages": [
                            { "src": "https://cdn2.unrealengine.com/shot1.jpg" },
                            { "src": "https://cdn2.unrealengine.com/shot2.jpg" },
                            { "src": "http://insecure.example/shot.jpg" }
                        ] },
                        "carousel": { "items": [
                            { "type": "video", "image": { "src": "https://cdn2.unrealengine.com/poster.jpg" }, "video": { "recipes": "x" } },
                            { "type": "image", "image": { "src": "https://cdn2.unrealengine.com/shot1.jpg" } },
                            { "type": "image", "image": { "src": "https://cdn2.unrealengine.com/shot3.jpg" } }
                        ] }
                    }
                }
            ]
        })
    }

    #[test]
    fn reads_the_product_home_page() {
        let media = parse_epic_product(&abzu_product(), "ABZÛ");
        assert_eq!(
            media.description.as_deref(),
            Some(
                "ABZÛ\n\nABZÛ is a beautiful underwater adventure.\n\nSee the official site for more."
            )
        );
        assert_eq!(
            media.screenshot_urls,
            vec![
                "https://cdn2.unrealengine.com/shot1.jpg",
                "https://cdn2.unrealengine.com/shot2.jpg",
                "https://cdn2.unrealengine.com/shot3.jpg",
            ]
        );
        assert_eq!(
            media.video_poster,
            Some(Some("https://cdn2.unrealengine.com/poster.jpg".to_string()))
        );
    }

    #[test]
    fn falls_back_to_short_description_and_drops_title_only_text() {
        let product = json!({ "pages": [ { "type": "productHome", "data": { "about": {
            "description": "ABZÛ™",
            "shortDescription": "Dive into a vivid world."
        } } } ] });
        let media = parse_epic_product(&product, "ABZÛ");
        assert_eq!(
            media.description.as_deref(),
            Some("Dive into a vivid world.")
        );
        assert!(media.screenshot_urls.is_empty());
        assert_eq!(media.video_poster, None);
    }

    #[test]
    fn empty_or_odd_product_yields_nothing() {
        assert_eq!(parse_epic_product(&json!({}), "X"), EpicMedia::default());
        assert_eq!(
            parse_epic_product(&json!({ "pages": "nope" }), "X"),
            EpicMedia::default()
        );
    }

    #[test]
    fn parses_mapping_and_skips_bad_entries() {
        let map = parse_mapping(&json!({ "ns1": "abzu", "ns2": "", "ns3": 5 }));
        assert_eq!(map.len(), 1);
        assert_eq!(map.get("ns1").map(String::as_str), Some("abzu"));
    }

    #[test]
    fn steam_match_requires_exact_normalized_title() {
        let search = json!({ "items": [
            { "id": 1, "name": "ABZÛ Soundtrack" },
            { "id": 384190, "name": "ABZÛ" }
        ] });
        assert_eq!(steam_match(&search, "ABZÛ™"), Some(384190));
        assert_eq!(steam_match(&search, "ABZU Deluxe"), None);
        assert_eq!(steam_match(&json!({}), "ABZÛ"), None);
    }

    #[test]
    fn reads_steam_details() {
        let data = json!({
            "short_description": "A &quot;beautiful&quot; underwater adventure.",
            "screenshots": [ { "path_full": "https://shared.akamai.steamstatic.com/a.jpg" } ],
            "movies": [ { "thumbnail": "https://shared.akamai.steamstatic.com/m.jpg" } ]
        });
        let media = parse_steam_details(384190, &data, "ABZÛ");
        assert_eq!(
            media.description.as_deref(),
            Some("A \"beautiful\" underwater adventure.")
        );
        assert_eq!(media.screenshot_urls.len(), 1);
        assert_eq!(
            media.trailer_thumbnail,
            Some(Some(
                "https://shared.akamai.steamstatic.com/m.jpg".to_string()
            ))
        );
    }

    #[test]
    fn merge_prefers_epic_and_fills_gaps_from_steam() {
        let epic = EpicMedia {
            description: Some("From Epic".into()),
            screenshot_urls: vec![],
            video_poster: None,
        };
        let steam = SteamMedia {
            app_id: 7,
            description: Some("From Steam".into()),
            screenshot_urls: vec!["https://s/1.jpg".into()],
            trailer_thumbnail: Some(None),
        };
        let out = merge(Some(("abzu".into(), epic)), Some(steam));
        assert_eq!(out.description.as_deref(), Some("From Epic"));
        assert_eq!(out.screenshot_urls, vec!["https://s/1.jpg"]);
        assert_eq!(
            out.trailer,
            Some(EgsTrailer {
                thumbnail_url: None,
                page_url: "https://store.steampowered.com/app/7/".into()
            })
        );
        assert_eq!(out.sources, vec!["Epic Games Store", "Steam"]);
    }

    #[test]
    fn merge_uses_epic_trailer_and_nothing_means_no_sources() {
        let epic = EpicMedia {
            description: None,
            screenshot_urls: vec![],
            video_poster: Some(Some("https://p.jpg".into())),
        };
        let out = merge(Some(("abzu".into(), epic)), None);
        assert_eq!(
            out.trailer.map(|t| t.page_url),
            Some("https://store.epicgames.com/p/abzu".into())
        );
        assert_eq!(merge(None, None), EgsExtraDetails::default());
    }
}
