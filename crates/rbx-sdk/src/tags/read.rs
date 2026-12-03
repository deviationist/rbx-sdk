//! The read API. Owned by slice S1.

use std::any::Any;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};

use lofty::file::FileType;
use lofty::probe::Probe;
use rbl_db::import::{self, ImportError};

use super::model::{Artwork, AudioFormat, TagProvenance, TagsOutcome, TagsRead};
use super::{artwork, convert, precheck};
use crate::error::TagError;
use crate::model::FileFailure;
use crate::version::TAGS_SCHEMA_VERSION;

/// Reads every field rekordbox import reads from `path`, plus the artwork's
/// fingerprint and whether the SDK would write the file.
///
/// A missing path is `NotFound`; a directory or a file upstream does not
/// import (by extension) is `Unsupported`; tags that do not parse are
/// `Unreadable`. A panic inside the tag reader is `Internal`, not a crash.
/// Reading changes nothing on disk and opens no file for writing, so a folder
/// watcher sees no `close_write`, `modify` or `attrib` event.
pub fn read_tags(path: &Path) -> Result<TagsRead, TagError> {
    check_readable(path)?;
    let tags = guarded(|| import::read_tags(path))?.map_err(map_import)?;
    let picture = guarded(|| import::read_artwork(path))?.map_err(map_import)?;
    Ok(TagsRead {
        schema_version: TAGS_SCHEMA_VERSION,
        path: path.to_string_lossy().into_owned(),
        format: format_of(path),
        audio: convert::audio(&tags, path),
        fields: convert::fields(&tags),
        artwork: picture.as_deref().map(artwork::info),
        writable: precheck::write_precheck(path),
        provenance: TagProvenance::current(),
    })
}

/// [`read_tags`] over many files: sequential, in input order, never stopping
/// at a failed file.
pub fn read_tags_files(paths: &[PathBuf]) -> impl Iterator<Item = TagsOutcome> + '_ {
    paths.iter().map(|path| match read_tags(path) {
        Ok(read) => TagsOutcome::Read(read),
        Err(e) => TagsOutcome::Failed(FileFailure {
            schema_version: TAGS_SCHEMA_VERSION,
            path: path.to_string_lossy().into_owned(),
            error: e.info(),
        }),
    })
}

/// The embedded picture (front cover first, else the first picture), or
/// `None` when the file has none. The MIME type comes from the bytes.
pub fn read_artwork(path: &Path) -> Result<Option<Artwork>, TagError> {
    check_readable(path)?;
    let picture = guarded(|| import::read_artwork(path))?.map_err(map_import)?;
    Ok(picture.map(|data| Artwork {
        mime: artwork::sniff_mime(&data).to_string(),
        data,
    }))
}

/// Missing, not a file, or not an extension upstream imports.
fn check_readable(path: &Path) -> Result<(), TagError> {
    let meta = match std::fs::metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(TagError::NotFound(path.display().to_string()));
        }
        Err(e) => return Err(TagError::Io(e)),
    };
    if !meta.is_file() {
        return Err(TagError::Unsupported(format!(
            "{} is not a file",
            path.display()
        )));
    }
    if !import::is_audio(path) {
        return Err(TagError::Unsupported(format!(
            "{} is not a format rekordbox plays",
            path.display()
        )));
    }
    Ok(())
}

fn map_import(e: ImportError) -> TagError {
    match e {
        ImportError::NotAFile(p) => TagError::Unsupported(format!("{p} is not a file")),
        e @ ImportError::UnsupportedFormat { .. } => TagError::Unsupported(e.to_string()),
        ImportError::Unreadable { reason, .. } => TagError::Unreadable(reason),
    }
}

/// Runs the upstream reader so that a panic in it is an `Internal` error.
fn guarded<T>(f: impl FnOnce() -> T) -> Result<T, TagError> {
    catch_unwind(AssertUnwindSafe(f)).map_err(|payload| {
        TagError::Internal(format!(
            "the tag reader panicked: {}",
            panic_text(&*payload)
        ))
    })
}

fn panic_text(payload: &(dyn Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(ToString::to_string)
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "unknown".to_string())
}

