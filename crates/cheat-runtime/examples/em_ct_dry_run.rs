//! Convert the user's actual EM .CT and print a manifest summary. Read-only;
//! no files are written. Used as a sanity check before wiring the auto-import
//! into the Tauri startup path.

// Developer tool run by hand, not part of the app: a panic here is fine.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
use std::path::PathBuf;

fn main() {
    let path = PathBuf::from(format!(
        "{}/.config/backlog-tracker/cheat-tables/2725260/Ender Magnolia v11.ct",
        std::env::var("HOME").expect("HOME unset"),
    ));
    let manifest = cheat_runtime::convert_ct_file(&path).expect("convert");
    println!("title: {}", manifest.title);
    println!("exe:   {}", manifest.exe);
    println!("features ({}):", manifest.features.len());
    for f in &manifest.features {
        let kind = match f.kind {
            cheat_runtime::FeatureKind::Toggle => "toggle",
            cheat_runtime::FeatureKind::Header => "header",
            cheat_runtime::FeatureKind::Value => "value",
        };
        let extra = match f.value.as_ref() {
            Some(v) => format!(
                " :: {} offsets={:X?} @ {}",
                format!("{:?}", v.vtype).to_lowercase(),
                v.offsets,
                v.base_expr
            ),
            None => String::new(),
        };
        println!("  - [{kind}] {}{extra}", f.name);
    }
}
