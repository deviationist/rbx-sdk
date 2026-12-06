//! Track queries: search, sort, paging, and the list row (`TrackSummary`).

use rbl_index::{Row, SortColumn, TrackFilter, TrackSource as IndexSource, ViewSpec};

use super::copy::LibraryCopy;
use super::model::{AnalysisState, TrackPage, TrackSummary};
use super::open::guard;
use super::playlists;
use super::query::{SearchField, SortKey, TrackQuery, TrackSource};
use crate::error::LibraryError;
use crate::path_map::PathMap;
use crate::tags::AudioFormat;
use crate::version::LIBRARY_SCHEMA_VERSION;

/// Bit 0x80 of `djmdContent.Analysed`: the analysis lock
/// (`rbl_index::Library::unanalysed_rows`' comment).
const ANALYSIS_LOCK: i64 = 0x80;

/// A library path through the path map, as the library reads give it: the
/// local path (unchanged when no pair matches), and whether a pair matched
/// (`None` when no map is set and for an empty library path).
pub(super) fn local_path_of(map: &PathMap, library_path: &str) -> (String, Option<bool>) {
    let mapped =
        (!map.is_empty() && !library_path.is_empty()).then(|| map.map_path(library_path).is_some());
    (map.apply(library_path), mapped)
}

/// The upstream column a sort key names.
pub(super) fn column(key: SortKey) -> SortColumn {
    match key {
        SortKey::Position => SortColumn::TrackNo,
        SortKey::Title => SortColumn::Title,
        SortKey::Artist => SortColumn::Artist,
        SortKey::Album => SortColumn::Album,
        SortKey::Genre => SortColumn::Genre,
        SortKey::Label => SortColumn::Label,
        SortKey::Comment => SortColumn::Comment,
        SortKey::Key => SortColumn::Key,
        SortKey::KeyCamelot => SortColumn::KeyCamelot,
        SortKey::Bpm => SortColumn::Bpm,
        SortKey::Duration => SortColumn::Duration,
        SortKey::Rating => SortColumn::Rating,
        SortKey::PlayCount => SortColumn::PlayCount,
        SortKey::DateAdded => SortColumn::DateAdded,
        SortKey::ReleaseDate => SortColumn::ReleaseDate,
        SortKey::Size => SortColumn::Size,
        SortKey::Year => SortColumn::Year,
        SortKey::SampleRate => SortColumn::SampleRate,
        SortKey::Bitrate => SortColumn::Bitrate,
        SortKey::Color => SortColumn::Color,
        SortKey::FileName => SortColumn::FileName,
        SortKey::Location => SortColumn::Location,
        SortKey::Composer => SortColumn::Composer,
        SortKey::AlbumArtist => SortColumn::AlbumArtist,
        SortKey::Remixer => SortColumn::Remixer,
        SortKey::OriginalArtist => SortColumn::OriginalArtist,
        SortKey::MixName => SortColumn::MixName,
        SortKey::DiscNumber => SortColumn::DiscNo,
        SortKey::TrackNumber => SortColumn::TrackNumber,
        SortKey::FileType => SortColumn::FileType,
        SortKey::BitDepth => SortColumn::BitDepth,
        SortKey::Lyricist => SortColumn::Lyricist,
        SortKey::DateCreated => SortColumn::DateCreated,
        SortKey::PublishTrackInfo => SortColumn::PublishTrackInfo,
        SortKey::Message => SortColumn::Message,
    }
}

/// The upstream search field a field names.
pub(super) fn search_field(field: SearchField) -> rbl_index::SearchField {
    use rbl_index::SearchField as U;
    match field {
        SearchField::All => U::All,
        SearchField::Title => U::Title,
        SearchField::Artist => U::Artist,
        SearchField::Album => U::Album,
        SearchField::Genre => U::Genre,
        SearchField::Year => U::Year,
        SearchField::Bpm => U::Bpm,
        SearchField::Composer => U::Composer,
        SearchField::AlbumArtist => U::AlbumArtist,
        SearchField::Remixer => U::Remixer,
        SearchField::Label => U::Label,
        SearchField::Comment => U::Comment,
        SearchField::OriginalArtist => U::OriginalArtist,
        SearchField::MixName => U::MixName,
    }
}

/// The audio format of rekordbox's `FileType` code (1 MP3, 4 and 6 M4A, 5
/// FLAC, 11 WAV, 12 AIFF); `None` for a code this SDK does not name.
pub(super) fn audio_format(code: u8) -> Option<AudioFormat> {
    match code {
        1 => Some(AudioFormat::Mp3),
        4 | 6 => Some(AudioFormat::M4a),
        5 => Some(AudioFormat::Flac),
        11 => Some(AudioFormat::Wav),
        12 => Some(AudioFormat::Aiff),
        _ => None,
    }
}

/// `Some` for a non-empty text.
pub(super) fn some(text: &str) -> Option<String> {
    (!text.is_empty()).then(|| text.to_string())
}

/// A colour id as the library reads name it, in a track's `color` and in
/// the colour list (`LibraryCopy::colors`): upstream's index's name
/// (`rbl_index::Library::color_name`: the library's own, else the stock
/// one). `None` for 0 (No Color), whatever the index says of it, and for
/// any id outside the eight, which the index names with nothing.
pub(super) fn color_shown(index: &rbl_index::Library, id: u8) -> Option<String> {
    if id == 0 {
        return None;
    }
    some(index.color_name(u32::from(id)))
}

