import { invoke } from "../tauri.js";
import { cancelScope } from "../downloads.js";
import { esc, formatBytes } from "../utils.js";
import { driveTag } from "../modals/drive_tag.js";
import { renderFormatConfirm } from "../modals/format_cartridge.js";

// Short labels for the same Preservability kinds the Steam tab's filter
// buttons already use (see index.html's #presRow) — no need for a second
// vocabulary here.
const PRES_LABEL = {
  trivial: "💾 Trivial",
  easy: "🔧 Easy (Goldberg)",
  alternative: "🍬 GOG",
  removed: "💧 Removido",
  hard: "🧱 Difícil",
  unknown: "? Desconocido",
};

function body() {
  return document.getElementById("cartridgeManageBody");
}

// Entry point, called every time the "Cartucho" tab is opened — a fresh
// scan each time rather than a cached one, since what's physically plugged
// in can change between visits.
export async function openCartridgeManagePanel() {
  await showDriveList();
}

// Lists EVERY removable drive, cartridge or not (#232) — formatting used to
// only be reachable through a specific game's "Instalar en un cartucho"
// modal, which meant there was no direct way to just turn a blank drive
// into a cartridge (or wipe and redo one) without that detour.
async function showDriveList() {
  const el = body();
  el.innerHTML = `<div class="loading"><div class="spinner"></div><br>Buscando discos...</div>`;
  try {
    const drives = await invoke("list_removable_drives");
    const withStatus = [];
    for (const drive of drives) {
      const isCartridge =
        !!drive.mount_point && (await invoke("has_cartridge_structure", { mountPoint: drive.mount_point }));
      withStatus.push({ drive, isCartridge });
    }

    if (!withStatus.length) {
      el.innerHTML = `<div class="cartridge-warn">No hay ningún disco removible conectado.</div>`;
      return;
    }

    let html = `<div class="cartridge-guide">Elegí un disco. Los cartuchos se abren para manejarlos; con el resto podés armar uno nuevo, borrando lo que tengan.</div>`;
    for (const { drive, isCartridge } of withStatus) {
      // A cartridge can still be looked at read-only; anything else could
      // only be formatted, which the backend refuses on a read-only drive.
      const disabled = drive.read_only && !isCartridge ? " disabled" : "";
      html +=
        `<div class="collection-row${disabled}" role="button" tabindex="0" aria-disabled="${!!disabled}" data-id="${esc(drive.id)}">` +
        `<span class="collection-name">${esc(drive.label || "Sin nombre")}</span>` +
        `<span class="collection-count">${formatBytes(drive.total_bytes)} ${driveTag(drive, isCartridge)}</span></div>`;
    }
    el.innerHTML = html;
    el.onclick = e => {
      const row = e.target.closest(".collection-row");
      if (!row || row.classList.contains("disabled")) return;
      const picked = withStatus.find(d => d.drive.id === row.dataset.id);
      if (!picked) return;
      if (picked.isCartridge) {
        showCartridge(picked.drive);
      } else if (!picked.drive.mount_point) {
        openUnmounted(picked.drive);
      } else {
        showFormatConfirm(picked.drive);
      }
    };
  } catch (e) {
    el.innerHTML = `<div class="cartridge-warn">Error al leer discos: ${esc(String(e))}</div>`;
  }
}

// An unmounted drive can't be told apart from a finished cartridge, so it is
// mounted and checked before offering to wipe it. One that won't mount (no
// filesystem yet, or a damaged one) can still be formatted.
async function openUnmounted(drive) {
  body().innerHTML = `<div class="loading"><div class="spinner"></div><br>Montando disco...</div>`;
  try {
    const mountPoint = await invoke("mount_cartridge", { device: drive.id });
    const mounted = { ...drive, mount_point: mountPoint };
    if (await invoke("has_cartridge_structure", { mountPoint })) {
      showCartridge(mounted);
    } else {
      showFormatConfirm(mounted);
    }
  } catch {
    showFormatConfirm(drive, {
      contents: "No pude leer este disco, así que no sé qué tiene. Si puede haber algo tuyo, revisalo antes de seguir.",
    });
  }
}

