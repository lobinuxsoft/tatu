//! The binary Epic manifest format: a byte reader and the parser that turns
//! a manifest into its chunk and file lists. Kept free of the app's other
//! modules (only `std` and `flate2`) so the fuzz target in `fuzz/` can build
//! it on its own (#381).

use std::io::Read;

use flate2::read::ZlibDecoder;
use sha1::{Digest, Sha1};

pub(super) const MANIFEST_MAGIC: u32 = 0x44BEC00C;
/// Manifest feature-level threshold where chunk entries grow the extra
/// `secret_guid`/`window_size_compressed`/`encryption_tag` fields, and chunk
/// paths switch from the plain hex scheme to the base64+secret-guid one —
/// confirmed against `legendary`'s `ChunkDataList.read`/`ChunkInfo.path`
/// (`manifest_version >= 22` is the exact condition both use).
pub(super) const SECRET_GUID_FEATURE_LEVEL: i32 = 22;
/// Most memory to reserve up front from a size the server declares. The
/// buffer still grows past this if the data really is bigger; this only
/// stops a wrong header from reserving gigabytes before reading a byte.
pub(super) const MAX_RESERVE: usize = 64 << 20;

// ---------------------------------------------------------------------
// Byte reader — UE4's own binary serialization primitives. Deliberately
// separate from `epic_manifest_parser_rs`'s `ByteReader`: this one never
// panics (`dbg!`/`.unwrap()` in that crate would crash the whole app on a
// single malformed chunk) and returns `Result` throughout.
// ---------------------------------------------------------------------

pub(super) struct ByteReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> ByteReader<'a> {
    pub(super) fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    pub(super) fn tell(&self) -> usize {
        self.pos
    }

    pub(super) fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    pub(super) fn bytes(&mut self, n: usize) -> Result<&'a [u8], String> {
        if self.pos + n > self.data.len() {
            return Err(format!(
                "manifest read overflow: wanted {n} bytes at {}, only {} left",
                self.pos,
                self.remaining()
            ));
        }
        let slice = self
            .data
            .get(self.pos..self.pos.saturating_add(n))
            .ok_or_else(|| format!("manifest read overflow: wanted {n} bytes at {}", self.pos))?;
        self.pos += n;
        Ok(slice)
    }

    /// Exactly `N` bytes as an array, for the fixed-size reads below.
    pub(super) fn array<const N: usize>(&mut self) -> Result<[u8; N], String> {
        self.bytes(N)?
            .try_into()
            .map_err(|_| format!("manifest read overflow: wanted {N} bytes"))
    }

    pub(super) fn u8(&mut self) -> Result<u8, String> {
        let [b] = self.array::<1>()?;
        Ok(b)
    }

    pub(super) fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.array()?))
    }

    pub(super) fn i32(&mut self) -> Result<i32, String> {
        Ok(i32::from_le_bytes(self.array()?))
    }

    pub(super) fn u64(&mut self) -> Result<u64, String> {
        Ok(u64::from_le_bytes(self.array()?))
    }

    pub(super) fn i64(&mut self) -> Result<i64, String> {
        Ok(i64::from_le_bytes(self.array()?))
    }

    /// Room to reserve for `count` items read from here, each taking at
    /// least `min_item_bytes`. A broken manifest can declare billions of
    /// items; reserving that up front aborted the whole app (#381) before
    /// the first short read could return an error.
    pub(super) fn capacity_for(&self, count: usize, min_item_bytes: usize) -> usize {
        count.min(self.remaining() / min_item_bytes.max(1))
    }

    pub(super) fn guid(&mut self) -> Result<[u32; 4], String> {
        Ok([self.u32()?, self.u32()?, self.u32()?, self.u32()?])
    }

    pub(super) fn sha1(&mut self) -> Result<[u8; 20], String> {
        self.array()
    }

    /// UE4's `FString` wire format: an `i32` length prefix. Positive means
    /// UTF-8, `length` bytes including a trailing NUL. Negative means
    /// UTF-16LE, `-length` code units (`-length * 2` bytes), also
    /// NUL-terminated. Zero means an empty string with no body at all.
    pub(super) fn fstring(&mut self) -> Result<String, String> {
        let length = self.i32()?;
        if length == 0 {
            return Ok(String::new());
        }
        if length > 0 {
            let raw = self.bytes(length as usize)?;
            let without_nul = raw.strip_suffix(&[0]).unwrap_or(raw);
            String::from_utf8(without_nul.to_vec())
                .map_err(|e| format!("manifest FString is not valid UTF-8: {e}"))
        } else {
            let units = length.unsigned_abs() as usize;
            let raw = self.bytes(units * 2)?;
            // `chunks_exact` over `as_chunks`: the latter is still nightly-only
            // (`slice_as_chunks`) on the stable toolchains this project builds
            // with — a newer clippy than this repo's pinned toolchain suggests
            // it anyway, so this is allowed rather than adopted. `unknown_lints`
            // is allowed alongside it: an older clippy (that predates this lint
            // existing at all) would otherwise error on the `allow` itself
            // under this project's `-D warnings` — confirmed live, CI's clippy
            // and this machine's local one disagreed on whether the lint name
            // is even valid.
            #[allow(unknown_lints)]
            #[allow(clippy::chunks_exact_to_as_chunks)]
            let code_units: Vec<u16> = raw
                .chunks_exact(2)
                .filter_map(|c| <[u8; 2]>::try_from(c).ok())
                .map(u16::from_le_bytes)
                .collect();
            let without_nul = code_units.strip_suffix(&[0]).unwrap_or(&code_units);
            Ok(String::from_utf16_lossy(without_nul))
        }
    }

    pub(super) fn fstring_array(&mut self) -> Result<Vec<String>, String> {
        let count = self.u32()?;
        (0..count).map(|_| self.fstring()).collect()
    }
}

