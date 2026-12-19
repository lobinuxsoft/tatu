//! `tatu_engine::parser`: the Auto Assembler script inside each cheat.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let _ = tatu_engine::parser::parse(&text);
});
