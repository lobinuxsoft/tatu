# Save Sync Design (epic #339)

> Design doc for [#339](https://github.com/lobinuxsoft/tatu/issues/339) — **not implemented as of version 0.25.1**. Sub-issues not written. Status: awaiting go-ahead to start.

## Problem

Steam Cloud only exists for games that actually ship Steamworks + Cloud support. A pure DRM-free non-Steam/GOG game (e.g. *The Blood of Dawnwalker*) has none of that — its save lands wherever the engine decides (`Documents\My Games\...`, `%APPDATA%\...`, etc.), and Tatu has zero mechanism today to move that save between the cartridge and a machine, or between two machines.

This is a **different** problem than the existing `[user::saves] local_save_path` redirect in `goldberg.rs` (`inject_goldberg`) — that one only helps Steamworks-Cloud games running through gbe_fork's emulation, and only within a single machine's real Steam `userdata/`. It doesn't apply here and isn't touched by this epic. See [[Cartridge and Launcher]].

## Two independent layers

**Layer 1 — cartridge as the sync medium** (mandatory baseline, zero network, zero credentials).
A `saves/<app_id>/` folder on the cartridge itself. Before Launch, compare mtime between the resolved local save path and the cartridge's copy — newest wins and gets copied into place; after the game process exits, copy the local save back to the cartridge. This alone covers "played on machine A, walk the cartridge to machine B."

**Layer 2 — Android phone as a P2P intermediary via Syncthing** (opt-in, per machine).
An earlier draft proposed a cloud backend (rclone → Drive/Dropbox/S3) — **explicitly rejected**: no third-party cloud provider, no OAuth. Instead the user's own Android phone acts as an always-nearby P2P node that carries the save between machines that never share the cartridge directly, or backs up saves for a machine even without the cartridge present.

## The hard part: where is the save?

Every engine/game puts saves somewhere different, with no discoverable convention. [Ludusavi's manifest](https://github.com/mtkennerly/ludusavi-manifest) (`data/manifest.yaml`, community-maintained, thousands of entries scraped from PCGamingWiki + Steam) already solves exactly this — per the project's dependency-adoption rule, **adopt the data, don't reinvent path detection**.

- No maintained Rust *crate* wraps this manifest — Tatu vendors/fetches `manifest.yaml` and deserializes the relevant `files`/`installDir`/`steam` keys itself. `serde_yaml` is deprecated/archived — use **[`serde-saphyr`](https://crates.io/crates/serde-saphyr)** instead (typed `from_str::<T>`, no intermediate `Value` DOM, actively maintained).
- Manifest paths use placeholders (`<base>`, `<home>`, `<winAppData>`, `<winLocalAppData>`, `<winDocuments>`, `<storeGameId>`, `<storeUserId>`, `<osUserName>`, `<xdgData>`/`<xdgConfig>`, ...). Since [#330](https://github.com/lobinuxsoft/tatu/issues/330) already established that non-Steam cartridge games are always Windows `.exe` run through Proton, resolving `<winDocuments>`/`<winAppData>`/etc. means substituting against `<wineprefix>/drive_c/users/steamuser/...`, not the host's own home dir — same category of path-mapping `goldberg.rs::to_wine_path` already does for the Goldberg config; reuse that pattern.
- **Matching a Tatu app entry to a manifest entry**: the manifest keys entries by canonical game name, but many also carry a `steam: {id: ...}` cross-reference. Tatu already resolves and stores a `steam_app_id` for GOG/non-Steam apps ([#328](https://github.com/lobinuxsoft/tatu/issues/328), for SteamGridDB artwork) — reuse that exact field as the primary manifest lookup key, falling back to fuzzy title match only when no `steam_app_id` is set.
- Resolve once, at "Preparar launcher" time (same lifecycle stage as Goldberg injection / GOG install-root resolution), and persist the resolved relative save path into the cartridge marker — play time never needs network access to re-fetch/re-parse the manifest.

## Layer 2 detail: Syncthing, no cloud provider, no credentials on the cartridge

**Why Syncthing, and why "nothing exists in 2026" is wrong**: the *official* "Syncthing for Android" wrapper app was discontinued (archived 2024) — but that's a wrapper, not the engine. The actual Syncthing daemon (Go, P2P, self-hosted, MPL-2.0) is mature and still actively developed, unrelated to that one wrapper's fate. Two actively-maintained Android clients exist (checked live, 2026): **Syncthing-Fork** (F-Droid, ownership passed from catfriend1 to researchxxl) and an independent **"Syncthing for Android"** by Benedek Szabó (Play Store, last updated 2026-08-17). Reinventing P2P sync (discovery + relay fallback + conflict versioning) from scratch would be years of work — clear case for adopting the engine.

- **No OAuth, no cloud provider, no per-provider client ID, no Google Drive 2026 billing/verification mess** (the exact reasons the rclone draft got rejected) — Syncthing pairs devices via self-generated device IDs (public-key-derived), exchanged once via QR code, never a username/password/token that needs "obscuring" in a config file.
- Each Syncthing instance runs its own local daemon with a REST API on `127.0.0.1:8384` (API-key protected). Tatu already has its own HTTP client (`tatu-net`) — talking to that local API needs no new dependency.
- **Design**: one Syncthing "folder" per machine (e.g. `<tatu data dir>/saves/`, subfoldered by `app_id`), shared with the phone's device ID and with any other paired PC. Syncthing itself resolves multi-peer convergence (version vectors, `sync-conflict` renames) — Tatu does **not** hand-roll a 3-way mtime merge like the rejected rclone draft assumed. Layer 1's mtime-compare logic only needs to treat the local Syncthing-managed folder the same way it already treats the cartridge.
- **Nothing secret ever touches the cartridge.** Syncthing manages its own per-machine device keys in its own config dir (`~/.config/syncthing` on Linux, `%LOCALAPPDATA%\Syncthing` on Windows) — same "per-machine state never travels on the cartridge" lesson already applied to `LocalInstallRoots` and `SteamShortcuts`. The cartridge (Layer 1) never carries a device ID or key, only the resolved relative save path.
- **Open question, not decided yet**: does Tatu vendor + auto-launch its own `syncthing` binary on the desktop side (matches the existing umu-run/Proton vendoring pattern, but adds a background daemon Tatu now owns), or expect the user to already have Syncthing installed/running? Decide at implementation time — the phone side is fixed either way (user installs one of the two apps above, Tatu doesn't ship or vendor anything for Android).

## Scope (sub-issues, not written yet)

1. Vendor + parse Ludusavi's `manifest.yaml`, resolve save path per app at "Preparar launcher" time, persist to the marker.
2. Layer 1: cartridge `saves/<app_id>/` folder, mtime-based sync in both Tatu (manual button, desktop-installed games) and the Godot launcher (automatic, before/after Launch).
3. Layer 2: Syncthing integration — decide vendor-vs-expect-installed for desktop, REST API client for folder/device setup, extend Layer 1's mtime compare to also check the Syncthing-managed folder.

## Explicitly out of scope

- The existing Goldberg/Steam-Cloud-emulation `local_save_path` redirect — separate mechanism, not touched.
- A bespoke Tatu-branded mobile app — the existing Syncthing Android clients already do everything the phone side needs. Could revisit as a thin branded UI later, but it'd just skin Syncthing, not replace it.
- A cloud provider backend (rclone → Drive/Dropbox/S3) — explicitly rejected in favor of the phone-as-intermediary design above.
