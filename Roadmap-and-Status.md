# Roadmap and Status

As of **version 0.25.1** (December 29, 2026). Tatu is usable every day on Linux, where it is developed and tested. Windows has a build of every release, but it gets little testing.

## What works today

- One library for Steam, GOG, Epic and your Steam shortcuts, with search, filters and story length.
- A window per game with achievements, trading cards, artwork and an answer to "can I play this on another PC?".
- Cartridges on Linux: format the drive, add games from any of the four sources, and play them on another Linux PC.
- Adding a cartridge to Steam on another PC, with shortcuts and artwork for GOG games and your own shortcuts.
- OptiScaler and newer DLSS, FSR and XeSS files in installed games.
- Sending games to Android and measuring how they run.
- Signed updates from inside the app.

## What's missing

| Issue | What it is |
|---|---|
| [#207](https://github.com/lobinuxsoft/tatu/issues/207) | Play straight from the launcher on Windows. Today it only does so on Linux. |
| [#339](https://github.com/lobinuxsoft/tatu/issues/339) | Carry DRM-free saves between PCs. Designed in [[Save Sync Design]], not started. |
| [#345](https://github.com/lobinuxsoft/tatu/issues/345) | Epic games on the cartridge. The download works; telling which Epic games really run without Epic is on hold. |
| [#233](https://github.com/lobinuxsoft/tatu/issues/233) | A full gallery in the launcher: every trailer, soundtrack and artbook. |
| [#189](https://github.com/lobinuxsoft/tatu/issues/189) | Trading card artwork at full resolution. |
| [#376](https://github.com/lobinuxsoft/tatu/issues/376) | A panel for recompiled games ("recomps"). |

Without an issue yet: formatting a cartridge from Windows.

## Dropped

- **Cheats.** Removed in 0.25.0, together with everything that supported them: `.CT` tables, Cheat Engine and the REFramework installer. The issues about them ([#181](https://github.com/lobinuxsoft/tatu/issues/181), [#135](https://github.com/lobinuxsoft/tatu/issues/135)) were closed as not planned.
- **Registering cartridges with an ID** ([#251](https://github.com/lobinuxsoft/tatu/issues/251)). Cartridges already work without it.

## Recent versions

| Version | Date | Main changes |
|---|---|---|
| 0.25.1 | Dec 29, 2026 | Menus, checkboxes and circles follow the theme. Only the game list scrolls. |
| 0.25.0 | Dec 29, 2026 | One library for every store, one *Actualizar* menu, a rearranged game window and *Cartucho* tab, durations looked up in bulk. Cheats removed. |
| 0.24.0 | Dec 26, 2026 | *Reportar un problema*, *Cancelar* on every download, slow downloads no longer cut. |

The full list is in the [changelog](https://github.com/lobinuxsoft/tatu/blob/main/CHANGELOG.md).
