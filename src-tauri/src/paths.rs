//! Relative path rules, matching src/lib/platform/browser.ts and src/lib/rename.ts.

use unicode_normalization::UnicodeNormalization;

const MAX_PATH: usize = 4096;
const MAX_SEGMENT: usize = 255;

/// Compares names like case-insensitive volumes do: ignoring case and Unicode normalization.
pub fn key(path: &str) -> String {
    path.nfc().collect::<String>().to_lowercase()
}

/// JavaScript string length, so the limits match the web build.
fn js_length(text: &str) -> usize {
    text.encode_utf16().count()
}

fn is_reserved(segment: &str) -> bool {
    let stem = segment
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    matches!(stem.as_str(), "con" | "prn" | "aux" | "nul")
        || (stem.len() == 4
            && (stem.starts_with("com") || stem.starts_with("lpt"))
            && matches!(stem.as_bytes()[3], b'1'..=b'9'))
}

/// Splits a path relative to the selected folder into its segments.
/// Destinations must also be portable across macOS, Windows, and Linux.
pub fn split(path: &str, destination: bool) -> Result<Vec<&str>, String> {
    let parts: Vec<&str> = path.split('/').collect();
    let unsafe_path = path.is_empty()
        || js_length(path) > MAX_PATH
        || path.contains('\\')
        || parts.iter().any(|part| {
            part.is_empty() || *part == "." || *part == ".." || part.chars().any(|c| c.is_control())
        });
    if unsafe_path {
        return Err("Paths must stay inside the selected folder and cannot contain empty, dot, or parent segments.".into());
    }
    let unportable = |part: &&str| {
        js_length(part) > MAX_SEGMENT
            || part.contains(['<', '>', ':', '"', '|', '?', '*'])
            || part.ends_with(['.', ' '])
            || is_reserved(part)
    };
    if destination && parts.iter().any(unportable) {
        return Err("The destination contains a filename that is not portable across supported file systems.".into());
    }
    Ok(parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_ignore_case_and_unicode_normalization() {
        assert_eq!(key("Cafe\u{301}/IMG.JPG"), key("café/img.jpg"));
    }

    #[test]
    fn accepts_nested_relative_paths() {
        assert_eq!(
            split("archive/2026/photo.jpg", true).unwrap(),
            ["archive", "2026", "photo.jpg"]
        );
    }

    #[test]
    fn rejects_paths_that_could_escape_the_folder() {
        for path in [
            "",
            "../escape.txt",
            "/absolute.txt",
            "one/../../escape.txt",
            "folder\\file.txt",
            "folder//file.txt",
            "./a",
            "a/\u{7}b",
        ] {
            assert!(split(path, false).is_err(), "{path:?} must be rejected");
        }
    }

    #[test]
    fn rejects_unportable_destinations_only() {
        for path in [
            "C:/file.txt",
            "what?.txt",
            "trailing.",
            "trailing ",
            "CON",
            "nul.txt",
            "com1.log",
            "LPT9",
        ] {
            assert!(split(path, false).is_ok(), "{path:?} is a valid source");
            assert!(
                split(path, true).is_err(),
                "{path:?} must be rejected as a destination"
            );
        }
        for path in ["console.txt", "com0", "com10.txt", "contents"] {
            assert!(split(path, true).is_ok(), "{path:?} is portable");
        }
        assert!(split(&"a".repeat(256), true).is_err());
    }
}
