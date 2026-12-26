//! Epic Games Store manifest + chunked download protocol (#344). Reverse-
//! engineered, no official documentation — every byte offset below was
//! verified against a real manifest and a real chunk downloaded from a
//! real owned game (Enter the Gungeon, catalogItemId
//! `25b771db01554b1bb40c5617b663d17e`) before being written, same
//! live-probe-first discipline `gog_download` used for GOG's protocol.
//! Cross-checked against `legendary`'s actual binary reader
//! (`legendary/models/manifest.py`) for anything the live probe alone
//! couldn't confirm (chunk path formula, chunk-dir version thresholds).
//!
//! A published crate (`epic_manifest_parser_rs` on crates.io) parses this
//! same format, but it's missing the `secret_guid`/`window_size_compressed`/
//! `encryption_tag` fields manifests version 22+ add to each chunk entry —
//! without those a chunk path can't be built for any game on the newer
//! format at all. Studied its source for the byte layout (which matched
//! `legendary` exactly for everything it does cover) rather than adopting
//! it outright, per the project's "study source, don't adopt blindly when
//! it only covers part of the case" rule.
//!
//! Scope here stops at fetch manifest → download chunks → reassemble files
//! into `dest_root`. Wired into a Tauri command by `commands::egs_cmd`
//! (#345).

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use flate2::read::ZlibDecoder;
use sha1::{Digest, Sha1};
use tatu_net::{Cancel, NetError, explain, ipv4_agent as agent};

use crate::egs_account::USER_AGENT;

mod json_manifest;
mod manifest;

pub use manifest::{ChunkInfo, ChunkPart, FileEntry, Manifest};

/// Parses a manifest as downloaded from the CDN. Most are the binary format
/// (see `manifest`); some games are still served the older JSON manifest
/// instead (seen live on ABZU: "not an EGS manifest (magic 0x614d227b)",
/// which is `{"Ma`), which `json_manifest` turns into the same model.
pub fn parse_manifest(raw: &[u8]) -> Result<Manifest, String> {
    if json_manifest::looks_like_json(raw) {
        return json_manifest::parse_json_manifest(raw);
    }
    manifest::parse_binary_manifest(raw)
}
use manifest::{ByteReader, MAX_RESERVE, SECRET_GUID_FEATURE_LEVEL};

const LAUNCHER_HOST: &str = "launcher-public-service-prod06.ol.epicgames.com";

const CHUNK_MAGIC: u32 = 0xB1FE3AA2;

// ---------------------------------------------------------------------
// Fetching — manifest metadata, manifest bytes, chunk bytes
// ---------------------------------------------------------------------

pub struct ManifestMirror {
    /// Full manifest URL including its auth query string.
    pub manifest_url: String,
    /// Everything up to (not including) the manifest filename — chunk
    /// paths are resolved relative to this, same mirror, same auth query
    /// string reused verbatim (confirmed live: a different mirror's token
    /// 403s, the manifest's own mirror's token works unmodified for
    /// sibling chunk paths under it).
    pub base_url: String,
    pub query_string: String,
}

