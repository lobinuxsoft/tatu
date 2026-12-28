import { esc, fold, gLetter } from "../utils.js";
import { AL, state } from "../state.js";

// The real list-rendering engine — extracted out of what used to be
// Steam-only code (render/steam.js) so a second data source (GOG) uses the
// SAME alphabetical grouping / per-letter progress bar / row markup
// instead of a stripped-down re-implementation (#243, live feedback: the
// first GOG pass "no tiene nivel de comparación" with Steam's list because
// it never went through this engine at all). Steam keeps its own category
// tabs / preservability filter / HLTB-duration sort — those are real
// Steam-specific data dimensions (Steam app categories, PCGamingWiki DRM
// classification) with no GOG equivalent, not part of the list template.

/// Search-box match shared by Steam and GOG: name, or any genre/developer/
/// publisher tag. `q` comes folded (utils.js). Uses `name || title` since GOG rows carry `title` instead.
export function matchesQuery(g, q) {
  const name = g.name || g.title || "";
  if (fold(name).includes(q)) return true;
  const inList = (list) => list && list.some(x => fold(x).includes(q));
  return inList(g.genres) || inList(g.developers) || inList(g.publishers);
}

/// One row — checkbox, thumbnail, name, tag pills, right-hand column.
export function buildGameRow({ id, listKey, chk, name, imgHtml = "", extraNameHtml = "", tagsHtml = "", rightText = "—" }) {
  const tags = tagsHtml ? `<div class="tags">${tagsHtml}</div>` : "";
  return (
    `<tr class="${chk ? "done" : ""}">` +
      `<td><input type="checkbox" data-id="${id}" data-list="${listKey}" aria-label="Terminado: ${esc(name)}" ${chk ? "checked" : ""}></td>` +
      `<td><div class="game-cell"><button type="button" class="gn">${imgHtml}${esc(name)}${extraNameHtml}</button>${tags}</div></td>` +
      `<td>${rightText}</td>` +
    `</tr>`
  );
}

/// Groups `items` (each needs `.name` and `.chk`) by first letter, renders
/// one `.letter-group` section per letter with its own progress bar into
/// `contentEl`, and (if `navEl` given) the A-Z jump nav highlighting only
/// the letters actually present — the exact structure `renderSteam()` used
/// to build inline.
export function renderLetterGroupedList({ items, buildRowHtml, contentEl, navEl, rightColumnHeader = "Horas", emptyHtml }) {
  contentEl.innerHTML = "";

  const groups = {};
  const stats = {};
  items.forEach(g => {
    const L = gLetter(g.name);
    if (!groups[L]) { groups[L] = []; stats[L] = { t: 0, d: 0 }; }
    groups[L].push(g);
    stats[L].t++;
    if (g.chk) stats[L].d++;
  });

  if (navEl) {
    navEl.innerHTML = AL.map(l => `<a href="#g-${l}" class="${groups[l] ? "hl" : ""}">${l}</a>`).join("");
  }

  Object.keys(groups)
    .sort((a, b) => (a === "#" ? -1 : b === "#" ? 1 : a.localeCompare(b)))
    .forEach(L => {
      const gg = groups[L];
      const st = stats[L];
      const pct = st.t ? Math.round((st.d / st.t) * 100) : 0;
      const sec = document.createElement("div");
      sec.className = "letter-group";
      sec.id = "g-" + L;
      const rows = gg.map(buildRowHtml).join("");
      sec.innerHTML =
        `<div class="letter-header">` +
          `<div class="letter-big">${esc(L)}</div>` +
          `<div class="letter-info">${st.d}/${st.t}</div>` +
          `<div class="letter-bar"><div class="letter-bar-fill" style="width:${pct}%"></div></div>` +
        `</div>` +
        `<table><thead><tr><th></th><th>Juego</th><th>${esc(rightColumnHeader)}</th></tr></thead><tbody>${rows}</tbody></table>`;
      contentEl.appendChild(sec);
    });

  if (Object.keys(groups).length === 0 && emptyHtml) {
    contentEl.innerHTML = emptyHtml;
  }
}

// "Solo instalados" — one flag shared by the Steam/GOG/EGS tabs, one
// `state.installed[source]` id set per store (filled by `refreshInstalled`).
export function passesInstalled(source, id) {
  return !state.view.only.has("installed") || state.installed[source].has(id);
}

// The toggle's on-state plus how many of `games` are installed — called by
// each tab's renderer. Missing in the detail window, which has no list.
export function renderInstalledToggle(source, games) {
  const btn = document.querySelector(`.sbtn[data-inst="${source}"]`);
  if (!btn) return;
  btn.classList.toggle("active", state.view.only.has("installed"));
  const n = games.filter(g => state.installed[source].has(g.id)).length;
  btn.querySelector(".cnt").textContent = "(" + n + ")";
}
