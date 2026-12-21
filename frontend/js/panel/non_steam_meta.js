import { invoke, emit } from "../tauri.js";
import { esc } from "../utils.js";

// The "Datos del juego" block of a Non-Steam entry's Info tab (#186):
// description, genres, hours played and HowLongToBeat durations, none of
// which `shortcuts.vdf` carries. "Buscar datos" only PRE-FILLS the form
// from Steam's store and HowLongToBeat — matching a free-text shortcut
// name can pick the wrong game, so nothing is stored until the user has
// looked at it and pressed "Guardar datos".

export function hltbTagsHtml(hltb) {
  if (!hltb) return "";
  let html = "";
  if (hltb.main_hours > 0) html += `<span class="tag tag-genre">\u{1F552} Historia: ${hltb.main_hours}h</span>`;
  if (hltb.extra_hours > 0) html += `<span class="tag tag-ach">\u{1F552} Main+Extra: ${hltb.extra_hours}h</span>`;
  if (hltb.completionist_hours > 0) html += `<span class="tag tag-cards">\u{1F552} 100%: ${hltb.completionist_hours}h</span>`;
  return html;
}

function metaOf(game) {
  return game.meta || { description: "", genres: [], hours: null, hltb: null };
}

function hltbValueHtml(hltb) {
  if (!hltb) return `<span style="color:var(--fg-muted)">Sin datos</span>`;
  const tags = hltbTagsHtml(hltb);
  const name = hltb.game_name ? `<span style="color:var(--fg-dim)">${esc(hltb.game_name)}</span> ` : "";
  return `${name}<span class="detail-tags" style="display:inline-flex;margin:0">${tags || "—"}</span>` +
    ` <button class="cartridge-btn-secondary" id="nsHltbClear" title="Quitar la duración">✕</button>`;
}

export function metaFormHtml(game) {
  const meta = metaOf(game);
  return (
    `<div class="ns-meta">` +
    `<div class="detail-info-row"><span class="detail-info-label">Datos del juego</span>` +
    `<span class="detail-info-value"><button class="cartridge-btn-secondary" id="nsMetaLookup">🔎 Buscar datos</button></span></div>` +
    `<div id="nsMetaMsg"></div>` +
    `<div class="detail-info-row"><span class="detail-info-label">Descripción</span>` +
    `<span class="detail-info-value" style="flex:1"><textarea id="nsMetaDesc" class="ns-meta-input" rows="4" maxlength="4000">${esc(meta.description || "")}</textarea></span></div>` +
    `<div class="detail-info-row"><span class="detail-info-label">Géneros</span>` +
    `<span class="detail-info-value" style="flex:1"><input type="text" id="nsMetaGenres" class="ns-meta-input" placeholder="separados por coma, ej. Action, Indie" value="${esc((meta.genres || []).join(", "))}"></span></div>` +
    `<div class="detail-info-row"><span class="detail-info-label">Horas jugadas</span>` +
    `<span class="detail-info-value"><input type="number" id="nsMetaHours" class="ns-meta-input" min="0" step="any" style="width:7rem" value="${meta.hours ?? ""}"></span></div>` +
    `<div class="detail-info-row"><span class="detail-info-label">Duración (HLTB)</span>` +
    `<span class="detail-info-value" id="nsMetaHltb">${hltbValueHtml(meta.hltb)}</span></div>` +
    `<div class="detail-info-row"><span class="detail-info-label"></span>` +
    `<span class="detail-info-value"><button class="cartridge-btn" id="nsMetaSave">Guardar datos</button></span></div>` +
    `<div id="nsMetaSaveMsg"></div>` +
    `</div>`
  );
}

function setMsg(id, html, color) {
  const el = document.getElementById(id);
  if (!el) return;
  el.innerHTML = html ? `<div class="detail-info-row" style="color:${color}">${html}</div>` : "";
}

