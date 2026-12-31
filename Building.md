# Building

You only need this to change Tatu. To use it, [download the latest release](https://github.com/lobinuxsoft/tatu/releases/latest).

## Requirements

- Rust stable: <https://rustup.rs>
- On Linux, the WebKitGTK 4.1 and GTK 3 development packages. The interface needs no toolchain: it is plain ES modules served from `frontend/`.

| Platform | Dependencies |
|----------|--------------|
| Bazzite / Fedora Atomic | `rpm-ostree install webkit2gtk4.1-devel gtk3-devel` |
| Ubuntu / Debian | `apt install libwebkit2gtk-4.1-dev libgtk-3-dev pkg-config build-essential` |
| Arch | `pacman -S webkit2gtk-4.1 gtk3 pkgconf base-devel` |
| Windows | Only the MSVC toolchain. WebView2 comes with Windows 10 and 11. |

## The app (`tatu-tracker`)

```sh
git clone https://github.com/lobinuxsoft/tatu
cd tatu
```

The build stops if the two launcher programs are missing, and they aren't in the repository because of their size. To work on the app, empty files are enough:

```sh
mkdir -p src-tauri/vendor/launcher/linux src-tauri/vendor/launcher/windows
: > src-tauri/vendor/launcher/linux/tatu-launcher
: > src-tauri/vendor/launcher/windows/tatu-launcher.exe
```

With those you can build and run the app, but *Preparar launcher* would copy empty files to the drive. Build the real ones [below](#the-launcher-godot) before you prepare a cartridge.

```sh
cargo build --release -p tatu-tracker   # → target/release/tatu-tracker
cargo test --workspace
```

`target/` is at the root of the repository, not under `src-tauri/`. A copy you build yourself doesn't update itself.

## The launcher (Godot)

It is exported apart from the app, with Godot 4.7.2 and its export templates. A container has both. From the root of the repository:

```sh
podman run --rm -v "$PWD:/srv" -w /srv docker.io/barichello/godot-ci:4.7.2 \
  sh -c 'git config --global --add safe.directory /srv && launcher/export.sh godot'
```

On SELinux systems such as Fedora or Bazzite, write the volume as `"$PWD:/srv:z"`.

It leaves both programs in `src-tauri/vendor/launcher/`, where the app picks them up on the next build. To use a Godot you already have, run `launcher/export.sh /path/to/godot`.

## AppImage

```sh
cargo install tauri-cli --locked        # once
./build_appimage.sh                     # → dist/appimage/
```

The script downloads the packaging tools it needs. The AppImage in each release is built by GitHub Actions instead.

## Before a pull request

GitHub runs these checks on Linux and also builds for Windows:

```sh
cargo fmt --check --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Pull requests go to the `development` branch. `main` holds what has been released. Release numbers and the changelog come from the commit messages, so write them as [Conventional Commits](https://www.conventionalcommits.org/) in English.

Tatu isn't under an open source license: personal, noncommercial use is free, and changes you share have to be shared back. Read the [LICENSE](https://github.com/lobinuxsoft/tatu/blob/main/LICENSE) first.

## Project structure

```
tatu/
├── Cargo.toml              # Workspace root
├── src-tauri/              # tatu-tracker: Tauri 2 app and its commands
│   ├── src/
│   │   ├── cartridge/      # Prepare and fill a cartridge
│   │   ├── commands/       # What the interface can call
│   │   ├── drm/            # Which protection a game has
│   │   ├── egs_account/    # Epic sign-in and library
│   │   ├── egs_download/   # Epic downloads
│   │   ├── gog_account/    # GOG sign-in and library
│   │   ├── gog_download/   # GOG downloads
│   │   └── steam/          # Steam Web API and the client's local files
│   └── vendor/             # Goldberg and the exported launcher
├── frontend/               # The interface: plain ES modules, no bundler
├── launcher/               # Godot 4.7 project that ends up on cartridges
├── crates/
│   ├── tatu-android/       # adb: copy games, measure performance
│   ├── tatu-net/           # Every network call, with the 60-second rule
│   ├── tatu-updater/       # Self-update with checksum and signature
│   └── tatu-upscalers/     # DLSS, FSR, XeSS and OptiScaler
└── build_appimage.sh       # Package an AppImage locally
```
