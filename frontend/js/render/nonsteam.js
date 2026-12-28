import { state } from "../state.js";
import { renderSimpleGameList } from "./simple_list.js";
import { emptyLibrary, markEmpty } from "./empty.js";
import { hltbTagsHtml } from "../panel/non_steam_meta.js";

// Genres, hours played and HowLongToBeat come from what the user saved in
// each entry's detail window (#186) — `shortcuts.vdf` itself has none.
export function renderNonSteam() {
  markEmpty(document.getElementById("nsContent"), state.NS.length === 0);
  renderSimpleGameList({
    items: state.NS,
    completedSet: state.completedNS,
    listKey: "nonsteam",
    countEl: document.getElementById("tabNonsteamCount"),
    contentEl: document.getElementById("nsContent"),
    compEl: document.getElementById("nsComp"),
    pendEl: document.getElementById("nsPend"),
    barEl: document.getElementById("nspBar"),
    textEl: document.getElementById("nspText"),
    emptyHtml: emptyLibrary(
      "No hay accesos directos",
      "Son los juegos que agregaste a mano al cliente de Steam. Si tenés alguno, actualizá para leerlos.",
      ["Actualizar todo", "refresh", "all"],
    ),
    subtitleOf: g => g.exe,
    tagsOf: g => (g.meta && g.meta.genres) || [],
    extraTagsHtmlOf: g => hltbTagsHtml(g.meta && g.meta.hltb),
    rightColumnOf: g => (g.meta && g.meta.hours > 0 ? g.meta.hours + "h" : "—"),
  });
}
