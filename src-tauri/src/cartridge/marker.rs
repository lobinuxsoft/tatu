use std::fs;
use std::path::Path;

use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};

use crate::drm::Preservability;

/// Filename of the marker Tatu writes at a cartridge's root once it has been
/// formatted (#194). No paths inside it — Linux and Windows resolve the
/// Steam library path for the same physical drive differently, so baking one
/// in would go stale the first time the drive moves between platforms.
pub const MARKER_FILENAME: &str = ".tatu-cartridge.json";

pub const MARKER_FORMAT_VERSION: u32 = 1;

/// Volume label every cartridge gets, always this exact string (leetspeak
/// for "GAME CARTRIDGE"). yaguarete_os's udev rule matches on it to
/// auto-run the cartridge launcher — obscure on purpose, though not a real
/// security boundary once this source is read; combined with the marker's
/// own checksum below it's enough to keep a random USB stick from ever
/// matching by accident.
pub const CARTRIDGE_LABEL: &str = "64M3_C4R7R1D63";

/// A Steam appid and a GOG product id are both plain `u64`s with no shared
/// namespace (same reasoning as `commands::window_cmd::DetailSource`) — in
/// practice GOG ids observed so far run 10 digits (1.1-2.0 billion) against
/// Steam appids still under 4 million, so a real collision is unlikely
/// today, but nothing enforces that. This field is the record of which
/// namespace `app_id` actually belongs to; it is NOT yet threaded through
/// every command that looks an app up by `app_id` alone (uninstall, install
/// polling, Goldberg injection) — those still assume global uniqueness,
/// same as before this field existed. Widening that lookup is separate
/// follow-up work, not done here.
///
/// 🔴 Learned the hard way, live (2026-08-30): this field must stay OUT of
/// `compute_checksum` below, same as `standalone`/`exe_path` already are.
/// It was briefly included there and instantly invalidated every marker
/// ever written before this field existed (`is_trustworthy()` recomputes
/// the checksum on every read, and old markers never hashed a `source`
/// suffix) — the cartridge stopped being recognized at all, straight into
/// the "format this drive" screen on a drive with real games already on
/// it. Never include newly-added `CartridgeApp` fields in the checksum
/// unless a full re-format is an acceptable cost for every drive already
/// in the wild.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AppSource {
    #[default]
    Steam,
    Gog,
    /// A `shortcuts.vdf` entry with no Steam listing at all (#236) —
    /// `app_id` here is Steam's own shortcut-id algorithm output
    /// (`CRC32(exe+name) | 0x80000000 | 0x02000000`, always ≥ 2^31), same
    /// collision reasoning as `Gog` above: distinct enough from both real
    /// Steam appids and observed GOG product ids in practice, not formally
    /// guaranteed unique.
    NonSteam,
    /// An Epic Games Store product downloaded via `egs_download` (#345) —
    /// `app_id` here is the SHA-256-derived id `egs_account::derive_app_id`
    /// produces, same "distinct enough in practice, not formally
    /// guaranteed unique" reasoning as `Gog` above.
    Egs,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CartridgeApp {
    pub app_id: u64,
    pub name: String,
    #[serde(default)]
    pub source: AppSource,
    /// From `drm::DrmInfo` at install time (#195) — `Easy` is what makes an
    /// app a #199 (Goldberg injection) candidate; the UI (#196) shows the
    /// rest as-is.
    pub preservability: Preservability,
    /// Set once #199's Goldberg injection has run for this app — lets the
    /// UI (#196) show "playable standalone" without re-probing the install.
    /// Deliberately left out of the checksum below: it's UI metadata, not
    /// part of what the checksum protects (the cartridge's identity and app
    /// list), so adding it can't invalidate a marker written before #199.
    #[serde(default)]
    pub standalone: bool,
    /// Cartridge-relative path (forward slashes, always — read by the
    /// cross-platform Godot launcher) to the main `.exe`, resolved once by
    /// [`crate::steam::exe::pick_main_exe_in`] at the same moment Goldberg
    /// injection runs (#206/#207): the launcher has no Steam client to ask,
    /// so it has to already know exactly which file to hand to Proton or
    /// run directly. Same out-of-checksum reasoning as `standalone` above.
    #[serde(default)]
    pub exe_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CartridgeMarker {
    pub format_version: u32,
    pub label: String,
    pub apps: Vec<CartridgeApp>,
    pub created_at: u64,
    /// The apps "Preparar launcher" went through the last time it finished,
    /// so the Cartucho tab can tell which ones came after. `None` on a
    /// cartridge that never went through it, or did before this field
    /// existed. Out of the checksum, same reasoning as `standalone` above.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prepared: Option<Vec<u64>>,
    /// MD5 over the version, label, app list and timestamp, never the
    /// installed games' own bytes. Recomputing this costs microseconds
    /// even on a full library, unlike hashing the actual game files: file
    /// integrity for those already belongs to Steam's own manifest
    /// verification. This only proves the marker was written by Tatu
    /// rather than hand-edited or corrupted.
    pub checksum: String,
}

impl CartridgeMarker {
    pub fn new(apps: Vec<CartridgeApp>, created_at: u64) -> Self {
        let format_version = MARKER_FORMAT_VERSION;
        let label = CARTRIDGE_LABEL.to_string();
        let checksum = compute_checksum(format_version, &label, &apps, created_at);
        Self {
            format_version,
            label,
            apps,
            created_at,
            prepared: None,
            checksum,
        }
    }

    /// This same cartridge with another app list and a fresh checksum. An
    /// app that left the list is no longer prepared: if it comes back, it
    /// comes back without its art.
    fn with_apps(self, apps: Vec<CartridgeApp>) -> Self {
        let prepared = self.prepared.map(|ids| {
            ids.into_iter()
                .filter(|id| apps.iter().any(|a| a.app_id == *id))
                .collect()
        });
        Self {
            prepared,
            ..Self::new(apps, self.created_at)
        }
    }

    /// Whether the stored checksum still matches the rest of the fields and
    /// the label is the exact one Tatu writes.
    fn is_trustworthy(&self) -> bool {
        self.label == CARTRIDGE_LABEL
            && self.checksum
                == compute_checksum(
                    self.format_version,
                    &self.label,
                    &self.apps,
                    self.created_at,
                )
    }
}

/// Deterministic string form of the marker's fields, hashed with MD5. Apps
/// are sorted by app_id first so insertion order never changes the result.
/// Keep this format simple and documented: yaguarete_os's own shell-side
/// verification has to reproduce it exactly, independent of this crate.
fn compute_checksum(
    format_version: u32,
    label: &str,
    apps: &[CartridgeApp],
    created_at: u64,
) -> String {
    let mut sorted: Vec<&CartridgeApp> = apps.iter().collect();
    sorted.sort_by_key(|a| a.app_id);

    let mut input = format!("{format_version}:{label}:{created_at}");
    for app in sorted {
        input.push(':');
        input.push_str(&app.app_id.to_string());
        input.push('=');
        input.push_str(&app.name);
        input.push('/');
        input.push_str(&format!("{:?}", app.preservability));
    }

    let mut hasher = Md5::new();
    hasher.update(input.as_bytes());
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Every read-modify-write of a marker holds this. GOG/EGS download threads,
/// "Gestionar cartucho" and the DRM refresh can all add apps at the same
/// time, and two interleaved rewrites lost one of them: the game stayed on
/// the drive but vanished from the list.
static EDIT: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Writes the marker through a temporary file and a rename. A plain
/// in-place write that was cut short (drive unplugged, crash) left a torn
/// JSON whose checksum then failed, so the drive was offered for
/// formatting.
fn persist(mount_point: &Path, marker: &CartridgeMarker) -> Result<(), String> {
    use std::io::Write;
    let json = serde_json::to_string_pretty(marker).map_err(|e| e.to_string())?;
    let target = mount_point.join(MARKER_FILENAME);
    let tmp = mount_point.join(format!("{MARKER_FILENAME}.tmp"));
    let written = (|| -> std::io::Result<()> {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(json.as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, &target)?;
        #[cfg(unix)]
        if let Ok(dir) = fs::File::open(mount_point) {
            let _ = dir.sync_all();
        }
        Ok(())
    })();
    written.map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("Cannot write {MARKER_FILENAME}: {e}")
    })
}

