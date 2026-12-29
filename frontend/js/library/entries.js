import { state } from "../state.js";
import { gCat } from "../utils.js";

// Where a game comes from, keyed by the name the backend gives each store.
// `done` is the set in `state` with the ones finished.
export const STORES = {
  steam: { label: "Steam", done: "completed", entries: steamEntries },
  gog: { label: "GOG", done: "completedGog", entries: gogEntries },
  egs: { label: "Epic", done: "completedEgs", entries: egsEntries },
  non_steam: { label: "Accesos directos", done: "completedNS", entries: shortcutEntries },
};

// The library list, its search, filters and orders work on entries: one shape
// for a game wherever it was bought, so none of them has to know what each
// store calls things. What a store doesn't tell stays null. The same game in
// two stores is two entries: they are two copies, installed separately.
export const libraryEntries = () => Object.values(STORES).flatMap(store => store.entries());

function entry(source, id, own) {
  return {
    source,
    id,
    genres: [],
    studios: [],
    kind: "game",
    icon: "",
    done: state[STORES[source].done].has(id),
    favorite: false,
    installed: !!state.installed[source]?.has(id),
    cartridge: state.cartridgeCache.has(`${source}:${id}`),
    cards: false,
    hours: null,
    achievements: null,
    hltb: null,
    size: null,
    drm: null,
    ...own,
  };
}

function steamEntries() {
  return state.G.map(g => {
    const seen = state.achProgress[g.id];
    const size = state.sizeCache[g.id];
    return entry("steam", g.id, {
      name: g.name,
      genres: g.genres || [],
      studios: [...(g.developers || []), ...(g.publishers || [])],
      kind: gCat(g),
      icon: g.icon ? `https://media.steampowered.com/steamcommunity/public/images/apps/${g.id}/${g.icon}.jpg` : "",
      favorite: state.favorites.has(g.id),
      cards: !!g.has_cards,
      hours: g.hours || 0,
      achievements: g.achievements > 0 ? { got: seen ? seen[0] : null, total: seen ? seen[1] : g.achievements } : null,
      hltb: state.hltbCache[g.id] || null,
      // Without an install the size is what Steam publishes, an upper bound.
      size: size && size.bytes > 0 ? { bytes: size.bytes, estimate: size.source?.kind === "appinfo" } : null,
      drm: state.drmCache[g.id] || null,
    });
  });
}

// GOG only sells games without protection, so that answer needs no lookup.
const GOG_DRM = { status: { kind: "drm_free" }, preservability: { kind: "trivial" } };

function gogEntries() {
  return state.GOG.map(g => entry("gog", g.id, {
    name: g.title,
    genres: g.genres || [],
    studios: [...(g.developers || []), ...(g.publishers || [])],
    icon: g.icon_url || "",
    drm: GOG_DRM,
  }));
}

function egsEntries() {
  return state.EGS.map(g => entry("egs", g.id, {
    name: g.title,
    genres: g.genres || [],
    studios: g.developers || [],
    icon: g.icon_url || "",
    drm: state.egsDrmCache[g.id] || null,
  }));
}

// Shortcuts added by hand to the Steam client: their data is what the user
// saved in each one's window.
function shortcutEntries() {
  return state.NS.map(g => entry("non_steam", g.id, {
    name: g.name,
    genres: g.meta?.genres || [],
    hours: g.meta?.hours ?? null,
    hltb: g.meta?.hltb || null,
  }));
}
