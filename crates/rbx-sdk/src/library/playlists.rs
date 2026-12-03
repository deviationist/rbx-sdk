//! The playlist and history trees.
//!
//! Both are built once, when the copy opens (so a smart playlist is
//! evaluated against that day), with every node's member ids; a caller that
//! does not want the ids gets them stripped.

use rbl_index::{Playlists, SortColumn, TrackFilter, TrackSource, View, ViewSpec, NO_ID};

use super::model::{PlaylistKind, PlaylistNode};
use crate::version::LIBRARY_SCHEMA_VERSION;

/// The upstream source that opens node `at` of `list`.
pub(super) fn source_at(list: &Playlists, at: usize, history: bool) -> TrackSource {
    if history {
        TrackSource::History(at)
    } else if list.is_folder(at) {
        TrackSource::PlaylistFolder(at)
    } else if list.is_smart(at) {
        TrackSource::SmartPlaylist(at)
    } else {
        TrackSource::Playlist(at)
    }
}

/// The source a rekordbox playlist (or history) id names; `None` for an id
/// that is not in the library.
pub(super) fn source_for(
    index: &rbl_index::Library,
    id: &str,
    history: bool,
) -> Option<TrackSource> {
    let wanted: u64 = id.parse().ok()?;
    let list = if history {
        index.histories()
    } else {
        index.playlists()
    };
    let at = list.index_of(wanted)?;
    Some(source_at(&list, at, history))
}

/// A view of a whole list in its own order, with no search.
pub(super) fn open_plain(index: &rbl_index::Library, source: TrackSource) -> View {
    index.open_view(&ViewSpec {
        source,
        sort: SortColumn::TrackNo,
        descending: false,
        query: String::new(),
        filter: TrackFilter::default(),
    })
}

struct Entry {
    id: u64,
    name: String,
    parent: Option<usize>,
    seq: u32,
    kind: PlaylistKind,
    source: TrackSource,
}

/// The tree of playlists (or of histories), depth first, siblings by `Seq`
/// (ties by library order), with every node's member ids and counts when
/// `with_members` (an outline has neither).
pub(super) fn build(
    index: &rbl_index::Library,
    history: bool,
    with_members: bool,
) -> Vec<PlaylistNode> {
    let entries: Vec<Entry> = {
        let list = if history {
            index.histories()
        } else {
            index.playlists()
        };
        (0..list.len())
            .map(|at| {
                let parent = list
                    .parent
                    .get(at)
                    .copied()
                    .filter(|&p| p != NO_ID)
                    .map(|p| p as usize)
                    .filter(|&p| p < list.len() && p != at);
                let kind = if list.is_folder(at) {
                    PlaylistKind::Folder
                } else if !history && list.is_smart(at) {
                    PlaylistKind::Smart
                } else {
                    PlaylistKind::Playlist
                };
                Entry {
                    id: list.ids[at],
                    name: list.name(at).to_string(),
                    parent,
                    seq: list.seq.get(at).copied().unwrap_or(0),
                    kind,
                    source: source_at(&list, at, history),
                }
            })
            .collect()
    };

    let mut children: Vec<Vec<usize>> = vec![Vec::new(); entries.len()];
    let mut roots = Vec::new();
    for (at, entry) in entries.iter().enumerate() {
        match entry.parent {
            Some(parent) => children[parent].push(at),
            None => roots.push(at),
        }
    }
    let by_seq = |list: &mut Vec<usize>| list.sort_by_key(|&at| (entries[at].seq, at));
    by_seq(&mut roots);
    for list in &mut children {
        by_seq(list);
    }

    let mut out = Vec::with_capacity(entries.len());
    let mut seen = vec![false; entries.len()];
    // An explicit stack: (node, path of its parent). Children are pushed in
    // reverse so the first sibling is visited first.
    let mut stack: Vec<(usize, Vec<String>)> =
        roots.iter().rev().map(|&at| (at, Vec::new())).collect();
    while let Some((at, mut path)) = stack.pop() {
        if std::mem::replace(&mut seen[at], true) {
            continue;
        }
        let entry = &entries[at];
        path.push(entry.name.clone());
        // Evaluating a list (a smart playlist's rule especially) is the cost;
        // an outline skips it.
        let ids: Option<Vec<String>> = with_members.then(|| {
            open_plain(index, entry.source.clone())
                .rows
                .iter()
                .filter_map(|&row| index.ids.get(row as usize))
                .map(ToString::to_string)
                .collect()
        });
        out.push(PlaylistNode {
            schema_version: LIBRARY_SCHEMA_VERSION,
            id: entry.id.to_string(),
            parent_id: entry.parent.map(|p| entries[p].id.to_string()),
            name: entry.name.clone(),
            kind: entry.kind,
            path: path.clone(),
            position: entry.seq,
            track_count: ids.as_ref().map_or(0, Vec::len),
            track_ids: ids,
        });
        for &child in children[at].iter().rev() {
            stack.push((child, path.clone()));
        }
    }
    out
}

/// A copy of the tree, with or without the member ids.
pub(super) fn present(tree: &[PlaylistNode], with_tracks: bool) -> Vec<PlaylistNode> {
    tree.iter()
        .cloned()
        .map(|mut node| {
            if !with_tracks {
                node.track_ids = None;
            }
            node
        })
        .collect()
}