/// Read and parse the marker at a drive's root, if present, valid JSON, and
/// internally consistent (label + checksum check out).
pub fn read_marker(mount_point: &Path) -> Option<CartridgeMarker> {
    let content = fs::read_to_string(mount_point.join(MARKER_FILENAME)).ok()?;
    let marker: CartridgeMarker = serde_json::from_str(&content).ok()?;
    marker.is_trustworthy().then_some(marker)
}

/// Whether `mount_point` is the root of an already-prepared, trustworthy
/// cartridge. A file that exists but fails to parse or fails its own
/// checksum counts as absent — better to re-offer the guided setup than to
/// trust a corrupt or hand-edited marker.
pub fn has_cartridge_structure(mount_point: &Path) -> bool {
    read_marker(mount_point).is_some()
}

/// Every app recorded on this cartridge — the "Gestionar cartucho" screen
/// (#204) reads this to show what's already there, independent of any one
/// game's install flow.
pub fn list_apps(mount_point: &Path) -> Result<Vec<CartridgeApp>, String> {
    read_marker(mount_point)
        .map(|marker| marker.apps)
        .ok_or_else(|| format!("{} has no valid cartridge marker", mount_point.display()))
}

/// Write a fresh, empty marker right after formatting (#194). Later
/// installs (#195) rewrite this file with the growing app list.
#[allow(dead_code)]
pub fn write_marker(mount_point: &Path) -> Result<(), String> {
    let marker = CartridgeMarker::new(Vec::new(), now_secs());
    persist(mount_point, &marker)
}

