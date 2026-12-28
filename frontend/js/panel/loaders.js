import { invoke } from "../tauri.js";
import { state, TL, TC } from "../state.js";
import { esc, fmtDate, mcColor, plainText } from "../utils.js";
import { renderSteam } from "../render/steam.js";
import { renderEgs } from "../render/egs.js";
import { emit } from "../tauri.js";
import { DRM_UNAVAILABLE_SOURCE, renderPortability } from "./drm_view.js";
import { answerBlock, headerImg, infoRow, setFigure, setTabCount, tagsRow } from "./detail_template.js";


const PORTABLE = "¿Lo puedo jugar en otra PC?";
const DURATION = "Cuánto dura";

// Caches (DRM, HowLongToBeat, achievements) are refreshed from whichever
// window the user is looking at. Re-render locally, and tell the other window
// so the list behind the detail view does not go stale.
function refreshLibraryViews() {
  renderSteam();
  emit("library-updated").catch(() => {});
}

function refreshEgsLibraryViews() {
  renderEgs();
  emit("library-updated").catch(() => {});
}

export async function loadGameDetails(gameId) {
  try {
    const g = await invoke("get_game_details", { appId: gameId });
    if (state.panelGameId !== gameId) return;

    const idx = state.G.findIndex(x => x.id === gameId);
    if (idx >= 0) state.G[idx] = { ...state.G[idx], ...g };

    const imgEl = document.getElementById("dpHeaderImg");
    if (imgEl && g.header_img) imgEl.innerHTML = headerImg(g.header_img);

    const metaEl = document.getElementById("dpMetaExtra");
    if (metaEl && g.developers && g.developers.length) metaEl.textContent = g.developers.join(", ");
    setFigure("dpFigScore", g.metacritic || null, g.metacritic ? "" : "Metacritic no lo puntuó");
    document.querySelector("#dpFigScore b")?.classList.toggle("metacritic-badge", !!g.metacritic);
    if (g.metacritic) document.querySelector("#dpFigScore b")?.classList.add(mcColor(g.metacritic));

    const infoEl = document.getElementById("dpInfo");
    if (!infoEl) return;

    let html = "";
    if (g.short_description) html += `<div class="detail-desc">${esc(plainText(g.short_description))}</div>`;
    html += answerBlock(PORTABLE, `<p>Consultando...</p>`, { id: "dpDrm" });
    html += answerBlock(DURATION, `<p>Buscando en HowLongToBeat...</p>`, { id: "dpHltb" });
    html += tagsRow("Géneros", g.genres);
    if (g.tag) {
      html += infoRow("Categoría", `<span class="tag ${TC[g.tag]}">${TL[g.tag]}</span>`);
    }
    infoEl.innerHTML = html;
    loadHltb(g.name, gameId);
    loadDrm(gameId);

    // Dynamically add Cromos tab if details reveal has_cards and tab doesn't exist yet.
    if (g.has_cards && !document.getElementById("dpCromos")) {
      const tabsEl = document.querySelector(".detail-tabs");
      if (tabsEl) {
        const tab = document.createElement("div");
        tab.className = "detail-tab";
        tab.dataset.dp = "cromos";
        tab.innerHTML = `Cromos<span class="detail-tab-count"></span>`;
        // Before any right-aligned tab (Gráficos, Android), not after it.
        tabsEl.insertBefore(tab, tabsEl.querySelector(".detail-tab-right"));
      }
      const panel = document.createElement("div");
      panel.className = "detail-tab-panel";
      panel.id = "dpCromos";
      panel.innerHTML = `<div class="loading"><div class="spinner"></div><br>Cargando cromos...</div>`;
      document.getElementById("detailContent").appendChild(panel);
      loadCards(gameId);
    }
  } catch (e) {
    if (state.panelGameId !== gameId) return;
    const infoEl = document.getElementById("dpInfo");
    if (infoEl) infoEl.innerHTML = `<div class="ach-empty">Error al cargar info: ${esc(String(e))}</div>`;
  }
}

