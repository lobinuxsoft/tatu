import { state } from "../state.js";
import { gCat } from "../utils.js";

// The library list, its search, filters and orders work on entries: one shape
// for a game wherever it was bought, so none of them has to know what each
// store calls things. What a store doesn't tell stays null.
export function steamEntries() {
  return state.G.map(g => {
    const seen = state.achProgress[g.id];
    const size = state.sizeCache[g.id];
    return {
      source: "steam",
      id: g.id,
      name: g.name,
      genres: g.genres || [],
      studios: [...(g.developers || []), ...(g.publishers || [])],
      kind: gCat(g),
      icon: g.icon ? `https://media.steampowered.com/steamcommunity/public/images/apps/${g.id}/${g.icon}.jpg` : "",
      done: state.completed.has(g.id),
      favorite: state.favorites.has(g.id),
      installed: state.installed.steam.has(g.id),
      cartridge: state.cartridgeCache.has(`steam:${g.id}`),
      cards: !!g.has_cards,
      hours: g.hours || 0,
      achievements: g.achievements > 0 ? { got: seen ? seen[0] : null, total: seen ? seen[1] : g.achievements } : null,
      hltb: state.hltbCache[g.id] || null,
      // Without an install the size is what Steam publishes, an upper bound.
      size: size && size.bytes > 0 ? { bytes: size.bytes, estimate: size.source?.kind === "appinfo" } : null,
      drm: state.drmCache[g.id] || null,
    };
  });
}