/// Add (or replace, by app_id) one app entry on an existing cartridge's
/// marker and rewrite it — the checksum is always recomputed, never
/// preserved from the old file. Called once #195's `poll_install_status`
/// sees Steam report the install fully done.
pub fn add_app(mount_point: &Path, app: CartridgeApp) -> Result<(), String> {
    let _guard = EDIT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut marker = read_marker(mount_point)
        .ok_or_else(|| format!("{} has no valid cartridge marker", mount_point.display()))?;
    let mut apps = std::mem::take(&mut marker.apps);
    apps.retain(|a| a.app_id != app.app_id);
    apps.push(app);
    persist(mount_point, &marker.with_apps(apps))
}

/// Drops `ids` from the marker's app list, if present, and rewrites it —
/// metadata-only, never touches the files those ids' entries pointed at.
/// For cleaning up entries that should never have been recorded at all
/// (#236 follow-up: a Valve compat tool swept in by an older
/// `sync_marker_with_installed_apps` before it knew to skip non-Game
/// appids), not for a player-initiated uninstall (`uninstall_from_cartridge`
/// deletes the real files too, a very different operation).
pub fn remove_apps(mount_point: &Path, ids: &[u64]) -> Result<(), String> {
    let _guard = EDIT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(mut marker) = read_marker(mount_point) else {
        return Ok(());
    };
    if !marker.apps.iter().any(|a| ids.contains(&a.app_id)) {
        return Ok(());
    }
    let mut kept = std::mem::take(&mut marker.apps);
    kept.retain(|a| !ids.contains(&a.app_id));
    persist(mount_point, &marker.with_apps(kept))
}

