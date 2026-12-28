import { invoke, listen, opener } from "./tauri.js";
import { cancelScope } from "./downloads.js";

// "Hay una versión nueva de Tatu" banner + the button in Ajustes. The backend
// (update_cmd.rs / tatu-updater) does the GitHub lookup, the download, the
// SHA-256 check and the swap; this only shows it.

const $ = id => document.getElementById(id);
const AUTO_KEY = "tatu.update.autoCheck";
const CACHE_KEY = "tatu.update.lastCheck";
// The automatic check at start asks GitHub at most this often (#384).
const AUTO_INTERVAL_MS = 6 * 60 * 60 * 1000;
let latest = null;
let installing = false;

function showBanner(info) {
  latest = info;
  const banner = $("updateBanner");
  const text = $("updateText");
  const installBtn = $("updateInstallBtn");
  text.textContent = `Hay una versión nueva de Tatu: v${info.latest} (tenés v${info.current}).`;
  if (!info.can_install) {
    text.textContent += info.reason
      ? ` Esta copia no se actualiza sola: ${info.reason}.`
      : " Bajala desde la página de la release.";
  }
  installBtn.hidden = !info.can_install;
  $("updateError").textContent = "";
  banner.hidden = false;
}

function setProgress(phase, done, total) {
  const wrap = $("updateProgressWrap");
  wrap.hidden = false;
  if (phase === "install") {
    // Files are being replaced: too late to cancel.
    $("updateCancelBtn").hidden = true;
    $("updateProgressBar").style.width = "100%";
    $("updateProgressText").textContent = "Instalando y reiniciando…";
    return;
  }
  const pct = total ? Math.floor((done * 100) / total) : 0;
  $("updateProgressBar").style.width = pct + "%";
  const mb = n => (n / 1048576).toFixed(0);
  $("updateProgressText").textContent = `Descargando… ${pct}% (${mb(done)} de ${mb(total)} MB)`;
}

async function install() {
  if (installing) return;
  installing = true;
  for (const id of ["updateInstallBtn", "updateDismissBtn"]) $(id).disabled = true;
  $("updateError").textContent = "";
  setProgress("download", 0, 0);
  forget(CACHE_KEY);
  const download = cancelScope();
  const cancelBtn = $("updateCancelBtn");
  cancelBtn.hidden = false;
  cancelBtn.disabled = false;
  cancelBtn.onclick = () => {
    cancelBtn.disabled = true;
    download.cancel();
  };
  try {
    // On success the app restarts into the new version and never returns here.
    await download.run("update_install");
  } catch (e) {
    $("updateError").textContent = download.cancelled ? String(e) : "No se pudo actualizar: " + e;
    cancelBtn.hidden = true;
    $("updateProgressWrap").hidden = true;
    for (const id of ["updateInstallBtn", "updateDismissBtn"]) $(id).disabled = false;
    installing = false;
  }
}

function remember(key, value) {
  try { localStorage.setItem(key, JSON.stringify(value)); } catch (_) {}
}
function recall(key) {
  try { return JSON.parse(localStorage.getItem(key)); } catch (_) { return null; }
}
function forget(key) {
  try { localStorage.removeItem(key); } catch (_) {}
}
const autoCheckEnabled = () => recall(AUTO_KEY) !== false;

/// `manual`: from the button in Ajustes, which reports every outcome (including
/// "ya tenés la última"). The automatic check at start stays silent unless
/// there is something new.
export async function checkForUpdates({ manual = false } = {}) {
  const msg = $("updateCheckMsg");
  if (manual && msg) msg.textContent = "Buscando…";
  if (!manual) {
    if (!autoCheckEnabled()) return;
    const cached = recall(CACHE_KEY);
    if (cached && Date.now() - cached.at < AUTO_INTERVAL_MS) {
      if (cached.info?.available) showBanner(cached.info);
      return;
    }
  }
  try {
    const info = await invoke("update_check");
    remember(CACHE_KEY, { at: Date.now(), info });
    if (info.available) {
      showBanner(info);
      if (manual && msg) msg.textContent = `Hay una versión nueva: v${info.latest}.`;
    } else if (manual && msg) {
      msg.textContent = `Tenés la última versión (v${info.current}).`;
    }
  } catch (e) {
    if (manual && msg) msg.textContent = "No pude consultar GitHub: " + e;
    else console.warn("update_check failed", e);
  }
}

export function installUpdater() {
  $("updateInstallBtn").addEventListener("click", install);
  $("updateDismissBtn").addEventListener("click", () => { $("updateBanner").hidden = true; });
  $("updateNotesBtn").addEventListener("click", () => {
    if (latest?.url) opener.openUrl(latest.url).catch(err => console.error("openUrl failed", err));
  });
  $("updateCheckBtn")?.addEventListener("click", () => checkForUpdates({ manual: true }));
  const auto = $("updateAutoCheck");
  if (auto) {
    auto.checked = autoCheckEnabled();
    auto.addEventListener("change", () => remember(AUTO_KEY, auto.checked));
  }
  listen("update-progress", e => setProgress(e.payload.phase, e.payload.done, e.payload.total));
}
