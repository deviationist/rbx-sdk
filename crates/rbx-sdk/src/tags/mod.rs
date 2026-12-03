//! Tags: read what rekordbox import reads from an audio file (through
//! upstream's own reader), and write fields with a verified rewrite.
//!
//! Feature `rekordbox`. Writing needs the feature `write` as well
//! (`docs/access.md`); the argument and outcome types are here without it.
//! The JSON shape is `docs/json-shape.md` (*Tags*), the rules are
//! `docs/tags.md`. The module tree and the re-exports below are frozen by the
//! contract release; each slice owns the files named in
//! `docs/plans/phase-2-tags-library.md`.

mod artwork;
mod convert;
pub(crate) mod fields;
mod model;
pub(crate) mod precheck;
#[doc(hidden)]
pub mod probe;
mod read;
#[cfg(feature = "write")]
mod write;

pub use fields::{TagChanges, TagField, TagValue, WriteOptions};
pub use model::{
    Artwork, ArtworkInfo, AudioFormat, FieldChange, RefusalReason, TagAudio, TagFields, TagKind,
    TagProvenance, TagsOutcome, TagsRead, Writable, WriteOutcome, WriteRefusal, WriteReport,
};
pub use read::{read_artwork, read_tags, read_tags_files};
#[cfg(feature = "write")]
pub use write::{write_tags, write_tags_files};
