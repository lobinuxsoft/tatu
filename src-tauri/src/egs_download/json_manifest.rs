//! The older JSON manifest format some Epic games are still served in
//! (the CDN answers with `{"ManifestFileVersion": ...` instead of the
//! binary `0x44BEC00C` header). Same data as the binary format, just
//! spelled differently, so it parses into the same `Manifest` model and
//! everything downstream (size, chunk paths, download) works unchanged.
//!
//! Layout cross-checked against `legendary`'s `models/json_manifest.py`:
//! - numbers are "blobs": decimal digit triplets, one per byte,
//!   least significant byte first (`"013000000000"` is 13);
//! - guids are 32 hex characters, four big-endian `u32`s back to back;
//! - chunk data lives in four maps keyed by guid: `ChunkHashList`,
//!   `ChunkShaList` (hex SHA1), `DataGroupList` and `ChunkFilesizeList`;
//! - file flags come from `bIsReadOnly` (0x01), `bIsCompressed` (0x02)
//!   and `bIsUnixExecutable` (0x04), the same bits the binary format uses.
//!
//! Unlike the binary format there's no body hash to check, but every
//! chunk is still verified against its `ChunkShaList` SHA1 at download
//! time, so a chunk without one is rejected here instead of downloaded
//! unchecked.

use std::collections::HashMap;

use serde_json::{Map, Value};

use super::{ChunkInfo, ChunkPart, FileEntry, Manifest};

/// What legendary assumes when `ManifestFileVersion` is missing.
const DEFAULT_FEATURE_LEVEL: i32 = 13;

/// True when `raw` looks like a JSON manifest rather than a binary one:
/// first non-whitespace byte (after an optional UTF-8 BOM) is `{`.
pub(super) fn looks_like_json(raw: &[u8]) -> bool {
    let body = raw.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(raw);
    body.iter()
        .find(|b| !b.is_ascii_whitespace())
        .is_some_and(|b| *b == b'{')
}

pub(super) fn parse_json_manifest(raw: &[u8]) -> Result<Manifest, String> {
    let body = raw.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(raw);
    let root: Value = serde_json::from_slice(body)
        .map_err(|e| format!("JSON manifest is not valid JSON: {e}"))?;
    let root = root.as_object().ok_or("JSON manifest is not an object")?;

    let feature_level = match root.get("ManifestFileVersion") {
        Some(v) => {
            let n = blob_to_num(as_str(v, "ManifestFileVersion")?)?;
            i32::try_from(n).map_err(|_| format!("JSON manifest version {n} out of range"))?
        }
        None => DEFAULT_FEATURE_LEVEL,
    };
    let text = |key: &str| -> String {
        root.get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };

    let chunks = parse_chunks(root)?;
    let files = parse_files(root)?;

    Ok(Manifest {
        feature_level,
        app_name: text("AppNameString"),
        build_version: text("BuildVersionString"),
        launch_exe: text("LaunchExeString"),
        chunks,
        files,
    })
}

fn parse_chunks(root: &Map<String, Value>) -> Result<Vec<ChunkInfo>, String> {
    let hashes = object(root, "ChunkHashList")?;
    let shas = guid_keyed(object(root, "ChunkShaList")?)?;
    let groups = guid_keyed(object(root, "DataGroupList")?)?;

    let mut chunks = Vec::with_capacity(hashes.len());
    for (guid_str, hash) in hashes {
        let guid = guid_from_hex(guid_str)?;
        let sha_hex = shas
            .get(&guid)
            .ok_or_else(|| format!("JSON manifest chunk {guid_str} has no SHA1"))?;
        let group = groups
            .get(&guid)
            .ok_or_else(|| format!("JSON manifest chunk {guid_str} has no data group"))?;
        let group_num = blob_to_num(as_str(group, "DataGroupList")?)?;
        chunks.push(ChunkInfo {
            guid,
            hash: blob_to_num(as_str(hash, "ChunkHashList")?)?,
            sha1: sha1_from_hex(as_str(sha_hex, "ChunkShaList")?)?,
            group_num: u8::try_from(group_num)
                .map_err(|_| format!("JSON manifest data group {group_num} out of range"))?,
            secret_guid: None,
        });
    }
    Ok(chunks)
}