function showFormatConfirm(drive, { contents, onCancel = () => showDriveList() } = {}) {
  const el = body();
  renderFormatConfirm(el, drive, {
    contents,
    onCancel,
    onSuccess: fresh => showCartridge(fresh),
    onError: msg => {
      el.innerHTML =
        `<div class="cartridge-warn">${esc(msg)}</div>` +
        `<div class="cartridge-actions"><button class="cartridge-btn-secondary" id="cartFormatBack">Volver</button></div>`;
      document.getElementById("cartFormatBack").onclick = () => showDriveList();
    },
  });
}

async function showCartridge(drive) {
  const el = body();
  el.innerHTML = `<div class="loading"><div class="spinner"></div><br>Leyendo cartucho...</div>`;
  try {
    const apps = await invoke("list_cartridge_apps", { mountPoint: drive.mount_point });
    // Best-effort (#228): the app list is the important part, a usage scan
    // failing (a mid-eject race, an odd filesystem) shouldn't block it.
    const usage = await invoke("get_cartridge_usage", { mountPoint: drive.mount_point }).catch(() => null);
    renderCartridge(drive, apps, usage);
  } catch (e) {
    el.innerHTML = `<div class="cartridge-warn">Error al leer el cartucho: ${esc(String(e))}</div>`;
  }
}

// Stable per-game color: hashed from the app_id rather than array index, so
// a game keeps the same color across re-renders even if others are
// added/removed around it. The launcher and "Otros" get fixed colors —
// always present, always meant to stand out/recede the same way.
function colorForApp(appId) {
  const hue = (appId * 47) % 360;
  return `hsl(${hue}, 60%, 55%)`;
}

// Bar + legend (#228): total/free/used, with used broken into the launcher
// (ONE combined segment — the player doesn't care it's a binary plus a
// bundled runtime), one segment per game, and a residual "Otros" so the
// bar always adds up to what the filesystem itself reports as used.
function renderUsage(usage) {
  if (!usage) return "";

  const segments = [{ label: "Launcher", bytes: usage.launcher_bytes, color: "var(--accent)" }];
  for (const app of usage.apps) {
    segments.push({ label: app.name, bytes: app.bytes, color: colorForApp(app.app_id) });
  }
  if (usage.other_bytes > 0) {
    segments.push({ label: "Otros", bytes: usage.other_bytes, color: "var(--fg-dim)" });
  }

  const total = usage.total_bytes || 1;
  const bar = segments
    .map(
      s =>
        `<div class="cartridge-usage-segment" style="width:${(s.bytes / total) * 100}%; background:${s.color}" title="${esc(s.label)}: ${formatBytes(s.bytes)}"></div>`
    )
    .join("");
  const freeBar = `<div class="cartridge-usage-segment is-free" style="width:${(usage.free_bytes / total) * 100}%" title="Libre: ${formatBytes(usage.free_bytes)}"></div>`;

  const legend = segments
    .concat([{ label: "Libre", bytes: usage.free_bytes, color: null }])
    .map(
      s =>
        `<div class="cartridge-usage-legend-item">` +
        `<span class="cartridge-usage-swatch${s.color ? "" : " is-free"}" style="${s.color ? `background:${s.color}` : ""}"></span>` +
        `${esc(s.label)} — ${formatBytes(s.bytes)}</div>`
    )
    .join("");

  return (
    `<div class="cartridge-usage">` +
    `<div class="cartridge-usage-summary">${formatBytes(usage.free_bytes)} libres de ${formatBytes(usage.total_bytes)}</div>` +
    `<div class="cartridge-usage-bar">${bar}${freeBar}</div>` +
    `<div class="cartridge-usage-legend">${legend}</div>` +
    `</div>`
  );
}

