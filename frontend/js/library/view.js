import { state } from "../state.js";
import { fold } from "../utils.js";

// What the library shows and in which order. The choices live in `state.view`;
// the texts and the rule behind each one live here, once.
export const ONLY = {
  installed: { label: "Instalados", test: e => e.installed },
  favorite: { label: "Favoritos de Steam", test: e => e.favorite },
  cartridge: { label: "En un cartucho", test: e => e.cartridge },
  cards: { label: "Con cromos", test: e => e.cards },
  // Only where hours are known: GOG and Epic don't tell them.
  unplayed: { label: "Sin empezar", test: e => e.hours === 0 && !e.done },
};
export const LENGTH = {
  short: { label: "Hasta 5 h", max: 5 },
  medium: { label: "De 6 a 15 h", min: 6, max: 15 },
  long: { label: "De 16 a 40 h", min: 16, max: 40 },
  huge: { label: "Más de 40 h", min: 41 },
};
// Keyed by the backend's `preservability.kind`, in the words the game window
// answers "¿Lo puedo jugar en otra PC?" with.
export const ELSEWHERE = {
  trivial: "Sí, tal cual",
  removed: "Sí, le sacaron la protección",
  easy: "Sí, con el launcher",
  alternative: "Hay versión en GOG",
  hard: "No, pide la tienda",
  unknown: "No se sabe",
};
export const ALSO = { mp: "Multijugador", tool: "Herramientas", demo: "Demos" };

const byLength = field => ({
  of: e => (e.hltb && e.hltb[field] > 0 ? e.hltb[field] : null),
  field,
  shortFirst: true,
});
export const ORDERS = {
  name: { label: "A-Z" },
  main: { label: "Más cortos: historia", ...byLength("main_hours"), column: "Historia" },
  extra: { label: "Más cortos: con extras", ...byLength("extra_hours"), column: "Con extras" },
  full: { label: "Más cortos: al 100%", ...byLength("completionist_hours"), column: "Al 100%" },
  played: { label: "Más jugados", of: e => e.hours || null },
  size: { label: "Más pesados", of: e => (e.size ? e.size.bytes : null) },
};

export const elsewhere = e => e.drm?.preservability?.kind || "unknown";

export const inStore = e => !state.view.store || e.source === state.view.store;

// The part of the library being looked at. Tools, demos and multiplayer
// clients aren't games to finish: they only count when asked for.
export const inScope = e => e.kind === "game" || state.view.also.has(e.kind);

function matches(e, q) {
  return [e.name, ...e.genres, ...e.studios].some(text => fold(text).includes(q));
}

export function passes(e) {
  const v = state.view;
  if (state.q && !matches(e, state.q)) return false;
  if (v.status === "pending" && e.done) return false;
  if (v.status === "done" && !e.done) return false;
  for (const key of v.only) if (!ONLY[key].test(e)) return false;
  if (v.elsewhere && elsewhere(e) !== v.elsewhere) return false;
  if (v.length) {
    const hours = Math.round(ORDERS.main.of(e) || 0);
    const { min = 1, max = Infinity } = LENGTH[v.length];
    if (hours < min || hours > max) return false;
  }
  return true;
}

export function sortEntries(entries) {
  const { of, shortFirst } = ORDERS[state.view.order];
  const byName = (a, b) => fold(a.name).localeCompare(fold(b.name));
  if (!of) return [...entries].sort(byName);
  // Games without the figure go last whichever way it is sorted.
  return [...entries].sort((a, b) => {
    const x = of(a), y = of(b);
    if (x === null || y === null) return (x === null) - (y === null) || byName(a, b);
    return (shortFirst ? x - y : y - x) || byName(a, b);
  });
}

// Everything narrowing the list right now, to show it and take it off.
export function activeFilters() {
  const v = state.view;
  return [
    ...Object.keys(ONLY).filter(k => v.only.has(k)).map(k => ({ group: "only", key: k, label: ONLY[k].label })),
    ...(v.length ? [{ group: "length", key: "", label: LENGTH[v.length].label }] : []),
    ...(v.elsewhere ? [{ group: "elsewhere", key: "", label: `Otra PC: ${ELSEWHERE[v.elsewhere]}` }] : []),
    ...Object.keys(ALSO).filter(k => v.also.has(k)).map(k => ({ group: "also", key: k, label: `Con ${ALSO[k].toLowerCase()}` })),
  ];
}
