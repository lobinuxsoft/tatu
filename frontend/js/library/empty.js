// What an empty library says: what is missing and what to do about it, the
// main thing first. The buttons are handled where they are wired:
// `data-refresh` (refresh_menu.js), `data-account` (app.js) and
// `data-filter-clear` (tools.js).
export function emptyLibrary(title, text, ...buttons) {
  const html = buttons.map(([label, attr, value], i) =>
    `<button type="button" class="cartridge-btn${i ? "-secondary" : ""}" data-${attr}="${value}">${label}</button>`);
  return `<div class="empty-library"><h2>${title}</h2><p>${text}</p><div class="empty-actions">${html.join("")}</div></div>`;
}
