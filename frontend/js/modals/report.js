import { invoke, listen, opener, INVOKE_FAILED } from "../tauri.js";

// "Reportar un problema": shows what would go into a GitHub issue, lets the
// user change it, and opens GitHub's form with it in their browser. The
// backend (issue_report.rs) gathers the system data and hides keys, accounts
// and paths; nothing leaves this machine until the browser opens.

const $ = id => document.getElementById(id);
const OPEN_ISSUES = "https://github.com/lobinuxsoft/tatu/issues";
const MAX_ERRORS = 5;

// The last different failures, oldest first. Only in memory.
let errors = [];
// The text already went to GitHub: the next report starts empty.
let sent = false;

function remember({ cmd, message }) {
  const line = `${cmd}: ${message}`;
  errors = [...errors.filter(e => e !== line), line].slice(-MAX_ERRORS);
}

function say(text, isError = false) {
  $("reportMsg").textContent = text;
  $("reportMsg").classList.toggle("is-error", isError);
}

async function open() {
  if (sent) $("reportDescription").value = "";
  sent = false;
  say("");
  $("reportOverlay").classList.remove("hidden");
  try {
    const draft = await invoke("issue_report_draft", { errors });
    $("reportEnvironment").value = draft.environment;
    $("reportErrors").value = draft.errors;
    $("reportErrorsBox").hidden = !draft.errors;
  } catch (e) {
    say("No pude juntar los datos de tu equipo: " + e, true);
  }
}

function close() {
  $("reportOverlay").classList.add("hidden");
}

async function send() {
  const description = $("reportDescription").value.trim();
  if (!description) {
    say("Contá qué pasó antes de abrir GitHub.", true);
    $("reportDescription").focus();
    return;
  }
  const btn = $("reportSend");
  btn.disabled = true;
  try {
    const link = await invoke("issue_report_link", {
      description,
      environment: $("reportEnvironment").value,
      errors: $("reportErrors").value,
    });
    await opener.openUrl(link.url);
    sent = true;
    say(
      link.shortened
        ? "Se abrió GitHub en tu navegador. El texto era largo y se cortó: revisalo ahí antes de enviarlo."
        : "Se abrió GitHub en tu navegador. Revisá el reporte y envialo desde ahí.",
    );
  } catch (e) {
    say("No pude abrir GitHub: " + e, true);
  } finally {
    btn.disabled = false;
  }
}

export function installReport() {
  listen(INVOKE_FAILED, e => remember(e.payload));
  document.querySelectorAll("[data-report-open]").forEach(b => b.addEventListener("click", open));
  $("reportClose").addEventListener("click", close);
  $("reportOverlay").addEventListener("click", e => {
    if (e.target.id === "reportOverlay") close();
  });
  $("reportSend").addEventListener("click", send);
  $("reportSeeOpen").addEventListener("click", () => {
    opener.openUrl(OPEN_ISSUES).catch(e => say("No pude abrir GitHub: " + e, true));
  });
}
