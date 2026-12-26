const { core, event } = window.__TAURI__;
export const { listen, emit } = event;

/// Heard by "Reportar un problema" (modals/report.js) in the main window, so a
/// failure in the detail or performance window can go into the report too.
export const INVOKE_FAILED = "invoke-failed";

export async function invoke(cmd, args, options) {
  try {
    return await core.invoke(cmd, args, options);
  } catch (e) {
    const message = typeof e === "string" || e instanceof Error ? String(e) : JSON.stringify(e);
    emit(INVOKE_FAILED, { cmd, message }).catch(() => {});
    throw e;
  }
}
export const { getVersion } = window.__TAURI__.app;
export const opener = window.__TAURI__.opener;
export const { getCurrentWindow } = window.__TAURI__.window;
