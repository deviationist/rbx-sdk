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
pub(crate) const ANALYSIS_LOCK: i64 = 0x80;

/// Whether a stored `djmdContent.Analysed` counts as analysed
/// (`analysis.analyzed`): any value but 0, **the lock bit included**.
///
/// That is upstream's own rule, mirrored: its index keeps "non-zero means
/// rekordbox analysed it" (rbl-index `load.rs`: `u8::from(num(..)? != 0)`),
/// which is what its app's track list marks as analysed, and its
/// `unanalysed_rows` asks for exactly 0, saying "a track with the analysis
/// lock has bit 0x80 set there, so it never counts as unanalysed". So a
/// track that was never analysed and is then locked (0 becomes 128) shows
/// as analysed, there and here; `has_analysis_file` still says it has no
/// analysis. Pinned against upstream's source
/// (`analysed_is_upstreams_non_zero`).
pub(crate) fn is_analysed(raw: i64) -> bool {
    raw != 0
}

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

/// A stored `ColorID` as upstream's index reads it into
/// `rbl_index::Library::color`, the id the library reads give: the text
/// trimmed and read as a real number, its whole part (`"3.7"` is 3),
/// clamped to 0 to 255; empty, NaN and text that is not a number are 0.
/// Upstream's rule (`num`, then `clamp_u8`, in `rbl-index`'s `load.rs`) is
/// not public, so it is written here once: the colour edit reads the
/// stored id with it, and `stored_color_ids_read_as_the_index_reads_them`
/// pins it against the reads.
#[cfg(any(test, feature = "write"))]
pub(super) fn color_id_stored(stored: &str) -> u8 {
    // `num`'s text case, then `real_to_i64`: NaN is 0, anything else
    // saturates to the `i64` range and loses its fraction.
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    let whole = stored.trim().parse::<f64>().map_or(0, |real| {
        if real.is_nan() {
            0
        } else {
            real.clamp(i64::MIN as f64, i64::MAX as f64).trunc() as i64
        }
    });
    // `clamp_u8(.., u8::MAX)`.
    u8::try_from(whole.clamp(0, i64::from(u8::MAX))).unwrap_or(0)
}

