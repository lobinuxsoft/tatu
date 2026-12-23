//! `cheat_runtime::ct_import` (and its `xml_walker`): a whole `.CT` file as
//! a user downloads it, plus the framework-table checks run on the same
//! text. The importer reads from a path, so each input goes through a
//! scratch file.
#![no_main]

use std::path::PathBuf;
use std::sync::OnceLock;

use libfuzzer_sys::fuzz_target;

fn scratch() -> &'static PathBuf {
    static PATH: OnceLock<PathBuf> = OnceLock::new();
    PATH.get_or_init(|| std::env::temp_dir().join(format!("tatu-fuzz-{}.ct", std::process::id())))
}

fuzz_target!(|data: &[u8]| {
    let path = scratch();
    if std::fs::write(path, data).is_err() {
        return;
    }
    let _ = cheat_runtime::convert_ct_file_with_exe_hint(path, Some("Game.exe"));
    if let Ok(text) = std::str::from_utf8(data) {
        let _ = cheat_runtime::framework::parse_framework_table(text);
        let _ = cheat_runtime::framework::framework_target_exe(text);
    }
});
