use std::fmt;

/// A plain `MAJOR.MINOR.PATCH` version, which is all release-please ever tags
/// Tatu with (`v0.19.2`). Pre-release or build suffixes are ignored for the
/// comparison: GitHub's "latest release" never points at a pre-release.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
}

impl Version {
    /// Parses `0.19.2`, `v0.19.2` or `v0.19.2-beta.1`. `None` for anything
    /// that doesn't start with three dot-separated numbers.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let text = text.strip_prefix(['v', 'V']).unwrap_or(text);
        let core = text.split(['-', '+']).next()?;
        let mut parts = core.split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next()?.parse().ok()?;
        let patch = parts.next()?.parse().ok()?;
        if parts.next().is_some() {
            return None;
        }
        Some(Self {
            major,
            minor,
            patch,
        })
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_release_please_tags() {
        let v = Version::parse("v0.19.2").unwrap();
        assert_eq!((v.major, v.minor, v.patch), (0, 19, 2));
        assert_eq!(Version::parse("0.19.2"), Some(v));
        assert_eq!(Version::parse(" v0.19.2-beta.1 "), Some(v));
        assert_eq!(v.to_string(), "0.19.2");
    }

    #[test]
    fn rejects_garbage() {
        for bad in ["", "v", "0.19", "0.19.x", "1.2.3.4", "latest"] {
            assert_eq!(Version::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn compares_numerically_not_as_text() {
        let a = Version::parse("0.9.9").unwrap();
        let b = Version::parse("0.10.0").unwrap();
        let c = Version::parse("1.0.0").unwrap();
        assert!(a < b && b < c);
        assert!(Version::parse("0.19.10").unwrap() > Version::parse("0.19.2").unwrap());
    }
}
