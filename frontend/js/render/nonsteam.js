import { state } from "../state.js";
import { renderSimpleGameList } from "./simple_list.js";
import { hltbTagsHtml } from "../panel/non_steam_meta.js";

// Genres, hours played and HowLongToBeat come from what the user saved in
// each entry's detail window (#186) — `shortcuts.vdf` itself has none.
export function renderNonSteam() {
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
    emptyHtml: '<div class="empty-state">No hay juegos Non-Steam. Dale a "Leer shortcuts.vdf".</div>',
    subtitleOf: g => g.exe,
    tagsOf: g => (g.meta && g.meta.genres) || [],
    extraTagsHtmlOf: g => hltbTagsHtml(g.meta && g.meta.hltb),
    rightColumnOf: g => (g.meta && g.meta.hours > 0 ? g.meta.hours + "h" : "—"),
  });
}
