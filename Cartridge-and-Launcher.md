# Cartridge and Launcher

A **cartridge** is a USB drive that carries your games and a small launcher. Plug it into another PC, open the launcher from the drive and play. That PC doesn't need Tatu, and many games don't need Steam either.

- [What works on each system](#what-works-on-each-system)
- [Which games run without their store](#which-games-run-without-their-store)
- [Build a cartridge](#build-a-cartridge)
- [Play on another PC](#play-on-another-pc)
- [Change a cartridge later](#change-a-cartridge-later)
- [How it works inside](#how-it-works-inside)

## What works on each system

| | Linux | Windows |
|---|---|---|
| Format a drive as a cartridge | Yes | Not yet |
| Put games on a cartridge that already exists | Yes | It should, but it's little tested |
| Prepare the launcher | Yes | It should, but it's little tested |
| Open the launcher and browse the games | Yes | It should, but it's little tested |
| Play straight from the launcher | Yes | **Not yet** ([#207](https://github.com/lobinuxsoft/tatu/issues/207)): *Launch* does nothing |
| Add the cartridge's Steam games to that PC's Steam | Yes | It should, if Steam is in its default folder |

In short: today you build a cartridge on Linux and play it on Linux.

## Which games run without their store

A game's window answers it under *¿Lo puedo jugar en otra PC?* (Can I play it on another PC?).

| Game | On another PC |
|---|---|
| **GOG** | Runs from the launcher. GOG games have no DRM. |
| **Epic** | Runs from the launcher if the game doesn't check with Epic. Tatu copies it either way. |
| **Shortcut** (a game you added to Steam by hand) | Runs from the launcher if it runs on its own today. |
| **Steam, with only Steam's basic protection** | Runs from the launcher once *Preparar launcher* has replaced its Steam library with [Goldberg](https://github.com/Detanup01/gbe_fork). |
| **Steam, without any protection** | The files work if you open the game by hand, but the launcher doesn't start it by itself yet: it sends you to Steam. |
| **Steam, with stronger protection or unknown** | Tatu leaves it as it is. It needs Steam open on that PC, with your account. |

This is for games you own. Tatu doesn't remove protections such as Denuvo.

## Build a cartridge

Everything happens in the *Cartucho* tab.

**1. Set up the drive.** Choose the drive and press *Convertir en cartucho…* (Turn into a cartridge). ⚠️ **This erases the whole drive, with all its partitions.** Tatu makes you tick a box before the button works. The drive ends up with a single NTFS partition, which Linux and Windows both read.

**2. Add games.** In the game's window press *Llevar al cartucho* and pick the drive. What happens next depends on the store:

- **Steam:** the first time, add the drive in Steam itself (*Settings → Storage → Add drive*). Then choose the version: *Windows / Proton (recomendado)*, which runs on any PC, or the one native to this system. Steam does the download. A game you install on the drive straight from Steam also counts.
- **GOG:** Tatu shows the size, asks, and downloads the Windows version in English. A few old games that depend on a separate GOG component, such as DOSBox, can't be downloaded this way.
- **Epic:** Tatu downloads the Windows version.
- **Shortcut:** Tatu copies the folder set as *Carpeta del juego*. Check that it is the right one first.

**3. Prepare the launcher.** Press *Preparar launcher*. Tatu replaces the Steam library in the games that allow it, and puts on the drive the launcher for Linux and Windows, what Linux needs to run Windows games, and covers, descriptions and screenshots. Tick *Incluir tráilers al preparar* to add trailers; that needs `ffmpeg` on your PC.

Covers need a SteamGridDB key in *Ajustes*. A shortcut shows only the artwork you picked for it in *Arte*.

Do step 3 again after adding games. The tab tells you when it's due.

> **Known problem in 0.25.1:** what Linux needs to run Windows games is only put on the drive when at least one *Steam* game on it runs without Steam. A cartridge that holds only GOG games, Epic games or shortcuts can't start them on a PC where no other Tatu cartridge was used before. Until it is fixed, include one Steam game of that kind.

## Play on another PC

On Linux, open `tatu-launcher` from the root of the drive. On Windows it is `tatu-launcher.exe`.

| Action | Keyboard | Gamepad |
|---|---|---|
| Change game | ← → | D-pad |
| Change screenshot | ↑ ↓ | D-pad |
| Play (*Launch*) | Enter | A |
| Enlarge the screenshot (*Gallery*) | G | Y |
| *Cartucho* menu | S | X |
| *Auto-montaje* (Linux) | M | R1 |
| Close | Esc | B |

**The first time on a PC** takes a while: the launcher unpacks about 700 MB into `~/.local/share/tatu` so that it can run Windows games. After that it starts right away.

The ***Cartucho*** menu holds what you can do beyond playing:

- *Add Cartridge*: adds the drive to that PC's Steam as one more library, and creates Steam shortcuts with artwork for the GOG games and your own shortcuts. Epic games don't get one yet. It restarts Steam. On a GOG game or a shortcut the same option reads *Agregar como Non-Steam*.
- *Copiar a carpeta de Steam* or *Copiar a carpeta local*, and *Elegir carpeta e instalar*: copy the game to that PC, so it runs without the drive.

*Auto-montaje* makes that Linux PC mount cartridges by itself. It asks for the administrator password once, and the same button undoes it.

**Saves** stay on the PC where you played; the cartridge doesn't carry them yet. The exception is a Steam game played on a PC where you also use Steam: it uses the same save files, so Steam Cloud can pick them up. The plan for the rest is in [[Save Sync Design]].

## Change a cartridge later

With the drive connected, the *Cartucho* tab lists its games, the space they take and what is missing.

- ▲ ▼ change the order, which is also the order in the launcher.
- *Quitar seleccionados…* deletes the ticked games from the drive.
- *Borrar y volver a armar…* erases everything and starts over.

A write-protected drive shows up locked: you can look at it but not change it.

---

## How it works inside

The rest of this page is for people reading the code. Two pieces share the work: the `cartridge/` module of the app prepares the drive, and `launcher/`, a Godot project, runs from it. Everything that needs the internet happens while preparing. The launcher only reads what is already on the drive, and the only thing it talks to is the Steam client on the same PC.

### What's on the drive

| Path | Contents |
|---|---|
| `.tatu-cartridge.json` | The list of games: store, name, protection, main `.exe`, order. It has no absolute paths, because the drive is mounted in a different place on each PC. |
| `steamapps/` | A normal Steam library |
| `GOG/`, `EGS/`, `NON-STEAM/` | GOG games, Epic games and shortcuts |
| `assets/` | Covers, descriptions, screenshots and trailers |
| `runtime/linux/` | umu-launcher, GE-Proton and the Steam Linux Runtime (see the known problem above) |
| `tatu-launcher`, `tatu-launcher.exe` | The launcher |

### `src-tauri/src/cartridge/`

| File | Role |
|---|---|
| `drives.rs` | Lists removable drives and whether they are write-protected. |
| `format.rs` *(Linux only)* | Partitions, formats and mounts the drive through udisks2. |
| `marker.rs` | Reads and writes `.tatu-cartridge.json`, with a checksum so a damaged or hand-edited file isn't trusted. |
| `install.rs` | Steam games: opens `steam://install/<app_id>` and follows Steam's progress. The Steam client does the download. |
| `non_steam.rs` | Shortcuts: a plain copy of the game's folder. |
| `goldberg.rs` | Puts [gbe_fork](https://github.com/Detanup01/gbe_fork) in place of `steam_api.dll` or `steam_api64.dll`, keeps the original beside it, and points its saves to the real Steam folder. |
| `prepare.rs` | Checks each game's protection again and runs the step above where it applies. |
| `symlinks.rs` *(Linux only)* | Changes the udisks2 mount options so that links on NTFS work the way Steam needs. Asks for the administrator password. |
| `runtime.rs` | Bundles [umu-launcher](https://github.com/Open-Wine-Components/umu-launcher), GE-Proton and the Steam Linux Runtime. It reuses the copy Steam already has, if there is one. |
| `launcher.rs` | Copies both launcher binaries to the drive. |
| `assets.rs`, `artwork_search.rs`, `custom_art.rs` | Covers, screenshots, descriptions and trailers. |
| `remove.rs`, `usage.rs` | Remove games; measure the space used. |

GOG and Epic downloads live in `gog_download/` and `egs_download/`, next to `cartridge/`.

### `launcher/scripts/`

| Script | Role |
|---|---|
| `main.gd` | Entry point: reads the game list, draws the screen, starts games and does the copies. |
| `game_card.gd`, `screenshot_gallery.gd` | One game's card; the gallery. |
| `local_install_roots.gd` | Remembers, on each PC, where a game was copied. Never written to the drive. |
| `steam_library.gd` | Adds the drive to Steam as a library. |
| `steam_cef_client.gd` | Talks to the running Steam client on the same PC. |
| `steam_shortcuts.gd`, `steam_shortcut_icon.gd` | Create the Steam shortcuts, with artwork and icon. |

The launcher is exported with Godot apart from the app and shipped inside it: see [[Building]].
