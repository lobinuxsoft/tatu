//! "Reportar un problema": builds the link that opens a pre-filled GitHub
//! issue in the user's browser. Tatu sends nothing by itself; the user reads
//! and edits the text in Tatu first, and publishes it on GitHub (or doesn't).
//!
//! The repository is public and `state.json` holds API keys and store tokens,
//! so every text that goes into the link passes through [`Scrubber`] first:
//! it removes what Tatu knows is private (the stored values, the user's home
//! and name) and anything that merely looks like it (tokens, Steam ids,
//! e-mails), which covers a key pasted into Settings but never saved.

use std::path::Path;

use regex::{Captures, Regex};
use tatu_updater::InstallKind;

use crate::state::AppState;

/// `.github/ISSUE_TEMPLATE/bug_report.yml`; the query parameters below are
/// the ids of its fields.
const NEW_ISSUE: &str = "https://github.com/lobinuxsoft/tatu/issues/new?template=bug_report.yml";

const HIDDEN: &str = "[oculto]";
const CUT: &str = " […]";

/// How much of the link each field may take, once percent-encoded. GitHub
/// answers 414 to a request line over 8 KB, so all of it together with
/// [`NEW_ISSUE`] stays well below that.
const MAX_TITLE: usize = 400;
const MAX_DESCRIPTION: usize = 4000;
const MAX_ENVIRONMENT: usize = 900;
const MAX_ERRORS: usize = 1800;

/// The title is the first line of the description, up to this many characters.
const TITLE_CHARS: usize = 80;

/// Account names that say nothing about who the user is (Steam Deck and Wine
/// defaults). Hiding them would only garble "Steam Deck" and the like.
const GENERIC_USERS: &[&str] = &[
    "deck",
    "steamuser",
    "steam",
    "user",
    "root",
    "linux",
    "tatu",
];

