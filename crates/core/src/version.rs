//! Version parsing/comparison and Wallpaper Engine compatibility checks.

/// Wallpaper Engine version this build of the patch was built and tested against.
pub const BUILT_FOR_WE_VERSION: &str = "2.9.23";

/// Parses `major.minor.patch` version strings.
///
/// A leading `v`/`V` is ignored, as is any `-prerelease` or `+build` suffix. Missing trailing
/// components default to zero (`v1.3` becomes `(1, 3, 0)`). Anything that does not start with a
/// number yields `None`.
pub fn parse_version(v: &str) -> Option<(u64, u64, u64)> {
    let trimmed = v.trim();
    let without_prefix = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    let core = without_prefix
        .split(['-', '+', ' '])
        .next()
        .unwrap_or_default();
    if core.is_empty() {
        return None;
    }

    let mut numbers = core.split('.');
    let major = parse_number(numbers.next()?)?;
    let minor = match numbers.next() {
        Some(part) => parse_number(part)?,
        None => 0,
    };
    let patch = match numbers.next() {
        Some(part) => parse_number(part)?,
        None => 0,
    };
    Some((major, minor, patch))
}

fn parse_number(part: &str) -> Option<u64> {
    if part.is_empty() || !part.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    part.parse().ok()
}

/// True when `latest_tag` names a strictly newer version than `current_ver`.
///
/// Numeric comparison is used whenever both sides parse (`v1.10.0` is newer than `v1.9.9`).
/// When either side is not numeric, any non-empty differing tag counts as newer, matching the
/// updater's historical behaviour.
pub fn is_newer_version(latest_tag: &str, current_ver: &str) -> bool {
    match (parse_version(latest_tag), parse_version(current_ver)) {
        (Some(latest), Some(current)) => latest > current,
        _ => {
            let latest = latest_tag.trim().trim_start_matches(['v', 'V']);
            let current = current_ver.trim().trim_start_matches(['v', 'V']);
            !latest.is_empty() && latest != current
        }
    }
}

/// How the detected Wallpaper Engine version relates to [`BUILT_FOR_WE_VERSION`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WeCompatibility {
    /// Detected version equals the version this patch was built for.
    Supported,
    /// Detected version is older than the build target.
    Older { detected: String, expected: String },
    /// Detected version is newer than the build target.
    Newer { detected: String, expected: String },
    /// No version file, or a version string that could not be parsed.
    Unknown,
}

/// Compares a detected Wallpaper Engine version against [`BUILT_FOR_WE_VERSION`].
///
/// A mismatch is advisory only: it never invalidates the patch itself.
pub fn we_compatibility(detected: Option<&str>) -> WeCompatibility {
    let Some(raw) = detected else {
        return WeCompatibility::Unknown;
    };
    let detected_text = raw.trim();
    let Some(parsed) = parse_version(detected_text) else {
        return WeCompatibility::Unknown;
    };
    let Some(expected) = parse_version(BUILT_FOR_WE_VERSION) else {
        return WeCompatibility::Unknown;
    };
    if parsed == expected {
        WeCompatibility::Supported
    } else if parsed < expected {
        WeCompatibility::Older {
            detected: detected_text.to_string(),
            expected: BUILT_FOR_WE_VERSION.to_string(),
        }
    } else {
        WeCompatibility::Newer {
            detected: detected_text.to_string(),
            expected: BUILT_FOR_WE_VERSION.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_versions_with_prefixes_and_suffixes() {
        assert_eq!(parse_version("2.9.23"), Some((2, 9, 23)));
        assert_eq!(parse_version("  v2.9.23  "), Some((2, 9, 23)));
        assert_eq!(parse_version("V2.10.5"), Some((2, 10, 5)));
        assert_eq!(parse_version("v1.2.3-beta.1"), Some((1, 2, 3)));
        assert_eq!(parse_version("1.2.3+build.7"), Some((1, 2, 3)));
        assert_eq!(parse_version("v1.3"), Some((1, 3, 0)));
        assert_eq!(parse_version("2"), Some((2, 0, 0)));
        assert_eq!(parse_version("2.9.23.1"), Some((2, 9, 23)));
        assert_eq!(parse_version("0.9.0"), Some((0, 9, 0)));
        for invalid in ["", "   ", "v", "invalid", "1.x.0", "1..2", "v-1.0.0", "nightly"] {
            assert_eq!(parse_version(invalid), None, "should reject {invalid:?}");
        }
    }

    #[test]
    fn compares_versions_numerically() {
        assert!(is_newer_version("v1.3.0", "1.2.0"));
        assert!(is_newer_version("v1.2.1", "1.2.0"));
        assert!(is_newer_version("v2.0.0", "1.9.9"));
        assert!(is_newer_version("v0.10.0", "0.9.0"));
        assert!(!is_newer_version("v1.2.0", "1.2.0"));
        assert!(!is_newer_version("v1.1.9", "1.2.0"));
        assert!(!is_newer_version("v1.0.0", "1.2.0"));
        assert!(!is_newer_version("v1.9.9", "v1.10.0"));
        assert!(!is_newer_version("", "1.2.0"));
        // Non-numeric fallbacks.
        assert!(is_newer_version("nightly-2", "nightly-1"));
        assert!(!is_newer_version("nightly-1", "nightly-1"));
    }

    #[test]
    fn classifies_wallpaper_engine_compatibility() {
        assert_eq!(we_compatibility(Some("2.9.23")), WeCompatibility::Supported);
        assert_eq!(we_compatibility(Some("v2.9.23")), WeCompatibility::Supported);
        assert_eq!(
            we_compatibility(Some("2.9.20")),
            WeCompatibility::Older {
                detected: "2.9.20".to_string(),
                expected: "2.9.23".to_string()
            }
        );
        assert_eq!(
            we_compatibility(Some("2.10.0")),
            WeCompatibility::Newer {
                detected: "2.10.0".to_string(),
                expected: "2.9.23".to_string()
            }
        );
        assert_eq!(we_compatibility(None), WeCompatibility::Unknown);
        assert_eq!(we_compatibility(Some("")), WeCompatibility::Unknown);
        assert_eq!(we_compatibility(Some("not-a-version")), WeCompatibility::Unknown);
    }
}
