use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

use sha2::{Digest, Sha256};
use tatu_net::{Agent, Cancel};

use crate::checksums::{hex, parse_checksums};
use crate::release::{CHECKSUMS_ASSET, Release};
use crate::signing;
use crate::{Result, UpdateError};

/// Asset names as `release.yml` uploads them.
const APPIMAGE_ASSET: &str = "Tatu.AppImage";
const LINUX_ARCHIVE_ASSET: &str = "tatu-tracker-linux-amd64.tar.gz";
const WINDOWS_ARCHIVE_ASSET: &str = "tatu-tracker-windows-amd64.zip";

/// Scratch folder, next to the binary, an archive is unpacked into before
/// anything is swapped. Same filesystem as the target, so every swap is a
/// rename.
const STAGING_DIR: &str = ".tatu-update";
/// Where the binary (or AppImage) and `vendor/` being replaced are parked:
/// kept as a manual rollback until the new version has started once, which
/// is when [`cleanup_leftovers`] removes them. (A running Windows .exe can be
/// renamed but not deleted, so it couldn't go sooner there anyway.)
const OLD_SUFFIX: &str = ".old";

/// How this copy of Tatu was installed, which decides what replaces it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallKind {
    /// Running from an AppImage (the AppImage runtime sets `$APPIMAGE`):
    /// the whole file at `path` is replaced by the new `Tatu.AppImage`,
    /// keeping whatever name and folder the user gave it (`--install` puts
    /// it in `~/.local/bin`).
    AppImage { path: PathBuf },
    /// The bare binary from the Linux tarball or the Windows zip, with its
    /// sibling `vendor/` folder: both are replaced from the same archive.
    Archive { exe: PathBuf, format: ArchiveFormat },
    /// Can't update itself (a `cargo build`, an OS with no published build);
    /// the UI still says there is a new version, it just links to it.
    Unsupported { reason: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveFormat {
    TarGz,
    Zip,
}

impl ArchiveFormat {
    fn asset(self) -> &'static str {
        match self {
            Self::TarGz => LINUX_ARCHIVE_ASSET,
            Self::Zip => WINDOWS_ARCHIVE_ASSET,
        }
    }

    /// The binary's name inside the archive.
    fn binary(self) -> &'static str {
        match self {
            Self::TarGz => "tatu-tracker",
            Self::Zip => "tatu-tracker.exe",
        }
    }
}

impl InstallKind {
    /// What the running process is: `$APPIMAGE` first, then the executable.
    pub fn current() -> Self {
        let appimage = std::env::var_os("APPIMAGE")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute() && p.is_file());
        match std::env::current_exe() {
            Ok(exe) => Self::detect(appimage, exe),
            Err(e) => Self::Unsupported {
                reason: format!("no sé dónde está el ejecutable ({e})"),
            },
        }
    }

    /// Pure version of [`Self::current`], for tests.
    pub fn detect(appimage: Option<PathBuf>, exe: PathBuf) -> Self {
        if let Some(path) = appimage {
            return Self::AppImage { path };
        }
        if is_cargo_build(&exe) {
            return Self::Unsupported {
                reason: "es una compilación local; actualizala con git pull y cargo build".into(),
            };
        }
        if !cfg!(target_arch = "x86_64") {
            return Self::Unsupported {
                reason: "las releases sólo traen builds para x86_64".into(),
            };
        }
        if cfg!(target_os = "linux") {
            Self::Archive {
                exe,
                format: ArchiveFormat::TarGz,
            }
        } else if cfg!(windows) {
            Self::Archive {
                exe,
                format: ArchiveFormat::Zip,
            }
        } else {
            Self::Unsupported {
                reason: "no hay builds publicadas para este sistema".into(),
            }
        }
    }

    /// The release asset that replaces this install.
    pub fn asset_name(&self) -> Option<&'static str> {
        match self {
            Self::AppImage { .. } => Some(APPIMAGE_ASSET),
            Self::Archive { format, .. } => Some(format.asset()),
            Self::Unsupported { .. } => None,
        }
    }

    /// Why this install can't update itself, if it can't.
    pub fn unsupported_reason(&self) -> Option<&str> {
        match self {
            Self::Unsupported { reason } => Some(reason),
            _ => None,
        }
    }

    /// The file that gets replaced (and relaunched).
    fn target(&self) -> Result<&Path> {
        match self {
            Self::AppImage { path } => Ok(path),
            Self::Archive { exe, .. } => Ok(exe),
            Self::Unsupported { reason } => Err(UpdateError::Unsupported(reason.clone())),
        }
    }

    fn dir(&self) -> Result<&Path> {
        let target = self.target()?;
        target
            .parent()
            .ok_or_else(|| UpdateError::Io(format!("{} no tiene carpeta", target.display())))
    }
}

