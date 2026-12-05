//! Tags: read what rekordbox import reads from an audio file (through
//! upstream's own reader), and read and write the musical key in a file's
//! tag (through upstream's key-tag writer), the one tag rekordbox writes.
//!
//! Feature `rekordbox`. Writing the key needs the feature `write` as well
//! (`docs/access.md`); the option and outcome types are here without it.
//! The JSON shape is `docs/json-shape.md` (*Tags*, *Key tag*), the rules are
//! `docs/tags.md`.

mod artwork;
mod convert;
mod fields;
mod key;
mod model;
pub(crate) mod precheck;
#[doc(hidden)]
pub mod probe;
mod read;
#[cfg(feature = "write")]
mod write;

pub use fields::TagField;
pub use key::{read_key, validate_key, KeyWriteOptions};
pub use model::{
    Artwork, ArtworkInfo, AudioFormat, KeyRead, KeyReadOutcome, KeyRefusal, KeyRefusalReason,
    KeySkipped, KeyWriteOutcome, KeyWritten, RefusalReason, TagAudio, TagFields, TagKind,
    TagProvenance, TagsOutcome, TagsRead, Writable,
};
pub use read::{read_artwork, read_tags, read_tags_files};
#[cfg(feature = "write")]
pub use write::{swap_key, write_key};