/// Resolves the CDN mirror list for `namespace`/`catalog_item_id`/`app_name`
/// — the same endpoint `legendary`'s `get_game_manifest` calls.
pub fn fetch_manifest_mirrors(
    access_token: &str,
    namespace: &str,
    catalog_item_id: &str,
    app_name: &str,
) -> Result<Vec<ManifestMirror>, String> {
    let url = format!(
        "https://{LAUNCHER_HOST}/launcher/api/public/assets/v2/platform/Windows/namespace/{}/catalogItem/{}/app/{}/label/Live",
        urlencoding::encode(namespace),
        urlencoding::encode(catalog_item_id),
        urlencoding::encode(app_name),
    );
    let mut response = agent()
        .get(&url)
        .header("User-Agent", USER_AGENT)
        .header("Authorization", &format!("Bearer {access_token}"))
        .call()
        .map_err(|e| explain("EGS manifest-list request failed", e))?;
    let body: serde_json::Value = response
        .body_mut()
        .read_json()
        .map_err(|e| explain("EGS manifest-list response parse failed", e))?;

    let elements = body
        .get("elements")
        .and_then(|v| v.as_array())
        .ok_or("EGS manifest-list response missing 'elements'")?;
    let element = elements.first().ok_or(
        "EGS manifest-list response has no elements — game may not be available on Windows",
    )?;
    let manifests = element
        .get("manifests")
        .and_then(|v| v.as_array())
        .ok_or("EGS manifest-list element missing 'manifests'")?;

    let mirrors = manifests
        .iter()
        .filter_map(|m| {
            let uri = m.get("uri")?.as_str()?;
            let base_url = uri.rsplit_once('/')?.0.to_string();
            let query_string = m
                .get("queryParams")
                .and_then(|v| v.as_array())
                .map(|params| {
                    params
                        .iter()
                        .filter_map(|p| {
                            let name = p.get("name")?.as_str()?;
                            let value = p.get("value")?.as_str()?;
                            Some(format!("{name}={value}"))
                        })
                        .collect::<Vec<_>>()
                        .join("&")
                })
                .unwrap_or_default();
            let manifest_url = if query_string.is_empty() {
                uri.to_string()
            } else {
                format!("{uri}?{query_string}")
            };
            Some(ManifestMirror {
                manifest_url,
                base_url,
                query_string,
            })
        })
        .collect::<Vec<_>>();

    if mirrors.is_empty() {
        return Err("EGS manifest-list returned no usable mirrors".to_string());
    }
    Ok(mirrors)
}

/// Downloads and parses the manifest, trying every mirror in order until
/// one succeeds — same fallback-through-mirrors approach `gog_download`
/// uses for its own CDN endpoint list.
pub fn fetch_manifest(mirrors: &[ManifestMirror]) -> Result<Manifest, String> {
    let mut last_err = NetError::Failed("no mirrors available".to_string());
    for mirror in mirrors {
        let raw = match agent()
            .get(&mirror.manifest_url)
            .header("User-Agent", USER_AGENT)
            .call()
        {
            Ok(mut response) => match response.body_mut().read_to_vec() {
                Ok(bytes) => bytes,
                Err(e) => {
                    last_err = NetError::from(e).context("manifest read failed");
                    continue;
                }
            },
            Err(e) => {
                last_err = NetError::from(e).context("manifest request failed");
                continue;
            }
        };
        match parse_manifest(&raw) {
            Ok(manifest) => return Ok(manifest),
            Err(e) => {
                last_err = NetError::Failed(format!("manifest parse failed: {e}"));
                continue;
            }
        }
    }
    Err(explain("all manifest mirrors failed", last_err))
}

/// `chunk_dir` name depends on the manifest's own feature level — confirmed
/// against `legendary`'s `get_chunk_dir`. Getting this wrong silently 404s
/// every chunk (caught live: `17` maps to `ChunksV4`, not `ChunksV3` as a
/// naive `>= 6` check alone would suggest — the thresholds must be checked
/// highest-first).
fn chunk_dir(feature_level: i32) -> &'static str {
    if feature_level >= 22 {
        "ChunksV5"
    } else if feature_level >= 15 {
        "ChunksV4"
    } else if feature_level >= 6 {
        "ChunksV3"
    } else if feature_level >= 3 {
        "ChunksV2"
    } else {
        "Chunks"
    }
}

