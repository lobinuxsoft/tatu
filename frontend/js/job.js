// Long work on the library (syncing, looking up data) runs one job at a time
// and shows in one place: the bar under the tabs. A job is a list of steps,
// each `{ name, run(report, signal) }`; `report(text, current, total)` moves the bar and
// `run` returns the line that sums it up. One step failing doesn't stop the
// next: a store that is down says nothing about the others. Steps asked for
// while a job runs (connecting a store halfway through a refresh) join it at
// the end, once each. Cancel drops the ones waiting and stops the one running:
// the backend's lookups through `cancel_lookup`, the steps that loop here
// through `signal`.
import { invoke } from "./tauri.js";

const $ = id => document.getElementById(id);
let running = false;
let queue = [];
let stop = null;

export async function runJob(steps) {
  queue = [...queue.filter(step => !steps.includes(step)), ...steps];
  if (running) return;
  running = true;
  const empty = !queue.length;
  const refreshBtn = $("refreshBtn");
  refreshBtn.disabled = true;
  $("jobClose").hidden = true;
  stop = new AbortController();
  const { signal } = stop;
  $("jobCancel").disabled = false;
  $("jobCancel").hidden = empty;
  $("job").classList.remove("is-error");
  $("job").hidden = false;

  const done = [];
  const failed = [];
  while (queue.length) {
    const { name, run } = queue.shift();
    const report = (text, current = 0, total = 0) => {
      if (signal.aborted) return;
      $("jobText").textContent = total ? `${text}: ${current} de ${total}` : `${text}...`;
      $("jobTrack").hidden = !total;
      $("jobBar").style.width = total ? `${(current / total) * 100}%` : "0%";
    };
    report(name);
    try {
      const line = await run(report, signal);
      if (!signal.aborted) done.push(line);
    } catch (e) {
      if (!signal.aborted) failed.push(`${name}: ${e}`);
    }
  }

  $("jobTrack").hidden = true;
  $("jobText").textContent = [
    signal.aborted ? "Cancelado: lo que ya estaba guardado queda, y lo que falta se busca la próxima vez." : "",
    done.length ? `Listo: ${done.join(" · ")}.` : "",
    failed.length ? `No pude terminar con ${failed.join(" · ")}` : "",
  ].filter(Boolean).join(" ");
  $("job").classList.toggle("is-error", failed.length > 0);
  if (empty) $("jobText").textContent = "Todavía no hay juegos: conectá una tienda en Ajustes y actualizá.";
  $("jobCancel").hidden = true;
  $("jobClose").hidden = false;
  refreshBtn.disabled = false;
  running = false;
}

export function installJobBar() {
  $("jobClose").onclick = () => { $("job").hidden = true; };
  $("jobCancel").onclick = () => {
    queue = [];
    stop.abort();
    $("jobCancel").disabled = true;
    $("jobText").textContent = "Cancelando...";
    $("jobTrack").hidden = true;
    invoke("cancel_lookup").catch(() => {});
  };
}
