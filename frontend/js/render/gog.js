import { state } from "../state.js";
import { esc } from "../utils.js";
import { emptyLibrary, markEmpty } from "./empty.js";
import { buildGameRow, matchesQuery, passesInstalled, renderInstalledToggle, renderLetterGroupedList } from "./game_list.js";

const CONNECT_HTML = emptyLibrary(
  "Tus juegos de GOG",
  "Conectá tu cuenta desde el navegador para verlos acá y llevarlos al cartucho.",
  ["Conectar GOG", "account", "gog"],
);
const EMPTY_HTML = emptyLibrary(
  "Todavía no hay juegos de GOG",
  "Tu cuenta ya está conectada: falta traer la biblioteca.",
  ["Actualizar todo", "refresh", "all"],
);
const NO_MATCH_HTML = '<div class="loading" style="color:var(--fg-dim)">No hay juegos con estos filtros.</div>';

// Same alphabetical-grouped list engine Steam's tab runs on
// (render/game_list.js) — filtered by name/genre search, same as Steam's
// own `state.q` filter does for its own list.
export function renderGog() {
  document.getElementById("tabGogCount").textContent = "(" + state.GOG.length + ")";

  renderInstalledToggle("gog", state.GOG);

  const q = state.gogQ;
  const filtered = state.GOG.filter(g => (!q || matchesQuery(g, q)) && passesInstalled("gog", g.id));

  let comp = 0;
  const items = filtered.map(g => {
    const chk = state.completedGog.has(g.id);
    if (chk) comp++;
    return { ...g, name: g.title, chk };
  });

  const contentEl = document.getElementById("gogContent");
  const navEl = document.getElementById("lNavGog");

  markEmpty(contentEl, state.GOG.length === 0);
  if (state.GOG.length === 0) {
    contentEl.innerHTML = state.gogConnected ? EMPTY_HTML : CONNECT_HTML;
    navEl.innerHTML = "";
  } else {
    renderLetterGroupedList({
      items,
      buildRowHtml: buildRow,
      contentEl,
      navEl,
      rightColumnHeader: "Año",
      emptyHtml: NO_MATCH_HTML,
    });
  }

  const total = items.length;
  const pct = total ? Math.round((comp / total) * 100) : 0;
  document.getElementById("gogComp").textContent = comp;
  document.getElementById("gogPend").textContent = total - comp;
  document.getElementById("gogpBar").style.width = pct + "%";
  document.getElementById("gogpText").textContent = pct + "% (" + comp + "/" + total + ")";
}

// Genre tags computed here (GOG-specific data), handed to the same shared
// row template Steam's own buildRow (render/steam.js) uses.
function buildRow(g) {
  const img = g.icon_url ? `<img src="${esc(g.icon_url)}" loading="lazy">` : "";
  let tagsHtml = (g.genres || []).map(x => `<span class="tag tag-genre">${esc(x)}</span>`).join("");
  if (state.cartridgeCache.has(`gog:${g.id}`)) tagsHtml += `<span class="tag tag-cartridge">\u{1F4BF} En cartucho</span>`;
  const year = g.release_date ? g.release_date.slice(0, 4) : "—";
  return buildGameRow({
    id: g.id,
    listKey: "gog",
    chk: g.chk,
    name: g.title,
    imgHtml: img,
    tagsHtml,
    rightText: year,
  });
}
