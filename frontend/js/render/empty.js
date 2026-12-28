// What an empty library says: what is missing and the one thing to do about
// it. The buttons are handled where they are wired: `data-refresh`
// (refresh_menu.js), `data-account` (app.js) and `data-filter-clear`
// (library/tools.js).
export function emptyLibrary(title, text, button) {
  const [label, attr, value] = button;
  return (
    `<div class="empty-library"><h2>${title}</h2><p>${text}</p>` +
    `<button type="button" class="cartridge-btn" data-${attr}="${value}">${label}</button></div>`
  );
}

// Counters, search and filters mean nothing without games.
export function markEmpty(contentEl, empty) {
  contentEl.closest(".tab-panel").classList.toggle("is-empty", empty);
}
