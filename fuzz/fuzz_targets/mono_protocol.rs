//! `cheat_mono_collector::protocol`: whatever arrives on the collector's
//! socket, read as a stream of commands, strings and integers.
#![no_main]

use std::io::Cursor;

use cheat_mono_collector::protocol::{Command, WireRead};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let mut wire = Cursor::new(data);
    while let Ok(byte) = wire.read_u8() {
        let step = match Command::from_u8(byte) {
            Some(_) => wire.read_string().map(drop),
            None => match byte % 3 {
                0 => wire.read_u16().map(drop),
                1 => wire.read_u32().map(drop),
                _ => wire.read_u64().map(drop),
            },
        };
        if step.is_err() {
            break;
        }
    }
});
