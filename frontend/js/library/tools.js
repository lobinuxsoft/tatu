import { state } from "../state.js";
import { fold, formatBytes } from "../utils.js";
import { STORES } from "./entries.js";
import { activeFilters, ALSO, elsewhere, ELSEWHERE, inScope, inStore, LENGTH, ONLY, ORDERS } from "./view.js";

const $ = id => document.getElementById(id);
const num = (n, digits = 0) => n.toLocaleString("es-AR", { maximumFractionDigits: digits });

// The controls are drawn once and only kept up to date afterwards, so the
// keyboard stays where it was while the list changes under them.
function drawControls() {
  $("order").innerHTML = Object.entries(ORDERS).map(([k, o]) => `<option value="${k}">${o.label}</option>`).join("");
  $("storeChips").innerHTML = [["", "Todas"], ...Object.entries(STORES).map(([k, s]) => [k, s.label])]
    .map(([k, label]) => `<button type="button" class="chip" data-store="${k}">${label} <span class="cnt"></span></button>`).join("");
  const box = (type, group, key, label) =>
    `<label><input type="${type}" name="${group}" value="${key}">${label}<span class="cnt" data-count="${group}:${key}"></span></label>`;
  const set = (title, inner) => `<fieldset><legend>${title}</legend>${inner}</fieldset>`;
  $("filterPanel").innerHTML =
    set("Mostrar solo", Object.entries(ONLY).map(([k, f]) => box("checkbox", "only", k, f.label)).join("")) +
    set("Duración de la historia", box("radio", "length", "", "Cualquiera") +
      Object.entries(LENGTH).map(([k, l]) => box("radio", "length", k, l.label)).join("")) +
    set("¿Anda en otra PC?", box("radio", "elsewhere", "", "Cualquiera") +
      Object.entries(ELSEWHERE).map(([k, label]) => box("radio", "elsewhere", k, label)).join("")) +
    set("Mostrar también", Object.entries(ALSO).map(([k, label]) => box("checkbox", "also", k, label)).join(""));
}

function choose(group, key, on) {
  const v = state.view;
  if (group === "only" || group === "also") {
    if (on) v[group].add(key); else v[group].delete(key);
  } else {
    v[group] = key;
  }
}

function clearFilters() {
  Object.assign(state.view, { status: "all", length: "", elsewhere: "" });
  state.view.only.clear();
  state.view.also.clear();
  state.q = "";
  $("search").value = "";
}

// `render` redraws the list. `look` asks again for what
// can change behind Tatu's back (installs, connected cartridges) when a
// filter that depends on it is turned on.
export function installLibraryTools({ render, look }) {
  drawControls();
  $("search").addEventListener("input", e => {
    state.q = fold(e.target.value).trim();
    render();
  });
  $("order").addEventListener("change", e => {
    state.view.order = e.target.value;
    render();
  });
  $("storeChips").addEventListener("click", e => {
    const chip = e.target.closest("[data-store]");
    if (!chip) return;
    state.view.store = chip.dataset.store;
    render();
  });
  $("statusSwitch").addEventListener("click", e => {
    const status = e.target.closest("button")?.dataset.status;
    if (!status) return;
    state.view.status = status;
    render();
  });
  $("filterBtn").addEventListener("click", () => {
    const open = $("filterPanel").hidden;
    $("filterPanel").hidden = !open;
    $("filterBtn").setAttribute("aria-expanded", String(open));
  });
  $("filterPanel").addEventListener("change", async e => {
    const { name, value, checked } = e.target;
    choose(name, value, checked);
    render();
    if (name === "only" && checked && look[value]) {
      await look[value]();
      render();
    }
  });
  document.addEventListener("click", e => {
    const off = e.target.closest("[data-filter-off]");
    if (off) choose(off.dataset.filterOff, off.dataset.key, false);
    else if (e.target.closest("[data-filter-clear]")) clearFilters();
    else return;
    render();
    // What was pressed is gone from the page.
    $("filterBtn").focus();
  });
}

// `entries` is the whole library, every store, `shown` what passed the filters.
export function renderTools(entries, shown) {
  const v = state.view;
  const own = entries.filter(inStore);
  const scope = own.filter(inScope);
  $("storeChips").querySelectorAll("[data-store]").forEach(chip => {
    const store = chip.dataset.store;
    chip.setAttribute("aria-pressed", String(store === v.store));
    chip.querySelector(".cnt").textContent = num(entries.filter(e => inScope(e) && (!store || e.source === store)).length);
  });
  $("order").value = v.order;
  $("statusSwitch").querySelectorAll("button").forEach(b => b.setAttribute("aria-pressed", String(b.dataset.status === v.status)));

  const counts = {
    only: k => scope.filter(ONLY[k].test).length,
    elsewhere: k => (k ? scope.filter(e => elsewhere(e) === k).length : null),
    also: k => own.filter(e => e.kind === k).length,
  };
  $("filterPanel").querySelectorAll("input").forEach(i => {
    i.checked = i.type === "radio" ? v[i.name] === i.value : v[i.name].has(i.value);
    const n = counts[i.name]?.(i.value);
    i.parentElement.querySelector(".cnt").textContent = n ?? "";
  });

  const active = activeFilters();
  $("filterBtn").textContent = active.length ? `Filtros · ${active.length}` : "Filtros";
  $("filterChips").hidden = !active.length;
  $("filterChips").innerHTML = active
    .map(f => `<button type="button" class="chip is-on" data-filter-off="${f.group}" data-key="${f.key}" aria-label="Quitar filtro: ${f.label}">${f.label} <span aria-hidden="true">✕</span></button>`)
    .join("") + '<button type="button" class="sync-btn" data-filter-clear>Limpiar filtros</button>';

  const done = scope.filter(e => e.done).length;
  const pct = scope.length ? Math.round((done / scope.length) * 100) : 0;
  const hours = shown.reduce((sum, e) => sum + (e.hours || 0), 0);
  const bytes = shown.reduce((sum, e) => sum + (e.size ? e.size.bytes : 0), 0);
  $("doneCount").innerHTML = `<strong>${num(done)}</strong> de ${num(scope.length)} terminados`;
  $("doneBar").style.width = pct + "%";
  $("donePct").textContent = pct + "%";
  $("shownInfo").textContent = [
    shown.length === scope.length ? "" : `Mostrando ${num(shown.length)}`,
    // Only Steam tells the hours; for the rest there is nothing to add up.
    shown.some(e => e.hours !== null) ? `${num(hours)} h jugadas` : "",
    bytes ? formatBytes(bytes) : "",
  ].filter(Boolean).join(" · ");
}
