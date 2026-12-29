import { invoke, listen } from "./tauri.js";
import { state } from "./state.js";
import { formatBytes, gCat } from "./utils.js";
import { runJob } from "./job.js";
import { renderLibrary, renderLibrarySoon } from "./library/library.js";

const games = n => `${n} ${n === 1 ? "juego" : "juegos"}`;

// Commands that answer at once and then work on a background thread, telling
// how they go through events named `<prefix>_...`.
async function fromEvents(command, { progress, done, error }, onProgress) {
  let finish;
  const finished = new Promise((resolve, reject) => { finish = { resolve, reject }; });
  const stop = [
    await listen(progress, e => onProgress(e.payload || {})),
    await listen(done, e => finish.resolve(e.payload || {})),
  ];
  if (error) stop.push(await listen(error, e => finish.reject(e.payload)));
  try {
    await invoke(command);
    return await finished;
  } finally {
    stop.forEach(fn => fn());
  }
}

const STEAM = {
  name: "Steam",
  async run() {
    state.G = await invoke("sync_steam");
    renderLibrary();
    return `Steam, ${games(state.G.length)}`;
  },
};

const SHORTCUTS = {
  name: "Accesos directos",
  async run() {
    state.NS = await invoke("sync_nonsteam");
    renderLibrary();
    return `Accesos directos, ${games(state.NS.length)}`;
  },
};

// One request per owned title (#243, #343): slow enough on a real library to
// look like a hang without its own progress.
function storeStep(name, prefix, key) {
  return {
    name,
    async run(report) {
      const found = [];
      await fromEvents(
        `fetch_${prefix}_library`,
        { progress: `${prefix}_library_progress`, done: `${prefix}_library_done`, error: `${prefix}_library_error` },
        p => {
          report(name, p.current, p.total);
          if (p.game) found.push(p.game);
        },
      );
      state[key] = found;
      renderLibrary();
      return `${name}, ${games(found.length)}`;
    },
  };
}
const GOG = storeStep("GOG", "gog", "GOG");
const EPIC = storeStep("Epic Games", "egs", "EGS");

// What is on this machine right now: installed games, their size and the
// connected cartridges (#270) — none of it is remembered between sessions.
const THIS_PC = {
  name: "Lo que hay en esta PC",
  async run() {
    await refreshInstalled();
    const sizes = await invoke("scan_sizes");
    for (const s of sizes) state.sizeCache[s.app_id] = s;
    await readCartridges();
    renderLibrary();
    const local = sizes.filter(s => s.source && s.source.kind === "local_manifest");
    const bytes = local.reduce((sum, s) => sum + (s.bytes || 0), 0);
    return `${local.length} instalados de Steam${bytes ? ` (${formatBytes(bytes)})` : ""}` +
      (state.cartridgeCache.size ? `, ${games(state.cartridgeCache.size)} en cartuchos` : "");
  },
};

// About a second per game, only for the ones without the data yet.
const STEAM_DETAILS = {
  name: "Géneros y estudios",
  async run(report) {
    const p = await fromEvents(
      "fetch_details",
      { progress: "detail_progress", done: "details_done" },
      e => report("Géneros y estudios", e.current, e.total),
    );
    if (p.games) state.G = p.games;
    renderLibrary();
    return "Géneros y estudios";
  },
};

function drmStep(name, command, prefix, cache) {
  return {
    name,
    async run(report) {
      const p = await fromEvents(
        command,
        { progress: `${prefix}_progress`, done: `${prefix}_done` },
        e => {
          report(name, e.current, e.total);
          if (e.app_id && e.info) {
            state[cache][e.app_id] = e.info;
            renderLibrarySoon();
          }
        },
      );
      return `${name} (${games(p.total || 0)})`;
    },
  };
}
const STEAM_DRM = drmStep("Protección en Steam", "fetch_all_drm", "drm", "drmCache");
const EPIC_DRM = drmStep("Protección en Epic", "fetch_all_egs_drm", "egs_drm", "egsDrmCache");

// How long each game takes, from HowLongToBeat: one title at a time and with
// a breather, since it is a site for people. A game it doesn't have stays
// without one; when it stops answering there is no point in going on.
const DURATION = {
  name: "Cuánto duran",
  async run(report, signal) {
    const pending = state.G.filter(g => gCat(g) === "game" && !state.hltbCache[g.id]);
    const stopped = new Promise(resolve => signal.addEventListener("abort", () => resolve(null), { once: true }));
    let found = 0;
    let silent = 0;
    for (const [i, game] of pending.entries()) {
      if (signal.aborted) break;
      report("Cuánto duran", i + 1, pending.length);
      try {
        const hltb = await Promise.race([invoke("search_hltb", { appId: game.id, gameName: game.name }), stopped]);
        silent = 0;
        if (hltb) {
          state.hltbCache[game.id] = hltb;
          found++;
          renderLibrarySoon();
        }
      } catch (e) {
        if (++silent === 3) throw `HowLongToBeat no responde (${e})`;
      }
      await Promise.race([new Promise(resolve => setTimeout(resolve, 700)), stopped]);
    }
    return `Cuánto duran (${games(found)})`;
  },
};

export const syncSteam = () => runJob([STEAM, THIS_PC]);
export const syncGog = () => runJob([GOG, THIS_PC]);
export const syncEpic = () => runJob([EPIC, THIS_PC]);

export function refreshAll() {
  return runJob([
    ...(state.hasConfig ? [STEAM] : []),
    SHORTCUTS,
    ...(state.gogConnected ? [GOG] : []),
    ...(state.egsConnected ? [EPIC] : []),
    THIS_PC,
  ]);
}

export function fetchMissing() {
  return runJob([
    ...(state.G.length ? [STEAM_DETAILS, DURATION, STEAM_DRM] : []),
    ...(state.EGS.length ? [EPIC_DRM] : []),
  ]);
}

// Which games are installed on this machine, per store. Best-effort: on a
// failure the last known answer stays.
export async function refreshInstalled() {
  try {
    const found = await invoke("installed_games");
    state.installed = { steam: new Set(found.steam), gog: new Set(found.gog), egs: new Set(found.egs) };
  } catch (_) {}
}

async function readCartridges() {
  const apps = await invoke("list_all_cartridge_apps");
  state.cartridgeCache = new Set(apps.map(a => `${a.source}:${a.app_id}`));
}

// The games on the cartridges connected right now, with the same best effort.
export async function refreshCartridges() {
  try {
    await readCartridges();
  } catch (_) {}
}
