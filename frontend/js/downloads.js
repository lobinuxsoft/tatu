import { invoke } from "./tauri.js";
import { downloadToken } from "./utils.js";

// Download commands under one Cancel button. Each command gets a token of its
// own (several can run at once); cancel() stops every one still running, at
// once, and none starts after it.
export function cancelScope() {
  const running = new Set();
  let cancelled = false;
  const check = () => {
    if (cancelled) throw "Descarga cancelada";
  };
  return {
    get cancelled() { return cancelled; },
    // Throws once cancelled, to leave between steps.
    check,
    async run(command, args = {}) {
      check();
      const cancelToken = downloadToken();
      running.add(cancelToken);
      try {
        return await invoke(command, { ...args, cancelToken });
      } finally {
        running.delete(cancelToken);
      }
    },
    cancel() {
      cancelled = true;
      for (const token of running) cancelDownload(token);
    },
  };
}

export function cancelDownload(token) {
  return invoke("cancel_download", { token }).catch(() => {});
}