// ---------------------------------------------------------------------
// Manifest model
// ---------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct ChunkInfo {
    pub guid: [u32; 4],
    pub hash: u64,
    pub sha1: [u8; 20],
    pub group_num: u8,
    /// Only set for feature level >= 22 — see `SECRET_GUID_FEATURE_LEVEL`.
    /// `None`/all-zero means the older, plain hex chunk path applies.
    pub secret_guid: Option<[u32; 4]>,
}

#[derive(Debug, Clone)]
pub struct ChunkPart {
    pub guid: [u32; 4],
    /// Byte offset *within that chunk's decompressed payload* this part starts at.
    pub offset: u32,
    pub size: u32,
    /// Byte offset in the reassembled output file this part lands at. Not
    /// read anywhere yet — `download_game` writes parts sequentially in
    /// manifest order instead of seeking (same "concatenating in order IS
    /// reassembly" reasoning `gog_download` uses), which happens to make
    /// this redundant for now. Kept on the model because it's real,
    /// verified wire data, not derived — a future out-of-order/resumable
    /// downloader would need it.
    #[allow(dead_code)]
    pub file_offset: u64,
}

#[derive(Debug, Clone)]
pub struct FileEntry {
    pub filename: String,
    pub flags: u8,
    pub chunk_parts: Vec<ChunkPart>,
}

impl FileEntry {
    pub fn executable(&self) -> bool {
        self.flags & 0x04 != 0
    }

    pub fn size(&self) -> u64 {
        self.chunk_parts.iter().map(|p| p.size as u64).sum()
    }
}

pub struct Manifest {
    pub feature_level: i32,
    /// The manifest's own internal codename (e.g. "Garlic"), not the
    /// display title — callers already have the real title from
    /// `EgsOwnedGame`, so nothing reads this back off the parsed manifest.
    /// Kept on the model since it's real parsed data, not derived.
    #[allow(dead_code)]
    pub app_name: String,
    pub build_version: String,
    pub launch_exe: String,
    pub chunks: Vec<ChunkInfo>,
    pub files: Vec<FileEntry>,
}

impl Manifest {
    #[cfg(test)]
    pub(super) fn chunk_by_guid(&self, guid: &[u32; 4]) -> Option<&ChunkInfo> {
        self.chunks.iter().find(|c| &c.guid == guid)
    }
}

