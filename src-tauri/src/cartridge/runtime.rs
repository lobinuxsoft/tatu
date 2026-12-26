use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tatu_net::{Cancel, NetError, explain};

/// Adopted rather than reinvented (#206): [umu-launcher](https://github.com/Open-Wine-Components/umu-launcher)
/// is the maintained, actively-used-by-Lutris/Heroic tool for running Proton
/// outside of Steam — replicating Steam's own runtime container so a game
/// behaves the same as it would through Steam's client, without needing that
/// client installed. Re-implementing that container/Proton-invocation dance
/// by hand would just be a worse, unmaintained copy of this.
const UMU_RUN_URL: &str = "https://github.com/Open-Wine-Components/umu-launcher/releases/download/1.4.4/umu-launcher-1.4.4-zipapp.tar";

const PROTON_VERSION: &str = "GE-Proton11-6";
const PROTON_URL: &str = "https://github.com/GloriousEggroll/proton-ge-custom/releases/download/GE-Proton11-6/GE-Proton11-6-x86_64.tar.gz";
const PROTON_SHA512_URL: &str = "https://github.com/GloriousEggroll/proton-ge-custom/releases/download/GE-Proton11-6/GE-Proton11-6-x86_64.sha512sum";

/// The Steam Linux Runtime container this pinned Proton build requires —
/// read out of its own `toolmanifest.vdf` (`require_tool_appid`), NOT
/// assumed. Verified empirically against `PROTON_VERSION` above: this maps
/// to appid 4183110 (variant "steamrt4"), not the older "sniper" (1628350)
/// most write-ups from before 2026 still reference. Re-check this mapping
/// by hand whenever `PROTON_VERSION` changes — umu's own
/// `RUNTIME_VERSIONS` table (`umu/umu_runtime.py`) is the source of truth.
const RUNTIME_VARIANT: &str = "steamrt4";
/// Archive name follows `SteamLinuxRuntime_<N>.tar.xz` for a numeric
/// codename (steamrt4 → "4") — see umu_runtime.py's own `_install_umu`.
const RUNTIME_ARCHIVE: &str = "SteamLinuxRuntime_4.tar.xz";
/// Steam's own appid for `RUNTIME_VARIANT` (the same 4183110 the pinned
/// Proton's `require_tool_appid` names). A Steam client that already ran
/// anything through a recent Proton has it installed under this appid, so
/// `ensure_cached` packs that copy instead of downloading it again (#308).
#[cfg(target_os = "linux")]
const RUNTIME_APPID: &str = "4183110";

const RUNTIME_SUBDIR: &str = "runtime/linux";

/// Bundles the shared umu-run + Proton + Steam Linux Runtime files onto the
/// cartridge (#206) — the launcher (#204) later deploys these locally on
/// whatever destination machine it runs on and never touches the network
/// itself. Every Goldberg-patched ("Easy") app needs the same runtime, so
/// this only ever runs the actual fetch once per Tatu install (cached under
/// the OS cache dir) and is a no-op copy after the first "Easy" game on a
/// given cartridge.
pub async fn bundle_linux_runtime(mount_point: PathBuf, cancel: Cancel) -> Result<(), String> {
    tokio::task::spawn_blocking(move || bundle_linux_runtime_sync(&mount_point, &cancel))
        .await
        .map_err(|e| format!("Task error: {e}"))?
}

fn bundle_linux_runtime_sync(mount_point: &Path, cancel: &Cancel) -> Result<(), String> {
    let dest = mount_point.join(RUNTIME_SUBDIR);
    if is_current(&dest) {
        return Ok(());
    }

    let cache = ensure_cached(cancel)?;
    fs::create_dir_all(&dest).map_err(|e| format!("Cannot create {}: {e}", dest.display()))?;
    for name in ["umu-run", proton_filename(), RUNTIME_ARCHIVE] {
        copy_file(&cache.join(name), &dest.join(name), cancel)
            .map_err(|e| explain(&format!("Cannot copy {name} onto cartridge"), e))?;
    }

    let manifest = RuntimeManifest {
        proton_version: PROTON_VERSION.to_string(),
        runtime_variant: RUNTIME_VARIANT.to_string(),
    };
    fs::write(
        dest.join("manifest.json"),
        serde_json::to_string(&manifest).map_err(|e| e.to_string())?,
    )
    .map_err(|e| format!("Cannot write runtime manifest: {e}"))
}

