//! Self-update for Tatu, straight from its own GitHub Releases.
//!
//! The release pipeline (`.github/workflows/release.yml`) already publishes
//! everything an updater needs: one asset per way of installing Tatu plus a
//! `checksums-sha256.txt` covering all of them. This crate only reads that:
//!
//! 1. [`fetch_latest`] asks GitHub for the latest non-draft, non-prerelease
//!    release and [`Version`] decides whether it is newer than this build.
//! 2. [`InstallKind::detect`] works out how *this* copy was installed (an
//!    AppImage, the bare Linux binary from the tarball, the Windows zip) and
//!    therefore which asset replaces it and where.
//! 3. [`download_verified`] streams that asset next to its final location and
//!    refuses it unless its SHA-256 matches the release's checksum file *and*
//!    its minisign signature verifies against the public key compiled into
//!    this build (`minisign.pub`). The checksum file is published by the same
//!    pipeline as the binary, so it only catches corruption; the signature is
//!    what proves the release was made by whoever holds the signing key.
//! 4. [`apply`] swaps it in place; [`relaunch`] starts the new copy.
//!
//! [`desktop`] keeps the AppImage's menu entry paired with its window and
//! its icon installed, so a copy the updater started shows the same icon as
//! one opened from the menu.
//!
//! Nothing here runs without the user pressing "Actualizar" — the tracker
//! only calls [`fetch_latest`] on its own.

mod checksums;
pub mod desktop;
mod install;
mod release;
mod signing;
mod version;

pub use checksums::{parse_checksums, sha256_hex};
pub use install::{
    ArchiveFormat, InstallKind, apply, cleanup_leftovers, download_verified, relaunch,
};
pub use release::{Asset, CHECKSUMS_ASSET, REPO, Release, fetch_latest, parse_release};
pub use signing::{public_key, trusted_comment};
pub use version::Version;

/// Everything that can go wrong updating. Messages are user-facing (Spanish,
/// like the rest of Tatu's UI) — the tracker shows them verbatim.
#[derive(Debug, thiserror::Error)]
pub enum UpdateError {
    #[error("No pude consultar GitHub: {0}")]
    Network(String),
    /// Cancelled, or a server gone silent: the notices the whole app shares.
    #[error(transparent)]
    Net(tatu_net::NetError),
    #[error("GitHub devolvió una release que no entiendo: {0}")]
    BadRelease(String),
    #[error("La release {tag} no trae el archivo {asset}")]
    MissingAsset { tag: String, asset: String },
    #[error(
        "La release {0} no trae una suma SHA-256 para lo que hay que bajar, así que no la instalo"
    )]
    MissingChecksum(String),
    #[error("No instalo esta versión sin firma: {0}")]
    Unsigned(String),
    #[error("La firma de la versión nueva no es válida ({0}); la borré y no instalé nada")]
    BadSignature(String),
    #[error(
        "El archivo bajado no coincide con su suma SHA-256 (esperaba {expected}, salió {actual}); lo borré y no instalé nada"
    )]
    ChecksumMismatch { expected: String, actual: String },
    #[error("No puedo escribir en {0}. Bajá la versión nueva a mano desde la página de la release")]
    NotWritable(String),
    #[error("Esta copia de Tatu no se puede actualizar sola: {0}")]
    Unsupported(String),
    #[error("{0}")]
    Io(String),
}

impl From<tatu_net::NetError> for UpdateError {
    fn from(e: tatu_net::NetError) -> Self {
        match e {
            tatu_net::NetError::Cancelled | tatu_net::NetError::Silent => Self::Net(e),
            other => Self::Network(other.to_string()),
        }
    }
}

pub type Result<T> = std::result::Result<T, UpdateError>;
