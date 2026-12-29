import { state } from "../state.js";
import { emptyLibrary } from "./empty.js";
import { libraryEntries } from "./entries.js";
import { renderList } from "./list.js";
import { renderTools } from "./tools.js";
import { inScope, inStore, passes, sortEntries } from "./view.js";

const CONNECT = "Conectá tu cuenta desde el navegador para verlos acá y llevarlos al cartucho.";
const REFRESH = ["Actualizar todo", "refresh", "all"];
const FIRST_TIME = emptyLibrary(
  "Traé tu biblioteca",
  "Con Steam alcanza para empezar: hace falta una API key gratis. GOG y Epic se suman cuando quieras.",
  ["Conectar Steam", "account", "steam"], ["Conectar GOG", "account", "gog"], ["Conectar Epic", "account", "egs"],
);
const NOT_YET = emptyLibrary("Todavía no hay juegos", "Tu cuenta ya está conectada: falta traer la biblioteca.", REFRESH);
const NO_MATCH = emptyLibrary(
  "Ningún juego coincide",
  "Probá con otra palabra o sacá algún filtro.",
  ["Limpiar búsqueda y filtros", "filter-clear", ""],
);
const EMPTY_STORE = {
  steam: () => (state.hasConfig
    ? emptyLibrary("Todavía no hay juegos de Steam", "Tu cuenta ya está puesta. Si no aparecen, revisá que el Steam ID sea el tuyo y que la API key siga activa.", REFRESH)
    : emptyLibrary("Tus juegos de Steam", "Hace falta una API key gratis, que da Steam.", ["Conectar Steam", "account", "steam"])),
  gog: () => (state.gogConnected ? NOT_YET : emptyLibrary("Tus juegos de GOG", CONNECT, ["Conectar GOG", "account", "gog"])),
  egs: () => (state.egsConnected ? NOT_YET : emptyLibrary("Tus juegos de Epic Games", CONNECT, ["Conectar Epic", "account", "egs"])),
  non_steam: () => emptyLibrary(
    "No hay accesos directos",
    "Son los juegos que agregaste a mano al cliente de Steam. Si tenés alguno, actualizá para leerlos.",
    REFRESH,
  ),
};

export function renderLibrary() {
  const content = document.getElementById("content");
  const entries = libraryEntries();
  document.getElementById("panel-library").classList.toggle("is-empty", !entries.length);
  if (!entries.length) {
    // Until the saved library is read, the page's own spinner stays.
    if (state.loaded) {
      const connected = state.hasConfig || state.gogConnected || state.egsConnected;
      content.innerHTML = connected ? NOT_YET : FIRST_TIME;
    }
    return;
  }

  const own = entries.filter(inStore);
  const shown = sortEntries(own.filter(e => inScope(e) && passes(e)));
  renderTools(entries, shown);
  if (shown.length) renderList(content, shown);
  else content.innerHTML = own.length ? NO_MATCH : EMPTY_STORE[state.view.store]();
}

// Runs once on the next animation frame, however many times it was asked for
// before then. Bulk progress (DRM for 500+ games) would rebuild the whole
// list once per event.
let queued = false;
export function renderLibrarySoon() {
  if (queued) return;
  queued = true;
  requestAnimationFrame(() => {
    queued = false;
    renderLibrary();
  });
}
