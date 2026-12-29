import { invoke } from "../tauri.js";
import { cancelScope } from "../downloads.js";
import { state } from "../state.js";
import { esc, formatBytes } from "../utils.js";
import { libraryEntries, STORES } from "../library/entries.js";
import { renderLibrarySoon } from "../library/library.js";
import { driveTag } from "../modals/drive_tag.js";
import { renderFormatConfirm } from "../modals/format_cartridge.js";

const games = n => `${n} ${n === 1 ? "juego" : "juegos"}`;

// "Preparar launcher" writes to the drive for minutes: opening the tab again
// must not draw over it.
let busy = false;

function body() {
  return document.getElementById("cartridgeManageBody");
}

// Entry point, called every time the "Cartucho" tab is opened — a fresh
// scan each time rather than a cached one, since what's physically plugged
// in can change between visits.
export async function openCartridgeManagePanel() {
  if (!busy) await showDrives();
}

// EVERY removable drive, cartridge or not (#232). The cartridge comes first
// and open, since it's what one comes here for; the rest wait below, each
// with what can be done with it. `openId` picks which cartridge to open when
// there are several.
async function showDrives(openId) {
  const el = body();
  el.innerHTML = `<div class="loading"><div class="spinner"></div><br>Buscando discos...</div>`;
  let drives;
  try {
    drives = await invoke("list_removable_drives");
    for (const drive of drives) {
      drive.isCartridge =
        !!drive.mount_point && (await invoke("has_cartridge_structure", { mountPoint: drive.mount_point }));
    }
  } catch (e) {
    el.innerHTML = `<div class="cartridge-warn">Error al leer discos: ${esc(String(e))}</div>`;
    return;
  }

  const cartridges = drives.filter(d => d.isCartridge);
  const open = cartridges.find(d => d.id === openId) || cartridges[0];
  const others = drives.filter(d => d !== open);
  el.innerHTML =
    `<div class="cart-page"><div id="cartOpen"></div>` +
    (open ? "" : `<div class="settings-card"><h2>${drives.length ? "Ningún cartucho conectado" : "Conectá un disco"}</h2>` +
      `<p class="account-hint">Un cartucho es un disco o un pendrive con tus juegos, para jugar en otra PC. ` +
      `${drives.length ? "Podés armar uno con alguno de estos discos." : "No hay ningún disco removible conectado."}</p>` +
      `<button type="button" class="sync-btn" id="cartRescan">Buscar de nuevo</button></div>`) +
    (others.length ? `<div class="settings-card" id="cartOthers"><h2>${open ? "Otros discos" : "Discos conectados"}</h2>${others.map(driveRow).join("")}</div>` : "") +
    `</div>`;
  const rescan = document.getElementById("cartRescan");
  if (rescan) rescan.onclick = () => showDrives();
  el.onclick = e => {
    const btn = e.target.closest("[data-drive]");
    if (!btn) return;
    const drive = others.find(d => d.id === btn.dataset.drive);
    if (drive.isCartridge) showDrives(drive.id);
    else if (!drive.mount_point) openUnmounted(drive);
    else showFormatConfirm(drive);
  };
  if (open) await showCartridge(open);
}

function driveRow(drive) {
  // Anything that isn't a cartridge could only be formatted, which the
  // backend refuses on a read-only drive.
  const action = drive.isCartridge ? "Abrir"
    : drive.read_only ? ""
    : drive.mount_point ? "Convertir en cartucho…" : "Revisar…";
  return (
    `<div class="cart-row" data-id="${esc(drive.id)}">` +
    `<div class="cart-row-text"><b>${esc(drive.label || "Sin nombre")}</b> <small>${formatBytes(drive.total_bytes)}</small><br>${driveTag(drive, drive.isCartridge)}</div>` +
    (action ? `<button type="button" class="cartridge-btn-secondary" data-drive="${esc(drive.id)}">${action}</button>` : "") +
    `</div>`
  );
}

