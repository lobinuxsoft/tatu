import { state } from "../state.js";
import { steamEntries } from "../library/entries.js";
import { renderList } from "../library/list.js";
import { renderTools } from "../library/tools.js";
import { inScope, passes, sortEntries } from "../library/view.js";
import { emptyLibrary, markEmpty } from "./empty.js";

const FIRST_TIME_HTML = emptyLibrary(
  "Traé tu biblioteca",
  "Con Steam alcanza para empezar: hace falta una API key gratis. GOG y Epic se suman cuando quieras.",
  ["Conectar Steam", "account", "steam"],
);
const EMPTY_HTML = emptyLibrary(
  "Todavía no hay juegos de Steam",
  "Tu cuenta ya está puesta. Si no aparecen, revisá que el Steam ID sea el tuyo y que la API key siga activa.",
  ["Actualizar todo", "refresh", "all"],
);
const NO_MATCH_HTML = emptyLibrary(
  "Ningún juego coincide",
  "Probá con otra palabra o sacá algún filtro.",
  ["Limpiar búsqueda y filtros", "filter-clear", ""],
);

export function renderSteam() {
  const content = document.getElementById("content");
  // The detail window shares these modules but has no library list; without
  // this guard every cache refresh from that window throws on the first
  // missing element.
  if (!content) return;
  document.getElementById("tabSteamCount").textContent = "(" + state.G.length + ")";
  markEmpty(content, !state.G.length);
  if (!state.G.length) {
    // Until the saved library is read, the page's own spinner stays.
    if (state.loaded) content.innerHTML = state.hasConfig ? EMPTY_HTML : FIRST_TIME_HTML;
    return;
  }

  const entries = steamEntries();
  const shown = sortEntries(entries.filter(e => inScope(e) && passes(e)));
  renderTools(entries, shown);
  if (shown.length) renderList(content, shown);
  else content.innerHTML = NO_MATCH_HTML;
}
