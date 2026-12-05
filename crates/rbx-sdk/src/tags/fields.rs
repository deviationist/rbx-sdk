//! The tag fields by name (the keys of [`TagFields`](super::TagFields) but
//! `bpm_x100`), as the test helpers that tag a generated file name them.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::error::TagError;

/// A tag field rekordbox import reads. The name is `snake_case`, in the JSON
/// and on a command line (`FromStr`, `Display`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TagField {
    Title,
    Artist,
    Album,
    AlbumArtist,
    OriginalArtist,
    Composer,
    Remixer,
    Lyricist,
    Subtitle,
    Isrc,
    Genre,
    Label,
    Comment,
    Year,
    ReleaseDate,
    TrackNumber,
    DiscNumber,
    Bpm,
    Key,
}

impl TagField {
    /// Every field, in declaration order.
    pub const ALL: [TagField; 19] = [
        Self::Title,
        Self::Artist,
        Self::Album,
        Self::AlbumArtist,
        Self::OriginalArtist,
        Self::Composer,
        Self::Remixer,
        Self::Lyricist,
        Self::Subtitle,
        Self::Isrc,
        Self::Genre,
        Self::Label,
        Self::Comment,
        Self::Year,
        Self::ReleaseDate,
        Self::TrackNumber,
        Self::DiscNumber,
        Self::Bpm,
        Self::Key,
    ];

    /// The `snake_case` name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Title => "title",
            Self::Artist => "artist",
            Self::Album => "album",
            Self::AlbumArtist => "album_artist",
            Self::OriginalArtist => "original_artist",
            Self::Composer => "composer",
            Self::Remixer => "remixer",
            Self::Lyricist => "lyricist",
            Self::Subtitle => "subtitle",
            Self::Isrc => "isrc",
            Self::Genre => "genre",
            Self::Label => "label",
            Self::Comment => "comment",
            Self::Year => "year",
            Self::ReleaseDate => "release_date",
            Self::TrackNumber => "track_number",
            Self::DiscNumber => "disc_number",
            Self::Bpm => "bpm",
            Self::Key => "key",
        }
    }
}

impl fmt::Display for TagField {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for TagField {
    type Err = TagError;

    fn from_str(s: &str) -> Result<Self, TagError> {
        Self::ALL
            .into_iter()
            .find(|field| field.as_str() == s)
            .ok_or_else(|| TagError::UnknownField(s.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip() {
        for field in TagField::ALL {
            assert_eq!(field.as_str().parse::<TagField>().unwrap(), field);
            assert_eq!(field.to_string(), field.as_str());
            let json = serde_json::to_value(field).unwrap();
            assert_eq!(json.as_str(), Some(field.as_str()));
        }
        assert!(matches!(
            "nope".parse::<TagField>(),
            Err(TagError::UnknownField(_))
        ));
    }
}
