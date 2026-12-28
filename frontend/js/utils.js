// Names one download so its own Cancel button reaches it: several can run
// at once (another game, another file).
export function downloadToken() {
  return `${Date.now().toString(36)}-${Math.random().toString(36).slice(2)}`;
}

export function esc(s) {
  return String(s ?? "")
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#39;");
}

export function fmtDate(epoch) {
  if (!epoch) return "";
  return new Date(epoch * 1000).toLocaleDateString("es-AR", {
    day: "numeric",
    month: "short",
    year: "numeric",
  });
}

export function mcColor(score) {
  return score >= 75 ? "mc-green" : score >= 50 ? "mc-yellow" : "mc-red";
}

export function formatBytes(n) {
  if (!n || n < 0) return "\u2014";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let i = 0, v = n;
  while (v >= 1024 && i < units.length - 1) { v /= 1024; i++; }
  return (v < 10 && i >= 2 ? v.toFixed(1) : Math.round(v)) + " " + units[i];
}

export const gCat = g => g.tag || "game";

// Lowercase and without accents, to compare and search names: "Ánimo" is
// found by "animo" and sits under the A.
export const fold = s => String(s ?? "").normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();

export const gLetter = n => {
  const f = fold(n).charAt(0).toUpperCase();
  return /[A-Z]/.test(f) ? f : "#";
};

// Store text from outside (Steam's short_description) may carry markup and
// entities. Keep only its text, then escape it: DOMParser builds an inert
// document, so nothing in it runs or loads.
export function plainText(html) {
  if (!html) return "";
  return new DOMParser().parseFromString(String(html), "text/html").body.textContent || "";
}