// Row order IS the launcher's display order (#272) — `main.gd::_load_apps`
// just iterates the marker's `apps` array as-is, so up/down here plus a
// persist call is the entire feature, no new marker field involved.
function renderAppRows(apps) {
  if (!apps.length) {
    return `<div class="cartridge-warn">Este cartucho todavía no tiene juegos instalados.</div>`;
  }
  return apps
    .map((app, i) => {
      const pres = PRES_LABEL[app.preservability && app.preservability.kind] || PRES_LABEL.unknown;
      const standalone = app.standalone ? " · standalone" : "";
      return (
        `<div class="collection-row" data-app-id="${app.app_id}">` +
        `<input type="checkbox" class="cartridge-pick" data-remove-pick title="Seleccionar para quitar">` +
        `<span class="collection-name">${esc(app.name)}</span>` +
        `<span class="collection-count">${pres}${standalone}</span>` +
        `<span class="cartridge-reorder-btns">` +
        `<button class="cartridge-btn-icon" data-reorder="up" ${i === 0 ? "disabled" : ""} title="Subir">▲</button>` +
        `<button class="cartridge-btn-icon" data-reorder="down" ${i === apps.length - 1 ? "disabled" : ""} title="Bajar">▼</button>` +
        `</span></div>`
      );
    })
    .join("");
}

function renderCartridge(drive, apps, usage) {
  const el = body();

  el.innerHTML =
    `<div class="cartridge-guide">Cartucho: <b>${esc(drive.label || drive.id)}</b> ` +
    `(${formatBytes(drive.total_bytes)}) — ${apps.length} juego(s)</div>` +
    renderUsage(usage) +
    `<div id="cartAppRows">${renderAppRows(apps)}</div>` +
    // Opt-in (#212): a trailer runs 10-100+ MB and takes real time to
    // transcode, unlike art/description below which are always-on and
    // basically free — never checked by default.
    `<label class="cartridge-guide" style="display:flex; align-items:center; gap:8px; cursor:pointer;">` +
    `<input type="checkbox" id="cartIncludeTrailers"> Incluir trailers (pesa más, tarda más por juego)</label>` +
    `<div class="cartridge-actions">` +
    `<button class="cartridge-btn-secondary" id="cartManageBack">Volver a discos</button>` +
    // Reachable even though this drive is already a cartridge (#232) — the
    // only way to wipe and redo one before this was unplugging it and
    // re-triggering the per-game install flow from scratch.
    `<button class="cartridge-btn-danger-quiet" id="cartReformatBtn">Borrar y volver a armar…</button>` +
    `<button class="cartridge-btn-secondary" id="cartRemoveBtn" disabled>Quitar seleccionados</button>` +
    `<button class="cartridge-btn" id="cartPrepareBtn">Preparar launcher</button>` +
    `</div>` +
    `<div id="cartPrepareResult"></div>`;

  document.getElementById("cartManageBack").onclick = () => showDriveList();
  document.getElementById("cartReformatBtn").onclick = () =>
    showFormatConfirm(drive, {
      contents: apps.length
        ? `Este cartucho tiene ${apps.length} juego(s): se borran, y también las partidas que estén guardadas en el disco.`
        : "Este cartucho todavía no tiene juegos.",
      onCancel: () => showCartridge(drive),
    });
  document.getElementById("cartPrepareBtn").onclick = () =>
    prepareLauncher(drive, apps, document.getElementById("cartIncludeTrailers").checked);

  const rowsEl = document.getElementById("cartAppRows");
  const removeBtn = document.getElementById("cartRemoveBtn");
  const picked = () => [...rowsEl.querySelectorAll("[data-remove-pick]:checked")]
    .map(c => Number(c.closest(".collection-row").dataset.appId));
  rowsEl.onchange = () => { removeBtn.disabled = picked().length === 0; };
  removeBtn.onclick = () => removeApps(drive, apps, picked());
  rowsEl.onclick = async e => {
    const btn = e.target.closest("[data-reorder]");
    if (!btn || btn.disabled) return;
    const row = btn.closest(".collection-row");
    const appId = Number(row.dataset.appId);
    const idx = apps.findIndex(a => a.app_id === appId);
    const swapWith = btn.dataset.reorder === "up" ? idx - 1 : idx + 1;
    if (swapWith < 0 || swapWith >= apps.length) return;
    [apps[idx], apps[swapWith]] = [apps[swapWith], apps[idx]];
    rowsEl.innerHTML = renderAppRows(apps);
    try {
      await invoke("reorder_cartridge_apps", {
        mountPoint: drive.mount_point,
        order: apps.map(a => a.app_id),
      });
    } catch (err) {
      // Revert the visual swap — the marker on disk didn't change, so the
      // in-memory `apps` order must not either.
      [apps[idx], apps[swapWith]] = [apps[swapWith], apps[idx]];
      rowsEl.innerHTML = renderAppRows(apps);
      document.getElementById("cartReorderWarn")?.remove();
      rowsEl.insertAdjacentHTML(
        "afterend",
        `<div class="cartridge-warn" id="cartReorderWarn">No se pudo guardar el nuevo orden: ${esc(String(err))}</div>`
      );
    }
  };
}