/// Base64 (URL-safe, no padding) of 4 little-endian `u32`s — the encoding
/// the v22+ chunk path scheme uses for both the hash and the guid/secret
/// components. Confirmed against `legendary`'s `ChunkInfo.path`.
fn b64_u32s(parts: &[u32]) -> String {
    use base64::Engine;
    let mut bytes = Vec::with_capacity(parts.len() * 4);
    for p in parts {
        bytes.extend_from_slice(&p.to_le_bytes());
    }
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

fn chunk_path(feature_level: i32, chunk: &ChunkInfo) -> String {
    let dir = chunk_dir(feature_level);
    if feature_level >= SECRET_GUID_FEATURE_LEVEL {
        let secret_part = match chunk.secret_guid {
            Some(g) => b64_u32s(&g),
            None => "plain".to_string(),
        };
        // hash is a u64 but the v22+ scheme base64-encodes it as if it were
        // two little-endian u32 halves back to back — same byte layout as
        // `struct.pack('<Q', hash)`, so splitting it that way here matches.
        let hash_lo = (chunk.hash & 0xFFFF_FFFF) as u32;
        let hash_hi = (chunk.hash >> 32) as u32;
        let hash_b64 = b64_u32s(&[hash_lo, hash_hi]);
        let guid_b64 = b64_u32s(&chunk.guid);
        format!(
            "{dir}/{secret_part}/{:02}/{hash_b64}_{guid_b64}.chunk",
            chunk.group_num
        )
    } else {
        let guid_hex: String = chunk.guid.iter().map(|g| format!("{g:08X}")).collect();
        format!(
            "{dir}/{:02}/{:016X}_{guid_hex}.chunk",
            chunk.group_num, chunk.hash
        )
    }
}

/// Real chunks are about 1 MB.
const MAX_CHUNK_BYTES: u64 = 10 << 20;

/// Downloads one chunk object, verifies its own header framing, decompresses
/// it if needed, and verifies the result against the chunk list's SHA1 for
/// that guid. Returns the chunk's full decompressed payload — callers slice
/// out whatever `ChunkPart::offset`/`size` range they need from it.
///
/// Tries every mirror in order, falling through on any failure (network,
/// framing, or checksum) rather than giving up on the first one — a single
/// mirror going briefly unreachable mid-download (confirmed live,
/// 2026-09-16: "No route to host" on one chunk request, dozens of prior
/// chunks from the same mirror had just succeeded) shouldn't fail the whole
/// download when two other working mirrors were already resolved and sitting
/// unused. Same fallback-through-endpoints shape `gog_download::download_chunk`
/// already uses for GOG's own CDN mirror list.
///
/// The whole mirror list is retried up to 3 times with a short backoff if
/// every mirror fails on a given pass — confirmed live (2026-09-16): a
/// second real download hit "No route to host" on *all three* mirrors for
/// the same chunk back to back, which a single blip on one mirror doesn't
/// explain. A brief, blanket network hiccup (VPN reroute, local link flap)
/// does, and it clears within a couple seconds — same retry-then-give-up
/// shape `gog_account::get_json_retrying` already uses for exactly this.
///
/// Cancelled, it stops at once: no other mirror, no other attempt.
fn download_chunk(
    mirrors: &[ManifestMirror],
    manifest: &Manifest,
    chunk: &ChunkInfo,
    cancel: &Cancel,
) -> Result<Vec<u8>, NetError> {
    const ATTEMPTS: u32 = 3;
    let path = chunk_path(manifest.feature_level, chunk);
    let mut last_err = NetError::Failed("no CDN mirrors available".to_string());
    for attempt in 1..=ATTEMPTS {
        for mirror in mirrors {
            match download_chunk_from(mirror, chunk, &path, cancel) {
                Ok(payload) => return Ok(payload),
                Err(NetError::Cancelled) => return Err(NetError::Cancelled),
                Err(e) => last_err = e,
            }
        }
        if attempt < ATTEMPTS {
            cancel.sleep(std::time::Duration::from_millis(500 * attempt as u64))?;
        }
    }
    Err(last_err.context(&format!(
        "all CDN mirrors failed for chunk {path} after {ATTEMPTS} attempts"
    )))
}

fn download_chunk_from(
    mirror: &ManifestMirror,
    chunk: &ChunkInfo,
    path: &str,
    cancel: &Cancel,
) -> Result<Vec<u8>, NetError> {
    let mut url = format!("{}/{path}", mirror.base_url);
    if !mirror.query_string.is_empty() {
        url.push('?');
        url.push_str(&mirror.query_string);
    }

    let raw = tatu_net::fetch(cancel, MAX_CHUNK_BYTES, tatu_net::get(agent(), &url))
        .map_err(|e| e.context(&format!("chunk request failed ({path})")))?;
    parse_chunk(&raw, chunk, path).map_err(NetError::Failed)
}

/// The payload inside a chunk object as downloaded.
fn parse_chunk(raw: &[u8], chunk: &ChunkInfo, path: &str) -> Result<Vec<u8>, String> {
    let mut r = ByteReader::new(raw);
    let magic = r.u32()?;
    if magic != CHUNK_MAGIC {
        return Err(format!("chunk {path} has wrong magic {magic:#x}"));
    }
    let version = r.i32()?;
    let header_size = r.u32()?;
    let _data_size_compressed = r.u32()?;
    let _guid = r.guid()?;
    let _rolling_hash = r.u64()?;
    let stored_as = r.u8()?;
    // version >= 2 ("StoresShaAndHashType"): sha1 + hash-type byte follow.
    if version >= 2 {
        r.sha1()?;
        r.u8()?;
    }
    // version >= 3 ("StoresDataSizeUncompressed"): uncompressed size follows.
    let data_size_uncompressed = if version >= 3 { Some(r.u32()?) } else { None };
    if r.tell() != header_size as usize {
        return Err(format!(
            "chunk header size mismatch ({path}): declared {header_size}, actually read {}",
            r.tell()
        ));
    }

    if stored_as & 0x02 != 0 {
        return Err(format!(
            "chunk {path} is encrypted — unsupported (no known key source)"
        ));
    }
    let payload_raw = raw.get(header_size as usize..).unwrap_or_default();
    let payload = if stored_as & 0x01 != 0 {
        let mut decoder = ZlibDecoder::new(payload_raw);
        let mut buf =
            Vec::with_capacity((data_size_uncompressed.unwrap_or(0) as usize).min(MAX_RESERVE));
        decoder
            .read_to_end(&mut buf)
            .map_err(|e| format!("chunk {path} decompress failed: {e}"))?;
        buf
    } else {
        payload_raw.to_vec()
    };

    let mut hasher = Sha1::new();
    hasher.update(&payload);
    let actual_sha1: [u8; 20] = hasher.finalize().into();
    if actual_sha1 != chunk.sha1 {
        return Err(format!("chunk {path} failed SHA1 verification"));
    }

    Ok(payload)
}

// ---------------------------------------------------------------------
// File reassembly
// ---------------------------------------------------------------------

/// Resolves `filename` (as it appears in a manifest, using `\` like every
/// real sample seen so far) against `dest_root`, rejecting anything that
/// would climb out of it — manifest paths come from Epic's CDN, not the
/// user, same zip-slip class of check `gog_download::resolve_install_path`
/// already applies to GOG's own manifest paths.
fn resolve_install_path(dest_root: &Path, filename: &str) -> Result<PathBuf, String> {
    let normalized = filename.replace('\\', "/");
    let mut resolved = dest_root.to_path_buf();
    for component in Path::new(&normalized).components() {
        match component {
            std::path::Component::Normal(part) => resolved.push(part),
            std::path::Component::CurDir => {}
            other => {
                return Err(format!("unsafe path component {other:?} in {filename}"));
            }
        }
    }
    if !resolved.starts_with(dest_root) {
        return Err(format!(
            "manifest entry escapes install directory: {filename}"
        ));
    }
    Ok(resolved)
}

/// Downloads every file in `manifest` into `dest_root`. Each unique chunk
/// is downloaded and decompressed once (many files/parts commonly share a
/// chunk — most manifests reference far fewer chunk *bytes on disk* than
/// chunk *parts*, e.g. shared engine content) and cached only for the
/// duration of this call, not persisted — chunk bytes aren't reusable
/// across a different game's manifest.
///
/// `on_progress` is called before each file. `cancel` stops it at once, in
/// the middle of a chunk too; cut short, the file being written is removed.
pub fn download_game(
    mirrors: &[ManifestMirror],
    manifest: &Manifest,
    dest_root: &Path,
    cancel: &Cancel,
    mut on_progress: impl FnMut(&FileEntry),
) -> Result<(), String> {
    if mirrors.is_empty() {
        return Err("no CDN mirror available for chunk downloads".to_string());
    }

    let mut chunks = ChunkCache::new(mirrors, manifest);
    for file in &manifest.files {
        cancel.check()?;
        on_progress(file);

        let dest_path = resolve_install_path(dest_root, &file.filename)?;
        if let Some(parent) = dest_path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("mkdir {parent:?} failed: {e}"))?;
        }
        if let Err(e) = write_file(&mut chunks, file, &dest_path, cancel) {
            let _ = fs::remove_file(&dest_path);
            return Err(e);
        }
    }

    Ok(())
}

