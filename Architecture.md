# Architecture

Tatu has two halves that run on different machines and never talk to each other over a network:

- the **tracker**, the desktop app where you manage your library, and
- the **launcher**, a small Godot program that travels on the cartridge and runs on whatever PC the drive is plugged into.

The tracker prepares everything ahead of time; the launcher only reads what it finds on the drive.

```
         your PC                                      another PC
┌───────────────────────────┐                ┌───────────────────────────┐
│       tatu-tracker        │                │       tatu-launcher       │
│  Tauri 2 + ES modules     │                │  Godot 4.7, GDScript      │
│  library · accounts ·     │   cartridge    │  game list · play ·       │
│  graphics · Android ·     ├───────────────▶│  add to that PC's Steam   │
│  cartridge preparation    │   (USB drive)  │                           │
└─────────────┬─────────────┘                └───────────────────────────┘
              │
   ┌──────────┼───────────────┬────────────────┐
┌──▼─────┐ ┌──▼──────────┐ ┌──▼───────────┐ ┌──▼───────────┐
│tatu-net│ │tatu-android │ │tatu-upscalers│ │ tatu-updater │
└────────┘ └─────────────┘ └──────────────┘ └──────────────┘
```

This page covers the tracker. For the drive and the launcher, see [[Cartridge and Launcher]].

## Components

| Component | Role |
|-----------|------|
| **tatu-tracker** (`src-tauri/`) | The desktop app: library, accounts, game window, graphics, Android and cartridge preparation. |
| **frontend/** | Its interface. Plain ES modules, with no bundler and no framework. |
| **tatu-net** (`crates/`) | Every network call and download goes through here. |
| **tatu-android** (`crates/`) | Talks to a phone through `adb`: copies games and measures performance. |
| **tatu-upscalers** (`crates/`) | Finds DLSS, FSR and XeSS files in a game, installs OptiScaler and puts the originals back. |
| **tatu-updater** (`crates/`) | Checks for a new release, verifies it and swaps the program. |
| **launcher/** | The Godot program that ends up on every cartridge. |

Inside `src-tauri/src/`:

| Folder | Role |
|---|---|
| `commands/` | What the interface can ask the app to do. |
| `steam/` | Steam Web API, the Steam client's local files, collections. |
| `gog_account/`, `gog_download/` | GOG sign-in, owned games and downloads. |
| `egs_account/`, `egs_download/` | The same for Epic. |
| `drm/` | Works out which protection a game has, from several sources. |
| `cartridge/` | Formats, fills and prepares the drive. |

## Rules the code follows

- **Local first.** There is no Tatu server and no telemetry. State is one JSON file in the user's config folder: see [Where your data lives](Using-Tatu#where-your-data-lives).
- **Only silence ends a network call.** A call is dropped after 60 seconds without receiving anything, and the count starts again with every byte that arrives. A slow download is never cut while data keeps coming, and downloads can be cancelled.
- **Files it replaces are kept.** Graphics changes and Goldberg keep the original next to the replacement.
- **Updates are verified.** A new version is installed only if its checksum and its minisign signature match.
- **The cartridge holds nothing that belongs to one PC.** No absolute paths, and no record of where a game was copied on another machine.

## Linux and Windows

Both builds come from the same code. These parts exist only on Linux: formatting a cartridge, fixing links on NTFS, checking a game's installed files for protection, and Proton's own upscaler upgrades. On the other PC, the launcher can start games by itself only on Linux ([#207](https://github.com/lobinuxsoft/tatu/issues/207)).