/// Parses a binary manifest as downloaded from the CDN (still
/// header-wrapped, possibly zlib-compressed) into a `Manifest`. Verifies
/// the decompressed body's SHA1 against the header's own hash before
/// trusting any of it — the same integrity check `legendary` and the
/// official launcher both do.
pub fn parse_binary_manifest(raw: &[u8]) -> Result<Manifest, String> {
    let mut header_reader = ByteReader::new(raw);
    let magic = header_reader.u32()?;
    if magic != MANIFEST_MAGIC {
        return Err(format!("not an EGS manifest (magic {magic:#x})"));
    }
    let header_size = header_reader.u32()?;
    let data_size_uncompressed = header_reader.u32()?;
    let _data_size_compressed = header_reader.u32()?;
    let header_sha1 = header_reader.sha1()?;
    let stored_as = header_reader.u8()?;
    let feature_level = header_reader.i32()?;
    if header_reader.tell() != header_size as usize {
        return Err(format!(
            "manifest header size mismatch: declared {header_size}, actually read {}",
            header_reader.tell()
        ));
    }

    let body_raw = raw.get(header_size as usize..).unwrap_or_default();
    let body = if stored_as & 0x01 != 0 {
        let mut decoder = ZlibDecoder::new(body_raw);
        let mut buf = Vec::with_capacity((data_size_uncompressed as usize).min(MAX_RESERVE));
        decoder
            .read_to_end(&mut buf)
            .map_err(|e| format!("manifest zlib decompress failed: {e}"))?;
        buf
    } else {
        body_raw.to_vec()
    };
    if body.len() as u32 != data_size_uncompressed {
        return Err(format!(
            "manifest body size mismatch: expected {data_size_uncompressed}, got {}",
            body.len()
        ));
    }
    let mut hasher = Sha1::new();
    hasher.update(&body);
    let actual_sha1: [u8; 20] = hasher.finalize().into();
    if actual_sha1 != header_sha1 {
        return Err("manifest body failed SHA1 verification".to_string());
    }

    parse_manifest_body(&body, feature_level)
}

/// The decompressed, already verified body of a binary manifest: its
/// metadata, chunk list and file list. Public on its own so the fuzz
/// target can reach it without forging a SHA1 first.
pub fn parse_manifest_body(body: &[u8], feature_level: i32) -> Result<Manifest, String> {
    let mut r = ByteReader::new(body);
    let meta = parse_meta(&mut r)?;
    let chunks = parse_chunk_list(&mut r, feature_level)?;
    let files = parse_file_list(&mut r)?;
    // Custom fields section follows but nothing here needs it — not parsed.

    Ok(Manifest {
        feature_level,
        app_name: meta.app_name,
        build_version: meta.build_version,
        launch_exe: meta.launch_exe,
        chunks,
        files,
    })
}

struct ManifestMeta {
    app_name: String,
    build_version: String,
    launch_exe: String,
}

/// Every field is read in order regardless of whether Tatu needs it —
/// `FString`s aren't fixed-size, so skipping one without decoding it would
/// mean not knowing where it ends.
fn parse_meta(r: &mut ByteReader) -> Result<ManifestMeta, String> {
    let start = r.tell();
    let meta_size = r.u32()?;
    let data_version = r.u8()?;
    let _feature_level = r.i32()?;
    let _is_file_data = r.u8()?;
    let _app_id = r.u32()?;
    let app_name = r.fstring()?;
    let build_version = r.fstring()?;
    let launch_exe = r.fstring()?;
    let _launch_command = r.fstring()?;
    let _prereq_ids = r.fstring_array()?;
    let _prereq_name = r.fstring()?;
    let _prereq_path = r.fstring()?;
    let _prereq_args = r.fstring()?;
    if data_version >= 1 {
        let _build_id = r.fstring()?;
    }
    if data_version >= 2 {
        let _uninstall_action_path = r.fstring()?;
        let _uninstall_action_args = r.fstring()?;
    }
    if r.tell() - start != meta_size as usize {
        return Err(format!(
            "manifest meta size mismatch: declared {meta_size}, actually read {}",
            r.tell() - start
        ));
    }
    Ok(ManifestMeta {
        app_name,
        build_version,
        launch_exe,
    })
}

