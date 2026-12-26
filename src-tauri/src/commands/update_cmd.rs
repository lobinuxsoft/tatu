//! "Hay una versión nueva" + the button that installs it. All the real work
//! (which asset, checksum, swapping files) lives in `tatu-updater`; this is
//! only the bridge to the UI.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;
use tatu_net::Cancel;
use tatu_updater::{InstallKind, Release, Version};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::busy::LongTasks;
use crate::commands::android_perf_cmd::PerfRecorder;
use crate::commands::pc_cmd::PcBusy;
use crate::downloads::Downloads;

/// Set while an install runs, so a double click can't start a second one.
#[derive(Default)]
pub struct UpdateBusy(AtomicBool);

#[derive(Serialize)]
pub struct UpdateInfo {
    current: String,
    latest: String,
    /// A newer release exists and is fully uploaded.
    available: bool,
    /// This copy can replace itself (an AppImage, or the binary from the
    /// tarball/zip in a folder the user can write to is decided at install).
    can_install: bool,
    /// Why not, when `can_install` is false.
    reason: Option<String>,
    /// Release notes (Markdown) and the release page.
    notes: String,
    url: String,
}

#[derive(Clone, Serialize)]
struct Progress {
    phase: &'static str,
    done: u64,
    total: u64,
}

fn current_version(app: &AppHandle) -> Result<Version, String> {
    let v = app.package_info().version.to_string();
    Version::parse(&v).ok_or_else(|| format!("Versión actual ilegible: {v}"))
}

fn user_agent(app: &AppHandle) -> String {
    format!("tatu-tracker/{}", app.package_info().version)
}

fn info(current: Version, release: &Release, kind: &InstallKind, signing_key: bool) -> UpdateInfo {
    let newer = release.is_newer_than(current);
    let (available, can_install, reason) = match kind.asset_name() {
        // Only announce it once release.yml finished uploading this asset and
        // the checksums; until then the next check picks it up.
        Some(asset) if !(newer && release.has_asset(asset)) => (false, false, None),
        // #384: no install without a verifiable signature.
        Some(_) if !signing_key => (
            true,
            false,
            Some("esta versión de Tatu todavía no trae la clave para verificar firmas".into()),
        ),
        Some(asset) if !release.is_signed(asset) => (
            true,
            false,
            Some(format!("la release {} no está firmada", release.tag)),
        ),
        Some(_) => (true, true, None),
        None => (newer, false, kind.unsupported_reason().map(str::to_string)),
    };
    UpdateInfo {
        current: current.to_string(),
        latest: release.version.to_string(),
        available,
        can_install,
        reason,
        notes: release.notes.clone(),
        url: release.html_url.clone(),
    }
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| e.to_string())?
}

/// Asks GitHub for the latest release. Called once at start and from the
/// "Buscar actualizaciones" button; downloads nothing.
#[tauri::command]
pub async fn update_check(app: AppHandle) -> Result<UpdateInfo, String> {
    let current = current_version(&app)?;
    let ua = user_agent(&app);
    blocking(move || {
        let release = tatu_updater::fetch_latest(&tatu_net::session(&ua), &Cancel::new())
            .map_err(|e| e.to_string())?;
        Ok(info(
            current,
            &release,
            &InstallKind::current(),
            tatu_updater::public_key().is_some(),
        ))
    })
    .await
}

/// Downloads the latest release over this copy, verifies it, swaps it in and
/// restarts into it. Re-fetches the release itself instead of trusting what
/// the UI saw at check time.
/// What would be cut short by restarting now, if anything (#384: never
/// update while a cartridge install, copy or perf session is running).
fn work_in_progress(app: &AppHandle) -> Option<&'static str> {
    if app.state::<LongTasks>().any_running() {
        Some("hay una copia o descarga en curso (cartucho, GOG, Epic o Android)")
    } else if app.state::<PerfRecorder>().is_recording() {
        Some("se está grabando una sesión de rendimiento")
    } else if !app.state::<PcBusy>().is_idle() {
        Some("hay una instalación en curso en la pestaña PC")
    } else if !app.state::<Arc<Downloads>>().is_idle() {
        Some("hay una descarga en curso")
    } else {
        None
    }
}

