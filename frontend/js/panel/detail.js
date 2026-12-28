import { state } from "../state.js";
import { getCurrentWindow } from "../tauri.js";
import { loadGameDetails, loadAchievements, loadCards } from "./loaders.js";
import { artworkTabHtml, installArtworkTabHandlers } from "./artwork_tab.js";
import { gameNativeTabHtml, installGameNativeTab } from "./gamenative_tab.js";
import { pcTabHtml, installPcTab } from "./pc_tab.js";
import { openCartridgeModal } from "../modals/cartridge.js";
import { installDetailActions } from "./detail_actions.js";
import {
  detailHeaderShell,
  detailTabsShell,
  figuresShell,
  installDetailTabSwitcher,
  loadingPlaceholder,
} from "./detail_template.js";

// Renders the detail view into `#detailContent`. Since #187 that container
// lives in its own OS window (detail.html), not in a modal inside the main
// one — so there is no overlay to raise and no close button to wire: the
// window title bar owns both.
export function renderDetail(gameId) {
  const g = state.G.find(x => x.id === gameId);
  if (!g) {
    document.getElementById("detailContent").innerHTML =
      `<div class="loading">No encontré ese juego en la biblioteca.</div>`;
    return;
  }
  state.panelOpen = true;
  state.panelGameId = gameId;

  const tabs = [
    { key: "info", label: "Resumen", initialHtml: loadingPlaceholder("Cargando el resumen...") },
    { key: "logros", label: "Logros", initialHtml: loadingPlaceholder("Cargando logros...") },
  ];
  if (g.has_cards) {
    tabs.push({ key: "cromos", label: "Cromos", initialHtml: loadingPlaceholder("Cargando inventario de Steam (puede tardar unos segundos)...") });
  }
  tabs.push({ key: "arte", label: "Arte", initialHtml: artworkTabHtml() });
  tabs.push({ key: "pc", label: "Gráficos", right: true, initialHtml: pcTabHtml() });
  tabs.push({ key: "gamenative", label: "Android", right: true, initialHtml: gameNativeTabHtml() });

  document.getElementById("detailContent").innerHTML =
    detailHeaderShell(g.name, `<span>Steam</span><span id="dpMetaExtra"></span>`) +
    figuresShell([
      { id: "dpFigHours", label: "Jugado", value: g.hours > 0 ? `${g.hours} h` : "Sin jugar" },
      { id: "dpFigStory", label: "Historia" },
      { id: "dpFigAch", label: "Logros" },
      { id: "dpFigScore", label: "Metacritic" },
    ]) +
    detailTabsShell(tabs);
  installDetailTabSwitcher();
  installDetailActions({ source: "steam", id: g.id, onCartridge: () => openCartridgeModal(g.id) });
  installArtworkTabHandlers(g.id, g.name);
  installGameNativeTab("steam", g.id, g.name);
  installPcTab("steam", g.id);

  // Naming the OS window after the game is the point of having a window:
  // on a second monitor the task bar entry has to say which game it is.
  // document.title does not reach the native title bar, so ask Tauri.
  getCurrentWindow().setTitle(g.name + " — Tatu").catch(() => {});

  // Each part fills its own spot when it arrives; none of them holds up the
  // rest of the window.
  loadGameDetails(gameId);
  loadAchievements(gameId);
  if (g.has_cards) loadCards(gameId);
}