export async function loadAchievements(gameId) {
  const panel = document.getElementById("dpLogros");
  try {
    const data = await invoke("get_game_achievements", { appId: gameId });
    if (state.panelGameId !== gameId) return;

    const achs = data.achievements || [];
    const unlocked = achs.filter(a => a.achieved);
    const locked = achs.filter(a => !a.achieved);
    const total = achs.length;
    const done = unlocked.length;
    const pct = total ? Math.round(done / total * 100) : 0;

    unlocked.sort((a, b) => b.unlock_time - a.unlock_time);
    locked.sort((a, b) => a.name.localeCompare(b.name));
    const sorted = [...unlocked, ...locked];

    let html = `<div class="ach-progress-wrap"><div class="ach-progress-bar" style="width:${pct}%"></div><div class="ach-progress-text">${done}/${total} \u2014 ${pct}%</div></div>`;
    html += `<ul class="ach-list">`;
    for (const a of sorted) {
      const icon = a.achieved ? a.icon : a.icon_gray;
      const cls = a.achieved ? "" : " locked";
      const date = a.achieved && a.unlock_time ? `<div class="ach-date">${fmtDate(a.unlock_time)}</div>` : "";
      html += `<li class="ach-item${cls}"><img class="ach-icon" src="${icon}" loading="lazy"><div class="ach-info"><div class="ach-name">${esc(a.name)}</div><div class="ach-desc">${esc(a.description)}</div>${date}</div></li>`;
    }
    html += `</ul>`;
    if (panel) panel.innerHTML = html;
    setFigure("dpFigAch", `${done} de ${total}`);
    setTabCount("logros", `${done}/${total}`);
    state.achProgress[gameId] = [done, total];
    refreshLibraryViews();
  } catch (e) {
    if (state.panelGameId !== gameId) return;
    const errStr = String(e);
    setFigure("dpFigAch", null, "Sin datos de logros");
    if (errStr.includes("no stats") || errStr.includes("Requested app has no")) {
      if (panel) panel.innerHTML = `<div class="ach-empty">Sin logros</div>`;
    } else if (errStr.includes("not public") || errStr.includes("403")) {
      if (panel) panel.innerHTML = `<div class="ach-empty">Perfil de Steam privado. Cambia la visibilidad a publico para ver logros.</div>`;
    } else {
      if (panel) panel.innerHTML = `<div class="ach-empty">Error al cargar logros: ${esc(errStr)}</div>`;
    }
  }
}

export async function loadCards(gameId) {
  const panel = document.getElementById("dpCromos");
  if (!panel) return;
  try {
    const data = await invoke("get_game_cards", { appId: gameId });
    if (state.panelGameId !== gameId) return;

    const cards = data.cards || [];
    if (cards.length === 0) {
      panel.innerHTML = `<div class="ach-empty">No hay cromos disponibles para este juego.</div>`;
      return;
    }

    const owned = cards.filter(c => c.owned);
    const total = cards.length;
    const pct = total ? Math.round(owned.length / total * 100) : 0;

    let html = "";

    const badges = data.badges || [];
    if (badges.length > 0) {
      const normalBadges = badges.filter(b => !b.foil);
      const foilBadges = badges.filter(b => b.foil);
      const earnedCount = normalBadges.filter(b => b.owned).length;

      html += `<div class="badges-section"><div class="cards-section-title">Insignias (${earnedCount}/${normalBadges.length})</div><div class="badges-grid">`;
      for (const b of normalBadges) {
        const cls = b.owned ? "" : " not-earned";
        const img = b.image_url ? `<img class="badge-img" src="${esc(b.image_url)}" loading="lazy">` : `<div class="badge-placeholder">${b.level}</div>`;
        html += `<div class="badge-item${cls}">${img}<div class="badge-name">${esc(b.name)}</div><div class="badge-level">Nivel ${b.level}</div><div class="badge-xp">${b.xp} XP</div></div>`;
      }
      html += `</div>`;
      if (foilBadges.length > 0) {
        html += `<div class="cards-section-title foil" style="margin-top:0.8rem">Foil</div><div class="badges-grid">`;
        for (const b of foilBadges) {
          const cls = "foil" + (b.owned ? "" : " not-earned");
          const img = b.image_url ? `<img class="badge-img" src="${esc(b.image_url)}" loading="lazy">` : `<div class="badge-placeholder">F</div>`;
          html += `<div class="badge-item ${cls}">${img}<div class="badge-name">${esc(b.name)}</div><div class="badge-xp">${b.xp} XP</div></div>`;
        }
        html += `</div>`;
      }
      html += `</div>`;
    }

    html += `<div class="cards-summary">${owned.length}/${total} cromos \u2014 ${pct}%</div>`;
    html += `<div class="ach-progress-wrap"><div class="ach-progress-bar" style="width:${pct}%"></div><div class="ach-progress-text">${owned.length}/${total}</div></div>`;
    html += `<div class="cards-grid">`;
    for (const c of cards) {
      const cls = c.owned ? "" : " unowned";
      const qty = c.quantity > 1 ? `<span class="card-qty">x${c.quantity}</span>` : "";
      html += `<div class="card-item${cls}"><img class="card-img" src="${esc(c.image_url)}" loading="lazy"><div class="card-name">${esc(c.name)}${qty}</div></div>`;
    }
    html += `</div>`;

    panel.innerHTML = html;
    setTabCount("cromos", `${owned.length}/${total}`);
  } catch (e) {
    if (state.panelGameId !== gameId) return;
    const errStr = String(e);
    if (errStr.includes("No trading cards")) {
      if (panel) panel.innerHTML = `<div class="ach-empty">Este juego no tiene cromos.</div>`;
    } else {
      if (panel) panel.innerHTML = `<div class="ach-empty">Error al cargar cromos: ${esc(errStr)}</div>`;
    }
  }
}

