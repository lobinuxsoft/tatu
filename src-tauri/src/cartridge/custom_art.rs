// Own art for a cartridge slot (#373): a picture from the user's own disk,
// for a game SteamGridDB has nothing for (or nothing the user likes). It
// lives in the same `ArtworkSelection` slots an SGDB pick does — a slot
// value is either an `https://` URL or an absolute path to a local image —
// so everything downstream (state.json, "Preparar launcher", the launcher's
// `card.<ext>`) keeps working unchanged.
//
// The picked file is copied into Tatu's own config folder on save, not
// referenced in place: a picture in ~/Downloads that later gets moved or
// cleaned up would otherwise silently drop the game's art the next time the
// cartridge is prepared.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine;

use crate::shortcuts::ArtworkSelection;

/// Same set the launcher looks for (`main.gd::IMAGE_EXTENSIONS`) and Godot's
/// `Image.load()` decodes — anything else would land on the cartridge as a
/// file the launcher never reads.
pub const CUSTOM_ART_EXTENSIONS: [&str; 4] = ["png", "jpg", "jpeg", "webp"];

/// Same headroom `artwork_search::MAX_ART_BYTES` gives a download.
const MAX_CUSTOM_ART_BYTES: u64 = 100 * 1024 * 1024;

/// An SGDB pick is always an http(s) URL; anything else in a slot is a
/// local file the user picked.
pub fn is_local_art(value: &str) -> bool {
    !value.is_empty() && !value.starts_with("https://") && !value.starts_with("http://")
}

/// `<config>/backlog-tracker/custom-art/`, next to `state.json`.
pub fn custom_art_root() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("backlog-tracker")
        .join("custom-art")
}

/// Lower-case extension of a local image, if it is one the launcher reads.
pub fn local_ext(path: &Path) -> Option<String> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    CUSTOM_ART_EXTENSIONS.contains(&ext.as_str()).then_some(ext)
}