/// `fs::copy` that `cancel` can stop: hundreds of MB onto a slow USB stick
/// take minutes. A partial copy is removed.
fn copy_file(from: &Path, to: &Path, cancel: &Cancel) -> Result<(), NetError> {
    let io_err = |e: io::Error| NetError::Failed(e.to_string());
    let mut source = File::open(from).map_err(io_err)?;
    let result = (|| -> Result<(), NetError> {
        let mut target = File::create(to).map_err(io_err)?;
        let mut buf = vec![0u8; 1 << 20];
        loop {
            cancel.check()?;
            let n = source.read(&mut buf).map_err(io_err)?;
            if n == 0 {
                break;
            }
            target
                .write_all(buf.get(..n).unwrap_or_default())
                .map_err(io_err)?;
        }
        let permissions = source.metadata().map_err(io_err)?.permissions();
        // exFAT and the like have none to set.
        let _ = target.set_permissions(permissions);
        Ok(())
    })();
    if result.is_err() {
        fs::remove_file(to).ok();
    }
    result
}

#[derive(Deserialize, Serialize)]
struct RuntimeManifest {
    proton_version: String,
    runtime_variant: String,
}

/// Whether the cartridge's already-bundled runtime matches what THIS build
/// of Tatu currently pins — not just whether *some* runtime is there. A
/// cartridge bundled before a `PROTON_VERSION`/`RUNTIME_VARIANT` bump would
/// otherwise keep a stale, silently mismatched Proton forever: the old
/// existence-only check (`umu-run` present?) had no way to notice a version
/// bump at all.
fn is_current(dest: &Path) -> bool {
    let Ok(raw) = fs::read_to_string(dest.join("manifest.json")) else {
        return false;
    };
    let Ok(manifest) = serde_json::from_str::<RuntimeManifest>(&raw) else {
        return false;
    };
    manifest.proton_version == PROTON_VERSION
        && manifest.runtime_variant == RUNTIME_VARIANT
        && dest.join("umu-run").is_file()
        && dest.join(proton_filename()).is_file()
        && dest.join(RUNTIME_ARCHIVE).is_file()
}

fn proton_filename() -> &'static str {
    "GE-Proton11-6-x86_64.tar.gz"
}

/// Downloads umu-run + the pinned Proton + its required Steam Linux Runtime
/// into a shared local cache (`<cache dir>/tatu/runtime/linux/`) if not
/// already there — this is the ONLY place that ever hits the network for
/// these files. Every cartridge's `bundle_linux_runtime_sync` call after the
/// first just copies from here.
fn ensure_cached(cancel: &Cancel) -> Result<PathBuf, String> {
    let cache = dirs::cache_dir()
        .ok_or("Cannot resolve the OS cache directory")?
        .join("tatu")
        .join(RUNTIME_SUBDIR);
    fs::create_dir_all(&cache).map_err(|e| format!("Cannot create {}: {e}", cache.display()))?;

    if !cache.join("umu-run").is_file() {
        download_umu_run(&cache, cancel)?;
    }
    if !cache.join(proton_filename()).is_file() {
        download_and_verify_sha512(
            PROTON_URL,
            PROTON_SHA512_URL,
            &cache,
            proton_filename(),
            cancel,
        )?;
    }
    if !cache.join(RUNTIME_ARCHIVE).is_file() && !reuse_installed_runtime(&cache, cancel) {
        download_runtime(&cache, cancel)?;
    }

    Ok(cache)
}