/// Flip `standalone` on an already-recorded app, record its resolved main
/// `.exe` path, and rewrite the marker. Called once #199's Goldberg
/// injection finishes for that app; errors if the app was never recorded by
/// #195's `add_app` in the first place.
pub fn set_standalone(mount_point: &Path, app_id: u64, exe_path: String) -> Result<(), String> {
    let _guard = EDIT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut marker = read_marker(mount_point)
        .ok_or_else(|| format!("{} has no valid cartridge marker", mount_point.display()))?;
    let Some(app) = marker.apps.iter_mut().find(|a| a.app_id == app_id) else {
        return Err(format!(
            "App {app_id} is not recorded on this cartridge yet"
        ));
    };
    app.standalone = true;
    app.exe_path = exe_path;

    let apps = std::mem::take(&mut marker.apps);
    persist(mount_point, &marker.with_apps(apps))
}

/// Records that "Preparar launcher" finished for `ids`.
pub fn mark_prepared(mount_point: &Path, ids: Vec<u64>) -> Result<(), String> {
    let _guard = EDIT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut marker = read_marker(mount_point)
        .ok_or_else(|| format!("{} has no valid cartridge marker", mount_point.display()))?;
    marker.prepared = Some(ids);
    let apps = std::mem::take(&mut marker.apps);
    persist(mount_point, &marker.with_apps(apps))
}

/// The apps the launcher was last prepared for, `None` when it isn't known.
pub fn prepared_apps(mount_point: &Path) -> Option<Vec<u64>> {
    read_marker(mount_point)?.prepared
}

/// Rewrite the app list in caller-supplied order and persist it (#272) — the
/// launcher (`main.gd::_load_apps`) just iterates `apps` as-is, and the
/// checksum already ignores array order (`checksum_ignores_app_order`
/// above), so reordering needs no new field, just a fresh write. `order`
/// must be exactly the same set of app_ids already on the cartridge, no
/// more, no less: a mismatch means the caller's copy of the list is stale
/// (an app got added/removed by another flow since it was fetched), and
/// silently dropping or duplicating entries would be worse than refusing.
pub fn reorder_apps(mount_point: &Path, order: &[u64]) -> Result<(), String> {
    let _guard = EDIT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut marker = read_marker(mount_point)
        .ok_or_else(|| format!("{} has no valid cartridge marker", mount_point.display()))?;

    if order.len() != marker.apps.len()
        || !order
            .iter()
            .all(|id| marker.apps.iter().any(|a| a.app_id == *id))
    {
        return Err("El orden recibido no coincide con los juegos del cartucho".to_string());
    }

    let mut apps = std::mem::take(&mut marker.apps);
    // A repeated id passes the checks above (same length, every id known)
    // but runs out of apps to take on its second use; that used to panic
    // and close TATU (#381). It's the same stale list, so the same refusal.
    let mut reordered: Vec<CartridgeApp> = Vec::with_capacity(order.len());
    for id in order {
        let Some(idx) = apps.iter().position(|a| a.app_id == *id) else {
            return Err("El orden recibido no coincide con los juegos del cartucho".to_string());
        };
        reordered.push(apps.remove(idx));
    }

    persist(mount_point, &marker.with_apps(reordered))
}