pub(super) fn parse_chunk_list(
    r: &mut ByteReader,
    feature_level: i32,
) -> Result<Vec<ChunkInfo>, String> {
    let start = r.tell();
    let size = r.u32()?;
    let _version = r.u8()?;
    let count = r.u32()? as usize;

    let mut guids = Vec::with_capacity(r.capacity_for(count, 16));
    for _ in 0..count {
        guids.push(r.guid()?);
    }
    let mut hashes = Vec::with_capacity(r.capacity_for(count, 8));
    for _ in 0..count {
        hashes.push(r.u64()?);
    }
    let mut sha1s = Vec::with_capacity(r.capacity_for(count, 20));
    for _ in 0..count {
        sha1s.push(r.sha1()?);
    }
    let mut group_nums = Vec::with_capacity(r.capacity_for(count, 1));
    for _ in 0..count {
        group_nums.push(r.u8()?);
    }
    for _ in 0..count {
        r.u32()?; // window_size (uncompressed size) — not needed for download
    }
    for _ in 0..count {
        r.i64()?; // file_size (compressed size) — not needed for download
    }

    let mut secret_guids: Vec<Option<[u32; 4]>> = vec![None; count];
    if feature_level >= SECRET_GUID_FEATURE_LEVEL {
        for slot in secret_guids.iter_mut() {
            *slot = Some(r.guid()?);
        }
        for _ in 0..count {
            r.u32()?; // window_size_compressed — not needed for download
        }
        for _ in 0..count {
            r.bytes(16)?; // encryption_tag — encrypted chunks unsupported, see download_chunk
        }
    }

    if r.tell() - start != size as usize {
        return Err(format!(
            "chunk list size mismatch: declared {size}, actually read {}",
            r.tell() - start
        ));
    }

    Ok(guids
        .into_iter()
        .zip(hashes)
        .zip(sha1s)
        .zip(group_nums)
        .zip(secret_guids)
        .map(
            |((((guid, hash), sha1), group_num), secret_guid)| ChunkInfo {
                guid,
                hash,
                sha1,
                group_num,
                secret_guid: secret_guid.filter(|g| *g != [0, 0, 0, 0]),
            },
        )
        .collect())
}

pub(super) fn parse_file_list(r: &mut ByteReader) -> Result<Vec<FileEntry>, String> {
    let start = r.tell();
    let size = r.u32()?;
    let version = r.u8()?;
    let count = r.u32()? as usize;

    let mut filenames = Vec::with_capacity(r.capacity_for(count, 4));
    for _ in 0..count {
        filenames.push(r.fstring()?);
    }
    for _ in 0..count {
        r.fstring()?; // symlink_target — Tatu targets Windows-via-Proton games only, never used
    }
    for _ in 0..count {
        r.sha1()?; // whole-file SHA1 — not verified here, per-chunk SHA1 already covers integrity
    }
    let mut flags = Vec::with_capacity(r.capacity_for(count, 1));
    for _ in 0..count {
        flags.push(r.u8()?);
    }
    for _ in 0..count {
        r.fstring_array()?; // install_tags — not used, Tatu always installs everything
    }

    let mut chunk_parts_per_file = Vec::with_capacity(r.capacity_for(count, 4));
    for _ in 0..count {
        let part_count = r.u32()?;
        let mut parts = Vec::with_capacity(r.capacity_for(part_count as usize, 28));
        let mut file_offset = 0u64;
        for _ in 0..part_count {
            let part_start = r.tell();
            let struct_size = r.u32()?;
            let guid = r.guid()?;
            let offset = r.u32()?;
            let part_size = r.u32()?;
            if r.tell() - part_start != struct_size as usize {
                return Err(format!(
                    "chunk part size mismatch: declared {struct_size}, actually read {}",
                    r.tell() - part_start
                ));
            }
            parts.push(ChunkPart {
                guid,
                offset,
                size: part_size,
                file_offset,
            });
            file_offset += part_size as u64;
        }
        chunk_parts_per_file.push(parts);
    }

    if version >= 1 {
        for _ in 0..count {
            let has_md5 = r.u32()?;
            if has_md5 != 0 {
                r.bytes(16)?;
            }
        }
        for _ in 0..count {
            r.fstring()?; // mime_type — not needed for download
        }
    }
    if version >= 2 {
        for _ in 0..count {
            r.bytes(32)?; // sha256 — not verified, per-chunk SHA1 already covers integrity
        }
    }

    if r.tell() - start != size as usize {
        return Err(format!(
            "file list size mismatch: declared {size}, actually read {}",
            r.tell() - start
        ));
    }

    Ok(filenames
        .into_iter()
        .zip(flags)
        .zip(chunk_parts_per_file)
        .map(|((filename, flags), chunk_parts)| FileEntry {
            filename,
            flags,
            chunk_parts,
        })
        .collect())
}