fn parse_files(root: &Map<String, Value>) -> Result<Vec<FileEntry>, String> {
    let list = root
        .get("FileManifestList")
        .and_then(Value::as_array)
        .ok_or("JSON manifest missing 'FileManifestList'")?;

    let mut files = Vec::with_capacity(list.len());
    for entry in list {
        let entry = entry
            .as_object()
            .ok_or("JSON manifest file entry is not an object")?;
        let filename = entry
            .get("Filename")
            .and_then(Value::as_str)
            .ok_or("JSON manifest file entry missing 'Filename'")?
            .to_string();
        let flags = u8::from(flag(entry, "bIsReadOnly"))
            | u8::from(flag(entry, "bIsCompressed")) << 1
            | u8::from(flag(entry, "bIsUnixExecutable")) << 2;

        let mut chunk_parts = Vec::new();
        let mut file_offset = 0u64;
        // An empty file has no parts at all.
        let parts = entry
            .get("FileChunkParts")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default();
        for part in parts {
            let part = part
                .as_object()
                .ok_or("JSON manifest chunk part is not an object")?;
            let field = |key: &str| -> Result<&Value, String> {
                part.get(key)
                    .ok_or_else(|| format!("JSON manifest chunk part missing '{key}'"))
            };
            let guid = guid_from_hex(as_str(field("Guid")?, "Guid")?)?;
            let offset = to_u32(blob_to_num(as_str(field("Offset")?, "Offset")?)?, "Offset")?;
            let size = to_u32(blob_to_num(as_str(field("Size")?, "Size")?)?, "Size")?;
            chunk_parts.push(ChunkPart {
                guid,
                offset,
                size,
                file_offset,
            });
            file_offset += u64::from(size);
        }

        files.push(FileEntry {
            filename,
            flags,
            chunk_parts,
        });
    }
    Ok(files)
}

fn object<'a>(root: &'a Map<String, Value>, key: &str) -> Result<&'a Map<String, Value>, String> {
    root.get(key)
        .and_then(Value::as_object)
        .ok_or_else(|| format!("JSON manifest missing '{key}'"))
}

/// Re-keys a guid-keyed map by parsed guid, so lookups don't depend on the
/// hex string's letter case matching between lists.
fn guid_keyed(map: &Map<String, Value>) -> Result<HashMap<[u32; 4], &Value>, String> {
    map.iter()
        .map(|(k, v)| Ok((guid_from_hex(k)?, v)))
        .collect()
}

fn as_str<'a>(v: &'a Value, what: &str) -> Result<&'a str, String> {
    v.as_str()
        .ok_or_else(|| format!("JSON manifest field '{what}' is not a string"))
}

fn flag(entry: &Map<String, Value>, key: &str) -> bool {
    match entry.get(key) {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => s.eq_ignore_ascii_case("true") || s == "1",
        _ => false,
    }
}

fn to_u32(n: u64, what: &str) -> Result<u32, String> {
    u32::try_from(n).map_err(|_| format!("JSON manifest {what} {n} out of range"))
}

/// Decimal digit triplets, one per byte, least significant first.
fn blob_to_num(blob: &str) -> Result<u64, String> {
    let bytes = blob.as_bytes();
    if bytes.is_empty() || !bytes.len().is_multiple_of(3) || bytes.len() > 24 {
        return Err(format!("JSON manifest blob {blob:?} has a bad length"));
    }
    let mut num = 0u64;
    for (i, triplet) in bytes.chunks(3).enumerate() {
        let byte = std::str::from_utf8(triplet)
            .ok()
            .filter(|t| t.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|t| t.parse::<u8>().ok())
            .ok_or_else(|| format!("JSON manifest blob {blob:?} is not byte triplets"))?;
        num |= u64::from(byte) << (8 * i);
    }
    Ok(num)
}

fn guid_from_hex(hex: &str) -> Result<[u32; 4], String> {
    if hex.len() != 32 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!(
            "JSON manifest guid {hex:?} is not 32 hex characters"
        ));
    }
    let mut guid = [0u32; 4];
    for (i, slot) in guid.iter_mut().enumerate() {
        *slot = u32::from_str_radix(&hex[i * 8..i * 8 + 8], 16)
            .map_err(|_| format!("JSON manifest guid {hex:?} is not hex"))?;
    }
    Ok(guid)
}