// One failing game (files in use, drive hiccup) must not abort the rest, so
// each id is its own call and the failures are listed afterwards (#382).
async function removeApps(drive, apps, ids) {
  const names = ids.map(id => apps.find(a => a.app_id === id)?.name ?? id);
  const free = (await invoke("get_cartridge_usage", { mountPoint: drive.mount_point }).catch(() => null))
    ?.apps.filter(a => ids.includes(a.app_id)).reduce((n, a) => n + a.bytes, 0);
  const size = free ? ` Se liberan ~${formatBytes(free)}.` : "";
  if (!confirm(`¿Quitar del cartucho ${names.join(", ")}?${size} Se borran los archivos del juego y no se puede deshacer.`)) return;

  const btn = document.getElementById("cartRemoveBtn");
  btn.disabled = true;
  btn.textContent = "Quitando...";
  const failed = [];
  for (const id of ids) {
    try {
      await invoke("remove_from_cartridge", { appId: id, mountPoint: drive.mount_point });
    } catch (err) {
      failed.push(`${apps.find(a => a.app_id === id)?.name ?? id}: ${err}`);
    }
  }
  await showCartridge(drive);
  if (failed.length) {
    document.getElementById("cartAppRows")?.insertAdjacentHTML(
      "afterend",
      `<div class="cartridge-warn">No se pudo quitar: ${failed.map(esc).join(" · ")}</div>`
    );
  }
}