/// Removes private data from a text. Building it fails rather than skipping a
/// pattern, so a report can never go out half checked.
pub struct Scrubber {
    /// Exact private values, longest first.
    literals: Vec<(String, &'static str)>,
    names: Vec<Regex>,
    patterns: Vec<(Regex, &'static str)>,
    blob: Regex,
}

impl Scrubber {
    /// `home` and `user` are the ones of whoever runs Tatu.
    pub fn new(
        state: &AppState,
        home: Option<&Path>,
        user: Option<&str>,
    ) -> Result<Self, regex::Error> {
        let mut literals = Vec::new();
        for secret in private_values(state) {
            let encoded = urlencoding::encode(&secret).into_owned();
            if encoded != secret {
                literals.push((encoded, HIDDEN));
            }
            literals.push((secret, HIDDEN));
        }
        if let Some(home) = home {
            // The home as configured and as mounted: Bazzite's /home is a
            // link to /var/home, and errors carry either.
            let real = home.canonicalize().ok();
            for path in [Some(home.to_path_buf()), real].into_iter().flatten() {
                let path = path.display().to_string();
                if path.len() > 3 {
                    literals.push((path.replace('\\', "\\\\"), "~"));
                    literals.push((path, "~"));
                }
            }
        }
        literals.sort_by_key(|(text, _)| std::cmp::Reverse(text.len()));
        literals.dedup();

        let bot_account = state.pcgw_username.split('@').next();
        let home_name = home.and_then(Path::file_name).and_then(|n| n.to_str());
        let names = [user, home_name, bot_account]
            .into_iter()
            .flatten()
            .map(str::trim)
            .filter(|n| n.chars().count() >= 3)
            .filter(|n| !GENERIC_USERS.contains(&n.to_lowercase().as_str()))
            .map(|n| Regex::new(&format!(r"(?i)(?:\b|_){}(?:\b|_)", regex::escape(n))))
            .collect::<Result<_, _>>()?;

        let patterns = [
            // Homes of anyone, also when they aren't the current user's.
            (r#"(?:/var)?/home/[^/\s:"'<>]+"#, "~"),
            (r#"(?i)\b[a-z]:[\\/]+Users[\\/]+[^\\/:"'<>|\r\n]+"#, "~"),
            (r#"(/media)/[^/\s:"'<>]+"#, "${1}/[oculto]"),
            // Steam ids, in their three spellings and as a folder name.
            (r"7656119\d{10}", HIDDEN),
            (r"\[U:1:\d+\]", HIDDEN),
            (r"STEAM_\d:\d:\d+", HIDDEN),
            (r"(userdata[\\/]+)\d+", "${1}[oculto]"),
            (r"[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}", HIDDEN),
            // `name=value`, `"name": "value"` and auth headers.
            (
                r#"(?i)((?:api[_-]?key|token|password|passwd|secret|cookie|authorization[_-]?code|[?&](?:key|code|sid))["']?\s*[=:]\s*["']?)[^\s"'&,;<>]+"#,
                "${1}[oculto]",
            ),
            (r"(?i)\b(bearer|basic)\s+[A-Za-z0-9._~+/=-]{16,}", "${1} [oculto]"),
        ]
        .into_iter()
        .map(|(re, with)| Ok((Regex::new(re)?, with)))
        .collect::<Result<_, regex::Error>>()?;

        Ok(Self {
            literals,
            names,
            patterns,
            blob: Regex::new(r"[A-Za-z0-9_-]{32,}")?,
        })
    }

    pub fn scrub(&self, text: &str) -> String {
        let mut out = text.to_string();
        for (literal, with) in &self.literals {
            out = out.replace(literal, with);
        }
        for (pattern, with) in &self.patterns {
            out = pattern.replace_all(&out, *with).into_owned();
        }
        // API keys, OAuth tokens and JWTs are all long runs without a space.
        // A long file name can look the same; it only goes when it has a
        // digit, or no separator at all.
        out = self
            .blob
            .replace_all(&out, |found: &Captures| {
                let run = found.get(0).map_or("", |m| m.as_str());
                let digit = run.contains(|c: char| c.is_ascii_digit());
                if digit || !run.contains(['-', '_']) {
                    HIDDEN.to_string()
                } else {
                    run.to_string()
                }
            })
            .into_owned();
        for name in &self.names {
            out = name.replace_all(&out, HIDDEN).into_owned();
        }
        out
    }
}

/// Everything in `state.json` that identifies the user or opens an account.
fn private_values(state: &AppState) -> Vec<String> {
    // Destructured with no `..` so that a new token field doesn't compile
    // until it's dealt with here.
    let gog = state.gog_tokens.iter().flat_map(|t| {
        let crate::gog_account::GogTokens {
            access_token,
            refresh_token,
        } = t;
        [access_token, refresh_token]
    });
    let egs = state.egs_tokens.iter().flat_map(|t| {
        let crate::egs_account::EgsTokens {
            access_token,
            refresh_token,
            account_id,
        } = t;
        [access_token, refresh_token, account_id]
    });
    [
        &state.steam_api_key,
        &state.steam_id,
        &state.steamgriddb_api_key,
        &state.pcgw_username,
        &state.pcgw_bot_password,
    ]
    .into_iter()
    .chain(gog)
    .chain(egs)
    .map(|v| v.trim().to_string())
    .filter(|v| v.len() >= 4)
    .collect()
}

/// What the report says about this computer: enough to reproduce a problem,
/// nothing that tells whose it is.
pub fn environment(version: &str, install: &InstallKind) -> String {
    let install = match install {
        InstallKind::AppImage { .. } => "AppImage",
        InstallKind::Archive { .. } => "archivo comprimido",
        InstallKind::Unsupported { .. } => "compilado a mano",
    };
    let mut lines = vec![
        format!("- Tatu: {version} ({install})"),
        format!("- Sistema: {} ({})", os_name(), std::env::consts::ARCH),
    ];
    #[cfg(target_os = "linux")]
    {
        let var = |name| std::env::var(name).ok().filter(|v| !v.trim().is_empty());
        let desktop: Vec<String> = [var("XDG_CURRENT_DESKTOP"), var("XDG_SESSION_TYPE")]
            .into_iter()
            .flatten()
            .collect();
        if !desktop.is_empty() {
            lines.push(format!("- Escritorio: {}", desktop.join(", ")));
        }
    }
    if let Ok(webview) = tauri::webview_version() {
        lines.push(format!("- WebView: {webview}"));
    }
    lines.join("\n")
}

#[cfg(not(windows))]
fn os_name() -> String {
    std::fs::read_to_string("/etc/os-release")
        .ok()
        .and_then(|text| pretty_name(&text))
        .unwrap_or_else(|| std::env::consts::OS.to_string())
}

/// Windows 11 still calls itself "Windows 10" in `ProductName`; the build
/// number is what tells them apart.
#[cfg(windows)]
fn os_name() -> String {
    let build: Option<String> = winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE)
        .open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion")
        .and_then(|key| key.get_value("CurrentBuild"))
        .ok();
    match build {
        Some(build) => {
            let eleven = build.parse::<u32>().is_ok_and(|b| b >= 22000);
            format!("Windows {} (build {build})", if eleven { 11 } else { 10 })
        }
        None => "Windows".into(),
    }
}

#[cfg(any(not(windows), test))]
fn pretty_name(os_release: &str) -> Option<String> {
    let value = os_release
        .lines()
        .find_map(|line| line.strip_prefix("PRETTY_NAME="))?;
    let value = value.trim().trim_matches(['"', '\'']);
    (!value.is_empty()).then(|| value.to_string())
}

/// The link that opens GitHub's form with these texts in it, and whether
/// something had to be shortened to fit. Each text must be scrubbed already.
pub fn issue_url(description: &str, environment: &str, errors: &str) -> (String, bool) {
    let title: String = description
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default()
        .chars()
        .take(TITLE_CHARS)
        .collect();
    let mut url = NEW_ISSUE.to_string();
    let mut shortened = false;
    for (field, text, max) in [
        ("title", format!("[Bug]: {title}").as_str(), MAX_TITLE),
        ("description", description, MAX_DESCRIPTION),
        ("environment", environment, MAX_ENVIRONMENT),
        ("logs", errors, MAX_ERRORS),
    ] {
        let text = text.trim();
        if text.is_empty() {
            continue;
        }
        let (encoded, cut) = encode_up_to(text, max);
        shortened |= cut;
        url.push_str(&format!("&{field}={encoded}"));
    }
    (url, shortened)
}

/// Percent-encodes `text`, dropping the end when the result would be longer
/// than `max` bytes.
fn encode_up_to(text: &str, max: usize) -> (String, bool) {
    let whole = urlencoding::encode(text);
    if whole.len() <= max {
        return (whole.into_owned(), false);
    }
    let mark = urlencoding::encode(CUT);
    let mut out = String::new();
    for c in text.chars() {
        let mut buf = [0; 4];
        let encoded = urlencoding::encode(c.encode_utf8(&mut buf)).into_owned();
        if out.len() + encoded.len() + mark.len() > max {
            break;
        }
        out.push_str(&encoded);
    }
    out.push_str(&mark);
    (out, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::egs_account::EgsTokens;
    use crate::gog_account::GogTokens;

    const STEAM_KEY: &str = "0123456789ABCDEF0123456789ABCDEF";
    const SGDB_KEY: &str = "feedfacefeedfacefeedfacefeedface";
    const STEAM_ID: &str = "76561198000000042";
    const BOT_PASSWORD: &str = "tatu@p4ss&word";
    const GOG_ACCESS: &str = "gog-short-A";
    const GOG_REFRESH: &str = "gog-short-R";
    const EGS_ACCESS: &str = "eg1~abc.def";
    const EGS_REFRESH: &str = "eg1~ghi.jkl";
    const EGS_ACCOUNT: &str = "epic-acct";

    fn state() -> AppState {
        AppState {
            steam_api_key: STEAM_KEY.into(),
            steam_id: STEAM_ID.into(),
            steamgriddb_api_key: SGDB_KEY.into(),
            pcgw_username: "Mariela99@tatu".into(),
            pcgw_bot_password: BOT_PASSWORD.into(),
            gog_tokens: Some(GogTokens {
                access_token: GOG_ACCESS.into(),
                refresh_token: GOG_REFRESH.into(),
            }),
            egs_tokens: Some(EgsTokens {
                access_token: EGS_ACCESS.into(),
                refresh_token: EGS_REFRESH.into(),
                account_id: EGS_ACCOUNT.into(),
            }),
            ..AppState::default()
        }
    }

    fn scrubber() -> Scrubber {
        Scrubber::new(
            &state(),
            Some(Path::new("/srv/people/jperez")),
            Some("jperez"),
        )
        .unwrap()
    }

    /// The same, for someone who configured nothing: only the patterns work.
    fn bare() -> Scrubber {
        Scrubber::new(&AppState::default(), None, None).unwrap()
    }

    #[test]
    fn nothing_stored_survives_into_the_link() {
        let everything = format!(
            "GET /?key={STEAM_KEY} id {STEAM_ID} sgdb {SGDB_KEY} login Mariela99@tatu / mariela99 \
             {BOT_PASSWORD} {} {GOG_ACCESS} {GOG_REFRESH} {EGS_ACCESS} {EGS_REFRESH} \
             {EGS_ACCOUNT} /srv/people/jperez/juegos JPerez",
            urlencoding::encode(BOT_PASSWORD)
        );
        let s = scrubber();
        let clean = s.scrub(&everything);
        let (url, _) = issue_url(&clean, &clean, &clean);
        let decoded = urlencoding::decode(&url).unwrap().to_lowercase();
        for private in [
            STEAM_KEY,
            STEAM_ID,
            SGDB_KEY,
            "mariela99",
            BOT_PASSWORD,
            "p4ss",
            GOG_ACCESS,
            GOG_REFRESH,
            EGS_ACCESS,
            EGS_REFRESH,
            EGS_ACCOUNT,
            "jperez",
            "/srv/people",
        ] {
            let private = private.to_lowercase();
            assert!(!decoded.contains(&private), "{private} in {decoded}");
        }
        assert!(decoded.contains("~/juegos"));
    }

    #[test]
    fn hides_secrets_it_was_never_told_about() {
        let s = bare();
        for (text, private) in [
            (format!("clave {STEAM_KEY}"), STEAM_KEY),
            (format!("https://api/x?key={SGDB_KEY}&l=es"), SGDB_KEY),
            (
                "https://embed.gog.com/ok?origin=client&code=ab12Cd".into(),
                "ab12Cd",
            ),
            (r#"{"refresh_token": "abc.123"}"#.into(), "abc.123"),
            (r#"{"authorizationCode":"q1w2e3"}"#.into(), "q1w2e3"),
            ("password=hunter2".into(), "hunter2"),
            ("Authorization: Bearer abcdefgh.ijklmnop".into(), "ijklmnop"),
            (format!("perfil {STEAM_ID}"), STEAM_ID),
            ("[U:1:12345]".into(), "12345"),
            ("STEAM_0:1:777".into(), "777"),
            ("/x/Steam/userdata/4242/config".into(), "4242"),
            ("mail juana@example.com".into(), "juana"),
        ] {
            let clean = s.scrub(&text);
            assert!(!clean.contains(private), "{private} in {clean}");
            assert!(clean.contains(HIDDEN), "{clean}");
        }
    }

    #[test]
    fn homes_become_a_tilde_on_every_system() {
        let s = bare();
        assert_eq!(s.scrub("/home/ana/Juegos/x"), "~/Juegos/x");
        assert_eq!(s.scrub("/var/home/ana/Juegos/x"), "~/Juegos/x");
        assert_eq!(s.scrub(r"C:\Users\Ana Paz\AppData"), r"~\AppData");
        assert_eq!(s.scrub(r"C:\\Users\\Ana\\AppData"), r"~\\AppData");
        assert_eq!(
            s.scrub("/run/media/ana/CARTUCHO"),
            "/run/media/[oculto]/CARTUCHO"
        );
    }

    #[test]
    fn what_helps_to_reproduce_a_problem_stays() {
        let s = scrubber();
        for text in [
            "- Tatu: 0.23.0 (AppImage)\n- Sistema: Bazzite 43 (x86_64)\n- Escritorio: KDE, wayland",
            "gog_download_game: HTTP status 404, code: 404",
            "No pude leer /opt/juegos/appmanifest_220.acf (Permission denied)",
            "El tatú no abre: ¿qué hago?",
        ] {
            assert_eq!(s.scrub(text), text);
        }
        let deck = Scrubber::new(
            &AppState::default(),
            Some(Path::new("/home/deck")),
            Some("deck"),
        )
        .unwrap();
        assert_eq!(deck.scrub("Steam Deck, /home/deck/x"), "Steam Deck, ~/x");
    }

    #[test]
    fn environment_carries_no_paths() {
        let kind = InstallKind::AppImage {
            path: "/home/ana/.local/bin/Tatu.AppImage".into(),
        };
        let text = environment("0.23.0", &kind);
        assert!(text.starts_with("- Tatu: 0.23.0 (AppImage)\n- Sistema: "));
        assert!(!text.contains("/home") && !text.contains("ana/"), "{text}");
    }

    #[test]
    fn link_opens_the_form_with_its_own_fields() {
        let (url, shortened) = issue_url("\nNo abre\nsegunda línea & más", "- Tatu: 1", "");
        assert!(!shortened);
        assert_eq!(
            url,
            format!(
                "{NEW_ISSUE}&title=%5BBug%5D%3A%20No%20abre\
                 &description=No%20abre%0Asegunda%20l%C3%ADnea%20%26%20m%C3%A1s\
                 &environment=-%20Tatu%3A%201"
            )
        );
        let form = include_str!("../../.github/ISSUE_TEMPLATE/bug_report.yml");
        for id in ["description", "environment", "logs"] {
            assert!(form.contains(&format!("    id: {id}\n")), "{id}");
        }
    }

    #[test]
    fn a_long_report_still_fits() {
        let long = "ñandú 🦔 ".repeat(2000);
        let (url, shortened) = issue_url(&long, &long, &long);
        assert!(shortened);
        assert!(url.len() < 7500, "{}", url.len());
        let decoded = urlencoding::decode(&url).unwrap();
        assert_eq!(decoded.matches(CUT).count(), 3);
    }

    #[test]
    fn reads_the_distro_name() {
        assert_eq!(
            pretty_name("NAME=x\nPRETTY_NAME=\"Bazzite 43\"\nID=y"),
            Some("Bazzite 43".into())
        );
        assert_eq!(pretty_name("NAME=x"), None);
    }
}