fn mime_for(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

/// Reads a local image the user picked, refusing anything that isn't
/// really a PNG/JPG/WEBP (the extension alone is just a name) or is too big
/// to be cover art.
pub fn read_local_image(path: &Path) -> Result<(Vec<u8>, &'static str), String> {
    if local_ext(path).is_none() {
        return Err("La imagen tiene que ser PNG, JPG o WEBP".to_string());
    }
    let meta = fs::metadata(path).map_err(|e| format!("No pude leer la imagen: {e}"))?;
    if !meta.is_file() {
        return Err("No es un archivo".to_string());
    }
    if meta.len() > MAX_CUSTOM_ART_BYTES {
        return Err("La imagen pesa más de 100 MB".to_string());
    }
    let bytes = fs::read(path).map_err(|e| format!("No pude leer la imagen: {e}"))?;
    let mime = mime_for(&bytes).ok_or("El archivo no es una imagen PNG, JPG o WEBP válida")?;
    Ok((bytes, mime))
}

/// A `data:` URL for the picker's own preview — the webview can't load an
/// arbitrary file from disk, and the picture is only shown at 64px anyway.
pub fn preview_data_url(path: &Path) -> Result<String, String> {
    let (bytes, mime) = read_local_image(path)?;
    let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
    Ok(format!("data:{mime};base64,{b64}"))
}

fn slots_mut(selection: &mut ArtworkSelection) -> [(&'static str, &mut String); 5] {
    [
        ("grid_portrait", &mut selection.grid_portrait),
        ("grid_landscape", &mut selection.grid_landscape),
        ("hero", &mut selection.hero),
        ("logo", &mut selection.logo),
        ("icon", &mut selection.icon),
    ]
}

/// Copies every local pick in `selection` that isn't already inside
/// `root/<id>/` into it, rewriting the slot to the copy's path, then removes
/// any earlier copy for this id that no slot points at anymore. An empty
/// selection (the "Limpiar todo" + Guardar case) clears the whole folder.
pub fn store_custom_art(
    root: &Path,
    id: u64,
    selection: &mut ArtworkSelection,
) -> Result<(), String> {
    let dir = root.join(id.to_string());
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);

    for (slot, value) in slots_mut(selection) {
        if !is_local_art(value) {
            continue;
        }
        let src = PathBuf::from(value.as_str());
        if src.parent() == Some(dir.as_path()) && src.is_file() {
            continue;
        }
        let (bytes, _) = read_local_image(&src)?;
        let ext = local_ext(&src).unwrap_or_else(|| "png".to_string());
        fs::create_dir_all(&dir).map_err(|e| format!("No pude guardar la imagen: {e}"))?;
        let dest = dir.join(format!("{slot}-{stamp}.{ext}"));
        fs::write(&dest, bytes).map_err(|e| format!("No pude guardar la imagen: {e}"))?;
        *value = dest.to_string_lossy().into_owned();
    }

    prune_custom_art(&dir, selection);
    Ok(())
}

fn prune_custom_art(dir: &Path, selection: &ArtworkSelection) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let keep = [
        &selection.grid_portrait,
        &selection.grid_landscape,
        &selection.hero,
        &selection.logo,
        &selection.icon,
    ];
    for entry in entries.flatten() {
        let path = entry.path();
        let referenced = keep.iter().any(|v| Path::new(v.as_str()) == path);
        if !referenced {
            let _ = fs::remove_file(&path);
        }
    }
    // Only succeeds when nothing is left — a cleared selection.
    let _ = fs::remove_dir(dir);
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0];

    #[test]
    fn urls_are_not_local() {
        assert!(!is_local_art(""));
        assert!(!is_local_art("https://cdn2.steamgriddb.com/grid/x.png"));
        assert!(!is_local_art("http://example.com/x.png"));
        assert!(is_local_art("/home/me/Pictures/cover.png"));
        assert!(is_local_art(r"C:\Users\me\Pictures\cover.png"));
    }

    #[test]
    fn rejects_wrong_extension_and_fake_images() {
        let tmp = tempfile::tempdir().unwrap();
        let txt = tmp.path().join("cover.txt");
        fs::write(&txt, PNG).unwrap();
        assert!(read_local_image(&txt).is_err());

        let fake = tmp.path().join("cover.png");
        fs::write(&fake, b"not an image").unwrap();
        assert!(read_local_image(&fake).is_err());

        let real = tmp.path().join("COVER.PNG");
        fs::write(&real, PNG).unwrap();
        let (_, mime) = read_local_image(&real).unwrap();
        assert_eq!(mime, "image/png");
        assert!(
            preview_data_url(&real)
                .unwrap()
                .starts_with("data:image/png;base64,")
        );
    }

    #[test]
    fn stores_copy_and_prunes_old_ones() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("custom-art");
        let picked = tmp.path().join("Cover.PNG");
        fs::write(&picked, PNG).unwrap();

        let mut sel = ArtworkSelection {
            grid_portrait: picked.to_string_lossy().into_owned(),
            hero: "https://cdn2.steamgriddb.com/hero/x.png".to_string(),
            ..Default::default()
        };
        store_custom_art(&root, 42, &mut sel).unwrap();

        let stored = PathBuf::from(&sel.grid_portrait);
        assert_eq!(stored.parent(), Some(root.join("42").as_path()));
        assert_eq!(stored.extension().unwrap(), "png");
        assert_eq!(fs::read(&stored).unwrap(), PNG);
        assert_eq!(sel.hero, "https://cdn2.steamgriddb.com/hero/x.png");

        // Saving again with the stored path keeps the same copy.
        let before = sel.grid_portrait.clone();
        store_custom_art(&root, 42, &mut sel).unwrap();
        assert_eq!(sel.grid_portrait, before);
        assert!(stored.is_file());

        // Clearing the slot removes the copy and the now-empty folder.
        sel.grid_portrait.clear();
        store_custom_art(&root, 42, &mut sel).unwrap();
        assert!(!stored.exists());
        assert!(!root.join("42").exists());
    }

    #[test]
    fn missing_file_is_an_error() {
        let tmp = tempfile::tempdir().unwrap();
        let mut sel = ArtworkSelection {
            grid_portrait: tmp.path().join("gone.png").to_string_lossy().into_owned(),
            ..Default::default()
        };
        assert!(store_custom_art(tmp.path(), 1, &mut sel).is_err());
    }
}