// An unmounted drive can't be told apart from a finished cartridge, so it is
// mounted and checked before offering to wipe it. One that won't mount (no
// filesystem yet, or a damaged one) can still be formatted.
async function openUnmounted(drive) {
  body().innerHTML = `<div class="loading"><div class="spinner"></div><br>Montando disco...</div>`;
  try {
    const mountPoint = await invoke("mount_cartridge", { device: drive.id });
    if (await invoke("has_cartridge_structure", { mountPoint })) {
      await showDrives(drive.id);
    } else {
      showFormatConfirm({ ...drive, mount_point: mountPoint });
    }
  } catch {
    showFormatConfirm(drive, {
      contents: "No pude leer este disco, así que no sé qué tiene. Si puede haber algo tuyo, revisalo antes de seguir.",
    });
  }
}

function showFormatConfirm(drive, { contents } = {}) {
  const el = body();
  el.onclick = null;
  el.innerHTML = `<div class="cart-page"><div class="settings-card" id="cartFormat"></div></div>`;
  const card = document.getElementById("cartFormat");
  renderFormatConfirm(card, drive, {
    contents,
    onCancel: () => showDrives(drive.id),
    onSuccess: fresh => showDrives(fresh.id),
    onError: msg => {
      card.innerHTML =
        `<div class="cartridge-warn">${esc(msg)}</div>` +
        `<div class="cartridge-actions"><button class="cartridge-btn-secondary" id="cartFormatBack">Volver</button></div>`;
      document.getElementById("cartFormatBack").onclick = () => showDrives();
    },
  });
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
    `<div class="cartridge-usage-bar">${bar}${freeBar}</div>` +
    `<div class="cartridge-usage-legend">${legend}</div>` +
    `</div>`
  );
}

// What it takes to play a game from the cartridge. The launcher only starts by itself what is marked `standalone`;
// a Steam game that isn't goes through Steam.
function howItRuns(app) {
  if (app.standalone) return ["ok", app.source === "steam" ? "Anda sin Steam" : "Anda sin la tienda"];
  if (app.source === "steam" && app.preservability?.kind === "easy") {
    return ["warn", "Va a andar sin Steam cuando prepares el launcher"];
  }
  return ["warn", `Necesita ${app.source === "steam" ? "Steam" : "la tienda"}`];
}

// The three things a cartridge needs before leaving with it, and which one is
// missing. `usage` and `prepared` arrive after the list: until then the
// launcher step says it's being checked.
function renderSteps(apps, usage, prepared) {
  const step = (kind, title, text) => `<div class="cart-step is-${kind}"><b>${title}</b>${text}</div>`;
  const bytes = usage ? usage.apps.reduce((n, a) => n + a.bytes, 0) : 0;
  const added = prepared ? apps.filter(a => !prepared.includes(a.app_id)).length : 0;
  let launcher;
  if (prepared === undefined) launcher = step("wait", "Launcher", "Revisando...");
  else if (!apps.length) launcher = step("wait", "Launcher", "Se prepara cuando haya juegos");
  else if (usage && !usage.launcher_bytes) launcher = step("now", "Falta preparar el launcher", "Es el programa que abre los juegos en la otra PC");
  else if (added) launcher = step("now", "Falta preparar el launcher", `Agregaste ${games(added)} desde la última vez`);
  else if (prepared) launcher = step("done", "Launcher listo", "Ya podés llevar el cartucho a otra PC");
  else launcher = step("wait", "Launcher copiado", "Si después agregaste juegos, preparalo de nuevo");
  return (
    step("done", "Disco armado", usage ? `${formatBytes(usage.free_bytes)} libres de ${formatBytes(usage.total_bytes)}` : "Listo para usar") +
    (apps.length
      ? step("done", `${games(apps.length)} en el cartucho`, bytes ? `${formatBytes(bytes)} en total` : "")
      : step("now", "Falta llevar juegos", "Con «Llevar al cartucho», en la ficha de cada uno")) +
    launcher
  );
}

