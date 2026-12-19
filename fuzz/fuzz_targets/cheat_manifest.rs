//! `cheat_runtime::manifest`: the JSON manifests TATU saves per game and
//! loads back on start, walked the way the UI walks them.
#![no_main]

use cheat_runtime::manifest::Manifest;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(manifest) = serde_json::from_slice::<Manifest>(data) {
        let _ = manifest.features_recursive().count();
        let _ = serde_json::to_vec(&manifest);
    }
});
