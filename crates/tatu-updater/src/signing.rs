use minisign_verify::{PublicKey, Signature, StreamVerifier};

use crate::{Result, UpdateError};

/// The release-signing public key, committed next to this crate. Empty until
/// the maintainer generates a keypair (see the crate's README): with no key,
/// Tatu still announces new versions but never installs one by itself.
const EMBEDDED_PUBLIC_KEY: &str = include_str!("../minisign.pub");

/// The key compiled into this build, if there is one. Accepts the whole
/// `minisign.pub` file or just its base64 line.
pub fn public_key() -> Option<PublicKey> {
    parse_public_key(EMBEDDED_PUBLIC_KEY)
}

pub(crate) fn parse_public_key(text: &str) -> Option<PublicKey> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("untrusted comment:"))
        .find_map(|l| PublicKey::from_base64(l).ok())
}

/// What `release.yml` signs as the trusted comment: binds the signature to
/// this release and this file, so a validly signed *older* asset (or another
/// asset of the same release) can't be passed off as the one being installed.
pub fn trusted_comment(tag: &str, asset: &str) -> String {
    format!("tatu {tag} {asset}")
}

/// A decoded `.minisig` whose trusted comment is exactly what this release
/// and asset should carry.
pub(crate) fn decode_signature(text: &str, tag: &str, asset: &str) -> Result<Signature> {
    let sig = Signature::decode(text)
        .map_err(|e| UpdateError::BadSignature(format!("la firma no se puede leer ({e})")))?;
    let expected = trusted_comment(tag, asset);
    if sig.trusted_comment() != expected {
        return Err(UpdateError::BadSignature(format!(
            "la firma es de «{}», no de «{expected}»",
            sig.trusted_comment()
        )));
    }
    Ok(sig)
}

pub(crate) fn verifier<'a>(key: &'a PublicKey, sig: &'a Signature) -> Result<StreamVerifier<'a>> {
    key.verify_stream(sig)
        .map_err(|e| UpdateError::BadSignature(e.to_string()))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A throwaway keypair made only for these tests (`minisign -G -W`); its
    /// secret half was never kept.
    pub const TEST_PUBLIC_KEY: &str = "untrusted comment: minisign public key 90B0859B4942FBDF
RWTf+0JJm4WwkMJpkfjryExE/HXhyQEL4ONyicnB2LrhBMhY/ykFfU+C
";
    pub const TEST_PAYLOAD: &[u8] = b"tatu-update-test-payload\n";
    pub const TEST_SIGNATURE: &str = "untrusted comment: signature from minisign secret key
RUTf+0JJm4WwkOL4yVcp8XtiskNEHfUQEhZOoM5WfcTbknaB4LMuqB9ahkTjZOT5GFPYjxRNdnrmxwxHajNO7mMjB6mD+ZhK4Qw=
trusted comment: tatu v9.9.9 payload.bin
RCQ3AmfhEpQdUycTD8GTW0iIcRYsUNFwHdIfwdBWDZpF4qJC1D+1J0VMPhMJFKErHxvjNl1XE4AIdolBMhrLCA==
";

    fn check(payload: &[u8]) -> Result<()> {
        let key = parse_public_key(TEST_PUBLIC_KEY).unwrap();
        let sig = decode_signature(TEST_SIGNATURE, "v9.9.9", "payload.bin")?;
        let mut v = verifier(&key, &sig)?;
        for chunk in payload.chunks(5) {
            v.update(chunk);
        }
        v.finalize()
            .map_err(|e| UpdateError::BadSignature(e.to_string()))
    }

    #[test]
    fn accepts_a_real_minisign_signature() {
        check(TEST_PAYLOAD).unwrap();
    }

    #[test]
    fn rejects_tampered_bytes() {
        assert!(matches!(
            check(b"tatu-update-test-payload!\n"),
            Err(UpdateError::BadSignature(_))
        ));
    }

    #[test]
    fn rejects_a_signature_for_another_release_or_file() {
        for (tag, asset) in [("v9.9.8", "payload.bin"), ("v9.9.9", "Tatu.AppImage")] {
            assert!(matches!(
                decode_signature(TEST_SIGNATURE, tag, asset),
                Err(UpdateError::BadSignature(_))
            ));
        }
    }

    #[test]
    fn parses_key_file_or_bare_line() {
        assert!(parse_public_key(TEST_PUBLIC_KEY).is_some());
        assert!(
            parse_public_key("RWTf+0JJm4WwkMJpkfjryExE/HXhyQEL4ONyicnB2LrhBMhY/ykFfU+C").is_some()
        );
        assert!(parse_public_key("").is_none());
        assert!(parse_public_key("untrusted comment: nothing here\n").is_none());
    }
}