/// A colour id as the library reads give it in a track's `color_id`: the
/// id itself when it is one of the eight (1 to 8), the one [`color_shown`]
/// names; else 0, as the track shows no colour. The id is upstream's
/// index's (`rbl_index::Library::color`): NULL, empty and text that is not
/// a number read as 0, and any other value is clamped to 0 to 255.
pub(super) fn color_id_shown(id: u8) -> u8 {
    if (1..=8).contains(&id) {
        id
    } else {
        0
    }
}

impl LibraryCopy {
    fn resolve_source(&self, source: &TrackSource) -> Result<IndexSource, LibraryError> {
        let (id, history) = match source {
            TrackSource::Collection => return Ok(IndexSource::Collection),
            TrackSource::Playlist(id) => (id, false),
            TrackSource::History(id) => (id, true),
        };
        guard("looking up the list", || {
            playlists::source_for(&self.index, id, history)
        })?
        .ok_or_else(|| LibraryError::UnknownPlaylist(id.clone()))
    }

    /// One page of tracks.
    pub(super) fn query_tracks(&self, query: &TrackQuery) -> Result<TrackPage, LibraryError> {
        let source = self.resolve_source(&query.source)?;
        guard("the track query", || {
            let spec = ViewSpec {
                source,
                sort: column(query.sort),
                descending: query.descending,
                query: query.search.clone().unwrap_or_default(),
                filter: TrackFilter::default(),
            };
            let view = self
                .index
                .open_view_scoped(&spec, search_field(query.search_field));
            let start = query.offset.min(view.len());
            let rows = view.window(query.offset, query.limit.unwrap_or(usize::MAX));
            let tracks = rows
                .iter()
                .enumerate()
                .map(|(i, &row)| self.summary(row, view.track_no_at(start + i)))
                .collect();
            TrackPage {
                total: view.len(),
                tracks,
            }
        })
    }

    /// A list row for the track at `row`; `position` is the list's `#`.
    pub(super) fn summary(&self, row: Row, position: u32) -> TrackSummary {
        let index = &self.index;
        let at = row as usize;
        let id = index.ids[at];
        let bpm_x100 = Some(index.bpm_x100[at]).filter(|&b| b > 0);
        let stored_color = index.color[at];
        let color = color_shown(index, stored_color);
        let raw = self.analysed_raw.get(&id).copied().unwrap_or(0);
        let library_path = index.folder_path.get(at).to_string();
        let (local_path, mapped) = local_path_of(&self.options.path_map, &library_path);
        TrackSummary {
            schema_version: LIBRARY_SCHEMA_VERSION,
            id: id.to_string(),
            position,
            title: index.title.get(at).to_string(),
            artist: some(index.artist_name(row)),
            album: some(index.album_name(row)),
            genre: some(index.genre_name(row)),
            label: some(index.label_name(row)),
            key: some(index.key_name(row)),
            bpm: bpm_x100.map(|b| f64::from(b) / 100.0),
            bpm_x100,
            duration_sec: index.length_sec[at],
            rating: index.rating[at],
            color,
            color_id: color_id_shown(stored_color),
            date_added: some(index.date_added.get(at)),
            file_type: audio_format(index.file_type[at]),
            file_size: index.file_size[at],
            file_name: index.file_name.get(at).to_string(),
            local_path,
            library_path,
            mapped,
            analysis: AnalysisState {
                analyzed: raw != 0,
                locked: raw & ANALYSIS_LOCK != 0,
                has_analysis_file: !index.analysis_path.get(at).is_empty(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_upstream_sort_column_is_reachable() {
        let mapped: std::collections::HashSet<SortColumn> =
            SortKey::ALL.iter().map(|&k| column(k)).collect();
        assert_eq!(
            mapped.len(),
            SortKey::ALL.len(),
            "keys map to distinct columns"
        );
        for upstream in SortColumn::ALL {
            assert!(mapped.contains(&upstream), "{upstream:?} has no SortKey");
        }
        for key in SortKey::ALL {
            assert!(SortColumn::ALL.contains(&column(*key)), "{key}");
        }
    }

    #[test]
    fn file_type_codes() {
        assert_eq!(audio_format(1), Some(AudioFormat::Mp3));
        assert_eq!(audio_format(4), Some(AudioFormat::M4a));
        assert_eq!(audio_format(6), Some(AudioFormat::M4a));
        assert_eq!(audio_format(5), Some(AudioFormat::Flac));
        assert_eq!(audio_format(11), Some(AudioFormat::Wav));
        assert_eq!(audio_format(12), Some(AudioFormat::Aiff));
        assert_eq!(audio_format(0), None);
        assert_eq!(audio_format(2), None);
    }

    /// Every id the index can hold: 1 to 8 are kept, everything else is 0;
    /// and `color_id` is not 0 exactly when `color` names a colour.
    #[test]
    fn color_ids_as_the_reads_give_them() {
        for id in 1..=8 {
            assert_eq!(color_id_shown(id), id);
        }
        for id in [0, 9, 10, 100, 255] {
            assert_eq!(color_id_shown(id), 0, "{id}");
        }
        let index = rbl_index::Library::default();
        for id in 0..=u8::MAX {
            assert_eq!(
                color_id_shown(id) != 0,
                color_shown(&index, id).is_some(),
                "{id}"
            );
        }
    }
}