// `onAppIdSaved(id)` lets the detail window refresh its Steam preview when
// saving also stored a new SteamAppID; `onSaved(meta)` lets it re-render
// whatever depends on the saved data.
export function installMetaForm(game, { onAppIdSaved, onSaved } = {}) {
  let pendingHltb = metaOf(game).hltb || null;

  const renderHltb = () => {
    const el = document.getElementById("nsMetaHltb");
    if (!el) return;
    el.innerHTML = hltbValueHtml(pendingHltb);
    const clear = document.getElementById("nsHltbClear");
    if (clear) clear.onclick = () => { pendingHltb = null; renderHltb(); };
  };
  renderHltb();

  document.getElementById("nsMetaLookup").onclick = async () => {
    const btn = document.getElementById("nsMetaLookup");
    btn.disabled = true;
    setMsg("nsMetaSaveMsg", "");
    setMsg("nsMetaMsg", "Buscando en Steam y HowLongToBeat...", "var(--fg-dim)");
    try {
      const r = await invoke("lookup_non_steam_data", { nonSteamId: game.id });
      if (r.description) document.getElementById("nsMetaDesc").value = r.description;
      if (r.genres && r.genres.length) document.getElementById("nsMetaGenres").value = r.genres.join(", ");
      if (r.hltb) { pendingHltb = r.hltb; renderHltb(); }
      const appIdInput = document.getElementById("nsAppIdInput");
      if (r.steam_app_id && appIdInput && !appIdInput.value) appIdInput.value = r.steam_app_id;

      const lines = [];
      if (r.steam_app_id) {
        lines.push(`Steam: <strong>${esc(r.steam_name || "?")}</strong> (AppID ${r.steam_app_id})`);
      }
      if (r.hltb) lines.push(`HowLongToBeat: <strong>${esc(r.hltb.game_name)}</strong>`);
      (r.notes || []).forEach(n => lines.push(esc(n)));
      const found = r.steam_app_id || r.hltb;
      if (found) lines.push("Revisá que sea el juego correcto y dale a <strong>Guardar datos</strong>.");
      setMsg("nsMetaMsg", lines.join("<br>"), found ? "var(--fg)" : "var(--fg-dim)");
    } catch (e) {
      setMsg("nsMetaMsg", `No pude buscar: ${esc(String(e))}`, "var(--danger)");
    } finally {
      btn.disabled = false;
    }
  };

  document.getElementById("nsMetaSave").onclick = async () => {
    const hoursRaw = document.getElementById("nsMetaHours").value.trim();
    const hours = hoursRaw === "" ? null : Number(hoursRaw);
    const meta = {
      description: document.getElementById("nsMetaDesc").value,
      genres: document.getElementById("nsMetaGenres").value.split(",").map(s => s.trim()).filter(Boolean),
      hours: Number.isFinite(hours) ? hours : null,
      hltb: pendingHltb,
    };
    try {
      // A SteamAppID the lookup filled in (or the user typed) is stored with
      // the rest, so one button saves everything the form shows.
      const appIdInput = document.getElementById("nsAppIdInput");
      const rawAppId = appIdInput ? appIdInput.value.trim() : "";
      const appId = rawAppId ? parseInt(rawAppId, 10) : null;
      const appIdChanged = appIdInput && (appId || null) !== (game.steam_app_id || null);
      if (appIdChanged) {
        await invoke("set_non_steam_appid", { nonSteamId: game.id, steamAppId: appId || null });
        game.steam_app_id = appId || null;
      }

      const saved = await invoke("set_non_steam_meta", { nonSteamId: game.id, meta });
      game.meta = saved;
      document.getElementById("nsMetaDesc").value = saved.description;
      document.getElementById("nsMetaGenres").value = saved.genres.join(", ");
      document.getElementById("nsMetaHours").value = saved.hours ?? "";
      pendingHltb = saved.hltb || null;
      renderHltb();
      setMsg("nsMetaSaveMsg", "Guardado.", "var(--success)");
      if (appIdChanged && onAppIdSaved) onAppIdSaved(game.steam_app_id);
      if (onSaved) onSaved(saved);
      emit("library-updated").catch(() => {});
    } catch (e) {
      setMsg("nsMetaSaveMsg", `No pude guardar: ${esc(String(e))}`, "var(--danger)");
    }
  };
}
