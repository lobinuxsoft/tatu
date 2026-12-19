//! Keeps the desktop's menu entry tied to the running window, with an icon.
//!
//! KDE and GNOME decide which `.desktop` file a window belongs to (and so
//! which icon its title bar and task bar show) by its Wayland app id or X11
//! `WM_CLASS`. The app names itself [`APP_ID`] before GTK starts (see
//! `main.rs`), so its window matches `com.lobinux.tatu-tracker.desktop`.
//!
//! That is only half of it: the entry's `Icon` has to load too. `--install`
//! used to point it at `~/.local/share/icons/com.lobinux.tatu-tracker.png`
//! but never managed to copy the file there (inside the AppImage that name
//! is a symlink, and extracting it alone leaves it dangling), so the title
//! bar and task bar showed an empty icon. [`repair_menu_entries`] now puts
//! the app's own icon in the user's icon theme on every start, which also
//! swaps in a new icon after an update, and points the entries that start
//! this AppImage at it.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::InstallKind;

/// The id the app's windows carry: Tauri's `identifier`, which is also the
/// name `--install` gives the menu entry (`<APP_ID>.desktop`) and the name
/// of its icon in the theme.
pub const APP_ID: &str = "com.lobinux.tatu-tracker";

const GROUP: &str = "[Desktop Entry]";
const CLASS_KEY: &str = "StartupWMClass";
const ICON_KEY: &str = "Icon";

/// What [`repair_menu_entries`] changed.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Repaired {
    /// Menu entries rewritten.
    pub entries: Vec<PathBuf>,
    /// Icon files written (missing or different from the app's own).
    pub icons: Vec<PathBuf>,
}

/// For an AppImage install: in every menu entry under the user's
/// applications folder whose `Exec` starts this AppImage, sets
/// `StartupWMClass=APP_ID` and, unless the user picked another icon,
/// `Icon=APP_ID`; then, if any entry starts this AppImage, writes `icons`
/// (`(size, png)` pairs) into the user's `hicolor` theme as `APP_ID.png`.
/// Entries that start something else are never touched, and with no entry
/// for this AppImage nothing is written at all. Failures are skipped: a
/// menu entry is never worth an error.
pub fn repair_menu_entries(kind: &InstallKind, icons: &[(u32, &[u8])]) -> Repaired {
    let InstallKind::AppImage { path } = kind else {
        return Repaired::default();
    };
    let Some(data) = data_home() else {
        return Repaired::default();
    };
    repair_in(&data, path, icons)
}

/// `$XDG_DATA_HOME`, or `~/.local/share`.
fn data_home() -> Option<PathBuf> {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
}

fn repair_in(data: &Path, appimage: &Path, icons: &[(u32, &[u8])]) -> Repaired {
    let mut out = Repaired::default();
    let Ok(entries) = fs::read_dir(data.join("applications")) else {
        return out;
    };
    let mut ours = false;
    for entry in entries.flatten() {
        let file = entry.path();
        if file.extension().is_none_or(|e| e != "desktop") || !file.is_file() {
            continue;
        }
        let Ok(text) = fs::read_to_string(&file) else {
            continue;
        };
        match fixed_entry(&text, appimage) {
            Fix::NotOurs => {}
            Fix::Unchanged => ours = true,
            Fix::Changed(fixed) => {
                ours = true;
                if write_replacing(&file, fixed.as_bytes()).is_ok() {
                    out.entries.push(file);
                }
            }
        }
    }
    if ours {
        for (size, png) in icons {
            let file = icon_path(data, *size);
            if fs::read(&file).is_ok_and(|have| have == *png) {
                continue;
            }
            let written = file
                .parent()
                .is_some_and(|dir| fs::create_dir_all(dir).is_ok())
                && write_replacing(&file, png).is_ok();
            if written {
                out.icons.push(file);
            }
        }
    }
    out
}

/// Where the theme looks for the app's icon at `size` pixels.
pub fn icon_path(data: &Path, size: u32) -> PathBuf {
    data.join(format!("icons/hicolor/{size}x{size}/apps/{APP_ID}.png"))
}

/// Writes next to `file` and renames over it, so a crash never leaves a
/// half-written file.
fn write_replacing(file: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut tmp = file.as_os_str().to_os_string();
    tmp.push(".tatu-tmp");
    let tmp = PathBuf::from(tmp);
    fs::write(&tmp, bytes)?;
    if let Ok(meta) = fs::metadata(file) {
        let _ = fs::set_permissions(&tmp, meta.permissions());
    }
    fs::rename(&tmp, file).inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })
}

