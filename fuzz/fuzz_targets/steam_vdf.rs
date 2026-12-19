//! The app's `localconfig.vdf` editor (launch options and compat tool),
//! included straight from `src-tauri` (it only needs `std`).
#![no_main]
#![allow(dead_code)]

#[path = "../../src-tauri/src/steam/launch_options/vdf.rs"]
mod vdf;

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let _ = vdf::read_launch_options(&text, "730");
    let _ = vdf::read_compat_tool(&text, "730");
    let _ = vdf::set_launch_options(&text, "730", "%command% -novid");
    let _ = vdf::set_compat_tool(&text, "730", "tatu");
});