/// Packs the Steam Linux Runtime the user's own Steam client already
/// installed into the cache, as the same `RUNTIME_ARCHIVE` the cartridge
/// expects (#308) — so a machine with Steam doesn't have to fetch it from
/// Valve again. `false` means "nothing reusable here", and the caller falls
/// back to the download: no installed copy, Steam still updating it, or the
/// packing itself failed (the partial archive is removed first).
#[cfg(target_os = "linux")]
fn reuse_installed_runtime(cache: &Path, cancel: &Cancel) -> bool {
    let Some(installed) = find_installed_runtime(&crate::steam::library_paths()) else {
        return false;
    };
    match pack_runtime_dir(&installed, &cache.join(RUNTIME_ARCHIVE), cancel) {
        Ok(()) => {
            eprintln!(
                "[runtime] reused the Steam Linux Runtime installed at {}",
                installed.display()
            );
            true
        }
        Err(e) => {
            eprintln!("[runtime] could not reuse {}: {e}", installed.display());
            false
        }
    }
}

/// Steam only installs the Steam Linux Runtime on Linux, so on any other OS
/// there's never an installed copy to reuse.
#[cfg(not(target_os = "linux"))]
fn reuse_installed_runtime(_cache: &Path, _cancel: &Cancel) -> bool {
    false
}

/// The runtime's install folder in whichever Steam library holds
/// `appmanifest_<RUNTIME_APPID>.acf`, but only when Steam itself considers
/// it complete (`StateFlags == 4`, the same "done" check #195 polls for):
/// a half-downloaded or mid-update runtime would pack a broken archive. The
/// two entry files every container runtime ships are checked too, so a
/// manifest left behind after the folder was deleted doesn't count.
#[cfg(target_os = "linux")]
fn find_installed_runtime(libraries: &[PathBuf]) -> Option<PathBuf> {
    use super::install::acf_field;

    libraries.iter().find_map(|lib| {
        let steamapps = lib.join("steamapps");
        let acf =
            fs::read_to_string(steamapps.join(format!("appmanifest_{RUNTIME_APPID}.acf"))).ok()?;
        if acf_field(&acf, "StateFlags").as_deref() != Some("4") {
            return None;
        }
        let dir = steamapps
            .join("common")
            .join(acf_field(&acf, "installdir")?);
        (dir.join("_v2-entry-point").is_file() && dir.join("toolmanifest.vdf").is_file())
            .then_some(dir)
    })
}

/// Builds `dest` (a `.tar.xz`) out of an installed runtime folder, laid out
/// exactly like Valve's own archive: everything under one top-level
/// `SteamLinuxRuntime_4/` folder, which the launcher strips on extraction
/// (`main.gd::_extract_tar`, `--strip-components=1`).
///
/// - Symlinks are stored as symlinks, never followed: the runtime's `files/`
///   tree is full of them and following them would both bloat the archive
///   and break the container.
/// - `var/` is left out: it isn't part of what Steam downloads, only
///   pressure-vessel's local scratch space (temp dirs, deployed copies) on
///   this one machine, and a fresh extraction recreates it on its own.
/// - Written to a `.part` file and renamed at the end, the same way
///   `download_to_file` does, so a failed pack never leaves a truncated
///   archive in the cache that `ensure_cached` would then trust.
#[cfg(target_os = "linux")]
fn pack_runtime_dir(src: &Path, dest: &Path, cancel: &Cancel) -> Result<(), String> {
    let tmp = dest.with_extension("part");
    let result = write_runtime_archive(src, &tmp, cancel)
        .and_then(|()| fs::rename(&tmp, dest).map_err(|e| e.to_string()));
    if result.is_err() {
        fs::remove_file(&tmp).ok();
    }
    result
}

/// A file whose writes fail once cancelled: what stops the packing below,
/// which only ever looks at its output.
#[cfg(target_os = "linux")]
struct Cancellable<'a> {
    file: io::BufWriter<File>,
    cancel: &'a Cancel,
}

#[cfg(target_os = "linux")]
impl Write for Cancellable<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.cancel.check().map_err(io::Error::other)?;
        self.file.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