/// What [`fixed_entry`] makes of a menu entry.
#[derive(Debug, PartialEq, Eq)]
pub enum Fix {
    /// Its `Exec` starts something other than this AppImage.
    NotOurs,
    /// It starts this AppImage and already says everything.
    Unchanged,
    /// It starts this AppImage; this is the corrected text.
    Changed(String),
}

/// `text` with `StartupWMClass=APP_ID` and, where the current icon can't be
/// a choice of the user's, `Icon=APP_ID` in its `[Desktop Entry]` group,
/// if that group's `Exec` starts `appimage`.
pub fn fixed_entry(text: &str, appimage: &Path) -> Fix {
    let lines: Vec<String> = text.lines().map(str::to_string).collect();
    let Some(start) = lines.iter().position(|l| l.trim() == GROUP) else {
        return Fix::NotOurs;
    };
    let (head, after) = lines.split_at(start + 1);
    let end = after
        .iter()
        .position(|l| l.trim_start().starts_with('['))
        .unwrap_or(after.len());
    let (group, tail) = after.split_at(end);
    let Some(exec) = group.iter().find_map(|l| value_of(l, "Exec")) else {
        return Fix::NotOurs;
    };
    if !execs(exec, appimage) {
        return Fix::NotOurs;
    }
    let icon_is_ours = match group.iter().find_map(|l| value_of(l, ICON_KEY)) {
        None => true,
        Some(icon) => ours_or_broken(icon),
    };

    let mut group: Vec<String> = group.to_vec();
    let mut changed = set_key(&mut group, CLASS_KEY, APP_ID);
    if icon_is_ours {
        changed |= set_key(&mut group, ICON_KEY, APP_ID);
    }
    if !changed {
        return Fix::Unchanged;
    }
    let mut out: Vec<String> = head.to_vec();
    out.extend(group);
    out.extend(tail.iter().cloned());
    let mut fixed = out.join("\n");
    if text.ends_with('\n') {
        fixed.push('\n');
    }
    Fix::Changed(fixed)
}

/// Whether an `Icon` value is ours to replace: empty, already the theme
/// name, a file that doesn't exist, or a file the installer named after the
/// app (its old place, which wouldn't follow a new icon after an update).
/// Anything else is a choice someone made, and stays.
fn ours_or_broken(icon: &str) -> bool {
    if icon.is_empty() || icon == APP_ID {
        return true;
    }
    let path = Path::new(icon);
    path.is_absolute() && (!path.is_file() || path.file_stem().is_some_and(|s| s == APP_ID))
}

/// Sets `key=value` in a group's lines: replaces the line if the key is
/// there with another value, otherwise adds it after the group's last
/// non-blank line (keeping any blank line before the next group). Returns
/// whether anything changed.
fn set_key(group: &mut Vec<String>, key: &str, value: &str) -> bool {
    let wanted = format!("{key}={value}");
    if let Some(line) = group.iter_mut().find(|l| value_of(l, key).is_some()) {
        if value_of(line, key) == Some(value) {
            return false;
        }
        *line = wanted;
        return true;
    }
    let at = group
        .iter()
        .rposition(|l| !l.trim().is_empty())
        .map_or(group.len(), |i| i + 1);
    group.insert(at, wanted);
    true
}

/// The value of `key=value` (spaces around `=` allowed); localized keys like
/// `Name[es]` don't count.
fn value_of<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let (k, v) = line.split_once('=')?;
    (k.trim() == key).then(|| v.trim())
}

/// Whether an `Exec` value's program is `appimage`, quoted or not. Paths
/// count as the same if they lead to the same file: on Fedora Atomic and
/// Bazzite `/home` is a symlink to `/var/home`, and `$APPIMAGE` holds the
/// resolved path while the menu entry says `/home/...`.
fn execs(exec: &str, appimage: &Path) -> bool {
    let exec = exec.trim_start();
    let program = if let Some(rest) = exec.strip_prefix('"') {
        // Exec quoting escapes `"`, `` ` ``, `$` and `\` with a backslash.
        let mut out = String::new();
        let mut chars = rest.chars();
        while let Some(c) = chars.next() {
            match c {
                '"' => break,
                '\\' => out.extend(chars.next()),
                c => out.push(c),
            }
        }
        out
    } else {
        exec.split_whitespace().next().unwrap_or("").to_string()
    };
    same_file(Path::new(&program), appimage)
}

