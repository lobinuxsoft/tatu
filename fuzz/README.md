# Fuzz targets

Each target feeds random input to one reader that takes data from outside
TATU, looking for panics, aborts and runaway memory (#381). They need a
nightly toolchain and `cargo-fuzz`:

```sh
rustup toolchain install nightly
cargo install cargo-fuzz
cd fuzz
cargo +nightly fuzz run egs_manifest -- -max_total_time=600 -rss_limit_mb=2048
```

| Target | What it reads |
|---|---|
| `egs_manifest` | the app's Epic binary manifest reader (`src-tauri/src/egs_download/manifest.rs`) |
| `steam_vdf` | the app's `localconfig.vdf` editor (`src-tauri/src/steam/launch_options/vdf.rs`) |

Both readers are included by path because the app crate keeps its
modules private, and must keep depending on nothing but `std`,
`flate2` and `sha1`.

When a target finds a crash, fix it and add a regression test with the
smallest input that triggers it (`cargo +nightly fuzz tmin <target> <artifact>`).
