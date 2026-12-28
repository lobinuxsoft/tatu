import { invoke, emit, listen, getCurrentWindow } from "./tauri.js";

// "Terminado" can be marked from the library and from a game's own window.
// Each mark is saved on its own and announced, so the other window follows.
const CHANGED = "completed-changed";

export async function saveCompleted(source, id, done) {
  await invoke("set_completed", { source, appId: id, completed: done });
  emit(CHANGED, { source, id, done, from: getCurrentWindow().label }).catch(() => {});
}

// Only marks made in another window: this one already shows its own.
export function onCompletedElsewhere(fn) {
  return listen(CHANGED, e => {
    const p = e.payload || {};
    if (p.from !== getCurrentWindow().label) fn(p);
  });
}
