# Fuzz targets

Each target feeds random input to one reader that takes data from outside
TATU, looking for panics, aborts and runaway memory (#381). They need a
nightly toolchain and `cargo-fuzz`:

```sh
rustup toolchain install nightly
cargo install cargo-fuzz
cd fuzz
cargo +nightly fuzz run ct_import -- -max_total_time=600 -rss_limit_mb=2048
```

| Target | What it reads |
|---|---|
| `aa_script` | `tatu_engine::parser`: the Auto Assembler script of a cheat |
| `ct_import` | `cheat_runtime::ct_import` and `xml_walker`: a whole `.CT` file, plus the framework-table checks |
| `cheat_manifest` | `cheat_runtime::manifest`: the JSON manifests TATU saves per game |
| `mono_protocol` | `cheat_mono_collector::protocol`: the collector's wire format |
| `egs_manifest` | the app's Epic binary manifest reader (`src-tauri/src/egs_download/manifest.rs`) |
| `steam_vdf` | the app's `localconfig.vdf` editor (`src-tauri/src/steam/launch_options/vdf.rs`) |

The two app readers are included by path because the app crate keeps its
modules private; both files must keep depending on nothing but `std`,
`flate2` and `sha1`.

A good starting corpus for `ct_import` is `crates/cheat-runtime/tests/fixtures/ct/`.
When a target finds a crash, fix it and add a regression test with the
smallest input that triggers it (`cargo +nightly fuzz tmin <target> <artifact>`).
