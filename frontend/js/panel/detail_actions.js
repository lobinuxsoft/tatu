import { invoke } from "../tauri.js";
import { onCompletedElsewhere, saveCompleted } from "../completed.js";

// Wires the header every detail view shares (detailHeaderShell). The nodes are
// captured here: when the window moves on to another game, a slow answer lands
// in the old, detached header instead of the new one.
let current = null;

export function installDetailActions({ source, id, onCartridge }) {
  const done = document.getElementById("dpDone");
  const msg = document.getElementById("dpActionsMsg");
  const installed = document.getElementById("dpInstalled");
  const cartridge = document.getElementById("dpOnCartridge");
  document.getElementById("dpCartridge").onclick = onCartridge;

  const show = value => {
    done.setAttribute("aria-pressed", String(value));
    done.textContent = value ? "✓ Terminado" : "Marcar terminado";
    done.title = value ? "Tocá para devolverlo a pendientes" : "";
    done.classList.toggle("is-done", value);
  };
  current = { source, id, show };

  invoke("is_completed", { appId: id, source })
    .then(value => { show(value); done.disabled = false; })
    .catch(() => { msg.textContent = "No pude leer si lo terminaste."; });

  done.onclick = async () => {
    const value = done.getAttribute("aria-pressed") !== "true";
    done.disabled = true;
    msg.textContent = "";
    try {
      await saveCompleted(source, id, value);
      show(value);
    } catch (e) {
      msg.textContent = `No pude guardarlo: ${e}`;
    } finally {
      done.disabled = false;
    }
  };

  // Best effort, both: the header is complete without them.
  if (source !== "non_steam") {
    invoke("installed_games")
      .then(found => { if (found[source].includes(id)) installed.textContent = "Instalado en esta PC"; })
      .catch(() => {});
  }
  invoke("list_all_cartridge_apps")
    .then(apps => {
      if (apps.some(a => a.source === source && a.app_id === id)) cartridge.textContent = "En el cartucho";
    })
    .catch(() => {});
}

onCompletedElsewhere(({ source, id, done }) => {
  if (current && current.source === source && current.id === id) current.show(done);
});