fn write_file(
    chunks: &mut ChunkCache,
    file: &FileEntry,
    dest_path: &Path,
    cancel: &Cancel,
) -> Result<(), String> {
    let mut out =
        fs::File::create(dest_path).map_err(|e| format!("create {dest_path:?} failed: {e}"))?;
    for part in &file.chunk_parts {
        let payload = chunks.get(part.guid, &file.filename, cancel)?;
        let start = part.offset as usize;
        let end = start + part.size as usize;
        let Some(bytes) = payload.get(start..end) else {
            return Err(format!(
                "chunk part for {} reads past its chunk's decompressed size",
                file.filename
            ));
        };
        out.write_all(bytes)
            .map_err(|e| format!("write {dest_path:?} failed: {e}"))?;
        chunks.part_written(part.guid);
    }

    #[cfg(unix)]
    if file.executable() {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = fs::metadata(dest_path) {
            let mut perms = meta.permissions();
            perms.set_mode(perms.mode() | 0o111);
            let _ = fs::set_permissions(dest_path, perms);
        }
    }
    Ok(())
}

/// The downloaded chunks still needed. A chunk stays in memory only until the
/// last file part that reads it has been written. The old "clear after 64
/// chunks, checked per file" cap let one big .pak (thousands of ~1 MB chunks)
/// pile up in RAM until that file ended, and re-downloaded chunks a later
/// file still needed.
struct ChunkCache<'a> {
    mirrors: &'a [ManifestMirror],
    manifest: &'a Manifest,
    index: HashMap<[u32; 4], &'a ChunkInfo>,
    parts_left: HashMap<[u32; 4], usize>,
    payloads: HashMap<[u32; 4], Vec<u8>>,
}