#[allow(dead_code)]
fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(app_id: u64, name: &str) -> CartridgeApp {
        CartridgeApp {
            app_id,
            name: name.to_string(),
            source: AppSource::Steam,
            preservability: Preservability::Unknown,
            standalone: false,
            exe_path: String::new(),
        }
    }

    #[test]
    fn absent_marker_is_not_a_cartridge() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!has_cartridge_structure(dir.path()));
    }

    #[test]
    fn valid_marker_is_a_cartridge() {
        let dir = tempfile::tempdir().unwrap();
        let marker = CartridgeMarker::new(vec![app(379720, "DOOM")], 0);
        fs::write(
            dir.path().join(MARKER_FILENAME),
            serde_json::to_string(&marker).unwrap(),
        )
        .unwrap();
        assert!(has_cartridge_structure(dir.path()));
    }

    #[test]
    fn list_apps_returns_the_recorded_apps() {
        let dir = tempfile::tempdir().unwrap();
        write_marker(dir.path()).unwrap();
        add_app(dir.path(), app(379720, "DOOM")).unwrap();

        let apps = list_apps(dir.path()).unwrap();
        assert_eq!(apps, vec![app(379720, "DOOM")]);
    }

    #[test]
    fn list_apps_errors_without_a_marker() {
        let dir = tempfile::tempdir().unwrap();
        assert!(list_apps(dir.path()).is_err());
    }

    #[test]
    fn garbage_marker_is_not_a_cartridge() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(MARKER_FILENAME), "not json").unwrap();
        assert!(!has_cartridge_structure(dir.path()));
    }

    #[test]
    fn tampered_marker_is_not_trusted() {
        let dir = tempfile::tempdir().unwrap();
        let mut marker = CartridgeMarker::new(Vec::new(), 0);
        marker.apps.push(app(999, "sneaked in after the checksum"));
        fs::write(
            dir.path().join(MARKER_FILENAME),
            serde_json::to_string(&marker).unwrap(),
        )
        .unwrap();
        assert!(!has_cartridge_structure(dir.path()));
    }

    #[test]
    fn wrong_label_is_not_trusted() {
        let dir = tempfile::tempdir().unwrap();
        let mut marker = CartridgeMarker::new(Vec::new(), 0);
        marker.label = "SOMETHING_ELSE".to_string();
        fs::write(
            dir.path().join(MARKER_FILENAME),
            serde_json::to_string(&marker).unwrap(),
        )
        .unwrap();
        assert!(!has_cartridge_structure(dir.path()));
    }

    #[test]
    fn checksum_ignores_app_order() {
        let a = CartridgeMarker::new(vec![app(1, "A"), app(2, "B")], 0);
        let b = CartridgeMarker::new(vec![app(2, "B"), app(1, "A")], 0);
        assert_eq!(a.checksum, b.checksum);
    }

    #[test]
    fn add_app_appends_and_stays_trusted() {
        let dir = tempfile::tempdir().unwrap();
        write_marker(dir.path()).unwrap();

        add_app(dir.path(), app(379720, "DOOM")).unwrap();
        let marker = read_marker(dir.path()).expect("still trustworthy after add_app");
        assert_eq!(marker.apps, vec![app(379720, "DOOM")]);
    }

    #[test]
    fn add_app_replaces_same_app_id() {
        let dir = tempfile::tempdir().unwrap();
        write_marker(dir.path()).unwrap();

        add_app(dir.path(), app(1, "Old Name")).unwrap();
        add_app(
            dir.path(),
            CartridgeApp {
                app_id: 1,
                name: "New Name".to_string(),
                source: AppSource::Steam,
                preservability: Preservability::Easy,
                standalone: false,
                exe_path: String::new(),
            },
        )
        .unwrap();

        let marker = read_marker(dir.path()).unwrap();
        assert_eq!(marker.apps.len(), 1);
        assert_eq!(marker.apps[0].name, "New Name");
        assert_eq!(marker.apps[0].preservability, Preservability::Easy);
    }

    #[test]
    fn set_standalone_flips_the_flag_and_stays_trusted() {
        let dir = tempfile::tempdir().unwrap();
        write_marker(dir.path()).unwrap();
        add_app(dir.path(), app(379720, "DOOM")).unwrap();

        set_standalone(
            dir.path(),
            379720,
            "steamapps/common/DOOM/DOOM.exe".to_string(),
        )
        .unwrap();

        let marker = read_marker(dir.path()).expect("still trustworthy after set_standalone");
        assert!(marker.apps[0].standalone);
        assert_eq!(marker.apps[0].exe_path, "steamapps/common/DOOM/DOOM.exe");
    }

    #[test]
    fn set_standalone_rejects_an_app_never_recorded() {
        let dir = tempfile::tempdir().unwrap();
        write_marker(dir.path()).unwrap();
        assert!(set_standalone(dir.path(), 1, String::new()).is_err());
    }

    #[test]
    fn prepared_survives_edits_and_forgets_removed_apps() {
        let dir = tempfile::tempdir().unwrap();
        write_marker(dir.path()).unwrap();
        add_app(dir.path(), app(1, "A")).unwrap();
        add_app(dir.path(), app(2, "B")).unwrap();
        assert_eq!(prepared_apps(dir.path()), None);

        mark_prepared(dir.path(), vec![1, 2]).unwrap();
        add_app(dir.path(), app(3, "C")).unwrap();
        reorder_apps(dir.path(), &[3, 2, 1]).unwrap();
        set_standalone(dir.path(), 2, "GOG/B/b.exe".to_string()).unwrap();
        assert_eq!(prepared_apps(dir.path()), Some(vec![1, 2]));

        remove_apps(dir.path(), &[1]).unwrap();
        add_app(dir.path(), app(1, "A")).unwrap();
        assert_eq!(prepared_apps(dir.path()), Some(vec![2]));
    }

    /// Cartridges made before `prepared` existed don't have it, and must
    /// stay recognized: otherwise they would be offered for formatting.
    #[test]
    fn marker_without_prepared_is_still_a_cartridge() {
        let dir = tempfile::tempdir().unwrap();
        write_marker(dir.path()).unwrap();
        add_app(dir.path(), app(379720, "DOOM")).unwrap();

        let json = fs::read_to_string(dir.path().join(MARKER_FILENAME)).unwrap();
        assert!(!json.contains("prepared"));
        assert!(has_cartridge_structure(dir.path()));

        mark_prepared(dir.path(), vec![379720]).unwrap();
        assert!(has_cartridge_structure(dir.path()));
    }

    #[test]
    fn reorder_apps_persists_the_new_order() {
        let dir = tempfile::tempdir().unwrap();
        write_marker(dir.path()).unwrap();
        add_app(dir.path(), app(1, "A")).unwrap();
        add_app(dir.path(), app(2, "B")).unwrap();
        add_app(dir.path(), app(3, "C")).unwrap();

        reorder_apps(dir.path(), &[3, 1, 2]).unwrap();

        let marker = read_marker(dir.path()).expect("still trustworthy after reorder_apps");
        let ids: Vec<u64> = marker.apps.iter().map(|a| a.app_id).collect();
        assert_eq!(ids, vec![3, 1, 2]);
    }

    #[test]
    fn reorder_apps_rejects_a_mismatched_set() {
        let dir = tempfile::tempdir().unwrap();
        write_marker(dir.path()).unwrap();
        add_app(dir.path(), app(1, "A")).unwrap();
        add_app(dir.path(), app(2, "B")).unwrap();

        assert!(reorder_apps(dir.path(), &[1]).is_err());
        assert!(reorder_apps(dir.path(), &[1, 2, 3]).is_err());
        assert!(reorder_apps(dir.path(), &[1, 3]).is_err());
    }

    /// #381: a repeated id with the right length used to panic on its
    /// second use. It's refused, and the cartridge keeps its order.
    #[test]
    fn reorder_apps_rejects_a_repeated_id() {
        let dir = tempfile::tempdir().unwrap();
        write_marker(dir.path()).unwrap();
        add_app(dir.path(), app(1, "A")).unwrap();
        add_app(dir.path(), app(2, "B")).unwrap();

        assert!(reorder_apps(dir.path(), &[1, 1]).is_err());

        let marker = read_marker(dir.path()).expect("marker untouched");
        let ids: Vec<u64> = marker.apps.iter().map(|a| a.app_id).collect();
        assert_eq!(ids, vec![1, 2]);
    }
}
