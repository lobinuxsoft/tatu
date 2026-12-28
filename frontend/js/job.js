// Long work on the library (syncing, looking up data) runs one job at a time
// and shows in one place: the bar under the tabs. A job is a list of steps,
// each `{ name, run(report) }`; `report(text, current, total)` moves the bar and
// `run` returns the line that sums it up. One step failing doesn't stop the
// next: a store that is down says nothing about the others.
const $ = id => document.getElementById(id);
let running = false;

export async function runJob(steps) {
  if (running) return;
  running = true;
  const refreshBtn = $("refreshBtn");
  refreshBtn.disabled = true;
  $("jobClose").hidden = true;
  $("job").classList.remove("is-error");
  $("job").hidden = false;

  const done = [];
  const failed = [];
  for (const { name, run } of steps) {
    const report = (text, current = 0, total = 0) => {
      $("jobText").textContent = total ? `${text}: ${current} de ${total}` : `${text}...`;
      $("jobTrack").hidden = !total;
      $("jobBar").style.width = total ? `${(current / total) * 100}%` : "0%";
    };
    report(name);
    try {
      done.push(await run(report));
    } catch (e) {
      failed.push(`${name}: ${e}`);
    }
  }

  $("jobTrack").hidden = true;
  $("jobText").textContent = [
    done.length ? `Listo: ${done.join(" · ")}.` : "",
    failed.length ? `No pude terminar con ${failed.join(" · ")}` : "",
  ].filter(Boolean).join(" ");
  $("job").classList.toggle("is-error", failed.length > 0);
  if (!steps.length) $("jobText").textContent = "Todavía no hay juegos: conectá una tienda en Ajustes y actualizá.";
  $("jobClose").hidden = false;
  refreshBtn.disabled = false;
  running = false;
}

export function installJobBar() {
  $("jobClose").onclick = () => { $("job").hidden = true; };
}