// Row order IS the launcher's display order (#272) — `main.gd::_load_apps`
// just iterates the marker's `apps` array as-is, so up/down here plus a
// persist call is the entire feature.
function renderAppRows(apps, usage) {
  if (!apps.length) return `<p class="account-hint">Este cartucho todavía no tiene juegos.</p>`;
  const icons = new Map(libraryEntries().map(e => [`${e.source}:${e.id}`, e.icon]));
  return apps
    .map((app, i) => {
      const [kind, text] = howItRuns(app);
      const icon = icons.get(`${app.source}:${app.app_id}`);
      const bytes = usage?.apps.find(a => a.app_id === app.app_id)?.bytes;
      const name = esc(app.name);
      return (
        `<div class="cart-row" data-app-id="${app.app_id}">` +
        `<input type="checkbox" class="cartridge-pick" data-remove-pick aria-label="Elegir ${name} para quitar">` +
        (icon ? `<img src="${esc(icon)}" alt="" loading="lazy">` : '<span class="lib-noicon"></span>') +
        `<div class="cart-row-text"><b>${name}</b><br><small class="is-${kind}">${STORES[app.source]?.label || "Steam"} · ${text}</small></div>` +
        `<small>${bytes ? formatBytes(bytes) : ""}</small>` +
        `<span class="cartridge-reorder-btns">` +
        `<button type="button" class="cartridge-btn-icon" data-reorder="up" ${i === 0 ? "disabled" : ""} aria-label="Subir ${name}">▲</button>` +
        `<button type="button" class="cartridge-btn-icon" data-reorder="down" ${i === apps.length - 1 ? "disabled" : ""} aria-label="Bajar ${name}">▼</button>` +
        `</span></div>`
      );
    })
    .join("");
}

// `notice` is what the last "Preparar launcher" had to say, kept on screen
// after the cartridge is read again.
async function showCartridge(drive, notice = "") {
  const el = document.getElementById("cartOpen");
  el.innerHTML = `<div class="loading"><div class="spinner"></div><br>Leyendo cartucho...</div>`;
  let apps;
  try {
    apps = await invoke("list_cartridge_apps", { mountPoint: drive.mount_point });
  } catch (e) {
    el.innerHTML = `<div class="cartridge-warn">Error al leer el cartucho: ${esc(String(e))}</div>`;
    return;
  }
  // The library marks what is on the cartridge; this is the freshest answer.
  for (const app of apps) state.cartridgeCache.add(`${app.source}:${app.app_id}`);
  renderLibrarySoon();
  const name = esc(drive.label || drive.id);
  const locked = drive.read_only ? " disabled" : "";
  el.innerHTML =
    `<div class="settings-card"><div class="cart-head"><h2>${name}</h2>${driveTag(drive, true)}` +
    `<button type="button" class="cartridge-btn-secondary" id="cartAddGames">Agregar juegos</button>` +
    `<button type="button" class="cartridge-btn" id="cartPrepareBtn"${locked}>Preparar launcher</button></div>` +
    `<div id="cartUsage"></div>` +
    `<div class="cart-steps" id="cartSteps">${renderSteps(apps)}</div>` +
    // Opt-in (#212): a trailer runs 10-100+ MB and takes real time to
    // transcode, unlike art/description which are always-on and basically
    // free — never checked by default.
    `<label class="cartridge-confirm"><input type="checkbox" class="cartridge-pick" id="cartIncludeTrailers"${locked}>` +
    `<span>Incluir tráilers al preparar (pesan y tardan más)</span></label>` +
    `<div id="cartPrepareResult" role="status">${notice}</div></div>` +
    `<div class="settings-card"><h2>Juegos en el cartucho</h2>` +
    `<div id="cartAppRows">${renderAppRows(apps)}</div>` +
    (apps.length
      ? `<div class="cart-foot"><span class="account-hint">Este es el orden en que aparecen en el launcher.</span>` +
        `<button type="button" class="cartridge-btn-secondary" id="cartRemoveBtn" disabled>Quitar seleccionados…</button></div>`
      : "") +
    `</div>` +
    // Reachable even though this drive is already a cartridge (#232) — the
    // only way to wipe and redo one before this was unplugging it and
    // re-triggering the per-game install flow from scratch.
    (locked ? "" : `<div class="cart-foot"><span class="account-hint">¿Querés empezar de cero con ${name}?</span>` +
      `<button type="button" class="cartridge-btn-danger-quiet" id="cartReformatBtn">Borrar y volver a armar…</button></div>`);

  const rowsEl = document.getElementById("cartAppRows");
  rowsEl.inert = !!locked;
  let usage = null;
  installAppRows(drive, apps, rowsEl, () => usage);
  document.getElementById("cartAddGames").onclick = () => document.getElementById("tab-library").click();
  document.getElementById("cartPrepareBtn").onclick = () =>
    prepareLauncher(drive, apps, document.getElementById("cartIncludeTrailers").checked);
  if (!locked) {
    document.getElementById("cartReformatBtn").onclick = () =>
      showFormatConfirm(drive, {
        contents: apps.length
          ? `Este cartucho tiene ${games(apps.length)}: se borran, y también las partidas que estén guardadas en el disco.`
          : "Este cartucho todavía no tiene juegos.",
      });
  }

  // Adding up every file on a USB drive takes a while (#228): the games are
  // on screen already, and a scan that fails only leaves the figures out.
  const [found, prepared] = await Promise.all([
    invoke("get_cartridge_usage", { mountPoint: drive.mount_point }).catch(() => null),
    invoke("cartridge_prepared", { mountPoint: drive.mount_point }).catch(() => null),
  ]);
  if (!rowsEl.isConnected) return;
  usage = found;
  document.getElementById("cartUsage").innerHTML = renderUsage(usage);
  document.getElementById("cartSteps").innerHTML = renderSteps(apps, usage, prepared);
  drawAppRows(rowsEl, apps, usage);
}

