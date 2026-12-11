//! storey-meta: embedded file-metadata reads for tag suggestions.
//!
//! Pure local parsing (audio tags, JPEG EXIF, PNG text); never any
//! network. Anything needing the network stays an external plugin.

pub mod audio;
pub mod image;

use std::path::Path;

/// One `category = value` hint read from a file.
#[derive(Debug, Clone, PartialEq)]
pub struct MetaTag {
    pub category: String,
    pub value: String,
}

/// Files larger than this skip embedded parsing entirely (the
/// extension hint still applies): metadata lives in headers, so a
/// giant file gains nothing from a full parse attempt.
const MAX_PARSE_BYTES: u64 = 256 * 1024 * 1024;
/// Bound on hints per file and on each value's length: embedded
/// metadata is untrusted input (anyone can hand you a photo), and
/// suggestion lists are a UI surface, not a bulk dump.
const MAX_HINTS: usize = 64;
const MAX_VALUE_CHARS: usize = 256;

/// Read suggestion hints from `path`, dispatched by extension.
/// Unknown extensions and unreadable files yield no tags, never
/// an error. Known extensions also suggest themselves uppercased.
pub fn suggest_for(path: &Path) -> Vec<MetaTag> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let known = matches!(
        ext.as_str(),
        "mp3"
            | "flac"
            | "ogg"
            | "oga"
            | "opus"
            | "m4a"
            | "mp4"
            | "aac"
            | "wav"
            | "aif"
            | "aiff"
            | "ape"
            | "mpc"
            | "wv"
            | "jpg"
            | "jpeg"
            | "tif"
            | "tiff"
            | "png"
    );
    if !known {
        return Vec::new();
    }
    let oversized = std::fs::metadata(path).is_ok_and(|m| m.len() > MAX_PARSE_BYTES);
    let mut out = if oversized {
        Vec::new()
    } else {
        match ext.as_str() {
            "jpg" | "jpeg" | "tif" | "tiff" => image::exif(path),
            "png" => image::png(path),
            _ => audio::read(path),
        }
    };
    out.truncate(MAX_HINTS);
    if let Some(hint) = tag("extension", &ext.to_uppercase()) {
        out.push(hint);
    }
    out
}

/// One hint, or `None` for blank/oversized values.
pub(crate) fn tag(category: &str, value: &str) -> Option<MetaTag> {
    let value = value.trim();
    if value.is_empty() || value.chars().count() > MAX_VALUE_CHARS {
        return None;
    }
    Some(MetaTag {
        category: category.into(),
        value: value.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_types_yield_no_tags() {
        assert!(suggest_for(Path::new("notes.txt")).is_empty());
        assert!(suggest_for(Path::new("no-such-file-xyz")).is_empty());
    }

    #[test]
    fn known_types_carry_extension() {
        let hints = suggest_for(Path::new("no-such-file-xyz.mp3"));
        assert_eq!(hints.len(), 1);
        assert_eq!(hints[0].category, "extension");
        assert_eq!(hints[0].value, "MP3");
    }

    #[test]
    fn oversized_files_skip_parsing_but_keep_extension_hint() {
        let dir = std::env::temp_dir().join(format!("storey-meta-big-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("big.mp3");
        let f = std::fs::File::create(&path).unwrap();
        f.set_len(MAX_PARSE_BYTES + 1).unwrap();
        drop(f);
        let hints = suggest_for(&path);
        assert_eq!(hints.len(), 1);
        assert_eq!(hints[0].value, "MP3");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn oversized_values_are_dropped() {
        assert_eq!(tag("artist", &"x".repeat(MAX_VALUE_CHARS + 1)), None);
        assert!(tag("artist", &"x".repeat(MAX_VALUE_CHARS)).is_some());
    }

    #[test]
    fn blank_values_are_dropped() {
        assert_eq!(tag("artist", "  "), None);
        assert_eq!(
            tag("artist", " X "),
            Some(MetaTag {
                category: "artist".into(),
                value: "X".into(),
            })
        );
    }
}
