//! Serde types of the library surface. `LIBRARY_SCHEMA_VERSION` locks the
//! shape (`tests/schema_library.rs`). No upstream type appears here.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::error::ErrorInfo;
use crate::path_map::PathMap;
use crate::tags::AudioFormat;

/// How a library is opened.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct LibraryOptions {
    /// Turns a library path into a local one (`TrackSummary.local_path`).
    pub path_map: PathMap,
    /// The database passphrase. `None` is rekordbox's own.
    pub passphrase: Option<String>,
}

/// `Debug` never prints the passphrase: it shows `Some("<redacted>")` or `None`.
impl fmt::Debug for LibraryOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LibraryOptions")
            .field("path_map", &self.path_map)
            .field(
                "passphrase",
                &self.passphrase.as_ref().map(|_| "<redacted>"),
            )
            .finish()
    }
}

/// What produced a result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct LibraryProvenance {
    pub sdk_version: String,
    pub upstream_tag: String,
}

impl LibraryProvenance {
    /// This build's.
    #[must_use]
    pub fn current() -> Self {
        Self {
            sdk_version: crate::SDK_VERSION.to_string(),
            upstream_tag: crate::UPSTREAM_TAG.to_string(),
        }
    }
}

/// A library at a glance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct LibraryInfo {
    pub schema_version: u32,
    /// The path given.
    pub source: String,
    pub tracks: usize,
    pub playlists: usize,
    pub folders: usize,
    pub smart_playlists: usize,
    pub histories: usize,
    pub provenance: LibraryProvenance,
}

/// One page of tracks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct TrackPage {
    /// Before `offset` and `limit`.
    pub total: usize,
    pub tracks: Vec<TrackSummary>,
}

/// One track, as a list row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct TrackSummary {
    pub schema_version: u32,
    pub id: String,
    /// The list's `#` column.
    pub position: u32,
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub genre: Option<String>,
    pub label: Option<String>,
    pub key: Option<String>,
    pub bpm: Option<f64>,
    pub bpm_x100: Option<u32>,
    pub duration_sec: u32,
    pub rating: u8,
    pub color: Option<String>,
    pub date_added: Option<String>,
    pub file_type: Option<AudioFormat>,
    pub file_size: u64,
    /// `djmdContent.FileNameL` as stored.
    pub file_name: String,
    /// As the library resolves it on this machine.
    pub library_path: String,
    /// `library_path` through the path map (unchanged when no pair matches).
    pub local_path: String,
    pub analysis: AnalysisState,
}

/// What rekordbox knows about a track's analysis.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct AnalysisState {
    pub analyzed: bool,
    pub locked: bool,
    pub has_analysis_file: bool,
}

/// One track in full: the Info-panel fields.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct TrackDetails {
    #[serde(flatten)]
    pub summary: TrackSummary,
    pub album_artist: Option<String>,
    pub original_artist: Option<String>,
    pub composer: Option<String>,
    pub remixer: Option<String>,
    pub lyricist: Option<String>,
    pub mix_name: Option<String>,
    pub comment: Option<String>,
    pub message: Option<String>,
    pub year: Option<u16>,
    pub release_date: Option<String>,
    pub track_number: Option<u32>,
    pub disc_number: Option<u32>,
    pub bitrate_kbps: u32,
    pub sample_rate: u32,
    pub bit_depth: u32,
    pub play_count: u32,
    pub date_created: Option<String>,
    pub cues: CueSummary,
    pub playlists: Vec<PlaylistRef>,
}

/// A track's cues, counted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct CueSummary {
    pub hot_cues: u8,
    /// The hot cues' letters in letter order (`ABD`).
    pub hot_letters: String,
    pub memory_cues: u16,
    pub loops: u16,
    pub active_loop: bool,
}

/// A playlist a track is in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct PlaylistRef {
    pub id: String,
    pub name: String,
    pub path: Vec<String>,
}

/// What a playlist-tree node is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaylistKind {
    Folder,
    Playlist,
    Smart,
}

/// One node of the playlist (or history) tree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct PlaylistNode {
    pub schema_version: u32,
    pub id: String,
    pub parent_id: Option<String>,
    pub name: String,
    pub kind: PlaylistKind,
    /// Names from the root, this one last.
    pub path: Vec<String>,
    /// `Seq` among its siblings.
    pub position: u32,
    /// Folder: descendants, once each. Smart: what the rule admits now.
    pub track_count: usize,
    /// With `with_tracks` only, in list order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track_ids: Option<Vec<String>>,
}

/// What looking up one track gave. The `status` field tells the two apart.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
#[allow(clippy::large_enum_variant)]
pub enum TrackOutcome {
    Found(TrackDetails),
    Failed(LookupFailure),
}

/// A track that could not be looked up.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct LookupFailure {
    pub schema_version: u32,
    pub id: String,
    pub error: ErrorInfo,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_never_prints_the_passphrase() {
        let options = LibraryOptions {
            path_map: PathMap::parse("/a=/b").unwrap(),
            passphrase: Some("hunter2-secret".into()),
        };
        let shown = format!("{options:?} {options:#?}");
        assert!(!shown.contains("hunter2"), "{shown}");
        assert!(shown.contains("<redacted>"));
        assert!(shown.contains("path_map"));
        let none = format!("{:?}", LibraryOptions::default());
        assert!(none.contains("passphrase: None"), "{none}");
    }
}
