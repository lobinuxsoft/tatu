import { fetchMissing, refreshAll } from "./actions.js";
import { openImportModal } from "./modals/import.js";

// Everything that brings data in, behind one button: what is quick, what
// takes about a second per game, and bringing over a Steam collection.
const ACTIONS = { all: refreshAll, missing: fetchMissing, import: openImportModal };

export function installRefreshMenu() {
  const btn = document.getElementById("refreshBtn");
  const menu = document.getElementById("refreshMenu");
  const items = [...menu.querySelectorAll('[role="menuitem"]')];
  const toggle = open => {
    menu.hidden = !open;
    btn.setAttribute("aria-expanded", String(open));
  };

  btn.addEventListener("click", () => {
    toggle(menu.hidden);
    if (!menu.hidden) items[0].focus();
  });
  document.addEventListener("click", e => {
    if (!menu.hidden && !e.target.closest(".menu-wrap")) toggle(false);
  });
  menu.addEventListener("keydown", e => {
    const at = items.indexOf(document.activeElement);
    const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
    if (step) {
      e.preventDefault();
      items[(at + step + items.length) % items.length].focus();
    } else if (e.key === "Escape" || e.key === "Tab") {
      toggle(false);
      btn.focus();
    }
  });

  // The menu's own items, and the same actions offered by an empty library.
  document.addEventListener("click", e => {
    const action = ACTIONS[e.target.closest("[data-refresh]")?.dataset.refresh];
    if (!action) return;
    if (!menu.hidden) {
      toggle(false);
      btn.focus();
    }
    action();
  });
}
