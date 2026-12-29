import { invoke, getVersion, listen } from "./js/tauri.js";
import { state } from "./js/state.js";
import { esc } from "./js/utils.js";
import { installLetters } from "./js/library/list.js";
import { installLibraryTools } from "./js/library/tools.js";
import { STORES } from "./js/library/entries.js";
import { renderLibrary } from "./js/library/library.js";
import { installExternalLinks } from "./js/links.js";
import { closeImportModal } from "./js/modals/import.js";
import { installReport } from "./js/modals/report.js";
import { installModalA11y, installRowKeys } from "./js/modals/a11y.js";
import { refreshCartridges, refreshInstalled, syncSteam } from "./js/actions.js";
import { installJobBar } from "./js/job.js";
import { installRefreshMenu } from "./js/refresh_menu.js";
import { saveCompleted, onCompletedElsewhere } from "./js/completed.js";
import { goToAccount, loadSettingsUI, installSettingsHandlers } from "./js/settings.js";
import { installTabKeys, selectTab } from "./js/tabs.js";
import { initTheme, installThemeSwitcher } from "./js/themes.js";
import { openCartridgeManagePanel } from "./js/panel/cartridge_manage.js";
import { installUpdater, checkForUpdates } from "./js/updater.js";

initTheme();

async function init() {
  // Before get_state: if the library fails to load, the help panel is exactly
  // where the user goes to find out what they were supposed to configure.
  fillHelpPanel();

  try {
    const data = await invoke("get_state");
    state.G = data.games || [];
    state.completed = new Set(data.completed || []);
    state.achProgress = data.ach_progress || {};
    state.hltbCache = data.hltb_cache || {};
    state.drmCache = data.drm_cache || {};
    state.sizeCache = data.size_cache || {};
    state.NS = data.non_steam || [];
    state.completedNS = new Set(data.completed_nonsteam || []);
    state.GOG = data.gog_library || [];
    state.completedGog = new Set(data.completed_gog || []);
    state.EGS = data.egs_library || [];
    state.completedEgs = new Set(data.completed_egs || []);
    state.egsDrmCache = data.egs_drm_cache || {};
    await refreshInstalled();

    loadSettingsUI(data);

    if (!data.steam_id) {
      try {
        const detectedId = await invoke("detect_steam_id");
        if (detectedId) document.getElementById("cfgSteamId").value = detectedId;
      } catch (_) {}
    }

    try {
      const favIds = await invoke("get_steam_favorites");
      state.favorites = new Set(favIds || []);
    } catch (_) {
      state.favorites = new Set();
    }

    state.loaded = true;
    renderLibrary();
    if (!state.G.length && state.hasConfig) syncSteam();
  } catch (e) {
    document.getElementById("content").innerHTML = '<div class="loading" style="color:var(--danger)">No pude leer tu biblioteca: ' + esc(e) + '</div>';
  }
}

// The help panel shows where state.json really lives, which this build cannot
// know at author time.
async function fillHelpPanel() {
  try {
    const path = await invoke("state_path");
    for (const id of ["helpStatePath", "settingsStatePath"]) {
      const el = document.getElementById(id);
      if (el) el.textContent = path;
    }
    const footer = document.getElementById("footerStatePath");
    if (footer) footer.textContent = "Estado guardado en " + path + " \u2014 ";
  } catch (_) {
    // Leave the placeholders rather than showing a wrong path.
  }
}

// --- Tabs ---
const tabBar = document.querySelector(".tabs");
installTabKeys(tabBar);
tabBar.addEventListener("click", e => {
  const tab = e.target.closest(".tab"); if (!tab) return;
  selectTab(tabBar, tab);
  document.querySelectorAll(".tab-panel").forEach(p => p.classList.remove("active"));
  document.getElementById("panel-" + tab.dataset.tab).classList.add("active");
  if (tab.dataset.tab === "cartridge") openCartridgeManagePanel();
});

document.addEventListener("click", e => {
  const account = e.target.closest("[data-account]")?.dataset.account;
  if (account) goToAccount(account);
});

document.getElementById("importClose").addEventListener("click", closeImportModal);
document.getElementById("importOverlay").addEventListener("click", e => {
  if (e.target.id === "importOverlay") closeImportModal();
});

