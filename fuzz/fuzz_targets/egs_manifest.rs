//! The app's Epic binary manifest reader, included straight from
//! `src-tauri` (it only needs `std`, `flate2` and `sha1`). The whole file
//! goes through the header and SHA1 check; the body parser is also fed the
//! input directly, since random bytes almost never pass that check.
#![no_main]
#![allow(dead_code)]

#[path = "../../src-tauri/src/egs_download/manifest.rs"]
mod manifest;

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = manifest::parse_binary_manifest(data);
    if let Some((&level, body)) = data.split_first() {
        let _ = manifest::parse_manifest_body(body, i32::from(level % 32));
    }
});
