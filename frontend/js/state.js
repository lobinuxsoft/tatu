// Shared mutable state. Modules import `state` and read/write its fields —
// a plain object wrapper is used so reassignments propagate across modules
// (which `export let` does not allow).
export const state = {
  G: [],
  NS: [],
  GOG: [],
  EGS: [],
  completed: new Set(),
  completedNS: new Set(),
  completedGog: new Set(),
  completedEgs: new Set(),
  achProgress: {},
  q: "",
  gogQ: "",
  egsQ: "",
  favorites: new Set(),
  hltbCache: {},
  drmCache: {},
  egsDrmCache: {},
  sizeCache: {},
  // Set of "source:app_id" keys already installed on some currently-plugged
  // cartridge (#270) — populated on demand, not persisted across sessions.
  cartridgeCache: new Set(),
  // Ids installed on THIS machine right now, per store ("Solo instalados") —
  // asked from the backend at startup and again every time the filter is
  // turned on, never persisted.
  installed: { steam: new Set(), gog: new Set(), egs: new Set() },
  // What the library shows (library/view.js holds the options). "installed"
  // in `only` holds for the GOG and EGS tabs too.
  view: { status: "all", order: "name", only: new Set(), length: "", elsewhere: "", also: new Set() },
  panelOpen: false,
  panelGameId: null,
  // The saved library has been read: only then is "no games" an answer.
  loaded: false,
  hasConfig: false,
  gogConnected: false,
  egsConnected: false,
};

export const TL = { tool: "Tool", mp: "MP", demo: "Demo" };
export const TC = { tool: "tag-tool", mp: "tag-mp", demo: "tag-demo" };
export const AL = [
  "#","A","B","C","D","E","F","G","H","I","J","K","L","M",
  "N","O","P","Q","R","S","T","U","V","W","X","Y","Z",
];
