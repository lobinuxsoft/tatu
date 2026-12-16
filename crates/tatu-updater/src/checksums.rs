use std::collections::HashMap;

use sha2::{Digest, Sha256};

/// Reads a `sha256sum` output file (`<hex>  <name>` or `<hex> *<name>`, one
/// per line) into `name -> lowercase hex`. Lines that aren't a 64-char hex
/// digest followed by a name are skipped rather than trusted.
pub fn parse_checksums(text: &str) -> HashMap<String, String> {
    text.lines()
        .filter_map(|line| {
            let (hash, name) = line.trim().split_once(char::is_whitespace)?;
            let name = name.trim_start().trim_start_matches('*').trim();
            let valid = hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit());
            (valid && !name.is_empty()).then(|| (name.to_string(), hash.to_ascii_lowercase()))
        })
        .collect()
}

/// Lowercase hex SHA-256 of `bytes`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

pub(crate) fn hex(digest: &[u8]) -> String {
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08";

    #[test]
    fn reads_sha256sum_output() {
        let text = format!(
            "{A}  Tatu.AppImage\n{}  checksums-sha256.txt\n\n{} *tatu-tracker-windows-amd64.zip\n",
            "0".repeat(64),
            A.to_uppercase()
        );
        let sums = parse_checksums(&text);
        assert_eq!(sums.get("Tatu.AppImage").map(String::as_str), Some(A));
        assert_eq!(
            sums.get("tatu-tracker-windows-amd64.zip")
                .map(String::as_str),
            Some(A)
        );
        assert_eq!(sums.len(), 3);
    }

    #[test]
    fn skips_malformed_lines() {
        let sums = parse_checksums("abc  short.txt\nnot-a-hash-at-all\n");
        assert!(sums.is_empty());
    }

    #[test]
    fn hashes_like_sha256sum() {
        assert_eq!(sha256_hex(b"test"), A);
    }
}
