# Using Tatu

Tatu reads the library you already own and keeps score of what you finished. It isn't a store: it never buys anything and doesn't replace the Steam, GOG or Epic apps for playing on your own PC. What it can do is put your games on a USB drive with their own launcher; that has its own page, [[Cartridge and Launcher]].

The window has four tabs: *Biblioteca* (Library), *Cartucho* (Cartridge), *Ajustes* (Settings) and *Ayuda* (Help).

- [Install and update](#install-and-update)
- [First steps](#first-steps)
- [The library](#the-library)
- [The Actualizar menu](#the-actualizar-menu)
- [A game's window](#a-games-window)
- [Better graphics on this PC](#better-graphics-on-this-pc)
- [Android](#android)
- [Where each field comes from](#where-each-field-comes-from)
- [Where your data lives](#where-your-data-lives)
- [Report a problem](#report-a-problem)

## Install and update

Every [release](https://github.com/lobinuxsoft/tatu/releases/latest) has three downloads, all for 64-bit x86 PCs:

| File | For |
|---|---|
| `Tatu.AppImage` | Linux. Make it executable and open it: it offers to install itself in `~/.local/bin` and to add Tatu to the application menu. `--uninstall` removes it. |
| `tatu-tracker-linux-amd64.tar.gz` | Linux, the bare binary. Needs WebKitGTK 4.1 and GTK 3 on the system. |
| `tatu-tracker-windows-amd64.zip` | Windows 10 and 11. |

Tatu looks for a new version when it opens, at most once every 6 hours, and shows a notice with *Actualizar* (Update), *Ver novedades* (See what's new) and *Ahora no* (Not now). *Ajustes → Tatu → Buscar actualizaciones* checks right away, and the box *Avisarme cuando haya una versión nueva* turns the notice off. An update is installed only if its checksum and its signature match, and the previous copy is kept until the new one has started.

## First steps

**1. Connect your stores.** Everything is in *Ajustes → Cuentas* (Accounts). Connect only what you use.

| Account | What you need |
|---|---|
| **Steam** | A free Web API key from [steamcommunity.com/dev/apikey](https://steamcommunity.com/dev/apikey) and your Steam ID. *Detectar* fills in the ID if the Steam client is installed. *Guardar* (Save) brings your library the first time. |
| **GOG** | *Abrir GOG en el navegador*, sign in, then copy the address of the page you end up on, even if it doesn't load, paste it in Tatu and press *Confirmar*. |
| **Epic Games** | *Abrir Epic en el navegador*, sign in, then copy the text the page shows and paste it in Tatu. |
| **SteamGridDB** (optional) | A free API key from [steamgriddb.com](https://www.steamgriddb.com/profile/preferences/api). Without it there is no cover search, and the cartridge launcher has no covers. |
| **PCGamingWiki** (optional) | A bot user (`name@bot`) and its password, created in your PCGamingWiki account. It is used to learn which protection a game has. For Epic games it is the only source. |

Shortcuts you added to Steam by hand appear by themselves; they need no account.

**2. Mark what you finished.** Tick games one by one, or bring them all at once: if you keep a **collection in the Steam client** (say, one called `TERMINADOS`), *Actualizar → Traer terminados de Steam…* marks every game in it. Collections are read from the Steam client on this PC, so Steam has to be installed and your account opened at least once.

**3. Fill in what's missing.** *Actualizar → Buscar datos que faltan* looks up genres, durations and protection. It takes a few seconds per game, so a large library takes a while. You can cancel it: what it found stays.

## The library

One list holds Steam, GOG, Epic and *Accesos directos* (shortcuts). A game you own in two stores appears twice, once per store.

- **Search:** by name, genre or studio. Accents don't matter.
- **Quick filters:** the store, and *Todos / Pendientes / Terminados* (All / Pending / Finished).
- ***Filtros*:** installed, Steam favourites, on a cartridge, with trading cards, not started; story length; and *¿Anda en otra PC?* (Does it run on another PC?). Multiplayer games, tools and demos are hidden until you tick them here.
- **Order:** A-Z, shortest (story, with extras or 100%), most played or largest.

Each row shows how long the story takes, hours played, achievements and size. A size with `~` in front is Steam's own estimate for a game that isn't installed.

## The *Actualizar* menu

| Option | What it does |
|---|---|
| *Actualizar todo* | Reads everything again: Steam, shortcuts, GOG and Epic if connected, what is installed, sizes and connected cartridges. |
| *Buscar datos que faltan* | Looks up genres and studios, durations and protection for the games that don't have them yet. |
| *Traer terminados de Steam…* | Marks a whole Steam collection as finished. |

One job runs at a time, with a progress bar and a *Cancelar* button.

## A game's window

Click a game and it opens in its own window. At the top are *Marcar terminado* (Mark as finished) and *Llevar al cartucho* (Put on the cartridge). The tabs depend on where the game comes from:

| Tab | Steam | GOG | Epic | Shortcut | What it holds |
|---|:-:|:-:|:-:|:-:|---|
| *Resumen* (Summary) | ✓ | ✓ | ✓ | ✓ | Whether you can play it on another PC and why, how long it takes, description. |
| *Logros* (Achievements) | ✓ | | | | Yours and the ones you're missing. |
| *Cromos* (Trading cards) | ✓ | | | | Only if the game has cards. |
| *Arte* (Artwork) | ✓ | ✓ | ✓ | ✓ | Cover, banner, logo and icon from SteamGridDB, or *Imagen propia*, a picture of your own. |
| *Gráficos* (Graphics) | ✓ | ✓ | ✓ | ✓ | See [below](#better-graphics-on-this-pc). |
| *Android* | ✓ | | | ✓ | See [below](#android). |

For a **shortcut**, *Resumen* also has:

- *Carpeta del juego* (Game folder). Check it: this is the folder that gets copied to a cartridge.
- *Datos del juego* (Game data), where you write the description, genres, hours and length yourself. *Buscar datos* looks for a Steam game with exactly the same name and fills the form in; nothing is kept until you press *Guardar datos*.

## Better graphics on this PC

The *Gráficos* tab works with a game **installed on this PC**. It lists the DLSS, FSR and XeSS files the game ships, and lets you:

- **Install [OptiScaler](https://github.com/optiscaler/OptiScaler)**, which swaps one upscaler for another and can add frame generation. Once installed, turn on DLSS, FSR or XeSS in the game's own options and press **INSERT** to open its menu.
- **Update the DLSS, FSR or XeSS files** to the newest ones the app knows, downloaded from NVIDIA, AMD and Intel. DLSS updates are for NVIDIA cards.
- **Turn on Proton's own upgrades**, on Linux, for Steam games that run with GE-Proton.

Every file it replaces is backed up inside the game's folder, and a button puts the original back (*Revertir parche* for OptiScaler). Don't use this in games with anti-cheat: it can get your account banned, and Tatu asks you to confirm it if it finds one.

## Android

For Steam games and shortcuts installed on this PC, to play them on a phone or handheld with GameNative:

- *Enviar a Android* copies the game over USB or Wi-Fi (Android 11 or later). It uses `adb`; if you don't have it, Tatu can download it from Google. Then add the folder in GameNative with *Añadir juego personalizado*.
- *Mejor configuración* is a notepad for the settings that worked best. Tatu doesn't apply them for you.
- *Medir rendimiento* measures the game while you play: FPS, 1% low, CPU, GPU, memory, temperature and power. For power, connect over Wi-Fi with the cable unplugged. You can compare up to four sessions.

## Where each field comes from

Each piece of data comes from a different place, which is why one can fail while the others work.

| Field | Source | Requires |
|---|---|---|
| Steam library and hours | Steam Web API | API key |
| Achievements | Steam Web API | API key and **public profile** |
| Trading cards | Your Steam Community page | **Public profile and inventory** |
| Badge art | Steam Card Exchange | Nothing |
| GOG and Epic libraries | Each store | The account connected |
| Shortcuts | The Steam client on this PC | Steam installed |
| Genres and studios | Steam Store, GOG catalogue | Nothing. Epic doesn't give them. |
| Duration | HowLongToBeat, times sent in by players | Nothing |
| Protection (DRM) | Steam Store, PCGamingWiki and, on Linux, the installed files. GOG games count as DRM-free. | PCGamingWiki account for its part |
| Size | The Steam client on this PC: exact if installed, estimated if not | Steam installed |
| Covers and artwork | SteamGridDB | API key |

Hours played and achievements exist only for Steam. For a shortcut you can type the hours in yourself.

If achievements or cards come up empty, it is almost always privacy: Steam refuses to answer for a private profile. In Steam, go to *Profile → Edit profile → Privacy settings* and set **Game details** to public, and the inventory too for cards.

Durations and trading cards are read from web pages, not from an official service, so a change on those sites can break them until Tatu is updated.

## Where your data lives

On your PC. Tatu has no server and no account of its own, and sends no usage data. The exact folder is shown at the bottom of the window.

It is `backlog-tracker/` (the project's old name) inside `~/.config` on Linux, or `$XDG_CONFIG_HOME` if you set it, and inside `%APPDATA%` on Windows:

| Path | Contents |
|---|---|
| `state.json` | Your library, what you finished, settings, looked-up data **and your keys and store sign-ins, in plain text** |
| `state.json.1` to `state.json.5` | Automatic backups of that file |
| `custom-art/` | Pictures you chose from your PC |
| `upscalers/` | Downloaded OptiScaler and DLSS, FSR and XeSS files |
| `platform-tools/` | `adb`, if Tatu downloaded it |
| `performance/` | Android measurements |

Because it holds your keys and sign-ins, **don't share `state.json` or its backups**. Deleting the folder makes Tatu start from zero. The Proton files used to prepare cartridges are kept apart, in `~/.cache/tatu/`; you can delete them and Tatu downloads them again when needed.

If you used a version older than 0.25.0, you may still have `cheat-tables/`, `trainers/`, `cheats/` or `active-hooks/` there. Tatu no longer uses them, and you can delete them.

## Report a problem

*Reportar un problema*, in *Ayuda* or at the bottom of the window, opens a GitHub form in your browser with your description, the version and recent errors filled in. Tatu hides your keys, accounts, Steam ID, user name and home folder first, and sends nothing itself: you read it and decide whether to publish it. The report is public, and you need a GitHub account.
