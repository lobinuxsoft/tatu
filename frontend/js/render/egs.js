import { state } from "../state.js";
import { esc } from "../utils.js";
import { emptyLibrary, markEmpty } from "./empty.js";
import { buildGameRow, matchesQuery, passesInstalled, renderInstalledToggle, renderLetterGroupedList } from "./game_list.js";
import { renderDrmInlineBadge } from "../panel/drm_view.js";

const CONNECT_HTML = emptyLibrary(
  "Tus juegos de Epic Games",
  "Conectá tu cuenta desde el navegador para verlos acá y llevarlos al cartucho.",
  ["Conectar Epic Games", "account", "egs"],
);
const EMPTY_HTML = emptyLibrary(
  "Todavía no hay juegos de Epic Games",
  "Tu cuenta ya está conectada: falta traer la biblioteca.",
  ["Actualizar todo", "refresh", "all"],
);
const NO_MATCH_HTML = '<div class="loading" style="color:var(--fg-dim)">No hay juegos con estos filtros.</div>';

// Same alphabetical-grouped list engine Steam/GOG's tabs run on
// (render/game_list.js) — filtered by name/developer search.
export function renderEgs() {
  document.getElementById("tabEgsCount").textContent = "(" + state.EGS.length + ")";

  renderInstalledToggle("egs", state.EGS);

  const q = state.egsQ;
  const filtered = state.EGS.filter(g => (!q || matchesQuery(g, q)) && passesInstalled("egs", g.id));

  let comp = 0;
  const items = filtered.map(g => {
    const chk = state.completedEgs.has(g.id);
    if (chk) comp++;
    return { ...g, name: g.title, chk };
  });

  const contentEl = document.getElementById("egsContent");
  const navEl = document.getElementById("lNavEgs");

  markEmpty(contentEl, state.EGS.length === 0);
  if (state.EGS.length === 0) {
    contentEl.innerHTML = state.egsConnected ? EMPTY_HTML : CONNECT_HTML;
    navEl.innerHTML = "";
  } else {
    renderLetterGroupedList({
      items,
      buildRowHtml: buildRow,
      contentEl,
      navEl,
      rightColumnHeader: "Developer",
      emptyHtml: NO_MATCH_HTML,
    });
  }

  const total = items.length;
  const pct = total ? Math.round((comp / total) * 100) : 0;
  document.getElementById("egsComp").textContent = comp;
  document.getElementById("egsPend").textContent = total - comp;
  document.getElementById("egspBar").style.width = pct + "%";
  document.getElementById("egspText").textContent = pct + "% (" + comp + "/" + total + ")";
}

// No genre tags — EGS's catalog exposes no genre field (checked live, see
// egs_account::mod.rs). Right column shows developer instead of a year.
function buildRow(g) {
  const img = g.icon_url ? `<img src="${esc(g.icon_url)}" loading="lazy">` : "";
  let tagsHtml = "";
  if (state.cartridgeCache.has(`egs:${g.id}`)) tagsHtml += `<span class="tag tag-cartridge">\u{1F4BF} En cartucho</span>`;
  const dev = (g.developers && g.developers[0]) || "—";
  return buildGameRow({
    id: g.id,
    listKey: "egs",
    chk: g.chk,
    name: g.title,
    imgHtml: img,
    extraNameHtml: renderDrmInlineBadge(state.egsDrmCache[g.id]),
    tagsHtml,
    rightText: esc(dev),
  });
}