/// A colour id as the library reads give it in a track's `color_id`: the
/// id itself when it is one of the eight (1 to 8), the one [`color_shown`]
/// names; else 0, as the track shows no colour. The id is upstream's
/// index's (`rbl_index::Library::color`, `color_id_stored`'s rule): NULL,
/// empty and text that is not a number read as 0, a real number as its
/// whole part, and any other value is clamped to 0 to 255.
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
                analyzed: is_analysed(raw),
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

    /// Analysed is "not 0", the lock bit included: a never-analysed track
    /// that is locked (0 to 128) counts, as it does upstream.
    #[test]
    fn any_non_zero_analysed_counts_the_lock_alone_included() {
        assert!(!is_analysed(0));
        for raw in [1, 16, 17, 104, 105, 233, 255, -1, 256] {
            assert!(is_analysed(raw), "{raw}");
        }
        // 0 locked: only the lock bit.
        assert_eq!(ANALYSIS_LOCK, 128);
        assert!(is_analysed(ANALYSIS_LOCK));
        assert_eq!(ANALYSIS_LOCK & 127, 0);
    }

    /// `is_analysed` is upstream's rule: its index's loader keeps
    /// `Analysed != 0` (so its app marks a locked, never-analysed track as
    /// analysed), and `unanalysed_rows` asks for 0 and says the lock bit
    /// keeps a track out. rbl-index is found as `tests/pins.rs` finds
    /// upstream (`cargo metadata --offline`). A bump that masks the lock
    /// bit (`& 127`) fails here: `is_analysed` then follows.
    #[test]
    fn analysed_is_upstreams_non_zero() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
        let out = std::process::Command::new(cargo)
            .args(["metadata", "--offline", "--format-version", "1"])
            .current_dir(&root)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "cargo metadata failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let meta: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        let manifest = meta["packages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["name"] == "rbl-index")
            .expect("rbl-index in the dependency graph")["manifest_path"]
            .as_str()
            .unwrap()
            .to_string();
        let src = std::path::Path::new(&manifest)
            .parent()
            .unwrap()
            .join("src");
        let read = |name: &str| {
            let source = src.join(name);
            std::fs::read_to_string(&source)
                .unwrap_or_else(|e| panic!("reading {}: {e}", source.display()))
        };

        // The loader: the one line that fills `analysed`, from "not 0".
        let load = read("load.rs");
        let pushes: Vec<&str> = load
            .lines()
            .map(str::trim)
            .filter(|line| line.starts_with("lib.analysed.push("))
            .collect();
        let [push] = pushes.as_slice() else {
            panic!(
                "upstream's load.rs fills `analysed` in {} places",
                pushes.len()
            );
        };
        assert!(
            push.starts_with("lib.analysed.push(u8::from(num(r, ") && push.ends_with(")? != 0));"),
            "upstream's loader no longer keeps `Analysed != 0`: {push}"
        );

        // `unanalysed_rows`: exactly 0, and its word on the lock bit.
        let lib = read("lib.rs");
        let start = lib
            .find("pub fn unanalysed_rows(")
            .expect("upstream's lib.rs has unanalysed_rows");
        let body = &lib[start..];
        let body = &body[..body[1..].find("pub fn ").map_or(body.len(), |end| end + 1)];
        assert!(
            body.contains("self.analysed.get(index).copied() == Some(0)"),
            "upstream's unanalysed_rows no longer asks for `Analysed` 0"
        );
        let comment = &lib[..start];
        let comment = &comment[comment.rfind("\n\n").unwrap_or(0)..];
        let said: String = comment
            .lines()
            .map(|line| line.trim().trim_start_matches("///").trim())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(
            said.contains("has bit 0x80 set there, so it never counts as unanalysed"),
            "upstream's unanalysed_rows no longer says the lock bit counts: {said}"
        );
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

    /// `color_id_stored` reads a stored `ColorID` as upstream's index does.
    /// On a fixture library, each value stored in a track's `ColorID`
    /// (`None` is NULL) gives, from the text upstream's details hold (the
    /// colour edit's input), the id the index holds for the track, and so
    /// the `color_id` and `color` the reads give.
    #[test]
    fn stored_color_ids_read_as_the_index_reads_them() {
        use crate::library::model::LibraryOptions;
        use crate::testing::{fixture_library, fixture_sql, LibrarySpec, FIXTURE_PASSPHRASE};

        let stored: &[(Option<&str>, u8)] = &[
            (None, 0),
            (Some(""), 0),
            (Some("0"), 0),
            (Some("3"), 3),
            (Some(" 3 "), 3),
            (Some("\t2\n"), 2),
            (Some("05"), 5),
            (Some("+3"), 3),
            (Some("3.7"), 3),
            (Some("8.9"), 8),
            (Some(" 8.99 "), 8),
            (Some("2."), 2),
            (Some("0.5"), 0),
            (Some("3e0"), 3),
            (Some(".5e1"), 5),
            (Some("1e1"), 10),
            (Some("9"), 9),
            (Some("300"), 255),
            (Some("1e400"), 255),
            (Some("inf"), 255),
            (Some("-1"), 0),
            (Some("-3.7"), 0),
            (Some("-inf"), 0),
            (Some("NaN"), 0),
            (Some("abc"), 0),
            (Some("7x"), 0),
            (Some("0x3"), 0),
        ];
        let spec = LibrarySpec::default();
        let options = LibraryOptions {
            passphrase: Some(FIXTURE_PASSPHRASE.into()),
            ..LibraryOptions::default()
        };
        for chunk in stored.chunks(spec.tracks.len()) {
            let dir = tempfile::tempdir().unwrap();
            let master = fixture_library(dir.path(), &spec).unwrap();
            let sql = chunk
                .iter()
                .zip(&spec.tracks)
                .map(|((value, _), t)| {
                    let value = value
                        .map_or_else(|| "NULL".into(), |v| format!("'{}'", v.replace('\'', "''")));
                    format!(
                        "UPDATE djmdContent SET ColorID = {value} WHERE ID = '{}';",
                        t.id
                    )
                })
                .collect::<Vec<_>>()
                .concat();
            fixture_sql(&master, &sql).unwrap();
            let copy = LibraryCopy::open(&master, &options).unwrap();
            for ((value, want), t) in chunk.iter().zip(&spec.tracks) {
                let details = copy.db.track_details(&t.id).unwrap().unwrap();
                assert_eq!(details.color, value.unwrap_or_default(), "{value:?}");
                let id = color_id_stored(&details.color);
                assert_eq!(id, *want, "{value:?}");
                let row = copy.index.row_of(&t.id).unwrap() as usize;
                assert_eq!(id, copy.index.color[row], "{value:?}");
                let read = copy.track(&t.id).unwrap().summary;
                assert_eq!(
                    (read.color_id, read.color),
                    (color_id_shown(id), color_shown(&copy.index, id)),
                    "{value:?}"
                );
            }
        }
    }
}
