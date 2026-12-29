import { esc } from "../utils.js";
import { installTabKeys, selectTab } from "../tabs.js";

// Shared building blocks for the detail window's markup — extracted so
// Steam's own renderer (loaders.js/detail.js) and GOG's (gog_detail.js)
// fill the SAME templates with their own data instead of each hand-writing
// its own copy of the same `.detail-header`/`.detail-info-row`/
// `.detail-tags`/`.cards-grid` HTML strings (#243, live feedback: GOG's
// first pass duplicated this instead of reusing it).

export function headerImg(url) {
  return url ? `<img class="detail-header-img" src="${esc(url)}" alt="">` : "";
}

// Cover, name and the two things done with a game: always in view, whatever
// tab is open. detail_actions.js wires them and fills the empty spans.
export function detailHeaderShell(title, metaHtml, imgHtml = "") {
  return (
    `<div class="detail-header">` +
      `<div class="detail-cover" id="dpHeaderImg">${imgHtml}</div>` +
      `<div class="detail-header-info">` +
        `<h1 class="detail-title">${esc(title)}</h1>` +
        `<div class="detail-meta">${metaHtml}<span id="dpInstalled"></span><span id="dpOnCartridge"></span></div>` +
        `<div class="detail-actions">` +
          `<button class="cartridge-btn" id="dpDone" aria-pressed="false" disabled>Marcar terminado</button>` +
          `<button class="cartridge-btn-secondary" id="dpCartridge">Llevar al cartucho</button>` +
        `</div>` +
        `<div class="detail-actions-msg" id="dpActionsMsg" aria-live="polite"></div>` +
      `</div>` +
    `</div>`
  );
}

// The few numbers worth reading at a glance, under the header.
export function figuresShell(figures) {
  const items = figures
    .map(f => `<div class="detail-figure" id="${f.id}"><b>${esc(f.value ?? "…")}</b><span>${esc(f.label)}</span></div>`)
    .join("");
  return `<div class="detail-figures">${items}</div>`;
}

// `value` null: there is no such data for this game, `why` goes in the tooltip.
export function setFigure(id, value, why = "") {
  const el = document.getElementById(id);
  if (!el) return;
  el.querySelector("b").textContent = value ?? "—";
  el.title = why;
}

// One question the user has, answered: heading, short answer, detail.
export function answerBlock(question, bodyHtml, { id = "", tone = "" } = {}) {
  return (
    `<section class="detail-answer${tone ? ` is-${tone}` : ""}"${id ? ` id="${id}"` : ""}>` +
    `<h2>${esc(question)}</h2>${bodyHtml}</section>`
  );
}

export function infoRow(label, valueHtml, id) {
  const idAttr = id ? ` id="${id}"` : "";
  return (
    `<div class="detail-info-row"${idAttr}><span class="detail-info-label">${esc(label)}</span>` +
    `<span class="detail-info-value">${valueHtml}</span></div>`
  );
}

export function tagsRow(label, tags, tagClass = "tag-genre") {
  if (!tags || !tags.length) return "";
  const pills = tags.map(t => `<span class="tag ${tagClass}">${esc(t)}</span>`).join("");
  return `<div class="detail-info-row"><span class="detail-info-label">${esc(label)}</span><div class="detail-tags">${pills}</div></div>`;
}

export function cardGridItem(imgUrl, alt) {
  return `<div class="card-item"><img class="card-img" src="${esc(imgUrl)}" alt="${esc(alt)}" loading="lazy"></div>`;
}

export function cardGrid(label, itemsHtml) {
  if (!itemsHtml.length) return "";
  return (
    `<div class="detail-info-row"><span class="detail-info-label">${esc(label)}</span></div>` +
    `<div class="cards-grid">${itemsHtml.join("")}</div>`
  );
}

export function loadingPlaceholder(text) {
  return `<div class="loading"><div class="spinner"></div><br>${esc(text)}</div>`;
}

// The whole tab bar + one panel per tab, GENUINELY the same markup/switch
// logic for every detail window (#243, live feedback: the window itself —
// tabs included — needs to be one template, not just the header). Steam
// passes Resumen always, Logros/Cromos when the game has
// that data; GOG passes no Logros/Cromos — the switcher below works the same
// either way, including the degenerate one-tab case. `right: true` pushes a
// tab to the far end of the bar — for tabs that aren't about the game's own
// data (Gráficos, Android), so they read as a different kind of thing.
export function detailTabsShell(tabs) {
  const tabsHtml = tabs
    .map((t, i) => detailTab(t.key, t.label, { active: i === 0, right: t.right }))
    .join("");
  const panelsHtml = tabs
    .map((t, i) => detailTabPanel(t.key, t.initialHtml || "", i === 0))
    .join("");
  return `<div class="detail-tabs" role="tablist" aria-label="Datos del juego">${tabsHtml}</div>` + panelsHtml;
}

// Wires tab clicks for whatever `.detail-tab`/`.detail-tab-panel` set
// `detailTabsShell()` just wrote into `#detailContent` — call once per
// render, after the shell's HTML is in the DOM.
export function installDetailTabSwitcher() {
  const tabsEl = document.querySelector(".detail-tabs");
  if (!tabsEl) return;
  installTabKeys(tabsEl);
  tabsEl.onclick = e => {
    const tab = e.target.closest(".detail-tab");
    if (!tab) return;
    selectTab(tabsEl, tab);
    document.querySelectorAll(".detail-tab-panel").forEach(p => p.classList.remove("active"));
    document.getElementById(panelId(tab.dataset.dp)).classList.add("active");
  };
}

// "12/40" next to a tab's name, once its data is in.
export function setTabCount(key, text) {
  const el = document.querySelector(`.detail-tab[data-dp="${key}"] .detail-tab-count`);
  if (el) el.textContent = text;
}

export function detailTab(key, label, { active = false, right = false } = {}) {
  return (
    `<button type="button" role="tab" class="detail-tab${active ? " active" : ""}${right ? " detail-tab-right" : ""}" ` +
    `id="tab${panelId(key)}" aria-controls="${panelId(key)}" aria-selected="${active}" tabindex="${active ? 0 : -1}" ` +
    `data-dp="${key}">${esc(label)}<span class="detail-tab-count"></span></button>`
  );
}

export function detailTabPanel(key, html, active = false) {
  return (
    `<div class="detail-tab-panel${active ? " active" : ""}" role="tabpanel" aria-labelledby="tab${panelId(key)}" ` +
    `id="${panelId(key)}">${html}</div>`
  );
}

function panelId(key) {
  return "dp" + key.charAt(0).toUpperCase() + key.slice(1);
}