function portableBlock(id, info, gameName) {
  const { tone, html } = renderPortability(info, gameName);
  return answerBlock(PORTABLE, html, { id, tone });
}

function answerFailed(id, text) {
  const p = document.querySelector(`#${id} p`);
  if (p) p.textContent = text;
}

export async function loadDrm(gameId) {
  try {
    const info = await invoke("get_game_drm", { appId: gameId });
    state.drmCache[gameId] = info;
    refreshLibraryViews();
    if (state.panelGameId !== gameId) return;
    const el = document.getElementById("dpDrm");
    if (!el) return;
    const game = state.G.find(x => x.id === gameId);
    const gameName = game ? game.name : "";
    el.outerHTML = portableBlock("dpDrm", info, gameName);
  } catch (_) {
    if (state.panelGameId !== gameId) return;
    answerFailed("dpDrm", "No pude averiguarlo ahora.");
  }
}

// Same shape as loadDrm above, keyed by title against PCGamingWiki instead
// of a Steam AppID (#345) — EGS games have none, and there's no Steam Store
// call at all here (EGS games aren't on Steam).
export async function loadEgsDrm(gameId, title) {
  try {
    const info = await invoke("get_egs_game_drm", { appId: gameId, title });
    if (info.source !== DRM_UNAVAILABLE_SOURCE) {
      state.egsDrmCache[gameId] = info;
      refreshEgsLibraryViews();
    }
    // egs_detail.js names its view `egs:<id>`.
    if (state.panelGameId !== `egs:${gameId}`) return;
    const el = document.getElementById("dpEgsDrm");
    if (!el) return;
    el.outerHTML = portableBlock("dpEgsDrm", info, title);
  } catch (_) {
    // The backend already turns "PCGamingWiki couldn't be asked" into a
    // normal answer that says why; this only catches something unexpected,
    // which still isn't the game's fault, so it reads as missing data.
    if (state.panelGameId !== `egs:${gameId}`) return;
    answerFailed("dpEgsDrm", "No pude averiguarlo ahora.");
  }
}

export async function loadHltb(gameName, gameId) {
  try {
    const r = await invoke("search_hltb", { appId: gameId, gameName });
    if (state.panelGameId !== gameId) return;
    const el = document.getElementById("dpHltb");
    if (!el) return;
    if (!r) {
      answerFailed("dpHltb", "HowLongToBeat no lo tiene.");
      setFigure("dpFigStory", null, "HowLongToBeat no lo tiene");
      return;
    }
    state.hltbCache[gameId] = r;
    const parts = [
      [r.main_hours, "la historia"],
      [r.extra_hours, "con extras"],
      [r.completionist_hours, "al 100%"],
    ].filter(([hours]) => hours > 0);
    el.outerHTML = answerBlock(
      DURATION,
      `<p>${parts.map(([hours, what]) => `<b>${hours} h</b> ${what}`).join(" · ") || "HowLongToBeat no tiene horas cargadas."}</p>` +
        `<p class="detail-answer-note">Según HowLongToBeat.</p>`,
      { id: "dpHltb" },
    );
    setFigure("dpFigStory", r.main_hours > 0 ? `${r.main_hours} h` : null);
    refreshLibraryViews();
  } catch (_) {
    if (state.panelGameId !== gameId) return;
    answerFailed("dpHltb", "No pude consultar HowLongToBeat ahora.");
    setFigure("dpFigStory", null, "No pude consultar HowLongToBeat");
  }
}