#[cfg(target_os = "linux")]
fn write_runtime_archive(src: &Path, out: &Path, cancel: &Cancel) -> Result<(), String> {
    use liblzma::stream::{Check, MtStreamBuilder};
    use liblzma::write::XzEncoder;

    let top = RUNTIME_ARCHIVE
        .strip_suffix(".tar.xz")
        .unwrap_or(RUNTIME_ARCHIVE);

    // Preset 3 on every core (capped at 8 to keep the encoder's memory use
    // reasonable): packing is a one-time cost per Tatu install, like the
    // download it replaces, so it shouldn't take noticeably longer than that.
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8)) as u32;
    let stream = MtStreamBuilder::new()
        .preset(3)
        .threads(threads)
        .check(Check::Crc64)
        .encoder()
        .map_err(|e| format!("Cannot start the xz encoder: {e}"))?;
    let file = File::create(out).map_err(|e| format!("Cannot create {}: {e}", out.display()))?;
    let out = Cancellable {
        file: io::BufWriter::new(file),
        cancel,
    };
    let mut archive = tar::Builder::new(XzEncoder::new_stream(out, stream));
    archive.follow_symlinks(false);

    let pack_err = |e: io::Error| format!("Cannot pack the installed runtime: {e}");
    archive.append_dir(top, src).map_err(pack_err)?;
    let mut entries: Vec<_> = fs::read_dir(src)
        .map_err(pack_err)?
        .collect::<Result<_, _>>()
        .map_err(pack_err)?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let name = entry.file_name();
        if name == "var" {
            continue;
        }
        let path = entry.path();
        let in_archive = Path::new(top).join(&name);
        if entry.file_type().map_err(pack_err)?.is_dir() {
            archive
                .append_dir_all(&in_archive, &path)
                .map_err(pack_err)?;
        } else {
            archive
                .append_path_with_name(&path, &in_archive)
                .map_err(pack_err)?;
        }
    }

    let mut writer = archive
        .into_inner()
        .map_err(pack_err)?
        .finish()
        .map_err(pack_err)?;
    writer.flush().map_err(pack_err)
}

/// The umu-run zipapp tarball has no companion checksum file published —
/// same trust level this codebase already extends to other GitHub-hosted
/// vendored assets (Kenney icons, Google Fonts) fetched over HTTPS.
fn download_umu_run(cache: &Path, cancel: &Cancel) -> Result<(), String> {
    let tmp = cache.join("umu-launcher.tar");
    download_to_file(UMU_RUN_URL, &tmp, cancel, |_| Ok(()))?;
    // Extracted under a temporary name: `umu-run` existing is what makes
    // later runs skip this step, so it must only appear once complete.
    let part = cache.join("umu-run.part");
    let result = extract_tar_member(&tmp, "umu/umu-run", &part)
        .and_then(|()| make_executable(&part))
        .and_then(|()| {
            fs::rename(&part, cache.join("umu-run"))
                .map_err(|e| format!("Cannot finalize umu-run: {e}"))
        });
    fs::remove_file(&tmp).ok();
    if result.is_err() {
        fs::remove_file(&part).ok();
    }
    result
}

/// Resolves the current sniper/steamrt4 build the same way umu-run itself
/// does (`umu/umu_runtime.py::_install_umu`) — a `latest-public-beta.txt`
/// version pointer, then the archive + its `SHA256SUMS` entry, both served
/// straight from Valve's own repo.
fn download_runtime(cache: &Path, cancel: &Cancel) -> Result<(), String> {
    let base = format!("https://repo.steampowered.com/{RUNTIME_VARIANT}/images");
    let version = fetch_text(&format!("{base}/latest-public-beta.txt"), cancel)
        .map_err(|e| explain("Runtime version lookup failed", e))?
        .trim()
        .to_string();

    let sums = fetch_text(&format!("{base}/{version}/SHA256SUMS"), cancel)
        .map_err(|e| explain("Runtime checksum request failed", e))?;
    let expected = sums
        .lines()
        .find_map(|line| line.strip_suffix(&format!(" *{RUNTIME_ARCHIVE}")))
        .ok_or(format!("No checksum entry for {RUNTIME_ARCHIVE}"))?
        .to_string();

    let dest = cache.join(RUNTIME_ARCHIVE);
    download_to_file(
        &format!("{base}/{version}/{RUNTIME_ARCHIVE}"),
        &dest,
        cancel,
        |part| verify_sha256(part, &expected),
    )
}

