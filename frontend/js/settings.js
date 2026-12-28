import { invoke, opener } from "./tauri.js";
import { state } from "./state.js";
import { syncEpic, syncGog, syncSteam, renderSubtitle } from "./actions.js";
import { renderGog } from "./render/gog.js";
import { renderEgs } from "./render/egs.js";
import { renderSteam } from "./render/steam.js";

const $ = id => document.getElementById(id);

// Each account saves its own fields, but the backend takes them all at once:
// the others go as they were last saved, never half-typed.
const FIELDS = {
  steam: { steamApiKey: "cfgApiKey", steamId: "cfgSteamId" },
  sgdb: { steamgriddbApiKey: "cfgSgdbApiKey" },
  pcgw: { pcgwUsername: "cfgPcgwUsername", pcgwBotPassword: "cfgPcgwBotPassword" },
};
const MESSAGE = { steam: "msgSteam", sgdb: "msgSgdb", pcgw: "msgPcgw" };
let saved = {};

export function loadSettingsUI(data) {
  saved = {
    steamApiKey: data.steam_api_key || "",
    steamId: data.steam_id || "",
    steamgriddbApiKey: data.steamgriddb_api_key || "",
    pcgwUsername: data.pcgw_username || "",
    pcgwBotPassword: data.pcgw_bot_password || "",
  };
  for (const fields of Object.values(FIELDS)) {
    for (const [name, id] of Object.entries(fields)) $(id).value = saved[name];
  }
  showSaved();
  showStore("gog", !!data.gog_connected);
  showStore("egs", !!data.egs_connected);
}

function setState(id, text, ok = false) {
  $(id).textContent = text;
  $(id).classList.toggle("is-ok", ok);
}

function showSaved() {
  state.hasConfig = !!(saved.steamApiKey && saved.steamId);
  setState(
    "stateSteam",
    state.hasConfig ? "Conectada" : saved.steamApiKey ? "Falta el Steam ID" : "Falta la API key",
    state.hasConfig,
  );
  setState("stateSgdb", saved.steamgriddbApiKey ? "Conectada" : "Opcional", !!saved.steamgriddbApiKey);
  const pcgw = !!(saved.pcgwUsername && saved.pcgwBotPassword);
  setState("statePcgw", pcgw ? "Conectada" : "Opcional", pcgw);
}

function showStore(store, connected) {
  state[`${store}Connected`] = connected;
  $(`${store}Disconnected`).hidden = connected;
  $(`${store}Connected`).hidden = !connected;
  setState(store === "gog" ? "stateGog" : "stateEgs", connected ? "Conectada" : "Sin conectar", connected);
}

function say(id, text, isError = false) {
  $(id).textContent = text;
  $(id).classList.toggle("is-error", isError);
}

async function save(account) {
  const next = { ...saved };
  for (const [name, id] of Object.entries(FIELDS[account])) next[name] = $(id).value.trim();
  try {
    await invoke("save_settings", next);
  } catch (e) {
    say(MESSAGE[account], `No pude guardar: ${e}`, true);
    return;
  }
  saved = next;
  showSaved();
  say(MESSAGE[account], "Guardado");
  setTimeout(() => say(MESSAGE[account], ""), 3000);
  if (account !== "steam") return;
  renderSteam();
  // The first time, what they want next is their games.
  if (state.hasConfig && !state.G.length) syncSteam();
}

// GOG and Epic: sign in on the browser, paste back what the store shows.
function installStore(store, { pasted, message, set, render, sync }) {
  $(`${store}ConnectBtn`).addEventListener("click", async () => {
    try {
      await opener.openUrl(await invoke(`${store}_login_url`));
    } catch (e) {
      say(message, `No pude abrir el navegador: ${e}`, true);
    }
  });
  const submit = $(`${store}SubmitCodeBtn`);
  submit.addEventListener("click", async () => {
    const text = $(pasted).value.trim();
    if (!text) return;
    submit.disabled = true;
    say(message, "Conectando...");
    try {
      await invoke(`${store}_connect`, { pasted: text });
      $(pasted).value = "";
      say(message, "");
      showStore(store, true);
      render();
      sync();
    } catch (e) {
      say(message, `No pude conectar: ${e}`, true);
    } finally {
      submit.disabled = false;
    }
  });
  $(`${store}DisconnectBtn`).addEventListener("click", async () => {
    try {
      await invoke(`${store}_disconnect`);
    } catch (e) {
      say(message, `No pude desconectar: ${e}`, true);
      return;
    }
    showStore(store, false);
    state[set] = [];
    render();
    renderSubtitle();
  });
}

export function installSettingsHandlers() {
  document.querySelectorAll("[data-reveal]").forEach(btn => btn.addEventListener("click", () => {
    const input = $(btn.dataset.reveal);
    const show = input.type === "password";
    input.type = show ? "text" : "password";
    btn.textContent = show ? "Ocultar" : "Mostrar";
  }));
  document.querySelectorAll("[data-save]").forEach(btn => btn.addEventListener("click", () => save(btn.dataset.save)));

  $("detectSteamIdBtn").addEventListener("click", async () => {
    const btn = $("detectSteamIdBtn");
    btn.disabled = true; btn.textContent = "Detectando...";
    try {
      const id = await invoke("detect_steam_id");
      if (id) $("cfgSteamId").value = id;
      btn.textContent = id ? "Detectado" : "No encontrado";
    } catch (_) {
      btn.textContent = "Error";
    }
    setTimeout(() => { btn.disabled = false; btn.textContent = "Detectar"; }, 3000);
  });

  installStore("gog", { pasted: "gogPastedCode", message: "msgGog", set: "GOG", render: renderGog, sync: syncGog });
  installStore("egs", { pasted: "egsPastedCode", message: "msgEgs", set: "EGS", render: renderEgs, sync: syncEpic });
}

// Opens the Ajustes tab on one account, for the places that need it set up.
export function goToAccount(account) {
  $("tab-settings").click();
  const box = $(`acc-${account}`);
  box.open = true;
  box.scrollIntoView({ block: "center" });
  box.querySelector("input, button")?.focus();
}