// Draws the rows again without losing which ones were ticked.
function drawAppRows(rowsEl, apps, usage) {
  const picked = pickedApps(rowsEl);
  rowsEl.innerHTML = renderAppRows(apps, usage);
  for (const id of picked) {
    const box = rowsEl.querySelector(`[data-app-id="${id}"] [data-remove-pick]`);
    if (box) box.checked = true;
  }
}

const pickedApps = rowsEl => [...rowsEl.querySelectorAll("[data-remove-pick]:checked")]
  .map(c => Number(c.closest("[data-app-id]").dataset.appId));

function installAppRows(drive, apps, rowsEl, usage) {
  const removeBtn = document.getElementById("cartRemoveBtn");
  if (!removeBtn) return;
  rowsEl.onchange = () => { removeBtn.disabled = pickedApps(rowsEl).length === 0; };
  removeBtn.onclick = () => removeApps(drive, apps, pickedApps(rowsEl), usage());
  rowsEl.onclick = async e => {
    const btn = e.target.closest("[data-reorder]");
    if (!btn || btn.disabled) return;
    const appId = Number(btn.closest("[data-app-id]").dataset.appId);
    const { reorder } = btn.dataset;
    const from = apps.findIndex(a => a.app_id === appId);
    const to = reorder === "up" ? from - 1 : from + 1;
    if (to < 0 || to >= apps.length) return;
    [apps[from], apps[to]] = [apps[to], apps[from]];
    drawAppRows(rowsEl, apps, usage());
    // The row moved: the keyboard goes with it, to press again.
    const moved = rowsEl.querySelector(`[data-app-id="${appId}"]`);
    (moved.querySelector(`[data-reorder="${reorder}"]:not(:disabled)`) || moved.querySelector("[data-reorder]:not(:disabled)"))?.focus();
    document.getElementById("cartReorderWarn")?.remove();
    try {
      await invoke("reorder_cartridge_apps", {
        mountPoint: drive.mount_point,
        order: apps.map(a => a.app_id),
      });
    } catch (err) {
      // Revert the visual swap — the marker on disk didn't change, so the
      // in-memory `apps` order must not either.
      [apps[from], apps[to]] = [apps[to], apps[from]];
      drawAppRows(rowsEl, apps, usage());
      rowsEl.insertAdjacentHTML(
        "afterend",
        `<div class="cartridge-warn" id="cartReorderWarn">No se pudo guardar el nuevo orden: ${esc(String(err))}</div>`
      );
    }
  };
}