// Everything that's shared by the WHOLE cartridge rather than tied to one
// game's install — the launcher binary, the Linux runtime, and every app's
// art/description — batched here instead of firing per-game at install
// time (finishInstall in cartridge.js only does Goldberg injection now).
async function prepareLauncher(drive, apps, includeTrailers) {
  const result = document.getElementById("cartPrepareResult");
  // Reassigned below if ensure_symlinks remounts the device onto a different
  // path (#246) — every later step in this run must target wherever the
  // device actually landed, not the pre-remount path.
  let mountPoint = drive.mount_point;
  const setStatus = msg => {
    result.innerHTML = `<div class="loading"><div class="spinner"></div><br>${esc(msg)}</div>`;
  };
  // The steps that download can be cancelled; the ones before them only
  // touch the drive.
  const downloads = cancelScope();
  const setDownloadStatus = msg => {
    downloads.check();
    setStatus(msg);
    result.insertAdjacentHTML(
      "beforeend",
      `<div class="cartridge-actions"><button class="cartridge-btn-secondary" id="cartPrepareCancel">Cancelar</button></div>`
    );
    document.getElementById("cartPrepareCancel").onclick = e => {
      e.target.disabled = true;
      downloads.cancel();
    };
  };
  // Best effort: one missing cover never stops the rest.
  const fetchAsset = (command, args) => downloads.run(command, args).catch(() => {});

  // Found live-testing with the user: nothing stopped "Volver a discos" or
  // a second "Preparar launcher" click mid-run — either tears down the DOM
  // nodes this function is still writing to, or races a second copy of the
  // same invokes. Locked for the duration, restored in `finally` either way.
  const checkbox = document.getElementById("cartIncludeTrailers");
  const backBtn = document.getElementById("cartManageBack");
  const prepareBtn = document.getElementById("cartPrepareBtn");
  // Wiping the drive or deleting games while files are being copied to it.
  const reformatBtn = document.getElementById("cartReformatBtn");
  const appRows = document.getElementById("cartAppRows");
  const removeBtn = document.getElementById("cartRemoveBtn");
  reformatBtn.disabled = true;
  appRows.inert = true;
  removeBtn.disabled = true;
  checkbox.disabled = true;
  backBtn.disabled = true;
  prepareBtn.disabled = true;

  let symlinkWarning = "";
  let drmNotice = "";
  try {
    // Fixes Proton itself, not just standalone/Goldberg — Steam-native
    // Proton launches from the cartridge fail the exact same way without
    // this. Unix-only (Windows never routes NTFS through udisks2), so a
    // "not found" here just means the platform doesn't need it.
    setStatus("Habilitando symlinks NTFS para Proton (puede pedir tu contraseña de administrador)...");
    try {
      const symResult = await invoke("ensure_symlinks", { mountPoint });
      if (symResult && symResult.changed && symResult.mount_point) {
        mountPoint = symResult.mount_point;
      }
    } catch (e) {
      const raw = String(e);
      if (!/not found|unknown command/i.test(raw)) {
        symlinkWarning =
          `<div class="cartridge-warn">No se pudo habilitar symlinks NTFS — los juegos con Proton ` +
          `pueden no arrancar: ${esc(raw)}</div>`;
      }
    }

    // Re-classifies every installed app against live DRM sources plus the
    // local-file fallback (#238) and injects Goldberg for whatever newly
    // resolves to Easy — not just what was known back when the game
    // finished installing. Runs before the runtime-bundling check below so
    // a game that just flipped to Easy still gets the Proton runtime it
    // now needs, not only ones classified Easy from the start.
    setStatus("Analizando DRM de cada juego instalado...");
    try {
      const drmResults = await invoke("refresh_cartridge_drm", { mountPoint });
      for (const r of drmResults) {
        const app = apps.find(a => a.app_id === r.app_id);
        if (app && r.drm_info) {
          app.preservability = r.drm_info.preservability;
        }
        if (app && r.goldberg_injected) {
          app.standalone = true;
        }
      }
      const injected = drmResults.filter(r => r.goldberg_injected).map(r => r.name);
      const failed = drmResults.filter(r => r.error);
      let notices = "";
      if (injected.length) {
        notices += `<div class="import-result import-result-ok">Goldberg agregado a: ${injected.map(esc).join(", ")}.</div>`;
      }
      if (failed.length) {
        const items = failed.map(r => `<li>${esc(r.name)}: ${esc(r.error)}</li>`).join("");
        notices += `<div class="cartridge-warn">No se pudo preparar standalone para:<ul>${items}</ul></div>`;
      }
      drmNotice = notices;
    } catch (e) {
      drmNotice = `<div class="cartridge-warn">No se pudo re-analizar el DRM del cartucho: ${esc(String(e))}</div>`;
    }

    setStatus("Copiando el launcher (Linux + Windows)...");
    await invoke("install_launcher_binaries", { mountPoint });

    if (apps.some(a => a.preservability && a.preservability.kind === "easy")) {
      // Hundreds of MB copied from Tatu's own cache onto whatever drive is
      // plugged in — no network involved, but real disk write time on a
      // slow USB stick, same one #217 already found stalling under load.
      setDownloadStatus("Preparando runtime de Linux (Proton)... puede tardar según la velocidad del disco.");
      await downloads.run("bundle_linux_runtime", { mountPoint });
    }

    // GOG apps carry a GOG product id in `app_id`, not a Steam appid, so
    // none of these three can key off it directly. Each GOG variant tries
    // to resolve the same title to a Steam listing first (real per-appid
    // art/description/screenshots when a GOG game also happens to be sold
    // on Steam) and falls back to SteamGridDB's own title search for art
    // only when no Steam match exists — description/screenshots have no
    // non-Steam source wired here at all, so those two are just empty
    // without a match. Live-reported (#243 follow-up): a downloaded GOG
    // game showed a blank launcher card next to Steam entries with real art.
    const steamApps = apps.filter(a => a.source !== "gog" && a.source !== "non_steam");
    const gogApps = apps.filter(a => a.source === "gog");
    // Non-Steam shortcuts have their own id space (the Steam shortcut id,
    // not a real Steam appid) — routing them through `fetch_cartridge_art`/
    // `fetch_cartridge_description` like a Steam app queried SteamGridDB/the
    // store with that shortcut id as if it were one. `fetch_non_steam_
    // cartridge_*` keys off `state.non_steam`/`state.artwork` instead (#236).
    const nonSteamApps = apps.filter(a => a.source === "non_steam");
    for (let i = 0; i < steamApps.length; i++) {
      const app = steamApps[i];
      setDownloadStatus(`Bajando arte, descripción y capturas (${i + 1}/${steamApps.length}): ${app.name}`);
      await Promise.all([
        fetchAsset("fetch_cartridge_art", { appId: app.app_id, mountPoint }),
        fetchAsset("fetch_cartridge_description", { appId: app.app_id, mountPoint }),
        fetchAsset("fetch_cartridge_screenshots", { appId: app.app_id, mountPoint }),
      ]);
    }
    for (let i = 0; i < gogApps.length; i++) {
      const app = gogApps[i];
      setDownloadStatus(`Bajando arte, descripción y capturas (GOG) (${i + 1}/${gogApps.length}): ${app.name}`);
      await Promise.all([
        fetchAsset("fetch_gog_cartridge_art", { appId: app.app_id, title: app.name, mountPoint }),
        fetchAsset("fetch_gog_cartridge_description", { appId: app.app_id, title: app.name, mountPoint }),
        fetchAsset("fetch_gog_cartridge_screenshots", { appId: app.app_id, title: app.name, mountPoint }),
      ]);
    }
    for (let i = 0; i < nonSteamApps.length; i++) {
      const app = nonSteamApps[i];
      setDownloadStatus(`Bajando arte, descripción y capturas (${i + 1}/${nonSteamApps.length}): ${app.name}`);
      await Promise.all([
        fetchAsset("fetch_non_steam_cartridge_art", { nonSteamId: app.app_id, mountPoint }),
        fetchAsset("fetch_non_steam_cartridge_description", { nonSteamId: app.app_id, mountPoint }),
        fetchAsset("fetch_non_steam_cartridge_screenshots", { nonSteamId: app.app_id, mountPoint }),
      ]);
    }

    // Separate loop, after art/description: transcoding a trailer takes
    // real wall-clock time (ffmpeg, not just an HTTP GET), worth its own
    // per-game progress line instead of hiding inside the loop above.
    if (includeTrailers) {
      for (let i = 0; i < steamApps.length; i++) {
        const app = steamApps[i];
        setDownloadStatus(`Bajando trailer (${i + 1}/${steamApps.length}): ${app.name}...`);
        await fetchAsset("fetch_cartridge_trailer", { appId: app.app_id, mountPoint });
      }
      for (let i = 0; i < gogApps.length; i++) {
        const app = gogApps[i];
        setDownloadStatus(`Bajando trailer (GOG) (${i + 1}/${gogApps.length}): ${app.name}...`);
        await fetchAsset("fetch_gog_cartridge_trailer", { appId: app.app_id, title: app.name, mountPoint });
      }
      for (let i = 0; i < nonSteamApps.length; i++) {
        const app = nonSteamApps[i];
        setDownloadStatus(`Bajando trailer (${i + 1}/${nonSteamApps.length}): ${app.name}...`);
        await fetchAsset("fetch_non_steam_cartridge_trailer", { nonSteamId: app.app_id, mountPoint });
      }
    }
    downloads.check();

    result.innerHTML =
      `<div class="import-result import-result-ok">✓ Cartucho listo — launcher instalado ` +
      `para Linux y Windows, ${apps.length} juego(s) preparados.</div>` +
      drmNotice +
      symlinkWarning;

    // Space just moved a lot (runtime bundled, art/screenshots/trailers
    // downloaded) — the bar chart drawn before this run started is stale.
    const usageEl = document.querySelector(".cartridge-usage");
    if (usageEl) {
      const usage = await invoke("get_cartridge_usage", { mountPoint }).catch(() => null);
      usageEl.outerHTML = renderUsage(usage);
    }
  } catch (e) {
    result.innerHTML = downloads.cancelled
      ? `<div class="cartridge-guide">Descarga cancelada. El launcher ya quedó copiado: tocá "Preparar launcher" para bajar lo que falta.</div>`
      : `<div class="cartridge-warn">No se pudo terminar de preparar el cartucho: ${esc(String(e))}</div>`;
  } finally {
    checkbox.disabled = false;
    backBtn.disabled = false;
    prepareBtn.disabled = false;
    reformatBtn.disabled = false;
    appRows.inert = false;
    removeBtn.disabled = !appRows.querySelector("[data-remove-pick]:checked");
  }
}
