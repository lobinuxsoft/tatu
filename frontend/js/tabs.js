// Tab bars as the keyboard and screen readers expect them: one stop for the
// whole bar, arrows to move along it, Home/End for the ends. Moving selects,
// by clicking the tab, so whatever a click on it does still runs.
export function installTabKeys(bar) {
  bar.addEventListener("keydown", e => {
    const tabs = [...bar.querySelectorAll('[role="tab"]')];
    const at = tabs.indexOf(e.target.closest('[role="tab"]'));
    if (at < 0) return;
    const to = {
      ArrowRight: (at + 1) % tabs.length,
      ArrowLeft: (at - 1 + tabs.length) % tabs.length,
      Home: 0,
      End: tabs.length - 1,
    }[e.key];
    if (to === undefined) return;
    e.preventDefault();
    tabs[to].click();
    tabs[to].focus();
  });
}

// Marks `tab` as the selected one of its bar.
export function selectTab(bar, tab) {
  bar.querySelectorAll('[role="tab"]').forEach(t => {
    const on = t === tab;
    t.classList.toggle("active", on);
    t.setAttribute("aria-selected", String(on));
    t.tabIndex = on ? 0 : -1;
  });
}
