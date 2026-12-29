import { invoke } from "../tauri.js";
import { esc, formatBytes } from "../utils.js";

const FOREIGN_DRIVE = "Este disco no lo armó Tatu: puede tener archivos tuyos.";

// Shared by both the per-game "Instalar en un cartucho" flow (cartridge.js)
// and the Cartucho tab's own standalone "Formatear/Reformatear" entry point
// (cartridge_manage.js, #232) — one destructive confirmation, one call to
// `format_as_cartridge`, each caller decides what happens before/after.
//
// `contents` is what the caller knows about the drive's current files, shown
// next to the warning. The button stays off until the box is ticked: the
// backend wipes the whole disk, other partitions included, not only the one
// listed.
export function renderFormatConfirm(el, drive, { contents, onCancel, onSuccess, onError }) {
  const name = esc(drive.label || "Sin nombre");
  el.innerHTML =
    `<div class="cartridge-warn">Vas a borrar <b>todo</b> lo que hay en "<b>${name}</b>" ` +
    `(${formatBytes(drive.total_bytes)}, ${esc(drive.id)}) para armarlo como cartucho. ` +
    `Se borra el disco entero, con todas sus particiones, y no se puede deshacer.</div>` +
    `<div class="cartridge-guide">${esc(contents || FOREIGN_DRIVE)}</div>` +
    `<label class="cartridge-confirm"><input type="checkbox" class="cartridge-pick" id="cartFormatAck">` +
    `<span>Entiendo que se borra todo lo que hay en "${name}"</span></label>` +
    `<div class="cartridge-actions">` +
    `<button class="cartridge-btn-secondary" id="cartFormatCancel">Volver</button>` +
    `<button class="cartridge-btn-danger" id="cartFormatGo" disabled>Borrar todo y armar el cartucho</button>` +
    `</div>`;

  document.getElementById("cartFormatAck").onchange = e => {
    document.getElementById("cartFormatGo").disabled = !e.target.checked;
  };
  document.getElementById("cartFormatCancel").onclick = onCancel;
  document.getElementById("cartFormatGo").onclick = async () => {
    el.innerHTML = `<div class="loading"><div class="spinner"></div><br>Formateando...</div>`;
    try {
      await invoke("format_as_cartridge", {
        device: drive.id,
        expectedLabel: drive.label,
        expectedBytes: drive.total_bytes,
      });
      const fresh = (await invoke("list_removable_drives")).find(d => d.id === drive.id);
      if (!fresh || !fresh.mount_point) {
        el.innerHTML = `<div class="cartridge-warn">Formateado, pero no encontré el punto de montaje. Reconectá el disco e intentá de nuevo.</div>`;
        return;
      }
      onSuccess(fresh);
    } catch (e) {
      // format_as_cartridge isn't registered at all on Windows yet (#194) —
      // Tauri's own "command not found" error is how that surfaces here.
      const raw = String(e);
      const msg = /not found|unknown command/i.test(raw)
        ? "Formatear todavía no está soportado en Windows (ver #194)."
        : raw;
      onError(msg);
    }
  };
}
