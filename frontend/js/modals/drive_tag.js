// What a removable drive is, in the words both drive pickers use (the
// per-game install modal and the Cartucho tab).
//
// `isCartridge` only says whether Tatu's own marker is there. A drive without
// it may be full of the user's files, so it is never called empty: Tatu
// doesn't look at what else is on it.
export function driveTag(drive, isCartridge) {
  if (drive.read_only) {
    return tag("blank", isCartridge ? "🔒 Cartucho de solo lectura" : "🔒 Solo lectura");
  }
  if (!drive.mount_point) return tag("blank", "Sin montar");
  return isCartridge
    ? tag("ready", "Cartucho")
    : tag("foreign", "No es un cartucho: puede tener archivos tuyos");
}

function tag(kind, text) {
  return `<span class="drive-tag drive-tag-${kind}">${text}</span>`;
}
