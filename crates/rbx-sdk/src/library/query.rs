//! What a caller asks of the library: source, search, sort, page.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::error::LibraryError;

/// Declares an enum whose variants have a `snake_case` name, with `ALL`,
/// `as_str`, `Display` and `FromStr` (an unknown name is a usage error that
/// lists the valid ones).
macro_rules! named_enum {
    (
        $(#[$meta:meta])*
        $name:ident, $what:literal {
            $( $(#[$vmeta:meta])* $variant:ident => $text:literal, )+
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum $name {
            $( $(#[$vmeta])* $variant, )+
        }

        impl $name {
            /// Every variant, in declaration order.
            pub const ALL: &'static [$name] = &[ $( Self::$variant, )+ ];

            /// The `snake_case` name.
            #[must_use]
            pub fn as_str(self) -> &'static str {
                match self { $( Self::$variant => $text, )+ }
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl FromStr for $name {
            type Err = LibraryError;

            fn from_str(s: &str) -> Result<Self, LibraryError> {
                Self::ALL.iter().copied().find(|v| v.as_str() == s).ok_or_else(|| {
                    let valid: Vec<&str> = Self::ALL.iter().map(|v| v.as_str()).collect();
                    LibraryError::InvalidOptions(format!(
                        "unknown {} `{s}` (one of: {})", $what, valid.join(", ")
                    ))
                })
            }
        }
    };
}

named_enum! {
    /// A column to sort by: every column of upstream's `SortColumn::ALL`.
    /// `Position` is upstream's `TrackNo`, the list's own order. Upstream's
    /// `FileCreated` is left out: it reads the files.
    SortKey, "sort key" {
        #[default]
        Position => "position",
        Title => "title",
        Artist => "artist",
        Album => "album",
        Genre => "genre",
        Label => "label",
        Comment => "comment",
        Key => "key",
        KeyCamelot => "key_camelot",
        Bpm => "bpm",
        Duration => "duration",
        Rating => "rating",
        PlayCount => "play_count",
        DateAdded => "date_added",
        ReleaseDate => "release_date",
        Size => "size",
        Year => "year",
        SampleRate => "sample_rate",
        Bitrate => "bitrate",
        Color => "color",
        FileName => "file_name",
        Location => "location",
        Composer => "composer",
        AlbumArtist => "album_artist",
        Remixer => "remixer",
        OriginalArtist => "original_artist",
        MixName => "mix_name",
        DiscNumber => "disc_number",
        TrackNumber => "track_number",
        FileType => "file_type",
        BitDepth => "bit_depth",
        Lyricist => "lyricist",
        DateCreated => "date_created",
        PublishTrackInfo => "publish_track_info",
        Message => "message",
    }
}

named_enum! {
    /// Where a search looks.
    SearchField, "search field" {
        #[default]
        All => "all",
        Title => "title",
        Artist => "artist",
        Album => "album",
        Genre => "genre",
        Year => "year",
        Bpm => "bpm",
        Composer => "composer",
        AlbumArtist => "album_artist",
        Remixer => "remixer",
        Label => "label",
        Comment => "comment",
        OriginalArtist => "original_artist",
        MixName => "mix_name",
    }
}

/// Which list of tracks a query reads. Ids are rekordbox's.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackSource {
    /// Every track in the library.
    #[default]
    Collection,
    /// A playlist, a folder (every descendant playlist's tracks, once each)
    /// or a smart playlist (its rule, evaluated now), by id.
    Playlist(String),
    /// A history session, by id.
    History(String),
}

/// One page of tracks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackQuery {
    pub source: TrackSource,
    pub search: Option<String>,
    pub search_field: SearchField,
    pub sort: SortKey,
    pub descending: bool,
    pub offset: usize,
    /// `None`: everything from `offset` on.
    pub limit: Option<usize>,
}

impl Default for TrackQuery {
    fn default() -> Self {
        Self {
            source: TrackSource::Collection,
            search: None,
            search_field: SearchField::All,
            sort: SortKey::Position,
            descending: false,
            offset: 0,
            limit: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sort_key_round_trips() {
        assert_eq!(SortKey::ALL.len(), 35);
        for key in SortKey::ALL {
            let name = key.to_string();
            assert_eq!(name.parse::<SortKey>().unwrap(), *key, "{name}");
            let json = serde_json::to_value(key).unwrap();
            assert_eq!(json.as_str(), Some(name.as_str()), "serde name of {name}");
        }
        let names: std::collections::BTreeSet<_> =
            SortKey::ALL.iter().map(|k| k.as_str()).collect();
        assert_eq!(names.len(), SortKey::ALL.len(), "names are unique");
    }

    #[test]
    fn every_search_field_round_trips() {
        for field in SearchField::ALL {
            let name = field.to_string();
            assert_eq!(name.parse::<SearchField>().unwrap(), *field, "{name}");
            let json = serde_json::to_value(field).unwrap();
            assert_eq!(json.as_str(), Some(name.as_str()), "serde name of {name}");
        }
        assert_eq!(SearchField::ALL.len(), 14);
    }

    #[test]
    fn an_unknown_name_is_a_usage_error_that_lists_the_valid_ones() {
        let err = "nope".parse::<SortKey>().unwrap_err();
        assert!(err.is_usage());
        assert!(err.to_string().contains("key_camelot"));
        let err = "nope".parse::<SearchField>().unwrap_err();
        assert!(err.is_usage());
        assert!(err.to_string().contains("original_artist"));
        // Names are exact: no case folding, no aliases.
        assert!("Title".parse::<SortKey>().is_err());
        assert!("camelot".parse::<SortKey>().is_err());
    }

    #[test]
    fn defaults() {
        assert_eq!(SortKey::default(), SortKey::Position);
        assert_eq!(SearchField::default(), SearchField::All);
        assert_eq!(TrackSource::default(), TrackSource::Collection);
        let q = TrackQuery::default();
        assert_eq!(q.source, TrackSource::Collection);
        assert_eq!(q.search, None);
        assert_eq!(q.search_field, SearchField::All);
        assert_eq!(q.sort, SortKey::Position);
        assert!(!q.descending);
        assert_eq!((q.offset, q.limit), (0, None));
    }
}