// One failing game (files in use, drive hiccup) must not abort the rest, so
// each id is its own call and the failures are listed afterwards (#382).
async function removeApps(drive, apps, ids, usage) {
  const picked = apps.filter(a => ids.includes(a.app_id));
  const free = usage?.apps.filter(a => ids.includes(a.app_id)).reduce((n, a) => n + a.bytes, 0);
  const size = free ? ` Se liberan ~${formatBytes(free)}.` : "";
  if (!confirm(`¿Quitar del cartucho ${picked.map(a => a.name).join(", ")}?${size} Se borran los archivos del juego y no se puede deshacer.`)) return;

  const unlock = lockPage();
  const btn = document.getElementById("cartRemoveBtn");
  btn.textContent = "Quitando...";
  const failed = [];
  for (const app of picked) {
    try {
      await invoke("remove_from_cartridge", { appId: app.app_id, mountPoint: drive.mount_point });
      state.cartridgeCache.delete(`${app.source}:${app.app_id}`);
    } catch (err) {
      failed.push(`${app.name}: ${err}`);
    }
  }
  unlock();
  await showCartridge(drive);
  if (failed.length) {
    document.getElementById("cartAppRows")?.insertAdjacentHTML(
      "afterend",
      `<div class="cartridge-warn">No se pudo quitar: ${failed.map(esc).join(" · ")}</div>`
    );
  }
}

// While files are written to a drive nothing else on the page may touch it:
// not another run, not a wipe, not leaving for another drive. Everything but
// the progress of what is running goes still.
function lockPage() {
  busy = true;
  const locked = [...body().querySelectorAll("button, input"), ...body().querySelectorAll("#cartAppRows, #cartOthers")]
    .map(el => ({ el, disabled: el.disabled, inert: el.inert }));
  for (const { el } of locked) {
    if ("disabled" in el) el.disabled = true;
    else el.inert = true;
  }
  return () => {
    busy = false;
    for (const { el, disabled, inert } of locked) {
      if ("disabled" in el) el.disabled = disabled;
      else el.inert = inert;
    }
  };
}

// The art, description, screenshots and trailer of a game come from commands
// with the same endings, one family per kind of id. GOG and Epic ids mean
// nothing to Steam or SteamGridDB: those go by title, looking for the same
// game on Steam first and falling back to SteamGridDB's own search.
const byTitle = { family: "gog_", args: app => ({ appId: app.app_id, title: app.name }) };
const ASSETS = {
  steam: { family: "", args: app => ({ appId: app.app_id }) },
  gog: byTitle,
  egs: byTitle,
  non_steam: { family: "non_steam_", args: app => ({ nonSteamId: app.app_id }) },
};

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

  // Found live-testing with the user: nothing stopped a second "Preparar
  // launcher" click mid-run, which races a second copy of the same invokes.
  const unlock = lockPage();

  let symlinkWarning = "";
  let drmNotice = "";
  let outcome;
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

    const fetchFor = (app, what) => {
      const { family, args } = ASSETS[app.source] || ASSETS.steam;
      return fetchAsset(`fetch_${family}cartridge_${what}`, { ...args(app), mountPoint });
    };
    for (const [i, app] of apps.entries()) {
      setDownloadStatus(`Bajando arte, descripción y capturas (${i + 1} de ${apps.length}): ${app.name}`);
      await Promise.all(["art", "description", "screenshots"].map(what => fetchFor(app, what)));
    }
    // Separate loop, after art/description: transcoding a trailer takes
    // real wall-clock time (ffmpeg, not just an HTTP GET), worth its own
    // per-game progress line instead of hiding inside the loop above.
    if (includeTrailers) {
      for (const [i, app] of apps.entries()) {
        setDownloadStatus(`Bajando tráiler (${i + 1} de ${apps.length}): ${app.name}`);
        await fetchFor(app, "trailer");
      }
    }
    downloads.check();

    // Only tells the next visit which games came later: not worth failing for.
    await invoke("mark_cartridge_prepared", { mountPoint, appIds: apps.map(a => a.app_id) }).catch(() => {});
    outcome =
      `<div class="import-result import-result-ok">✓ Launcher listo para Linux y Windows, con ${games(apps.length)}.</div>` +
      drmNotice +
      symlinkWarning;
  } catch (e) {
    outcome = downloads.cancelled
      ? `<div class="cartridge-guide">Descarga cancelada. El launcher ya quedó copiado: tocá "Preparar launcher" para bajar lo que falta.</div>`
      : `<div class="cartridge-warn">No se pudo terminar de preparar el cartucho: ${esc(String(e))}</div>`;
  } finally {
    unlock();
  }
  // Space, order of the steps and which games run by themselves just changed.
  await showCartridge({ ...drive, mount_point: mountPoint }, outcome);
}
