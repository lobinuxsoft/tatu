import { esc } from "../utils.js";

// Source the backend uses when PCGamingWiki couldn't be asked at all (no
// credentials, failed login, failed request): nothing was classified, so
// the panel says "Sin datos" and the explanation says why.
export const DRM_UNAVAILABLE_SOURCE = "unavailable";

function drmStatusLabel(info) {
  if (!info || !info.status) return { icon: "", label: "DRM: Desconocido", cls: "tag-drm-unknown" };
  if (info.source === DRM_UNAVAILABLE_SOURCE) return { icon: "", label: "DRM: Sin datos", cls: "tag-drm-unknown" };
  const k = info.status.kind;
  if (k === "drm_free") return { icon: "\u{1F513}", label: "DRM: Ninguno", cls: "tag-drm-free" };
  if (k === "steam_only") return { icon: "\u{1F6E1}", label: "DRM: Solo Steam", cls: "tag-drm-steam" };
  if (k === "third_party") {
    const vendors = (info.status.vendors || []).map(v => esc(v)).join(", ");
    return { icon: "\u{1F512}", label: "DRM: " + (vendors || "desconocido"), cls: "tag-drm-third" };
  }
  return { icon: "", label: "DRM: Desconocido", cls: "tag-drm-unknown" };
}

function drmImpactTooltip(info) {
  if (!info) return "";
  const impact = info.affects_copy
    ? "[Afecta tu copia] "
    : (info.status && info.status.kind === "drm_free" ? "[Tu copia es libre de DRM] " : "");
  const explanation = info.explanation || info.notes || "";
  return impact + explanation;
}

function renderDrmBadge(info) {
  const { icon, label, cls } = drmStatusLabel(info);
  const inner = icon ? `${icon} ${label}` : label;
  return `<span class="tag ${cls}">${inner}</span>`;
}

export function renderDrmInlineBadge(info) {
  if (!info || !info.status) return "";
  const k = info.status.kind;
  if (k === "unknown") return "";
  const { icon, label, cls } = drmStatusLabel(info);
  const tip = drmImpactTooltip(info);
  const tipAttr = tip ? ` title="${esc(tip)}"` : "";
  return `<span class="drm-inline tag ${cls}"${tipAttr}>${icon} ${label}</span>`;
}

// The library only names a protection that ties the game to its store.
export function drmListNote(info) {
  if (info?.status?.kind !== "third_party") return "";
  const vendors = (info.status.vendors || []).join(", ") || "Protección de terceros";
  return `<em class="is-locked" title="${esc(drmImpactTooltip(info))}">${esc(vendors)}</em>`;
}

function renderDrmExplanation(info) {
  if (!info) return "";
  const affects = info.affects_copy;
  const cls = affects
    ? "drm-impact-warn"
    : (info.status && info.status.kind === "drm_free" ? "drm-impact-ok" : "drm-impact-muted");
  const heading = affects
    ? "\u26A0 Afecta tu copia"
    : info.source === DRM_UNAVAILABLE_SOURCE
      ? "\u2139 No se pudo consultar PCGamingWiki"
      : (info.status && info.status.kind === "drm_free" ? "\u2705 Tu copia es libre de DRM" : "\u2139 Impacto desconocido");
  const text = info.explanation || info.notes || "";
  return `<div class="drm-impact ${cls}"><div class="drm-impact-heading">${heading}</div><div class="drm-impact-text">${esc(text)}</div></div>`;
}

function preservabilityInfo(info) {
  if (!info || !info.preservability || !info.preservability.kind) {
    return { key: "unknown", heading: "? Preservabilidad desconocida", cls: "pres-unknown" };
  }
  const k = info.preservability.kind;
  if (k === "trivial") return { key: "trivial", heading: "\u2705 Preservación trivial", cls: "pres-trivial" };
  if (k === "easy") return { key: "easy", heading: "\u2705 Compatible con Goldberg Emulator", cls: "pres-easy" };
  if (k === "alternative") return { key: "alternative", heading: "\u2139 Disponible DRM-free en GOG", cls: "pres-alternative" };
  if (k === "removed") return { key: "removed", heading: "\u2705 DRM removido oficialmente", cls: "pres-removed" };
  if (k === "hard") return { key: "hard", heading: "\u26A0 Preservación compleja", cls: "pres-hard" };
  return { key: "unknown", heading: "? Preservabilidad desconocida", cls: "pres-unknown" };
}

function gogSearchUrl(name) {
  return "https://www.gog.com/en/games?query=" + encodeURIComponent(name || "");
}

function renderPreservabilityBlock(info) {
  if (!info || info.source === DRM_UNAVAILABLE_SOURCE) return "";
  const p = preservabilityInfo(info);
  const hint = info.preservability_hint || "";
  return `<div class="pres-block ${p.cls}"><div class="pres-heading">${p.heading}</div><div class="pres-text">${esc(hint)}</div></div>`;
}

// "¿Lo puedo jugar en otra PC?": the answer first, in plain words; what the
// sources said (badge, impact, technical hint) folded below it.
export function renderPortability(info, gameName) {
  const { tone, answer, why } = portabilityAnswer(info);
  const gog = info && info.preservability && info.preservability.kind === "alternative" && gameName
    ? ` <a href="${esc(gogSearchUrl(gameName))}">Buscarlo en GOG</a>`
    : "";
  return {
    tone,
    html:
      `<p><b>${answer}</b> ${esc(why)}${gog}</p>` +
      `<details class="detail-desc-toggle"><summary>Ver el detalle de la protección</summary>` +
      `<div class="drm-detail-value"><div>${renderDrmBadge(info)}</div>${renderDrmExplanation(info)}` +
      `${renderPreservabilityBlock(info)}</div></details>`,
  };
}

function portabilityAnswer(info) {
  if (!info || info.source === DRM_UNAVAILABLE_SOURCE) {
    return {
      tone: "",
      answer: "No lo pude averiguar.",
      why: (info && info.explanation) || "No hubo respuesta de PCGamingWiki.",
    };
  }
  const vendors = ((info.status && info.status.vendors) || []).join(", ");
  switch (info.preservability && info.preservability.kind) {
    case "trivial":
      return { tone: "ok", answer: "Sí, tal cual.", why: "No tiene protección: alcanza con copiarlo." };
    case "easy":
      return {
        tone: "ok",
        answer: "Sí, desde el cartucho.",
        why: "Solo usa la protección de Steam. Tatu lo prepara para andar sin el cliente de Steam.",
      };
    case "removed":
      return { tone: "ok", answer: "Sí.", why: "La versión actual ya no trae la protección que tenía." };
    case "alternative":
      return {
        tone: "warn",
        answer: info.affects_copy ? "Esta copia no." : "De esta copia no se sabe.",
        why: "En GOG se vende sin protección.",
      };
    case "hard":
      return {
        tone: "warn",
        answer: "No sin la tienda.",
        why: `${vendors ? `Trae ${vendors}` : "Trae una protección propia"}: en la otra PC vas a necesitar tu cuenta.`,
      };
    default:
      return { tone: "", answer: "Todavía no se sabe.", why: "Ninguna fuente tiene datos de este juego." };
  }
}