fn same_file(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const APPIMAGE: &str = "/home/u/.local/bin/Tatu_0.20.0_x86_64.AppImage";
    const OLD_ICON: &str = "/home/u/.local/share/icons/com.lobinux.tatu-tracker.png";

    fn entry(exec: &str, icon: &str, extra: &str) -> String {
        format!("[Desktop Entry]\nName=Tatu\nExec={exec}\nIcon={icon}\nType=Application\n{extra}")
    }

    fn fixed(text: &str) -> String {
        match fixed_entry(text, Path::new(APPIMAGE)) {
            Fix::Changed(t) => t,
            other => panic!("expected a change, got {other:?}"),
        }
    }

    #[test]
    fn fixes_class_and_missing_icon_for_this_appimage() {
        // What the user's PC had: the class missing, the icon file absent.
        let text = entry(&format!("\"{APPIMAGE}\" --run"), OLD_ICON, "");
        let out = fixed(&text);
        assert_eq!(
            out,
            entry(
                &format!("\"{APPIMAGE}\" --run"),
                APP_ID,
                &format!("StartupWMClass={APP_ID}\n")
            )
        );
        // Running it again changes nothing.
        assert_eq!(fixed_entry(&out, Path::new(APPIMAGE)), Fix::Unchanged);
    }

    #[test]
    fn unquoted_exec_counts_too() {
        let text = entry(&format!("{APPIMAGE} --run"), APP_ID, "");
        assert!(matches!(
            fixed_entry(&text, Path::new(APPIMAGE)),
            Fix::Changed(_)
        ));
    }

    #[test]
    fn replaces_an_old_class() {
        let text = entry(
            APPIMAGE,
            APP_ID,
            "StartupWMClass=tatu-tracker\nTerminal=false\n",
        );
        assert_eq!(
            fixed(&text),
            entry(
                APPIMAGE,
                APP_ID,
                &format!("StartupWMClass={APP_ID}\nTerminal=false\n")
            )
        );
    }

    #[test]
    fn adds_an_icon_when_there_is_none() {
        let text = format!("[Desktop Entry]\nName=Tatu\nExec={APPIMAGE}\n");
        assert_eq!(
            fixed(&text),
            format!(
                "[Desktop Entry]\nName=Tatu\nExec={APPIMAGE}\nStartupWMClass={APP_ID}\nIcon={APP_ID}\n"
            )
        );
    }

    #[test]
    fn keeps_an_icon_someone_chose() {
        let dir = tempfile::tempdir().unwrap();
        let mine = dir.path().join("my-armadillo.png");
        fs::write(&mine, b"png").unwrap();
        for icon in ["steam", mine.to_str().unwrap()] {
            let out = fixed(&entry(APPIMAGE, icon, ""));
            assert!(out.contains(&format!("\nIcon={icon}\n")), "{out}");
        }
    }

    #[test]
    fn replaces_an_existing_icon_named_after_the_app() {
        // The old installer's place: it wouldn't follow a new icon.
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join(format!("{APP_ID}.png"));
        fs::write(&old, b"png").unwrap();
        let out = fixed(&entry(APPIMAGE, old.to_str().unwrap(), ""));
        assert!(out.contains(&format!("\nIcon={APP_ID}\n")), "{out}");
    }

    #[test]
    fn leaves_other_apps_alone() {
        let text = entry("/usr/bin/firefox %u", OLD_ICON, "");
        assert_eq!(fixed_entry(&text, Path::new(APPIMAGE)), Fix::NotOurs);
        let other = entry("/home/u/.local/bin/Tatu_old.AppImage --run", OLD_ICON, "");
        assert_eq!(fixed_entry(&other, Path::new(APPIMAGE)), Fix::NotOurs);
    }

    #[test]
    fn only_the_main_group_is_read_and_changed() {
        let text = format!(
            "# comment\n[Desktop Entry]\nName=Tatu\nExec=\"{APPIMAGE}\" --run\n\n[Desktop Action Uninstall]\nExec=\"{APPIMAGE}\" --uninstall\nIcon=x\n"
        );
        assert_eq!(
            fixed(&text),
            format!(
                "# comment\n[Desktop Entry]\nName=Tatu\nExec=\"{APPIMAGE}\" --run\nStartupWMClass={APP_ID}\nIcon={APP_ID}\n\n[Desktop Action Uninstall]\nExec=\"{APPIMAGE}\" --uninstall\nIcon=x\n"
            )
        );
        // An action that runs the AppImage doesn't make the entry ours.
        let action_only = format!(
            "[Desktop Entry]\nName=Other\nExec=/usr/bin/other\n\n[Desktop Action X]\nExec={APPIMAGE}\n"
        );
        assert_eq!(fixed_entry(&action_only, Path::new(APPIMAGE)), Fix::NotOurs);
    }

    #[cfg(unix)]
    #[test]
    fn a_path_through_a_symlink_is_the_same_appimage() {
        // Bazzite: the entry says /home/..., $APPIMAGE says /var/home/...
        let root = tempfile::tempdir().unwrap();
        let real = root.path().join("var/home/u/.local/bin");
        fs::create_dir_all(&real).unwrap();
        let appimage = real.join("Tatu.AppImage");
        fs::write(&appimage, b"elf").unwrap();
        std::os::unix::fs::symlink(root.path().join("var/home"), root.path().join("home")).unwrap();
        let via_link = root.path().join("home/u/.local/bin/Tatu.AppImage");

        let text = entry(&format!("\"{}\" --run", via_link.display()), APP_ID, "");
        assert!(matches!(fixed_entry(&text, &appimage), Fix::Changed(_)));
    }

    #[test]
    fn repairs_matching_entries_and_installs_the_icon() {
        let data = tempfile::tempdir().unwrap();
        let apps = data.path().join("applications");
        fs::create_dir_all(&apps).unwrap();
        let ours = apps.join(format!("{APP_ID}.desktop"));
        let renamed = apps.join("tatu.desktop");
        let other = apps.join("firefox.desktop");
        let not_desktop = apps.join("notes.txt");
        fs::write(&ours, entry(&format!("\"{APPIMAGE}\" --run"), OLD_ICON, "")).unwrap();
        fs::write(&renamed, entry(APPIMAGE, OLD_ICON, "")).unwrap();
        fs::write(&other, entry("/usr/bin/firefox", OLD_ICON, "")).unwrap();
        fs::write(&not_desktop, entry(APPIMAGE, OLD_ICON, "")).unwrap();

        let icons: [(u32, &[u8]); 2] = [(32, b"small"), (256, b"big")];
        let mut got = repair_in(data.path(), Path::new(APPIMAGE), &icons);
        got.entries.sort();
        let mut expected = vec![ours.clone(), renamed.clone()];
        expected.sort();
        assert_eq!(got.entries, expected);
        assert_eq!(
            got.icons,
            vec![icon_path(data.path(), 32), icon_path(data.path(), 256)]
        );
        assert_eq!(fs::read(icon_path(data.path(), 256)).unwrap(), b"big");
        for f in [&ours, &renamed] {
            let text = fs::read_to_string(f).unwrap();
            assert!(text.contains(&format!("StartupWMClass={APP_ID}")));
            assert!(text.contains(&format!("\nIcon={APP_ID}\n")));
        }
        assert!(!fs::read_to_string(&other).unwrap().contains(CLASS_KEY));
        assert!(
            !fs::read_to_string(&not_desktop)
                .unwrap()
                .contains(CLASS_KEY)
        );
        // No temp files left behind, and a second pass is a no-op.
        assert_eq!(fs::read_dir(&apps).unwrap().count(), 4);
        assert_eq!(
            repair_in(data.path(), Path::new(APPIMAGE), &icons),
            Repaired::default()
        );

        // A new icon after an update replaces the installed one.
        let newer: [(u32, &[u8]); 1] = [(256, b"redesign")];
        let got = repair_in(data.path(), Path::new(APPIMAGE), &newer);
        assert_eq!(got.icons, vec![icon_path(data.path(), 256)]);
        assert_eq!(fs::read(icon_path(data.path(), 256)).unwrap(), b"redesign");
    }

    #[test]
    fn writes_nothing_without_an_entry_for_this_appimage() {
        let data = tempfile::tempdir().unwrap();
        let apps = data.path().join("applications");
        fs::create_dir_all(&apps).unwrap();
        fs::write(
            apps.join("firefox.desktop"),
            entry("/usr/bin/firefox", "x", ""),
        )
        .unwrap();
        let icons: [(u32, &[u8]); 1] = [(256, b"big")];
        assert_eq!(
            repair_in(data.path(), Path::new(APPIMAGE), &icons),
            Repaired::default()
        );
        assert!(!data.path().join("icons").exists());
    }

    #[test]
    fn only_appimage_installs_are_repaired() {
        let kind = InstallKind::Unsupported { reason: "x".into() };
        assert_eq!(repair_menu_entries(&kind, &[]), Repaired::default());
    }
}
