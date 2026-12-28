import { state } from "../state.js";
import { esc, formatBytes, gLetter } from "../utils.js";
import { drmListNote } from "../panel/drm_view.js";
import { STORES } from "./entries.js";
import { ORDERS } from "./view.js";

const KIND = { mp: "Multijugador", tool: "Herramienta", demo: "Demo" };
const hoursText = h => (h ? `${h.toLocaleString("es-AR", { maximumFractionDigits: 1 })} h` : "—");

function row(e, length) {
  const data = [
    state.view.store ? "" : STORES[e.source].label,
    KIND[e.kind] || "",
    // Epic doesn't tell genres: the studio says more than nothing.
    esc(e.genres.join(", ") || e.studios[0] || ""),
    e.cartridge ? '<em class="is-cartridge">En el cartucho</em>' : "",
    e.installed ? "Instalado" : "",
    drmListNote(e.drm),
  ].filter(Boolean).join(" · ");
  const a = e.achievements;
  const achievements = !a ? "—" : a.got === null ? a.total
    : `<span class="mini-ach-track"><span class="mini-ach-fill" style="width:${a.total ? Math.round((a.got / a.total) * 100) : 0}%"></span></span> ${a.got}/${a.total}`;
  const size = !e.size ? "—" : e.size.estimate
    ? `<span title="Lo que informa Steam: instalado puede ocupar menos">~${formatBytes(e.size.bytes)}</span>`
    : formatBytes(e.size.bytes);
  return (
    `<tr class="${e.done ? "done" : ""}">` +
      `<td><input type="checkbox" data-id="${e.id}" data-source="${e.source}" aria-label="Terminado: ${esc(e.name)}"${e.done ? " checked" : ""}></td>` +
      `<td><div class="lib-game">${e.icon ? `<img src="${esc(e.icon)}" alt="" loading="lazy">` : '<span class="lib-noicon"></span>'}` +
        `<div><button type="button" class="gn">${esc(e.name)}</button><span class="lib-data">${data}</span></div></div></td>` +
      `<td>${hoursText(length(e))}</td><td class="op">${hoursText(e.hours)}</td>` +
      `<td class="op">${achievements}</td><td class="op">${size}</td>` +
    `</tr>`
  );
}

const table = (length, bodies) =>
  `<table class="lib-table"><thead><tr><th><span class="sr-only">Terminado</span></th><th>Juego</th><th>${length}</th>` +
  `<th class="op">Jugado</th><th class="op">Logros</th><th class="op">Tamaño</th></tr></thead>${bodies}</table>`;

// `entries` come filtered and in order. By name they are grouped under their
// letter, with the letters at the side to jump to them.
export function renderList(contentEl, entries) {
  const order = ORDERS[state.view.order];
  const lengthOrder = order.column ? order : ORDERS.main;
  const rows = list => list.map(e => row(e, lengthOrder.of)).join("");

  if (state.view.order !== "name") {
    const missing = order.column ? entries.filter(e => order.of(e) === null).length : 0;
    contentEl.innerHTML =
      (missing ? `<p class="lib-note">${missing} de estos juegos todavía no tienen duración y van al final. En los de Steam se trae con «Buscar datos que faltan», en Actualizar.</p>` : "") +
      table(lengthOrder.column, `<tbody>${rows(entries)}</tbody>`);
    return;
  }

  const groups = new Map();
  for (const e of entries) {
    const letter = gLetter(e.name);
    if (!groups.has(letter)) groups.set(letter, []);
    groups.get(letter).push(e);
  }
  const letters = [...groups.keys()].sort((a, b) => (a === "#" ? -1 : b === "#" ? 1 : a.localeCompare(b)));
  const anchor = letter => `letter-${letter === "#" ? "num" : letter}`;
  contentEl.innerHTML =
    '<div class="lib-list"><div class="lib-groups">' +
    table(lengthOrder.column, letters.map(l =>
      `<tbody id="${anchor(l)}"><tr class="lib-letter"><th colspan="6" scope="rowgroup">${l}` +
      `<span>${groups.get(l).filter(e => e.done).length} de ${groups.get(l).length}</span></th></tr>${rows(groups.get(l))}</tbody>`).join("")) +
    `</div><nav class="lib-letters" aria-label="Ir a una letra">${letters.map(l => `<button type="button" data-letter="${anchor(l)}">${l}</button>`).join("")}</nav></div>`;
}

export function installLetters(contentEl) {
  contentEl.addEventListener("click", e => {
    const letter = e.target.closest("[data-letter]")?.dataset.letter;
    if (letter) document.getElementById(letter).scrollIntoView({ behavior: "smooth", block: "start" });
  });
}