/// A version pointer or a checksum list.
fn fetch_text(url: &str, cancel: &Cancel) -> Result<String, NetError> {
    let bytes = tatu_net::fetch(cancel, 1 << 20, tatu_net::get(tatu_net::ipv4_agent(), url))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn download_and_verify_sha512(
    url: &str,
    sha512_url: &str,
    cache: &Path,
    filename: &str,
    cancel: &Cancel,
) -> Result<(), String> {
    let sums = fetch_text(sha512_url, cancel).map_err(|e| explain("Checksum request failed", e))?;
    let expected = sums
        .split_whitespace()
        .next()
        .ok_or("Empty checksum file")?
        .to_string();

    let dest = cache.join(filename);
    download_to_file(url, &dest, cancel, |part| verify_sha512(part, &expected))
}

/// Downloads `url` to `dest` through a `.part` file. `verify` checks the
/// `.part` before it is renamed: the cache trusts any file that exists under
/// its final name, so a corrupt or truncated download must never get there
/// (it used to, and was then skipped and copied onto every cartridge).
fn download_to_file(
    url: &str,
    dest: &Path,
    cancel: &Cancel,
    verify: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<(), String> {
    let tmp = dest.with_extension("part");
    let result = (|| -> Result<(), String> {
        let mut file =
            File::create(&tmp).map_err(|e| format!("Cannot create {}: {e}", tmp.display()))?;
        let write_err = |e: io::Error| format!("Download write failed: {e}");
        tatu_net::stream(
            cancel,
            tatu_net::get(tatu_net::ipv4_agent(), url),
            |chunk| {
                file.write_all(chunk)
                    .map_err(|e| NetError::Failed(write_err(e)))
            },
        )
        .map_err(|e| explain(&format!("Download failed for {url}"), e))?;
        file.sync_all().map_err(write_err)?;
        drop(file);
        verify(&tmp)?;
        fs::rename(&tmp, dest).map_err(|e| format!("Cannot finalize {}: {e}", dest.display()))
    })();
    if result.is_err() {
        fs::remove_file(&tmp).ok();
    }
    result
}

/// Hashes a file in pieces: Proton alone is ~500 MB, too much to read whole.
fn hash_file<D: sha2::Digest>(path: &Path) -> Result<String, String> {
    let mut file = File::open(path).map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
    let mut hasher = D::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        hasher.update(buf.get(..n).unwrap_or_default());
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

fn verify_sha256(path: &Path, expected: &str) -> Result<(), String> {
    let actual = hash_file::<sha2::Sha256>(path)?;
    (actual == expected).then_some(()).ok_or_else(|| {
        format!(
            "Checksum mismatch for {}: expected {expected}, got {actual}",
            path.display()
        )
    })
}

fn verify_sha512(path: &Path, expected: &str) -> Result<(), String> {
    let actual = hash_file::<sha2::Sha512>(path)?;
    (actual == expected).then_some(()).ok_or_else(|| {
        format!(
            "Checksum mismatch for {}: expected {expected}, got {actual}",
            path.display()
        )
    })
}

/// Extracts a single named member out of a plain (uncompressed) tar file —
/// the umu-launcher zipapp release ships as a bare `.tar`, not `.tar.gz`.
fn extract_tar_member(tar_path: &Path, member: &str, dest: &Path) -> Result<(), String> {
    let file =
        File::open(tar_path).map_err(|e| format!("Cannot open {}: {e}", tar_path.display()))?;
    let mut archive = tar::Archive::new(file);
    let mut entries = archive
        .entries()
        .map_err(|e| format!("Cannot read tar entries: {e}"))?;
    let mut entry = entries
        .find_map(|e| {
            e.ok()
                .filter(|e| e.path().ok().is_some_and(|p| p == Path::new(member)))
        })
        .ok_or(format!("{member} not found in {}", tar_path.display()))?;
    let mut out =
        File::create(dest).map_err(|e| format!("Cannot create {}: {e}", dest.display()))?;
    io::copy(&mut entry, &mut out).map_err(|e| format!("Cannot extract {member}: {e}"))?;
    Ok(())
}

#[cfg(unix)]
fn make_executable(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let mut perms = fs::metadata(path)
        .map_err(|e| format!("Cannot stat {}: {e}", path.display()))?
        .permissions();
    perms.set_mode(0o755);
    fs::set_permissions(path, perms).map_err(|e| format!("Cannot chmod {}: {e}", path.display()))
}

#[cfg(not(unix))]
fn make_executable(_path: &Path) -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_manifest(dest: &Path, proton_version: &str, runtime_variant: &str) {
        fs::create_dir_all(dest).unwrap();
        for name in ["umu-run", proton_filename(), RUNTIME_ARCHIVE] {
            fs::write(dest.join(name), b"stub").unwrap();
        }
        fs::write(
            dest.join("manifest.json"),
            serde_json::to_string(&RuntimeManifest {
                proton_version: proton_version.to_string(),
                runtime_variant: runtime_variant.to_string(),
            })
            .unwrap(),
        )
        .unwrap();
    }

    #[test]
    fn a_cancelled_copy_leaves_no_partial_file() {
        let dir = tempfile::tempdir().unwrap();
        let (from, to) = (dir.path().join("a"), dir.path().join("b"));
        fs::write(&from, b"proton").unwrap();
        let cancel = Cancel::new();
        copy_file(&from, &to, &cancel).unwrap();
        assert_eq!(fs::read(&to).unwrap(), b"proton");
        cancel.cancel();
        assert_eq!(copy_file(&from, &to, &cancel), Err(NetError::Cancelled));
        assert!(!to.exists());
    }

    #[test]
    fn no_manifest_is_not_current() {
        let dest = tempfile::tempdir().unwrap();
        assert!(!is_current(dest.path()));
    }

    #[test]
    fn a_matching_manifest_with_all_files_present_is_current() {
        let dest = tempfile::tempdir().unwrap();
        write_manifest(dest.path(), PROTON_VERSION, RUNTIME_VARIANT);
        assert!(is_current(dest.path()));
    }

    #[test]
    fn a_stale_proton_version_is_not_current() {
        let dest = tempfile::tempdir().unwrap();
        write_manifest(dest.path(), "GE-Proton10-1", RUNTIME_VARIANT);
        assert!(!is_current(dest.path()));
    }

    #[test]
    fn a_matching_manifest_missing_a_file_is_not_current() {
        let dest = tempfile::tempdir().unwrap();
        write_manifest(dest.path(), PROTON_VERSION, RUNTIME_VARIANT);
        fs::remove_file(dest.path().join(RUNTIME_ARCHIVE)).unwrap();
        assert!(!is_current(dest.path()));
    }
}

#[cfg(all(test, target_os = "linux"))]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod installed_runtime_tests {
    use super::*;

    /// A Steam library holding the runtime the way Steam lays it out:
    /// `steamapps/appmanifest_<appid>.acf` plus the install folder under
    /// `steamapps/common/`.
    fn fake_library(root: &Path, state_flags: &str) -> PathBuf {
        let steamapps = root.join("steamapps");
        let dir = steamapps.join("common").join("SteamLinuxRuntime_4");
        fs::create_dir_all(dir.join("steamrt4/files/lib")).unwrap();
        fs::create_dir_all(dir.join("var/tmp-123")).unwrap();
        fs::write(dir.join("_v2-entry-point"), b"#!/bin/sh\n").unwrap();
        fs::write(dir.join("toolmanifest.vdf"), b"\"manifest\" {}").unwrap();
        fs::write(dir.join("steamrt4/files/lib/libfoo.so.1"), b"elf").unwrap();
        fs::write(dir.join("var/tmp-123/junk"), b"scratch").unwrap();
        std::os::unix::fs::symlink("libfoo.so.1", dir.join("steamrt4/files/lib/libfoo.so"))
            .unwrap();
        fs::write(
            steamapps.join(format!("appmanifest_{RUNTIME_APPID}.acf")),
            format!(
                r#""AppState" {{ "appid" "{RUNTIME_APPID}" "installdir" "SteamLinuxRuntime_4" "StateFlags" "{state_flags}" }}"#
            ),
        )
        .unwrap();
        dir
    }

    #[test]
    fn finds_a_fully_installed_runtime_in_any_library() {
        let empty = tempfile::tempdir().unwrap();
        let lib = tempfile::tempdir().unwrap();
        let dir = fake_library(lib.path(), "4");
        let libraries = [empty.path().to_path_buf(), lib.path().to_path_buf()];
        assert_eq!(find_installed_runtime(&libraries), Some(dir));
    }

    #[test]
    fn ignores_a_runtime_steam_is_still_updating() {
        let lib = tempfile::tempdir().unwrap();
        fake_library(lib.path(), "1026");
        assert_eq!(find_installed_runtime(&[lib.path().to_path_buf()]), None);
    }

    #[test]
    fn ignores_a_manifest_whose_folder_is_gone() {
        let lib = tempfile::tempdir().unwrap();
        let dir = fake_library(lib.path(), "4");
        fs::remove_dir_all(dir).unwrap();
        assert_eq!(find_installed_runtime(&[lib.path().to_path_buf()]), None);
    }

    #[test]
    fn packs_the_installed_folder_like_valves_own_archive() {
        let lib = tempfile::tempdir().unwrap();
        let dir = fake_library(lib.path(), "4");
        let cache = tempfile::tempdir().unwrap();
        let dest = cache.path().join(RUNTIME_ARCHIVE);

        pack_runtime_dir(&dir, &dest, &Cancel::new()).unwrap();
        assert!(!dest.with_extension("part").exists());

        let file = File::open(&dest).unwrap();
        let mut archive = tar::Archive::new(liblzma::read::XzDecoder::new(file));
        let mut paths = Vec::new();
        for entry in archive.entries().unwrap() {
            let entry = entry.unwrap();
            let path = entry.path().unwrap().to_string_lossy().into_owned();
            if path.ends_with("libfoo.so") {
                assert!(entry.header().entry_type().is_symlink());
                assert_eq!(
                    entry.link_name().unwrap().unwrap(),
                    Path::new("libfoo.so.1")
                );
            }
            paths.push(path);
        }

        assert!(
            paths.iter().all(|p| p.starts_with("SteamLinuxRuntime_4")),
            "{paths:?}"
        );
        for expected in [
            "SteamLinuxRuntime_4/_v2-entry-point",
            "SteamLinuxRuntime_4/toolmanifest.vdf",
            "SteamLinuxRuntime_4/steamrt4/files/lib/libfoo.so.1",
            "SteamLinuxRuntime_4/steamrt4/files/lib/libfoo.so",
        ] {
            assert!(
                paths.iter().any(|p| p == expected),
                "{expected} missing: {paths:?}"
            );
        }
        assert!(
            !paths.iter().any(|p| p.contains("/var")),
            "var/ must not be packed: {paths:?}"
        );
    }

    #[test]
    fn a_failed_pack_leaves_nothing_in_the_cache() {
        let cache = tempfile::tempdir().unwrap();
        let dest = cache.path().join(RUNTIME_ARCHIVE);
        let missing = cache.path().join("no-such-runtime");

        assert!(pack_runtime_dir(&missing, &dest, &Cancel::new()).is_err());
        assert!(!dest.exists());
        assert!(!dest.with_extension("part").exists());

        // Nor does a cancelled one.
        let lib = tempfile::tempdir().unwrap();
        let dir = fake_library(lib.path(), "4");
        let cancel = Cancel::new();
        cancel.cancel();
        assert!(pack_runtime_dir(&dir, &dest, &cancel).is_err());
        assert!(!dest.exists());
        assert!(!dest.with_extension("part").exists());
    }
}

#[cfg(test)]
mod manual_network_tests {
    use super::*;

    // Real network, ~660MB download — not part of the normal suite. Run by
    // hand with `cargo test -- --ignored manual_full_bundle` after touching
    // this file's URLs/checksums logic.
    #[test]
    #[ignore]
    fn manual_full_bundle() {
        let cartridge = tempfile::tempdir().unwrap();
        bundle_linux_runtime_sync(cartridge.path(), &Cancel::new()).unwrap();

        let dest = cartridge.path().join(RUNTIME_SUBDIR);
        assert!(dest.join("umu-run").is_file());
        assert!(dest.join(proton_filename()).is_file());
        assert!(dest.join(RUNTIME_ARCHIVE).is_file());
        assert!(dest.join("manifest.json").is_file());

        // Idempotent: a second call must not re-download or re-copy.
        bundle_linux_runtime_sync(cartridge.path(), &Cancel::new()).unwrap();
    }
}
