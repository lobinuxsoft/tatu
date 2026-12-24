import { invoke, getCurrentWindow, opener } from "../tauri.js";
import { state } from "../state.js";
import { esc, formatBytes } from "../utils.js";
import { openEgsCartridgeModal } from "../modals/egs_cartridge.js";
import { artworkTabHtml, installArtworkTabHandlers } from "./artwork_tab.js";
import { pcTabHtml, installPcTab } from "./pc_tab.js";
import { loadEgsDrm } from "./loaders.js";
import {
  detailHeaderShell,
  headerImg,
  infoRow,
  cardGridItem,
  cardGrid,
  detailTabsShell,
  installDetailTabSwitcher,
  loadingPlaceholder,
} from "./detail_template.js";

// Same shared window template Steam/GOG's detail views use (#243). Just an
// "Info" tab plus "Arte" — no Logros/Cromos/Cheats (real Steam APIs GOG/EGS
// have no equivalent of). Description, screenshots and trailer load after
// the window opens (#347), from Epic's own store page or, when the game is
// also on Steam under the exact same title, from Steam.
export function renderEgsDetail(game) {
  // Same race-guard `panel/detail.js::renderDetail` sets for Steam —
  // loadEgsDrm checks this before touching the DOM, in case the user
  // navigates to a different game while the PCGW request is in flight.
  state.panelGameId = egsViewId(game);

  let infoHtml = `<div class="detail-info-row"><button class="cartridge-btn" id="egsCartridgeBtn">💾 Instalar en cartucho</button></div>`;
  if (game.developers && game.developers.length) {
    infoHtml += infoRow("Developer", esc(game.developers.join(", ")));
  }
  infoHtml += infoRow("Plataforma", "Epic Games Store");
  infoHtml += infoRow("App name", esc(game.app_name));
  infoHtml += infoRow("Peso de descarga", "Consultando...", "dpEgsSize");
  infoHtml += infoRow("DRM", `<span style="color:#6e7681">Consultando...</span>`, "dpEgsDrm");
  // Collapsed by default, same as GOG's: store descriptions can be long
  // enough to push the gallery far below the fold.
  infoHtml +=
    `<details class="detail-desc-toggle" id="dpEgsDescToggle"><summary>Descripción</summary>` +
    `<div id="dpEgsDesc">${loadingPlaceholder("Cargando descripción...")}</div></details>` +
    `<div id="dpEgsTrailer"></div>` +
    `<div id="dpEgsShots"></div>` +
    `<div id="dpEgsSources"></div>`;

  document.getElementById("detailContent").innerHTML =
    detailHeaderShell(game.title, `<span>Epic Games Store</span>`, headerImg(game.background_url)) +
    detailTabsShell([
      { key: "info", label: "Info", initialHtml: infoHtml },
      { key: "arte", label: "Arte", initialHtml: artworkTabHtml() },
      { key: "pc", label: "PC", right: true, initialHtml: pcTabHtml() },
    ]);
  installDetailTabSwitcher();
  document.getElementById("egsCartridgeBtn").onclick = () => openEgsCartridgeModal(game.id);
  installArtworkTabHandlers(game.id, game.title);
  installPcTab("egs", game.id);

  getCurrentWindow().setTitle(game.title + " — Tatu").catch(() => {});

  loadEgsDrm(game.id, game.title);
  loadEgsExtraDetails(game);

  // Fetches and parses the real manifest (no chunk bytes) — cheap enough to
  // run every time the detail window opens, same reasoning gog_detail.js's
  // own size row uses.
  invoke("egs_get_download_size", { appId: game.id })
    .then(info => {
      if (state.panelGameId !== egsViewId(game)) return;
      const value = document.querySelector("#dpEgsSize .detail-info-value");
      if (value) value.textContent = formatBytes(info.total_size);
    })
    .catch(e => {
      if (state.panelGameId !== egsViewId(game)) return;
      const value = document.querySelector("#dpEgsSize .detail-info-value");
      if (value) {
        value.textContent = String(e);
        value.style.color = "#484f58";
      }
    });
}

// Prefixed so an Epic game can't pass a Steam or GOG view's check by
// sharing its number.
function egsViewId(game) {
  return `egs:${game.id}`;
}

function loadEgsExtraDetails(game) {
  invoke("fetch_egs_extra_details", { appId: game.id })
    .then(details => {
      // The user may have moved to another game while this was in flight.
      if (state.panelGameId !== egsViewId(game)) return;

      const descEl = document.getElementById("dpEgsDesc");
      if (descEl) {
        // The library's own description is only a fallback: it's the
        // catalog's short text, already filtered when it just repeats the
        // title.
        const text = details.description || game.description;
        if (text) {
          descEl.innerHTML = `<div class="detail-desc" style="white-space:pre-wrap;">${esc(text)}</div>`;
        } else {
          document.getElementById("dpEgsDescToggle")?.remove();
        }
      }

      const trailerEl = document.getElementById("dpEgsTrailer");
      if (trailerEl && details.trailer) {
        trailerEl.innerHTML = trailerCard(details.trailer, game.title);
        trailerEl.querySelector("button").onclick = () =>
          opener.openUrl(details.trailer.page_url).catch(err => console.error("openUrl failed", err));
      }

      const shotsEl = document.getElementById("dpEgsShots");
      if (shotsEl && details.screenshot_urls && details.screenshot_urls.length) {
        const items = details.screenshot_urls.map(url => cardGridItem(url, game.title));
        shotsEl.innerHTML = cardGrid("Capturas", items);
      }

      const sourcesEl = document.getElementById("dpEgsSources");
      if (sourcesEl && details.sources && details.sources.length) {
        sourcesEl.innerHTML =
          `<div class="detail-info-row" style="color:#6e7681;font-size:0.85em;">` +
          `Descripción e imágenes: ${esc(details.sources.join(" y "))}</div>`;
      }
    })
    .catch(e => {
      if (state.panelGameId !== egsViewId(game)) return;
      const descEl = document.getElementById("dpEgsDesc");
      if (descEl) {
        descEl.innerHTML = game.description
          ? `<div class="detail-desc" style="white-space:pre-wrap;">${esc(game.description)}</div>`
          : `<div class="detail-info-row" style="color:var(--danger)">No pude cargar la descripción: ${esc(String(e))}</div>`;
      }
    });
}

// Neither store's trailer plays inside Tatu (Steam only serves HLS
// playlists, Epic's video needs its browser-only API), so this is the
// thumbnail plus a button that opens the store page in the browser. Not a
// `.card-img`: the lightbox would grab the click and just zoom the poster.
function trailerCard(trailer, title) {
  const label = `<div class="detail-info-row"><span class="detail-info-label">Tráiler</span></div>`;
  if (!trailer.thumbnail_url) {
    return label + `<button type="button" class="cartridge-btn">▶ Ver tráiler en el navegador</button>`;
  }
  return (
    label +
    `<button type="button" title="Abrir el tráiler en el navegador" ` +
    `style="position:relative;display:block;max-width:420px;width:100%;padding:0;border:none;background:none;cursor:pointer;">` +
    `<img src="${esc(trailer.thumbnail_url)}" alt="${esc(title)}" loading="lazy" style="display:block;width:100%;border-radius:6px;">` +
    `<span style="position:absolute;inset:0;display:flex;align-items:center;justify-content:center;font-size:2.5em;color:#fff;text-shadow:0 0 8px #000;">▶</span>` +
    `</button>` +
    `<div style="color:#6e7681;font-size:0.85em;margin-top:4px;">Se abre en el navegador.</div>`
  );
}