/// `…/target/debug/tatu-tracker` or `…/target/release/tatu-tracker`.
fn is_cargo_build(exe: &Path) -> bool {
    let parts: Vec<_> = exe.components().collect();
    parts.windows(2).any(|w| {
        matches!(
            w,
            [Component::Normal(a), Component::Normal(b)]
                if *a == "target" && (*b == "debug" || *b == "release")
        )
    })
}

/// Downloads the asset that replaces `kind` from `release` into the folder it
/// will be installed to, verifying it while it streams against both the
/// release's `checksums-sha256.txt` (corruption, truncation) and its
/// `<asset>.minisig` against the public key compiled into this build (a
/// release nobody with the signing key made). Returns the downloaded file;
/// on any mismatch nothing is left behind. `progress(done, total)` is called
/// as bytes arrive.
pub fn download_verified(
    agent: &Agent,
    release: &Release,
    kind: &InstallKind,
    cancel: &Cancel,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<PathBuf> {
    let name = kind
        .asset_name()
        .ok_or_else(|| UpdateError::Unsupported(kind.unsupported_reason().unwrap_or("").into()))?;
    let asset = release.asset(name)?;
    let key = signing::public_key().ok_or_else(|| {
        UpdateError::Unsigned("esta versión de Tatu no trae la clave para verificar firmas".into())
    })?;
    let sig_asset = release.asset(&format!("{name}.minisig")).map_err(|_| {
        UpdateError::Unsigned(format!("la release {} no está firmada", release.tag))
    })?;
    let sums_asset = release
        .asset(CHECKSUMS_ASSET)
        .map_err(|_| UpdateError::MissingChecksum(release.tag.clone()))?;

    let sums = get_text(agent, &sums_asset.url, cancel)?;
    let expected = parse_checksums(&sums)
        .remove(name)
        .ok_or_else(|| UpdateError::MissingChecksum(release.tag.clone()))?;

    let sig_text = get_text(agent, &sig_asset.url, cancel)?;
    let sig = signing::decode_signature(&sig_text, &release.tag, name)?;
    let mut verifier = signing::verifier(&key, &sig)?;

    let dir = kind.dir()?;
    ensure_writable(dir)?;
    let dest = dir.join(format!(".{name}.download"));
    write_verified(
        |sink| tatu_net::stream(cancel, tatu_net::get(agent, &asset.url), sink),
        &dest,
        &expected,
        asset.size,
        Some(&mut verifier),
        progress,
    )?;
    Ok(dest)
}

/// A checksum list or a signature: a few hundred bytes.
fn get_text(agent: &Agent, url: &str, cancel: &Cancel) -> Result<String> {
    let bytes = tatu_net::fetch(cancel, 1 << 20, tatu_net::get(agent, url))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// What a download hands each piece to, as it arrives.
type Sink<'a> = &'a mut dyn FnMut(&[u8]) -> Result<()>;

/// Writes what `download` hands over into `dest`, hashing on the way; removes
/// `dest` and errors unless the SHA-256 equals `expected` and, when given,
/// the signature verifies over the same bytes.
pub(crate) fn write_verified(
    download: impl FnOnce(Sink<'_>) -> Result<()>,
    dest: &Path,
    expected: &str,
    total: u64,
    mut signature: Option<&mut minisign_verify::StreamVerifier<'_>>,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<()> {
    let result = (|| {
        let mut writer = BufWriter::new(File::create(dest).map_err(|e| io_err(dest, e))?);
        let mut hasher = Sha256::new();
        let mut done = 0u64;
        download(&mut |chunk| {
            hasher.update(chunk);
            if let Some(v) = signature.as_deref_mut() {
                v.update(chunk);
            }
            writer.write_all(chunk).map_err(|e| io_err(dest, e))?;
            done += chunk.len() as u64;
            progress(done, total.max(done));
            Ok(())
        })?;
        writer.flush().map_err(|e| io_err(dest, e))?;
        let actual = hex(&hasher.finalize());
        if !actual.eq_ignore_ascii_case(expected) {
            return Err(UpdateError::ChecksumMismatch {
                expected: expected.to_string(),
                actual,
            });
        }
        if let Some(v) = signature.as_deref_mut() {
            v.finalize().map_err(|_| {
                UpdateError::BadSignature("no corresponde al archivo bajado".into())
            })?;
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(dest);
    }
    result
}

fn ensure_writable(dir: &Path) -> Result<()> {
    let probe = dir.join(".tatu-update-probe");
    File::create(&probe)
        .and_then(|_| fs::remove_file(&probe))
        .map_err(|_| UpdateError::NotWritable(dir.display().to_string()))
}

/// Puts the verified download in place of the running copy. Returns the path
/// to start again. If a step fails, what was there before is put back.
pub fn apply(kind: &InstallKind, downloaded: &Path) -> Result<PathBuf> {
    let result = match kind {
        InstallKind::AppImage { path } => apply_appimage(path, downloaded),
        InstallKind::Archive { exe, format } => apply_archive(exe, *format, downloaded),
        InstallKind::Unsupported { reason } => Err(UpdateError::Unsupported(reason.clone())),
    };
    let _ = fs::remove_file(downloaded);
    result
}

fn apply_appimage(path: &Path, downloaded: &Path) -> Result<PathBuf> {
    make_executable(downloaded)?;
    // Renaming the running AppImage away is safe: the mounted image keeps its
    // open inode until this process exits.
    swap(downloaded, path)?;
    Ok(path.to_path_buf())
}

fn apply_archive(exe: &Path, format: ArchiveFormat, downloaded: &Path) -> Result<PathBuf> {
    let dir = exe
        .parent()
        .ok_or_else(|| UpdateError::Io(format!("{} no tiene carpeta", exe.display())))?;
    let staging = dir.join(STAGING_DIR);
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(&staging).map_err(|e| io_err(&staging, e))?;

    let result = (|| {
        extract(format, downloaded, &staging)?;
        let new_bin = staging.join(format.binary());
        if !new_bin.is_file() {
            return Err(UpdateError::BadRelease(format!(
                "{} no trae {}",
                format.asset(),
                format.binary()
            )));
        }
        make_executable(&new_bin)?;
        swap(&new_bin, exe)?;
        let new_vendor = staging.join("vendor");
        if new_vendor.is_dir()
            && let Err(e) = swap(&new_vendor, &dir.join("vendor"))
        {
            // Keep the pair consistent: undo the binary too.
            restore(exe);
            return Err(e);
        }
        Ok(())
    })();

    let _ = fs::remove_dir_all(&staging);
    result?;
    Ok(exe.to_path_buf())
}

/// Moves `new` to `target`, parking whatever was at `target` as
/// `<target>.old`; puts it back if the second rename fails.
fn swap(new: &Path, target: &Path) -> Result<()> {
    let old = with_old_suffix(target);
    remove_any(&old);
    let had_old = target.exists();
    if had_old {
        fs::rename(target, &old).map_err(|e| io_err(target, e))?;
    }
    if let Err(e) = fs::rename(new, target) {
        if had_old {
            let _ = fs::rename(&old, target);
        }
        return Err(io_err(target, e));
    }
    Ok(())
}

fn restore(target: &Path) {
    let old = with_old_suffix(target);
    if old.exists() {
        remove_any(target);
        let _ = fs::rename(&old, target);
    }
}

fn extract(format: ArchiveFormat, archive: &Path, into: &Path) -> Result<()> {
    let file = File::open(archive).map_err(|e| io_err(archive, e))?;
    match format {
        // `unpack` refuses entries that would land outside `into`.
        ArchiveFormat::TarGz => tar::Archive::new(flate2::read::GzDecoder::new(file))
            .unpack(into)
            .map_err(|e| UpdateError::BadRelease(format!("no pude descomprimir: {e}"))),
        // `extract` only writes entries whose `enclosed_name` stays inside.
        ArchiveFormat::Zip => zip::ZipArchive::new(file)
            .and_then(|mut z| z.extract(into))
            .map_err(|e| UpdateError::BadRelease(format!("no pude descomprimir: {e}"))),
    }
}

/// Removes what an earlier update left behind: the previous version parked
/// as `.old` (its job as a rollback is done once the new one starts), an
/// interrupted download or staging folder. Call once at start.
pub fn cleanup_leftovers(kind: &InstallKind) {
    let (Ok(target), Ok(dir), Some(asset)) = (kind.target(), kind.dir(), kind.asset_name()) else {
        return;
    };
    remove_any(&with_old_suffix(target));
    remove_any(&dir.join(format!(".{asset}.download")));
    if matches!(kind, InstallKind::Archive { .. }) {
        remove_any(&with_old_suffix(&dir.join("vendor")));
        remove_any(&dir.join(STAGING_DIR));
    }
}

/// Starts the copy at `path`, detached. For an AppImage the environment its
/// own runtime and `AppRun` added (paths into the old, soon-unmounted image)
/// is stripped first, so the new image sets up its own.
pub fn relaunch(kind: &InstallKind, path: &Path) -> io::Result<()> {
    let mut cmd = Command::new(path);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let InstallKind::AppImage { .. } = kind {
        cmd.arg("--run");
        if let Some(appdir) = std::env::var_os("APPDIR") {
            for var in ["PATH", "LD_LIBRARY_PATH"] {
                if let Some(value) = std::env::var_os(var) {
                    cmd.env(var, strip_entries(&value, Path::new(&appdir)));
                }
            }
        }
        for var in [
            "APPIMAGE",
            "APPDIR",
            "ARGV0",
            "OWD",
            "GIO_MODULE_DIR",
            "GDK_PIXBUF_MODULE_FILE",
            "GSETTINGS_SCHEMA_DIR",
            "GST_PLUGIN_PATH",
            "GST_PLUGIN_SYSTEM_PATH",
            "GST_PLUGIN_SCANNER",
        ] {
            cmd.env_remove(var);
        }
    }
    cmd.spawn().map(|_| ())
}

/// `value` (a `:`-separated path list) without the entries under `prefix`.
fn strip_entries(value: &std::ffi::OsStr, prefix: &Path) -> OsString {
    let kept: Vec<PathBuf> = std::env::split_paths(value)
        .filter(|p| !p.as_os_str().is_empty() && !p.starts_with(prefix))
        .collect();
    std::env::join_paths(kept).unwrap_or_default()
}

fn with_old_suffix(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(OLD_SUFFIX);
    PathBuf::from(name)
}

fn remove_any(path: &Path) {
    if path.is_dir() {
        let _ = fs::remove_dir_all(path);
    } else {
        let _ = fs::remove_file(path);
    }
}

fn make_executable(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755))
            .map_err(|e| io_err(path, e))?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

fn io_err(path: &Path, e: io::Error) -> UpdateError {
    UpdateError::Io(format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sha256_hex;

    /// A download that hands over `bytes`, in pieces.
    fn arriving(bytes: &[u8]) -> impl FnOnce(Sink<'_>) -> Result<()> {
        move |sink| bytes.chunks(64 * 1024).try_for_each(sink)
    }

    #[test]
    fn detects_appimage_first() {
        let kind = InstallKind::detect(
            Some("/home/u/.local/bin/Tatu.AppImage".into()),
            "/tmp/.mount_Tatu/usr/bin/tatu-tracker".into(),
        );
        assert_eq!(
            kind,
            InstallKind::AppImage {
                path: "/home/u/.local/bin/Tatu.AppImage".into()
            }
        );
        assert_eq!(kind.asset_name(), Some("Tatu.AppImage"));
    }

    #[test]
    fn cargo_builds_do_not_update_themselves() {
        for exe in [
            "/home/u/tatu/target/release/tatu-tracker",
            "/home/u/tatu/target/debug/tatu-tracker",
        ] {
            let kind = InstallKind::detect(None, exe.into());
            assert!(kind.unsupported_reason().is_some(), "{exe}");
            assert_eq!(kind.asset_name(), None);
        }
    }

    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    #[test]
    fn bare_linux_binary_updates_from_the_tarball() {
        let kind = InstallKind::detect(None, "/home/u/.local/bin/tatu-tracker".into());
        assert_eq!(kind.asset_name(), Some(LINUX_ARCHIVE_ASSET));
    }

    #[test]
    fn verified_download_keeps_good_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("f");
        let data = vec![7u8; 200_000];
        let mut seen = Vec::new();
        write_verified(
            arriving(&data),
            &dest,
            &sha256_hex(&data),
            data.len() as u64,
            None,
            &mut |d, t| seen.push((d, t)),
        )
        .unwrap();
        assert_eq!(fs::read(&dest).unwrap(), data);
        assert_eq!(seen.last(), Some(&(200_000, 200_000)));
    }

    #[test]
    fn verified_download_deletes_bad_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("f");
        let err = write_verified(
            arriving(b"tampered"),
            &dest,
            &sha256_hex(b"original"),
            8,
            None,
            &mut |_, _| {},
        )
        .unwrap_err();
        assert!(matches!(err, UpdateError::ChecksumMismatch { .. }));
        assert!(!dest.exists());
    }

    #[test]
    fn a_cancelled_download_leaves_nothing_behind() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("f");
        let err = write_verified(
            |sink| {
                sink(b"half")?;
                Err(tatu_net::NetError::Cancelled.into())
            },
            &dest,
            &sha256_hex(b"half"),
            8,
            None,
            &mut |_, _| {},
        )
        .unwrap_err();
        assert_eq!(err.to_string(), "Descarga cancelada");
        assert!(!dest.exists());
    }

    #[test]
    fn verified_download_checks_the_signature_too() {
        use crate::signing::tests::{TEST_PAYLOAD, TEST_PUBLIC_KEY, TEST_SIGNATURE};
        let key = signing::parse_public_key(TEST_PUBLIC_KEY).unwrap();
        let sig = signing::decode_signature(TEST_SIGNATURE, "v9.9.9", "payload.bin").unwrap();
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("f");

        let mut v = signing::verifier(&key, &sig).unwrap();
        write_verified(
            arriving(TEST_PAYLOAD),
            &dest,
            &sha256_hex(TEST_PAYLOAD),
            0,
            Some(&mut v),
            &mut |_, _| {},
        )
        .unwrap();
        assert!(dest.exists());

        // Right checksum (a compromised release ships a matching one) but
        // not what the key signed: refused and deleted.
        let forged = b"forged".to_vec();
        let mut v = signing::verifier(&key, &sig).unwrap();
        let err = write_verified(
            arriving(&forged),
            &dest,
            &sha256_hex(&forged),
            0,
            Some(&mut v),
            &mut |_, _| {},
        )
        .unwrap_err();
        assert!(matches!(err, UpdateError::BadSignature(_)));
        assert!(!dest.exists());
    }

    #[cfg(unix)]
    #[test]
    fn replaces_an_appimage_in_place() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Tatu.AppImage");
        fs::write(&path, "old").unwrap();
        let dl = dir.path().join(".Tatu.AppImage.download");
        fs::write(&dl, "new").unwrap();
        let kind = InstallKind::AppImage { path: path.clone() };

        assert_eq!(apply(&kind, &dl).unwrap(), path);
        assert_eq!(fs::read_to_string(&path).unwrap(), "new");
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o111,
            0o111
        );
        assert!(!dl.exists());
        // The previous version stays as a rollback until the next start.
        assert_eq!(fs::read_to_string(with_old_suffix(&path)).unwrap(), "old");
        cleanup_leftovers(&kind);
        assert!(!with_old_suffix(&path).exists());
    }

    fn old_install(dir: &Path, bin: &str) -> PathBuf {
        let exe = dir.join(bin);
        fs::write(&exe, "old-bin").unwrap();
        fs::create_dir_all(dir.join("vendor/launcher")).unwrap();
        fs::write(dir.join("vendor/launcher/old-only"), "x").unwrap();
        exe
    }

    fn assert_new_install(dir: &Path, exe: &Path) {
        assert_eq!(fs::read_to_string(exe).unwrap(), "new-bin");
        assert_eq!(
            fs::read_to_string(dir.join("vendor/launcher/new-only")).unwrap(),
            "y"
        );
        assert!(!dir.join("vendor/launcher/old-only").exists());
        assert!(!dir.join(STAGING_DIR).exists());
        // Previous version parked as a rollback until the next start.
        assert_eq!(fs::read_to_string(with_old_suffix(exe)).unwrap(), "old-bin");
        assert!(dir.join("vendor.old/launcher/old-only").exists());
    }

    fn targz(path: &Path, bin: &str) {
        let gz = flate2::write::GzEncoder::new(File::create(path).unwrap(), Default::default());
        let mut tar = tar::Builder::new(gz);
        for (name, body) in [(bin, "new-bin"), ("vendor/launcher/new-only", "y")] {
            let mut header = tar::Header::new_gnu();
            header.set_size(body.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            tar.append_data(&mut header, name, body.as_bytes()).unwrap();
        }
        tar.into_inner().unwrap().finish().unwrap();
    }

    #[test]
    fn replaces_binary_and_vendor_from_the_tarball() {
        let dir = tempfile::tempdir().unwrap();
        // The user may have renamed the binary; it is replaced where it is.
        let exe = old_install(dir.path(), "tatu");
        let dl = dir.path().join(".download");
        targz(&dl, "tatu-tracker");
        let kind = InstallKind::Archive {
            exe: exe.clone(),
            format: ArchiveFormat::TarGz,
        };

        assert_eq!(apply(&kind, &dl).unwrap(), exe);
        assert_new_install(dir.path(), &exe);
        assert!(!dl.exists());
    }

    #[test]
    fn replaces_binary_and_vendor_from_the_zip() {
        let dir = tempfile::tempdir().unwrap();
        let exe = old_install(dir.path(), "tatu-tracker.exe");
        let dl = dir.path().join(".download");
        let mut zip = zip::ZipWriter::new(File::create(&dl).unwrap());
        for (name, body) in [
            ("tatu-tracker.exe", "new-bin"),
            ("vendor/launcher/new-only", "y"),
        ] {
            zip.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(body.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        let kind = InstallKind::Archive {
            exe: exe.clone(),
            format: ArchiveFormat::Zip,
        };

        apply(&kind, &dl).unwrap();
        assert_new_install(dir.path(), &exe);
    }

    #[test]
    fn an_archive_without_the_binary_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let exe = old_install(dir.path(), "tatu-tracker");
        let dl = dir.path().join(".download");
        targz(&dl, "something-else");
        let kind = InstallKind::Archive {
            exe: exe.clone(),
            format: ArchiveFormat::TarGz,
        };

        assert!(matches!(apply(&kind, &dl), Err(UpdateError::BadRelease(_))));
        assert_eq!(fs::read_to_string(&exe).unwrap(), "old-bin");
        assert!(dir.path().join("vendor/launcher/old-only").exists());
        assert!(!dir.path().join(STAGING_DIR).exists());
    }

    #[test]
    fn cleanup_removes_parked_copies() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("tatu-tracker.exe");
        fs::write(&exe, "bin").unwrap();
        fs::write(with_old_suffix(&exe), "old").unwrap();
        fs::create_dir_all(dir.path().join("vendor.old/x")).unwrap();
        fs::create_dir_all(dir.path().join(STAGING_DIR)).unwrap();
        let kind = InstallKind::Archive {
            exe: exe.clone(),
            format: ArchiveFormat::Zip,
        };

        cleanup_leftovers(&kind);
        assert!(exe.exists());
        assert!(!with_old_suffix(&exe).exists());
        assert!(!dir.path().join("vendor.old").exists());
        assert!(!dir.path().join(STAGING_DIR).exists());
    }

    #[test]
    fn unwritable_folders_are_reported() {
        let err = ensure_writable(Path::new("/definitely/not/a/folder")).unwrap_err();
        assert!(matches!(err, UpdateError::NotWritable(_)));
    }

    #[cfg(unix)]
    #[test]
    fn strips_paths_into_the_old_image() {
        let out = strip_entries(
            std::ffi::OsStr::new("/tmp/.mount_Tatu/usr/bin:/usr/bin::/bin"),
            Path::new("/tmp/.mount_Tatu"),
        );
        assert_eq!(out, "/usr/bin:/bin");
    }
}
