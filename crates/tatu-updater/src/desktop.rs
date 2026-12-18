//! Keeps the desktop's menu entry tied to the running window.
//!
//! KDE and GNOME decide which `.desktop` file a window belongs to (and so
//! which icon its title bar and task bar show) by its Wayland app id or X11
//! `WM_CLASS`. Tatu's window used to carry the binary's name,
//! `tatu-tracker`, while its menu entry is `com.lobinux.tatu-tracker.desktop`
//! with no `StartupWMClass`, so nothing matched: a copy opened from the menu
//! could still be paired through the launch itself, but the copy the updater
//! starts on its own could not, and KWin fell back to its generic icon.
//!
//! The app now names itself [`APP_ID`] before GTK starts (see `main.rs`), and
//! [`repair_menu_entries`] makes the menu entries that start this AppImage say
//! so too, for installs whose entry was written before this fix.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::InstallKind;

/// The id the app's windows carry: Tauri's `identifier`, which is also the
/// name `--install` gives the menu entry (`<APP_ID>.desktop`).
pub const APP_ID: &str = "com.lobinux.tatu-tracker";

const GROUP: &str = "[Desktop Entry]";
const KEY: &str = "StartupWMClass";

/// For an AppImage install, sets `StartupWMClass=APP_ID` in every menu entry
/// under the user's applications folder whose `Exec` starts this AppImage.
/// Entries that start something else are never touched. Returns the entries
/// it changed; failures are skipped, a menu entry is never worth an error.
pub fn repair_menu_entries(kind: &InstallKind) -> Vec<PathBuf> {
    let InstallKind::AppImage { path } = kind else {
        return Vec::new();
    };
    let Some(dir) = applications_dir() else {
        return Vec::new();
    };
    repair_in(&dir, path)
}

/// `$XDG_DATA_HOME/applications`, or `~/.local/share/applications`.
fn applications_dir() -> Option<PathBuf> {
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))?;
    Some(data.join("applications"))
}

fn repair_in(dir: &Path, appimage: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut changed = Vec::new();
    for entry in entries.flatten() {
        let file = entry.path();
        if file.extension().is_none_or(|e| e != "desktop") || !file.is_file() {
            continue;
        }
        let Ok(text) = fs::read_to_string(&file) else {
            continue;
        };
        if let Some(fixed) = with_wm_class(&text, appimage)
            && write_replacing(&file, &fixed).is_ok()
        {
            changed.push(file);
        }
    }
    changed
}

/// Writes next to `file` and renames over it, so a crash never leaves a
/// half-written menu entry.
fn write_replacing(file: &Path, text: &str) -> io::Result<()> {
    let mut tmp = file.as_os_str().to_os_string();
    tmp.push(".tatu-tmp");
    let tmp = PathBuf::from(tmp);
    fs::write(&tmp, text)?;
    if let Ok(meta) = fs::metadata(file) {
        let _ = fs::set_permissions(&tmp, meta.permissions());
    }
    fs::rename(&tmp, file).inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })
}

/// `text` with `StartupWMClass=APP_ID` in its `[Desktop Entry]` group, if
/// that group's `Exec` starts `appimage` and doesn't already say so. `None`
/// when there is nothing to change.
pub fn with_wm_class(text: &str, appimage: &Path) -> Option<String> {
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.iter().position(|l| l.trim() == GROUP)?;
    let end = lines[start + 1..]
        .iter()
        .position(|l| l.trim_start().starts_with('['))
        .map_or(lines.len(), |i| start + 1 + i);
    let group = &lines[start + 1..end];

    let exec = group.iter().find_map(|l| value_of(l, "Exec"))?;
    if !execs(exec, appimage) {
        return None;
    }

    let wanted = format!("{KEY}={APP_ID}");
    let mut out: Vec<String> = Vec::with_capacity(lines.len() + 1);
    out.extend(lines[..=start].iter().map(|l| l.to_string()));
    match group.iter().position(|l| value_of(l, KEY).is_some()) {
        Some(i) if value_of(group[i], KEY) == Some(APP_ID) => return None,
        // Someone set it to the old class: point it at the current one.
        Some(i) => {
            for (j, l) in group.iter().enumerate() {
                out.push(if j == i {
                    wanted.clone()
                } else {
                    l.to_string()
                });
            }
        }
        None => {
            // After the group's last non-blank line, keeping any blank line
            // that separates it from the next group.
            let last = group.iter().rposition(|l| !l.trim().is_empty());
            for (j, l) in group.iter().enumerate() {
                out.push(l.to_string());
                if Some(j) == last {
                    out.push(wanted.clone());
                }
            }
            if last.is_none() {
                out.push(wanted.clone());
            }
        }
    }
    out.extend(lines[end..].iter().map(|l| l.to_string()));
    let mut fixed = out.join("\n");
    if text.ends_with('\n') {
        fixed.push('\n');
    }
    Some(fixed)
}