/// The format by content where lofty can tell, else by extension. Both
/// kinds of M4A (AAC and ALAC) are `M4a`: the codec is in
/// `audio.rekordbox_file_type` (4 or 6).
fn format_of(path: &Path) -> AudioFormat {
    let by_content = guarded(|| {
        Probe::open(path)
            .ok()
            .and_then(|p| p.guess_file_type().ok())
            .and_then(|p| p.file_type())
    })
    .ok()
    .flatten();
    match by_content {
        Some(FileType::Mpeg) => AudioFormat::Mp3,
        Some(FileType::Aac) => AudioFormat::Aac,
        Some(FileType::Mp4) => AudioFormat::M4a,
        Some(FileType::Flac) => AudioFormat::Flac,
        Some(FileType::Wav) => AudioFormat::Wav,
        Some(FileType::Aiff) => AudioFormat::Aiff,
        Some(FileType::Vorbis) => AudioFormat::Ogg,
        Some(FileType::Opus) => AudioFormat::Opus,
        _ => by_extension(path),
    }
}

fn by_extension(path: &Path) -> AudioFormat {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match ext.as_str() {
        "aac" => AudioFormat::Aac,
        "m4a" => AudioFormat::M4a,
        "flac" => AudioFormat::Flac,
        "wav" => AudioFormat::Wav,
        "aiff" | "aif" => AudioFormat::Aiff,
        "ogg" => AudioFormat::Ogg,
        "opus" => AudioFormat::Opus,
        _ => AudioFormat::Mp3,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorKind;

    #[test]
    fn a_batch_keeps_going_past_failures_in_order() {
        let paths = vec![
            PathBuf::from("/nonexistent/a.mp3"),
            PathBuf::from("/nonexistent/b.mp3"),
        ];
        let out: Vec<_> = read_tags_files(&paths).collect();
        assert_eq!(out.len(), 2);
        for (outcome, name) in out.into_iter().zip(["a.mp3", "b.mp3"]) {
            let TagsOutcome::Failed(f) = outcome else {
                panic!("expected a failure");
            };
            assert_eq!(f.schema_version, TAGS_SCHEMA_VERSION);
            assert_eq!(f.error.kind, ErrorKind::NotFound);
            assert!(f.path.ends_with(name));
        }
    }

    /// Reading must raise no write event: a watcher on the music folder takes
    /// `IN_CLOSE_WRITE` for a change, and `read_tags` runs `write_precheck`.
    #[cfg(target_os = "linux")]
    #[test]
    fn reading_raises_no_write_events() {
        use crate::testing::{audio_fixture, Fixture};
        use rustix::fs::inotify::{self, CreateFlags, ReadFlags, WatchFlags};
        use std::mem::MaybeUninit;

        let dir = tempfile::tempdir().unwrap();
        let fd = inotify::init(CreateFlags::NONBLOCK | CreateFlags::CLOEXEC).unwrap();
        let mut paths = Vec::new();
        for (fixture, name) in [
            (Fixture::Mp3, "a.mp3"),
            (Fixture::Aiff, "a.aiff"),
            (Fixture::Flac, "a.flac"),
            (Fixture::Wav, "a.wav"),
            (Fixture::M4aAac, "a.m4a"),
        ] {
            paths.push(audio_fixture(dir.path(), fixture, name).unwrap());
        }
        let watch = WatchFlags::CLOSE_WRITE | WatchFlags::MODIFY | WatchFlags::ATTRIB;
        inotify::add_watch(&fd, dir.path(), watch).unwrap();

        let drain = |fd: &rustix::fd::OwnedFd| -> Vec<ReadFlags> {
            let mut buf = [MaybeUninit::<u8>::uninit(); 4096];
            let mut reader = inotify::Reader::new(fd, &mut buf);
            let mut seen = Vec::new();
            while let Ok(event) = reader.next() {
                seen.push(event.events());
            }
            seen
        };
        // Writing the fixtures raised events of their own: clear them.
        drain(&fd);

        for path in &paths {
            read_tags(path).unwrap();
            read_artwork(path).unwrap();
        }
        assert_eq!(drain(&fd), Vec::<ReadFlags>::new());

        // The control: the watch does see a write-mode open and close.
        drop(
            std::fs::OpenOptions::new()
                .write(true)
                .open(&paths[0])
                .unwrap(),
        );
        let seen = drain(&fd);
        assert!(
            seen.iter().any(|f| f.contains(ReadFlags::CLOSE_WRITE)),
            "the watch is blind: {seen:?}"
        );
    }

    #[test]
    fn a_panic_is_internal() {
        let r: Result<(), TagError> = guarded(|| panic!("boom"));
        assert!(matches!(&r, Err(TagError::Internal(m)) if m.contains("boom")));
        let r: Result<(), TagError> = guarded(|| std::panic::panic_any(7_u8));
        assert!(matches!(r, Err(TagError::Internal(_))));
    }
}
