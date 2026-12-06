//! Whether `add_track` imports a file's format ([`is_importable`]), for a
//! head's file picker: upstream's own rule, the one behind an add's
//! `unsupported_format` (`docs/library-edits.md`, *Adding a track*, step 4).

use std::path::Path;

/// Whether `add_track` imports a file of this format: upstream's own rule,
/// `rbl_db::import::is_audio` over its list
/// `rbl_db::import::AUDIO_EXTENSIONS` (the formats rekordbox plays). It is
/// the check `add_track` makes in its step 4, which calls this function, and
/// refuses as `unsupported_format`; so a file this says yes to is never
/// refused for its format.
///
/// **What it reads**: the path's extension, nothing else. ASCII case is
/// ignored (`a.MP3` is importable); a name with no extension is not, and
/// neither is a hidden file named only by one (`.mp3`). No file is opened,
/// read or stat'ed, so a path that does not exist is answered too, and the
/// feature `write` is not needed.
///
/// The add may still refuse the file for anything else, each with its own
/// reason: a path that is not a regular file (also `unsupported_format`:
/// a picker offers regular files only), a path that is not absolute or not
/// UTF-8, tags that cannot be read (`unreadable`), a key tag that is not a
/// key, a track already in the library.
#[must_use]
pub fn is_importable(path: &Path) -> bool {
    rbl_db::import::is_audio(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upstreams_formats_in_any_case_and_nothing_else() {
        for ext in rbl_db::import::AUDIO_EXTENSIONS {
            for name in [
                format!("a.{ext}"),
                format!("a.{}", ext.to_ascii_uppercase()),
                format!("/music/x y/b.c.{ext}"),
            ] {
                assert!(is_importable(Path::new(&name)), "{name}");
            }
        }
        for name in [
            "a.txt",
            "a.mp4",
            "a.wma",
            "a.mp3.part",
            "a",
            ".mp3",
            "a.",
            "/music/flac",
            "",
        ] {
            assert!(!is_importable(Path::new(name)), "{name}");
        }
    }
}