// --- Library tools ---
const content = document.getElementById("content");
// The tools stay on screen while the list is far down: what they bring starts
// from the top.
const showFromTop = () => { renderLibrary(); content.scrollTop = 0; };
installLibraryTools({ render: showFromTop, look: { installed: refreshInstalled, cartridge: refreshCartridges } });
installLetters(content);

// Nothing but the open tab scrolls, so the browser only pages through it with
// the keyboard inside it. From the tabs or the search box it's done here.
document.addEventListener("keydown", e => {
  const to = { PageDown: 1, PageUp: -1 }[e.key];
  if (!to || e.target.closest("textarea, select, .modal-overlay")) return;
  const panel = document.querySelector(".tab-panel.active");
  const area = panel.contains(content) ? content : panel;
  if (area.contains(e.target)) return;
  e.preventDefault();
  area.scrollBy({ top: to * area.clientHeight * 0.9 });
});

// --- Completed checkboxes ---
function showCompleted(source, id, done) {
  const set = state[STORES[source].done];
  if (done) set.add(id); else set.delete(id);
  // The list is rebuilt: the keyboard stays on the box it just ticked.
  const at = document.activeElement?.dataset;
  renderLibrary();
  if (at?.id && at.source) document.querySelector(`input[data-id="${at.id}"][data-source="${at.source}"]`)?.focus();
}
document.addEventListener("change", async e => {
  const { id: rawId, source } = e.target.dataset;
  if (!rawId || !STORES[source]) return;
  const id = parseInt(rawId, 10);
  const done = e.target.checked;
  showCompleted(source, id, done);
  try {
    await saveCompleted(source, id, done);
  } catch (_) {
    showCompleted(source, id, !done);
  }
});
onCompletedElsewhere(({ source, id, done }) => showCompleted(source, id, done));

// #187: a game opens in its own window, so it can be moved, resized past this
// window's bounds, and left open beside the list. `source` tells the backend
// which library to look the id up in: the stores share no namespace.
content.addEventListener("click", e => {
  if (e.target.type === "checkbox") return;
  const box = e.target.closest("tr")?.querySelector("input[data-id]");
  if (!box) return;
  invoke("open_detail_window", { appId: parseInt(box.dataset.id, 10), source: box.dataset.source })
    .catch(e => console.error("open_detail_window failed", e));
});

// The detail window fills the DRM / HowLongToBeat / achievement caches for
// whichever game is open there. Re-read state so the list behind it reflects
// what was just fetched instead of going stale until the next sync.
// One detail open emits this up to three times in a row (achievements, DRM,
// HowLongToBeat), and each answer is the whole ~2.8 MB state. Coalesce them:
// wait a moment for the burst to end, and never run two refreshes at once.
let libraryRefreshTimer = null;
let libraryRefreshRunning = false;
let libraryRefreshAgain = false;
listen("library-updated", () => {
  clearTimeout(libraryRefreshTimer);
  libraryRefreshTimer = setTimeout(refreshLibrary, 300);
});

async function refreshLibrary() {
  if (libraryRefreshRunning) {
    libraryRefreshAgain = true;
    return;
  }
  libraryRefreshRunning = true;
  try {
    const data = await invoke("get_state");
    state.G = data.games || [];
    state.achProgress = data.ach_progress || {};
    state.hltbCache = data.hltb_cache || {};
    state.drmCache = data.drm_cache || {};
    state.sizeCache = data.size_cache || {};
    state.EGS = data.egs_library || [];
    state.egsDrmCache = data.egs_drm_cache || {};
    state.NS = data.non_steam || [];
    renderLibrary();
  } catch (_) {
    // A failed refresh just means the list is a sync behind; not worth a toast.
  } finally {
    libraryRefreshRunning = false;
    if (libraryRefreshAgain) {
      libraryRefreshAgain = false;
      refreshLibrary();
    }
  }
}

installSettingsHandlers();
installJobBar();
installRefreshMenu();
installThemeSwitcher();
installExternalLinks();
installReport();
installModalA11y();
installRowKeys();
installUpdater();

getVersion().then(v => { document.getElementById("appVersion").textContent = "v" + v; });
init();
// Off the critical path: the library loads first, the banner shows up when
// (and if) GitHub answers.
checkForUpdates();