#[tauri::command]
pub async fn update_install(
    app: AppHandle,
    busy: State<'_, UpdateBusy>,
    downloads: State<'_, Arc<Downloads>>,
    cancel_token: String,
) -> Result<(), String> {
    if let Some(what) = work_in_progress(&app) {
        return Err(format!(
            "Ahora no: {what}. Actualizá cuando termine, Tatu se reinicia al instalar"
        ));
    }
    if busy.0.swap(true, Ordering::SeqCst) {
        return Err("Ya se está actualizando".into());
    }
    let start = current_version(&app).and_then(|v| Ok((v, downloads.claim(&cancel_token)?)));
    let ua = user_agent(&app);
    let worker = app.clone();
    let result = match start {
        Err(e) => Err(e),
        Ok((current, download)) => {
            blocking(move || {
                let kind = InstallKind::current();
                let agent = tatu_net::session(&ua);
                let cancel = &download.cancel;
                let release =
                    tatu_updater::fetch_latest(&agent, cancel).map_err(|e| e.to_string())?;
                if !release.is_newer_than(current) {
                    return Err(format!("Ya tenés la última versión (v{current})"));
                }
                let mut last_pct = u64::MAX;
                let mut progress = |done: u64, total: u64| {
                    let pct = done * 100 / total.max(1);
                    if pct != last_pct {
                        last_pct = pct;
                        let _ = worker.emit(
                            "update-progress",
                            Progress {
                                phase: "download",
                                done,
                                total,
                            },
                        );
                    }
                };
                let downloaded =
                    tatu_updater::download_verified(&agent, &release, &kind, cancel, &mut progress)
                        .map_err(|e| e.to_string())?;
                // Cancelled with the last byte: still before anything is
                // replaced. From here on there is nothing left to cancel, and
                // this download must not count as work in progress.
                if let Err(e) = cancel.check() {
                    let _ = std::fs::remove_file(&downloaded);
                    return Err(e.into());
                }
                drop(download);
                // The download can take minutes: something may have started
                // since the check above. Restarting now would cut it short.
                if let Some(what) = work_in_progress(&worker) {
                    return Err(format!(
                        "Ahora no: {what}. Actualizá cuando termine, Tatu se reinicia al instalar"
                    ));
                }
                let _ = worker.emit(
                    "update-progress",
                    Progress {
                        phase: "install",
                        done: 0,
                        total: 0,
                    },
                );
                let path = tatu_updater::apply(&kind, &downloaded).map_err(|e| e.to_string())?;
                tatu_updater::relaunch(&kind, &path).map_err(|e| {
                    format!(
                        "Instalé la v{} pero no pude abrirla ({e}). Cerrá Tatu y abrilo de nuevo",
                        release.version
                    )
                })
            })
            .await
        }
    };
    match result {
        // The new copy is already starting; this one gets out of its way.
        Ok(()) => {
            app.exit(0);
            Ok(())
        }
        Err(e) => {
            app.state::<UpdateBusy>().0.store(false, Ordering::SeqCst);
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, with_assets: bool) -> Release {
        let mut json = format!(
            r#"{{"tag_name":"{tag}","html_url":"https://github.com/lobinuxsoft/tatu/releases/tag/{tag}","assets":["#
        );
        if with_assets {
            for name in [
                "Tatu.AppImage",
                "Tatu.AppImage.minisig",
                "checksums-sha256.txt",
            ] {
                json.push_str(&format!(
                    r#"{{"name":"{name}","size":1,"browser_download_url":"https://github.com/lobinuxsoft/tatu/releases/download/{tag}/{name}"}},"#
                ));
            }
            json.pop();
        }
        json.push_str("]}");
        tatu_updater::parse_release(&json).unwrap()
    }

    fn appimage() -> InstallKind {
        InstallKind::AppImage {
            path: "/home/u/.local/bin/Tatu.AppImage".into(),
        }
    }

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    #[test]
    fn offers_a_newer_uploaded_release() {
        let i = info(v("0.19.2"), &release("v0.20.0", true), &appimage(), true);
        assert!(i.available && i.can_install);
        assert_eq!(
            (i.current.as_str(), i.latest.as_str()),
            ("0.19.2", "0.20.0")
        );
    }

    #[test]
    fn stays_quiet_on_the_same_version() {
        let i = info(v("0.20.0"), &release("v0.20.0", true), &appimage(), true);
        assert!(!i.available && !i.can_install);
    }

    #[test]
    fn waits_until_the_assets_are_uploaded() {
        let i = info(v("0.19.2"), &release("v0.20.0", false), &appimage(), true);
        assert!(!i.available);
    }

    #[test]
    fn announces_but_does_not_install_without_a_signature() {
        let unsigned = tatu_updater::parse_release(
            r#"{"tag_name":"v0.20.0","html_url":"https://github.com/lobinuxsoft/tatu/releases/tag/v0.20.0","assets":[
              {"name":"Tatu.AppImage","size":1,"browser_download_url":"https://github.com/lobinuxsoft/tatu/releases/download/v0.20.0/Tatu.AppImage"},
              {"name":"checksums-sha256.txt","size":1,"browser_download_url":"https://github.com/lobinuxsoft/tatu/releases/download/v0.20.0/checksums-sha256.txt"}]}"#,
        )
        .unwrap();
        let i = info(v("0.19.2"), &unsigned, &appimage(), true);
        assert!(i.available && !i.can_install);
        assert!(i.reason.unwrap().contains("no está firmada"));

        let i = info(v("0.19.2"), &release("v0.20.0", true), &appimage(), false);
        assert!(i.available && !i.can_install);
        assert!(i.reason.unwrap().contains("clave"));
    }

    #[test]
    fn local_builds_are_told_but_not_offered_the_button() {
        let kind = InstallKind::detect(None, "/src/tatu/target/release/tatu-tracker".into());
        let i = info(v("0.19.2"), &release("v0.20.0", false), &kind, true);
        assert!(i.available && !i.can_install);
        assert!(i.reason.is_some());
    }
}