impl<'a> ChunkCache<'a> {
    fn new(mirrors: &'a [ManifestMirror], manifest: &'a Manifest) -> Self {
        let mut parts_left = HashMap::new();
        for part in manifest.files.iter().flat_map(|f| &f.chunk_parts) {
            *parts_left.entry(part.guid).or_insert(0) += 1;
        }
        Self {
            mirrors,
            manifest,
            index: manifest.chunks.iter().map(|c| (c.guid, c)).collect(),
            parts_left,
            payloads: HashMap::new(),
        }
    }

    /// The chunk's payload, downloaded if it isn't here yet.
    fn get(&mut self, guid: [u32; 4], filename: &str, cancel: &Cancel) -> Result<&[u8], String> {
        match self.payloads.entry(guid) {
            Entry::Occupied(payload) => Ok(payload.into_mut()),
            Entry::Vacant(slot) => {
                let info = self
                    .index
                    .get(&guid)
                    .ok_or_else(|| format!("file {filename} references unknown chunk guid"))?;
                let payload = download_chunk(self.mirrors, self.manifest, info, cancel)?;
                Ok(slot.insert(payload))
            }
        }
    }

    fn part_written(&mut self, guid: [u32; 4]) {
        if let Some(left) = self.parts_left.get_mut(&guid) {
            *left = left.saturating_sub(1);
            if *left == 0 {
                self.payloads.remove(&guid);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::manifest::{MANIFEST_MAGIC, parse_chunk_list, parse_file_list};
    use super::*;

    /// #381: a chunk list that declares ~4 billion chunks used to reserve
    /// tens of gigabytes before the first read, which aborts the app. Now
    /// the short read returns an error.
    #[test]
    fn huge_declared_chunk_count_is_an_error_not_an_abort() {
        let mut data = Vec::new();
        data.extend_from_slice(&64u32.to_le_bytes()); // size
        data.push(0); // version
        data.extend_from_slice(&u32::MAX.to_le_bytes()); // count
        data.extend_from_slice(&[0u8; 40]);
        let mut r = ByteReader::new(&data);
        assert!(parse_chunk_list(&mut r, 22).is_err());
    }

    /// #381: the same for a file list with a huge file or part count.
    #[test]
    fn huge_declared_file_count_is_an_error_not_an_abort() {
        let mut data = Vec::new();
        data.extend_from_slice(&64u32.to_le_bytes()); // size
        data.push(0); // version
        data.extend_from_slice(&u32::MAX.to_le_bytes()); // count
        data.extend_from_slice(&[0u8; 40]);
        let mut r = ByteReader::new(&data);
        assert!(parse_file_list(&mut r).is_err());
    }

    /// #381: the most negative length can't be negated; it must come back
    /// as a short read, not an overflow.
    #[test]
    fn fstring_with_most_negative_length_is_an_error() {
        let data = i32::MIN.to_le_bytes();
        let mut r = ByteReader::new(&data);
        assert!(r.fstring().is_err());
    }

    /// #381: truncated or garbage manifests are errors at every length.
    #[test]
    fn truncated_manifest_is_an_error_at_every_length() {
        let mut data = Vec::new();
        data.extend_from_slice(&MANIFEST_MAGIC.to_le_bytes());
        data.extend_from_slice(&41u32.to_le_bytes()); // header size
        data.extend_from_slice(&u32::MAX.to_le_bytes()); // uncompressed size
        data.extend_from_slice(&0u32.to_le_bytes()); // compressed size
        data.extend_from_slice(&[0u8; 20]); // sha1
        data.push(0); // stored as: raw
        data.extend_from_slice(&22i32.to_le_bytes()); // feature level
        data.extend_from_slice(&[0xFFu8; 64]);
        for end in 0..=data.len() {
            assert!(parse_manifest(data.get(..end).unwrap()).is_err());
        }
    }

    #[test]
    fn chunk_dir_thresholds_check_highest_first() {
        // Live bug this test exists to pin: a naive `>= 6` check alone
        // would wrongly return ChunksV3 for a real feature level 17
        // manifest (confirmed live, 2026-09-16) — every level below the
        // next threshold up must fail before falling through.
        assert_eq!(chunk_dir(17), "ChunksV4");
        assert_eq!(chunk_dir(21), "ChunksV4");
        assert_eq!(chunk_dir(22), "ChunksV5");
        assert_eq!(chunk_dir(15), "ChunksV4");
        assert_eq!(chunk_dir(14), "ChunksV3");
        assert_eq!(chunk_dir(6), "ChunksV3");
        assert_eq!(chunk_dir(5), "ChunksV2");
        assert_eq!(chunk_dir(3), "ChunksV2");
        assert_eq!(chunk_dir(2), "Chunks");
    }

    #[test]
    fn chunk_path_pre_v22_matches_a_real_verified_url() {
        // Exact values from a real chunk on a real owned game (Enter the
        // Gungeon) — this path was fetched live and returned HTTP 200 with
        // the correct chunk magic (2026-09-16).
        let chunk = ChunkInfo {
            guid: [3142351150, 1241232442, 3744784272, 572789316],
            hash: 0xb8538f067e8af70a,
            sha1: [0; 20],
            group_num: 37,
            secret_guid: None,
        };
        assert_eq!(
            chunk_path(17, &chunk),
            "ChunksV4/37/B8538F067E8AF70A_BB4C792E49FBB43ADF34DF9022241244.chunk"
        );
    }

    #[test]
    fn fstring_reads_a_short_utf8_string() {
        // "Hi" as UTF-8: length=3 (2 chars + NUL), bytes 'H','i',0.
        let data = [3, 0, 0, 0, b'H', b'i', 0];
        let mut r = ByteReader::new(&data);
        assert_eq!(r.fstring().unwrap(), "Hi");
    }

    #[test]
    fn fstring_reads_an_empty_string() {
        let data = [0, 0, 0, 0];
        let mut r = ByteReader::new(&data);
        assert_eq!(r.fstring().unwrap(), "");
    }

    #[test]
    fn fstring_reads_a_utf16_string() {
        // "Hi" as UTF-16LE: length=-3 (2 units + NUL unit), units H,i,0.
        let data: [u8; 4 + 6] = {
            let mut d = [0u8; 10];
            d[0..4].copy_from_slice(&(-3i32).to_le_bytes());
            d[4..6].copy_from_slice(&0x0048u16.to_le_bytes());
            d[6..8].copy_from_slice(&0x0069u16.to_le_bytes());
            d[8..10].copy_from_slice(&0x0000u16.to_le_bytes());
            d
        };
        let mut r = ByteReader::new(&data);
        assert_eq!(r.fstring().unwrap(), "Hi");
    }

    #[test]
    fn resolve_install_path_joins_a_backslash_path() {
        let root = Path::new("/tmp/tatu-egs/MyGame");
        let resolved = resolve_install_path(root, "Data\\Textures\\a.pak").unwrap();
        assert_eq!(resolved, root.join("Data/Textures/a.pak"));
    }

    #[test]
    fn resolve_install_path_rejects_parent_dir_climb() {
        let root = Path::new("/tmp/tatu-egs/MyGame");
        assert!(resolve_install_path(root, "..\\..\\etc\\passwd").is_err());
    }

    /// Full pipeline against a real owned game (Enter the Gungeon), reusing
    /// Tatu's own stored EGS session from `state.json` — same file
    /// `AppState::path()` resolves. `#[ignore]` because it depends on a
    /// real, connected EGS account and live network access.
    #[test]
    #[ignore]
    fn fetches_and_downloads_a_real_chunk() {
        let home = std::env::var("HOME").expect("HOME not set");
        let state_path = format!("{home}/.config/backlog-tracker/state.json");
        let state_json = std::fs::read_to_string(&state_path)
            .unwrap_or_else(|e| panic!("cannot read {state_path}: {e}"));
        let state: serde_json::Value =
            serde_json::from_str(&state_json).expect("state.json is not valid JSON");
        let access_token = state["egs_tokens"]["access_token"]
            .as_str()
            .expect("no egs_tokens.access_token in state.json — connect an EGS account first")
            .to_string();

        const NAMESPACE: &str = "be13f6c4fb11427fbf3313ce93b97cc0";
        const CATALOG_ITEM_ID: &str = "25b771db01554b1bb40c5617b663d17e";
        const APP_NAME: &str = "Garlic"; // Enter the Gungeon

        let mirrors = fetch_manifest_mirrors(&access_token, NAMESPACE, CATALOG_ITEM_ID, APP_NAME)
            .expect("fetch_manifest_mirrors failed");
        assert!(!mirrors.is_empty());

        let manifest = fetch_manifest(&mirrors).expect("fetch_manifest failed");
        assert!(!manifest.chunks.is_empty());
        assert!(!manifest.files.is_empty());

        let chunk = &manifest.chunks[0];
        let payload = download_chunk(&mirrors, &manifest, chunk, &Cancel::new())
            .expect("download_chunk failed");
        assert!(!payload.is_empty());
    }

    /// Same account/game as `fetches_and_downloads_a_real_chunk`, but
    /// exercises the full `download_game` orchestration into a scratch
    /// temp dir. `#[ignore]`: real account, live network, and downloads
    /// the entire game (~tens of MB for this title).
    #[test]
    #[ignore]
    fn download_game_installs_a_real_title() {
        let home = std::env::var("HOME").expect("HOME not set");
        let state_path = format!("{home}/.config/backlog-tracker/state.json");
        let state_json = std::fs::read_to_string(&state_path)
            .unwrap_or_else(|e| panic!("cannot read {state_path}: {e}"));
        let state: serde_json::Value =
            serde_json::from_str(&state_json).expect("state.json is not valid JSON");
        let access_token = state["egs_tokens"]["access_token"]
            .as_str()
            .expect("no egs_tokens.access_token in state.json")
            .to_string();

        const NAMESPACE: &str = "be13f6c4fb11427fbf3313ce93b97cc0";
        const CATALOG_ITEM_ID: &str = "25b771db01554b1bb40c5617b663d17e";
        const APP_NAME: &str = "Garlic";

        let mirrors = fetch_manifest_mirrors(&access_token, NAMESPACE, CATALOG_ITEM_ID, APP_NAME)
            .expect("fetch_manifest_mirrors failed");
        let manifest = fetch_manifest(&mirrors).expect("fetch_manifest failed");

        let dest_root = std::env::temp_dir().join("tatu-egs-download-test");
        let _ = std::fs::remove_dir_all(&dest_root);

        download_game(&mirrors, &manifest, &dest_root, &Cancel::new(), |file| {
            eprintln!("downloading {}", file.filename);
        })
        .expect("download_game failed");

        let mut files_checked = 0;
        for file in &manifest.files {
            let on_disk = dest_root.join(file.filename.replace('\\', "/"));
            let actual_size = std::fs::metadata(&on_disk)
                .unwrap_or_else(|e| panic!("{on_disk:?} missing after download_game: {e}"))
                .len();
            assert_eq!(actual_size, file.size(), "{on_disk:?} size mismatch");
            files_checked += 1;
        }
        assert!(files_checked > 0, "manifest had no file entries to check");

        std::fs::remove_dir_all(&dest_root).ok();
    }
}
