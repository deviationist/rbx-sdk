//! `LibraryCopy`: a private temp copy of a `master.db`, opened read-only.
//!
//! The copy rule lives in `docs/library.md`: the file given is only ever read
//! as bytes; the library is opened on a private copy (with any `-wal`, `-shm`
//! and `-journal` beside it), because a read-only open of a database with a
//! hot journal escalates to a recovery open that must never reach a file we
//! were handed. The installed library is refused.

use std::collections::HashMap;
use std::path::Path;

use tempfile::TempDir;

use super::model::{
    LibraryInfo, LibraryOptions, LibraryProvenance, LookupFailure, PlaylistKind, PlaylistNode,
    TrackDetails, TrackOutcome, TrackPage,
};
use super::open::{self, guard};
use super::playlists;
use super::query::TrackQuery;
use crate::error::LibraryError;
use crate::version::LIBRARY_SCHEMA_VERSION;

/// A library copy: the temp folder, the open copy and the loaded index.
///
/// Field order is drop order: the connection closes before the folder is
/// removed.
#[derive(Debug)]
pub struct LibraryCopy {
    pub(super) db: rbl_db::Library,
    pub(super) index: rbl_index::Library,
    pub(super) options: LibraryOptions,
    /// The path given.
    source: String,
    /// `djmdContent.Analysed` as stored, by track id: the index keeps only
    /// whether it is non-zero, and the analysis lock is a bit in it.
    pub(super) analysed_raw: HashMap<u64, i64>,
    pub(super) playlist_tree: Vec<PlaylistNode>,
    pub(super) history_tree: Vec<PlaylistNode>,
    dir: TempDir,
}

impl LibraryCopy {
    /// Copies `source` (and any `-wal`, `-shm`, `-journal` beside it) into a
    /// private temp folder and opens that copy read-only. Refuses the
    /// installed library.
    pub fn open(source: &Path, options: &LibraryOptions) -> Result<Self, LibraryError> {
        let installed = open::detect_installed()?;
        Self::open_with(source, options, installed.as_deref())
    }

    /// [`Self::open`] with the installed library's path given, so a test can
    /// name one without touching the environment.
    pub(crate) fn open_with(
        source: &Path,
        options: &LibraryOptions,
        installed: Option<&Path>,
    ) -> Result<Self, LibraryError> {
        let opened = open::open_copy(source, options, installed, None)?;
        Self::from_opened(source, options, opened)
    }

    fn from_opened(
        source: &Path,
        options: &LibraryOptions,
        opened: open::Opened,
    ) -> Result<Self, LibraryError> {
        let open::Opened { db, index, dir } = opened;
        let analysed_raw = read_analysed(&db)?;
        let (playlist_tree, history_tree) = guard("building the playlist trees", || {
            (
                playlists::build(&index, false),
                playlists::build(&index, true),
            )
        })?;
        Ok(Self {
            db,
            index,
            options: options.clone(),
            source: source.display().to_string(),
            analysed_raw,
            playlist_tree,
            history_tree,
            dir,
        })
    }

    /// The private temp folder this copy lives in. For tests: it proves the
    /// folder is private and that dropping the copy removes it.
    #[doc(hidden)]
    #[must_use]
    pub fn temp_folder(&self) -> &Path {
        self.dir.path()
    }

    /// Counts of what the library holds: plain playlists, folders, smart
    /// playlists, and history sessions (not history folders).
    #[must_use]
    pub fn info(&self) -> LibraryInfo {
        let count = |tree: &[PlaylistNode], kind: PlaylistKind| {
            tree.iter().filter(|n| n.kind == kind).count()
        };
        LibraryInfo {
            schema_version: LIBRARY_SCHEMA_VERSION,
            source: self.source.clone(),
            tracks: self.index.len(),
            playlists: count(&self.playlist_tree, PlaylistKind::Playlist),
            folders: count(&self.playlist_tree, PlaylistKind::Folder),
            smart_playlists: count(&self.playlist_tree, PlaylistKind::Smart),
            histories: count(&self.history_tree, PlaylistKind::Playlist),
            provenance: LibraryProvenance::current(),
        }
    }

    /// One page of tracks: search, sort and paging as `query` says.
    pub fn tracks(&self, query: &TrackQuery) -> Result<TrackPage, LibraryError> {
        self.query_tracks(query)
    }

    /// One track's details.
    pub fn track(&self, id: &str) -> Result<TrackDetails, LibraryError> {
        self.track_details(id)
    }

    /// [`Self::track`] for many ids, in input order, never stopping at an
    /// unknown one.
    pub fn tracks_by_id<'a>(
        &'a self,
        ids: &'a [String],
    ) -> impl Iterator<Item = TrackOutcome> + 'a {
        ids.iter().map(|id| match self.track(id) {
            Ok(details) => TrackOutcome::Found(details),
            Err(e) => TrackOutcome::Failed(LookupFailure {
                schema_version: LIBRARY_SCHEMA_VERSION,
                id: id.clone(),
                error: e.info(),
            }),
        })
    }

    /// The playlist tree, depth first, siblings by position.
    #[must_use]
    pub fn playlists(&self, with_tracks: bool) -> Vec<PlaylistNode> {
        playlists::present(&self.playlist_tree, with_tracks)
    }

    /// The history tree, depth first, siblings by position.
    #[must_use]
    pub fn histories(&self, with_tracks: bool) -> Vec<PlaylistNode> {
        playlists::present(&self.history_tree, with_tracks)
    }
}

/// Every live track's raw `Analysed`.
fn read_analysed(db: &rbl_db::Library) -> Result<HashMap<u64, i64>, LibraryError> {
    let unreadable =
        |e: String| LibraryError::Unreadable(format!("cannot read the library copy: {e}"));
    guard("reading analysis state", || {
        let mut statement = db
            .connection()
            .prepare(
                "SELECT CAST(ID AS INTEGER), CAST(Analysed AS INTEGER) FROM djmdContent \
                 WHERE rb_local_deleted = 0",
            )
            .map_err(|e| e.to_string())?;
        let rows = statement
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))
            .map_err(|e| e.to_string())?;
        let mut out = HashMap::new();
        for row in rows {
            let (id, analysed) = row.map_err(|e| e.to_string())?;
            if let Ok(id) = u64::try_from(id) {
                out.insert(id, analysed);
            }
        }
        Ok::<_, String>(out)
    })?
    .map_err(unreadable)
}