fn sha1_from_hex(hex: &str) -> Result<[u8; 20], String> {
    if hex.len() != 40 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!(
            "JSON manifest SHA1 {hex:?} is not 40 hex characters"
        ));
    }
    let mut out = [0u8; 20];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16)
            .map_err(|_| format!("JSON manifest SHA1 {hex:?} is not hex"))?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GUID_A: &str = "BB4C792E49FBB43ADF34DF9022241244";
    const GUID_B: &str = "0123456789abcdef0123456789ABCDEF";

    fn sample() -> String {
        // Hand-built in the shape legendary reads; values chosen so every
        // conversion is checkable by eye.
        format!(
            r#"{{
                "ManifestFileVersion": "013000000000",
                "bIsFileData": false,
                "AppID": "000000000000",
                "AppNameString": "Curry",
                "BuildVersionString": "1.0.2",
                "LaunchExeString": "AbzuGame/Binaries/Win64/AbzuGame.exe",
                "LaunchCommand": "",
                "FileManifestList": [
                    {{
                        "Filename": "AbzuGame/Binaries/Win64/AbzuGame.exe",
                        "FileHash": "000000000000000000000000000000000000000000000000000000000000",
                        "bIsUnixExecutable": true,
                        "FileChunkParts": [
                            {{ "Guid": "{GUID_A}", "Offset": "000000000000", "Size": "000016000000" }},
                            {{ "Guid": "{GUID_B}", "Offset": "016000000000", "Size": "255001000000" }}
                        ]
                    }},
                    {{ "Filename": "empty.txt", "FileHash": "000", "bIsReadOnly": true }}
                ],
                "ChunkHashList": {{
                    "{GUID_A}": "010247138126006143083184",
                    "{GUID_B}": "001000000000000000000000"
                }},
                "ChunkShaList": {{
                    "{GUID_A}": "00112233445566778899aabbccddeeff00112233",
                    "{guid_b_lower}": "ffeeddccbbaa99887766554433221100ffeeddcc"
                }},
                "DataGroupList": {{
                    "{GUID_A}": "037",
                    "{GUID_B}": "005"
                }},
                "ChunkFilesizeList": {{
                    "{GUID_A}": "000016000000",
                    "{GUID_B}": "000016000000"
                }}
            }}"#,
            guid_b_lower = GUID_B.to_lowercase()
        )
    }

    #[test]
    fn detects_json_by_first_byte() {
        assert!(looks_like_json(
            b"{\"ManifestFileVersion\":\"013000000000\"}"
        ));
        assert!(looks_like_json(b"\xEF\xBB\xBF \n{}"));
        assert!(!looks_like_json(&0x44BEC00Cu32.to_le_bytes()));
        assert!(!looks_like_json(b""));
    }

    #[test]
    fn the_error_the_user_saw_is_a_json_manifest() {
        // "not an EGS manifest (magic 0x614d227b)": those four bytes,
        // little-endian, are `{"Ma`, the start of `{"ManifestFileVersion"`.
        assert_eq!(&0x614d227bu32.to_le_bytes(), b"{\"Ma");
        assert!(looks_like_json(b"{\"Ma"));
    }

    #[test]
    fn blobs_are_little_endian_byte_triplets() {
        assert_eq!(blob_to_num("013000000000").unwrap(), 13);
        assert_eq!(blob_to_num("000016000000").unwrap(), 0x1000);
        assert_eq!(blob_to_num("255001000000").unwrap(), 0x1FF);
        assert_eq!(
            blob_to_num("010247138126006143083184").unwrap(),
            0xb853_8f06_7e8a_f70a
        );
        assert!(
            blob_to_num("010247138126006143083184001").is_err(),
            "9 bytes can't fit a u64"
        );
        assert!(blob_to_num("256").is_err());
        assert!(blob_to_num("12").is_err());
        assert!(blob_to_num("1a3").is_err());
    }

    #[test]
    fn guids_are_four_big_endian_words() {
        assert_eq!(
            guid_from_hex(GUID_A).unwrap(),
            [3142351150, 1241232442, 3744784272, 572789316]
        );
        assert!(guid_from_hex("xyz").is_err());
    }

    #[test]
    fn parses_a_whole_manifest() {
        let m = parse_json_manifest(sample().as_bytes()).unwrap();
        assert_eq!(m.feature_level, 13);
        assert_eq!(m.build_version, "1.0.2");
        assert_eq!(m.launch_exe, "AbzuGame/Binaries/Win64/AbzuGame.exe");

        assert_eq!(m.files.len(), 2);
        let exe = &m.files[0];
        assert!(exe.executable());
        assert_eq!(exe.size(), 0x1000 + 0x1FF);
        assert_eq!(exe.chunk_parts[1].offset, 0x10);
        assert_eq!(exe.chunk_parts[1].file_offset, 0x1000);
        let empty = &m.files[1];
        assert_eq!(empty.flags, 0x01);
        assert_eq!(empty.size(), 0);

        assert_eq!(m.chunks.len(), 2);
        let a = m.chunk_by_guid(&guid_from_hex(GUID_A).unwrap()).unwrap();
        assert_eq!(a.group_num, 37);
        assert_eq!(a.hash, 0xb853_8f06_7e8a_f70a);
        // Same chunk as the binary-format test: same CDN path comes out.
        assert_eq!(
            super::super::chunk_path(m.feature_level, a),
            "ChunksV3/37/B8538F067E8AF70A_BB4C792E49FBB43ADF34DF9022241244.chunk"
        );
        assert_eq!(a.sha1[0], 0x00);
        assert_eq!(a.sha1[19], 0x33);
        assert!(a.secret_guid.is_none());
        // The SHA list spelled guid B in lower case; still matched.
        let b = m.chunk_by_guid(&guid_from_hex(GUID_B).unwrap()).unwrap();
        assert_eq!(b.sha1[0], 0xff);
        assert_eq!(b.group_num, 5);
    }

    #[test]
    fn goes_through_parse_manifest() {
        let m = super::super::parse_manifest(sample().as_bytes()).unwrap();
        assert_eq!(m.files.len(), 2);
    }

    #[test]
    fn rejects_a_chunk_without_sha1() {
        let json = sample().replace(
            &format!(
                ",\n                    \"{}\": \"ffeeddccbbaa99887766554433221100ffeeddcc\"",
                GUID_B.to_lowercase()
            ),
            "",
        );
        assert_ne!(json, sample(), "test setup must remove guid B's SHA1");
        let err = parse_json_manifest(json.as_bytes()).err().unwrap();
        assert!(err.contains("has no SHA1"), "{err}");
    }
}
