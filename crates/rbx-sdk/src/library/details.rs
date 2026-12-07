//! One track's details: upstream's `track_details` for the Info-panel
//! fields and the track's My Tag ids (named through the catalog,
//! `my_tags.rs`), the index for the cues and the playlists the track is in.

use std::collections::HashSet;

use super::copy::LibraryCopy;
use super::model::{CueSummary, PlaylistRef, TrackDetails};
use super::my_tags;
use super::open::guard;
use super::tracks::some;
use crate::error::LibraryError;

/// A cue summary of one track's cues.
///
/// `hot_cues` counts the distinct hot-cue slots, as many as `hot_letters` has
/// letters (a hot cue with an end is also a loop);
/// `memory_cues` counts memory entries (kind 0 and 4) with no end; `loops`
/// counts every cue with an end, hot or memory; `active_loop` is a cue of
/// kind 4.
fn cue_summary(index: &rbl_index::Library, row: rbl_index::Row) -> CueSummary {
    let cues = index.cues_of(row);
    let hot_letters = index.cues().hot_letters_of(row);
    let count = |keep: &dyn Fn(&rbl_index::Cue) -> bool| cues.iter().filter(|c| keep(c)).count();
    CueSummary {
        hot_cues: u8::try_from(hot_letters.chars().count()).unwrap_or(u8::MAX),
        hot_letters,
        memory_cues: u16::try_from(count(&|c| c.is_memory() && c.out_ms == 0)).unwrap_or(u16::MAX),
        loops: u16::try_from(count(&|c| c.out_ms > 0)).unwrap_or(u16::MAX),
        active_loop: cues.iter().any(rbl_index::Cue::is_active_loop),
    }
}

impl LibraryCopy {
    /// One track in full.
    pub(super) fn track_details(&self, id: &str) -> Result<TrackDetails, LibraryError> {
        let unknown = || LibraryError::UnknownTrack(id.to_string());
        let Some(row) = guard("looking up the track", || self.index.row_of(id))? else {
            return Err(unknown());
        };
        let found = guard("reading the track", || self.db.track_details(id))?
            .map_err(|e| LibraryError::Unreadable(format!("cannot read the track: {e}")))?;
        let Some(d) = found else {
            return Err(unknown());
        };
        // A catalog that cannot be read names no tag: the track stays
        // readable (`docs/library.md`, *Lists for an edit form*), as
        // upstream's details read gives no My Tag it cannot read
        // (`my_tags_of`). So an empty `my_tags` is not proof of "no tags":
        // `my_tags()` reports the catalog's error, and
        // `track_my_tag_ids()` reads the track's memberships with theirs.
        // No write's read-back takes this list as its evidence: a My Tag
        // edit reads the catalog (errors surfaced) and the rows directly
        // before it compares this list against them.
        let my_tags = my_tags::refs(self.my_tag_catalog().unwrap_or_default(), &d.my_tags);
        guard("reading the track", || {
            let containing: HashSet<String> = self
                .index
                .playlists_containing(row)
                .into_iter()
                .filter_map(|at| self.index.playlists().ids.get(at).map(ToString::to_string))
                .collect();
            let playlists = self
                .playlist_outline()
                .iter()
                .filter(|node| containing.contains(&node.id))
                .map(|node| PlaylistRef {
                    id: node.id.clone(),
                    name: node.name.clone(),
                    path: node.path.clone(),
                })
                .collect();
            TrackDetails {
                // Outside a list the `#` is the track's place in the collection.
                summary: self.summary(row, row.saturating_add(1)),
                album_artist: some(&d.album_artist),
                original_artist: some(&d.original_artist),
                composer: some(&d.composer),
                remixer: some(&d.remixer),
                lyricist: some(&d.lyricist),
                mix_name: some(&d.mix_name),
                comment: some(&d.comment),
                message: some(&d.message),
                year: u16::try_from(d.year).ok().filter(|&y| y > 0),
                release_date: some(&d.release_date),
                track_number: Some(d.track_number).filter(|&n| n > 0),
                disc_number: Some(d.disc_number).filter(|&n| n > 0),
                bitrate_kbps: d.bitrate,
                sample_rate: d.sample_rate,
                bit_depth: d.bit_depth,
                play_count: d.play_count,
                date_created: some(&d.date_created),
                cues: cue_summary(&self.index, row),
                playlists,
                my_tags,
                // Upstream's app's Artwork tab read (`details.rs`,
                // `track_details`): its index's path, empty for none.
                artwork_path: self
                    .index
                    .artwork_path_of(id)
                    .filter(|p| !p.is_empty())
                    .map(str::to_string),
            }
        })
    }
}