/// The value of `key=value` (spaces around `=` allowed); localized keys like
/// `Name[es]` don't count.
fn value_of<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let (k, v) = line.split_once('=')?;
    (k.trim() == key).then(|| v.trim())
}

/// Whether an `Exec` value's program is `appimage`, quoted or not.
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
    Path::new(&program) == appimage
}

#[cfg(test)]
mod tests {
    use super::*;

    const APPIMAGE: &str = "/home/u/.local/bin/Tatu_0.20.0_x86_64.AppImage";

    fn entry(exec: &str, extra: &str) -> String {
        format!(
            "[Desktop Entry]\nName=Tatu\nExec={exec}\nIcon=/home/u/.local/share/icons/{APP_ID}.png\nType=Application\n{extra}"
        )
    }

    #[test]
    fn adds_the_class_to_an_entry_for_this_appimage() {
        let text = entry(&format!("\"{APPIMAGE}\" --run"), "");
        let fixed = with_wm_class(&text, Path::new(APPIMAGE)).unwrap();
        assert_eq!(fixed, format!("{text}StartupWMClass={APP_ID}\n"));
        // Running it again changes nothing.
        assert_eq!(with_wm_class(&fixed, Path::new(APPIMAGE)), None);
    }

    #[test]
    fn unquoted_exec_counts_too() {
        let text = entry(&format!("{APPIMAGE} --run"), "");
        assert!(with_wm_class(&text, Path::new(APPIMAGE)).is_some());
    }

    #[test]
    fn replaces_an_old_class() {
        let text = entry(APPIMAGE, "StartupWMClass=tatu-tracker\nTerminal=false\n");
        let fixed = with_wm_class(&text, Path::new(APPIMAGE)).unwrap();
        assert_eq!(
            fixed,
            entry(
                APPIMAGE,
                &format!("StartupWMClass={APP_ID}\nTerminal=false\n")
            )
        );
    }

    #[test]
    fn leaves_other_apps_alone() {
        let text = entry("/usr/bin/firefox %u", "");
        assert_eq!(with_wm_class(&text, Path::new(APPIMAGE)), None);
        let other = entry("/home/u/.local/bin/Tatu_old.AppImage --run", "");
        assert_eq!(with_wm_class(&other, Path::new(APPIMAGE)), None);
    }

    #[test]
    fn only_the_main_group_is_read_and_changed() {
        let text = format!(
            "# comment\n[Desktop Entry]\nName=Tatu\nExec=\"{APPIMAGE}\" --run\n\n[Desktop Action Uninstall]\nExec=\"{APPIMAGE}\" --uninstall\n"
        );
        let fixed = with_wm_class(&text, Path::new(APPIMAGE)).unwrap();
        assert_eq!(
            fixed,
            format!(
                "# comment\n[Desktop Entry]\nName=Tatu\nExec=\"{APPIMAGE}\" --run\nStartupWMClass={APP_ID}\n\n[Desktop Action Uninstall]\nExec=\"{APPIMAGE}\" --uninstall\n"
            )
        );
        // An action that runs the AppImage doesn't make the entry ours.
        let action_only = format!(
            "[Desktop Entry]\nName=Other\nExec=/usr/bin/other\n\n[Desktop Action X]\nExec={APPIMAGE}\n"
        );
        assert_eq!(with_wm_class(&action_only, Path::new(APPIMAGE)), None);
    }

    #[test]
    fn repairs_only_matching_files_in_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        let ours = dir.path().join(format!("{APP_ID}.desktop"));
        let renamed = dir.path().join("tatu.desktop");
        let other = dir.path().join("firefox.desktop");
        let not_desktop = dir.path().join("notes.txt");
        fs::write(&ours, entry(&format!("\"{APPIMAGE}\" --run"), "")).unwrap();
        fs::write(&renamed, entry(APPIMAGE, "")).unwrap();
        fs::write(&other, entry("/usr/bin/firefox", "")).unwrap();
        fs::write(&not_desktop, entry(APPIMAGE, "")).unwrap();

        let mut changed = repair_in(dir.path(), Path::new(APPIMAGE));
        changed.sort();
        let mut expected = vec![ours.clone(), renamed.clone()];
        expected.sort();
        assert_eq!(changed, expected);
        for f in [&ours, &renamed] {
            assert!(
                fs::read_to_string(f)
                    .unwrap()
                    .contains(&format!("StartupWMClass={APP_ID}"))
            );
        }
        assert!(!fs::read_to_string(&other).unwrap().contains(KEY));
        assert!(!fs::read_to_string(&not_desktop).unwrap().contains(KEY));
        // No temp files left behind, and a second pass is a no-op.
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 4);
        assert!(repair_in(dir.path(), Path::new(APPIMAGE)).is_empty());
    }

    #[test]
    fn only_appimage_installs_are_repaired() {
        let kind = InstallKind::Unsupported { reason: "x".into() };
        assert!(repair_menu_entries(&kind).is_empty());
    }
}
