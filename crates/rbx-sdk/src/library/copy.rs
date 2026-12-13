//! `LibraryCopy`: a private temp copy of a `master.db`, opened read-only.
//!
//! The copy rule lives in `docs/library.md`: the file given is only ever read
//! as bytes; the library is opened on a private copy (with any `-wal`, `-shm`
//! and `-journal` beside it), because a read-only open of a database with a
//! hot journal escalates to a recovery open that must never reach a file we
//! were handed. The installed library is refused.

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use tempfile::TempDir;

use super::edit::{CueChange, CueCheck, RowSnapshot, TableDump};
use super::model::{
    ColorChoice, CueInfo, LibraryInfo, LibraryOptions, LibraryProvenance, LocalTrackOutcome,
    LookupFailure, MyTagCategory, PathCheckOptions, PathReport, PlaylistNode, TrackDetails,
    TrackOutcome, TrackPage,
};
use super::open::{self, guard};
use super::query::TrackQuery;
use super::tracks::color_shown;
use super::{cues, edit, lookup, my_tags, paths, playlists};
use crate::error::LibraryError;
use crate::path_map::normalize;
use crate::version::LIBRARY_SCHEMA_VERSION;

/// A library copy: the temp folder, the open copy and the loaded index.
///
/// Field order is drop order: the connection closes before the folder is
/// removed. `Debug` is written by hand: upstream's derived one prints the
/// database passphrase.
pub struct LibraryCopy {
    pub(crate) db: rbl_db::Library,
    pub(crate) index: rbl_index::Library,
    pub(crate) options: LibraryOptions,
    /// The path given.
    pub(super) source: String,
    /// The path given, as given: the USB export's share folder and folder
    /// guard are beside it (`usb`).
    pub(crate) source_path: PathBuf,
    /// `djmdContent.Analysed` as stored, by track id: the index keeps only
    /// whether it is non-zero, and the analysis lock is a bit in it.
    pub(super) analysed_raw: HashMap<u64, i64>,
    /// Live rows whose id is not a number (upstream's index reads each as
    /// 0): `unaddressable_tracks`.
    unaddressable: usize,
    /// Built on first use: opening and listing tracks evaluates no smart
    /// playlist.
    playlist_tree: OnceLock<Vec<PlaylistNode>>,
    history_tree: OnceLock<Vec<PlaylistNode>>,
    /// The playlists' names and paths only (no members), for a track's
    /// `playlists`.
    outline: OnceLock<Vec<PlaylistNode>>,
    /// Normalised library path to the rows that have it, for the lookup by
    /// local path. Built on the first lookup; a row whose path is empty (or
    /// normalises to nothing) is not in it.
    by_library_path: OnceLock<HashMap<String, Vec<u32>>>,
    /// The My Tag catalog, read on first use. A failed read is not kept:
    /// the next use reads again.
    my_tag_catalog: OnceLock<Vec<MyTagCategory>>,
    dir: TempDir,
}

impl fmt::Debug for LibraryCopy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LibraryCopy")
            .field("source", &self.source)
            .field("tracks", &self.index.len())
            .field("temp_folder", &self.dir.path())
            .finish_non_exhaustive()
    }
}

impl LibraryCopy {
    /// Copies `source` (and any `-wal`, `-shm`, `-journal` beside it) into a
    /// private temp folder and opens that copy read-only. Refuses the
    /// installed library.
    pub fn open(source: &Path, options: &LibraryOptions) -> Result<Self, LibraryError> {
        let installed = open::detect_installed()?;
        Self::open_with(source, options, &installed)
    }

    /// [`Self::open`] with the installed library's paths given, so a test can
    /// name one without touching the environment.
    pub(crate) fn open_with(
        source: &Path,
        options: &LibraryOptions,
        installed: &[PathBuf],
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
        let (analysed_raw, unaddressable) = read_analysed(&db)?;
        Ok(Self {
            db,
            index,
            options: options.clone(),
            source: source.display().to_string(),
            source_path: source.to_path_buf(),
            analysed_raw,
            unaddressable,
            playlist_tree: OnceLock::new(),
            history_tree: OnceLock::new(),
            outline: OnceLock::new(),
            by_library_path: OnceLock::new(),
            my_tag_catalog: OnceLock::new(),
            dir,
        })
    }

    /// The copy's private temp folder (mode 0700, removed with the copy).
    #[cfg_attr(not(feature = "rekordbox"), allow(dead_code))]
    pub(crate) fn private_dir(&self) -> &Path {
        self.dir.path()
    }

    /// How many live tracks have an id that is not a number. Normally 0.
    ///
    /// Upstream's index reads such an id as 0, so the reads cannot address
    /// the track: [`Self::track`] cannot fetch it, and a lookup by local
    /// path that lands on one is refused (`UnaddressableTrack`). The track
    /// still counts in [`Self::info`]. Counted once, at open. SQLite does
    /// not mind such an id: [`Self::quick_check`] does not see it.
    #[must_use]
    pub fn unaddressable_tracks(&self) -> usize {
        self.unaddressable
    }

    /// The old name of [`Self::unaddressable_tracks`], kept so callers of
    /// it still build.
    #[doc(hidden)]
    #[deprecated(note = "use `unaddressable_tracks`")]
    #[must_use]
    pub fn unparsed_ids(&self) -> usize {
        self.unaddressable_tracks()
    }

    // A panic in upstream's tree code is caught; the tree is then empty.
    fn playlist_nodes(&self) -> &[PlaylistNode] {
        self.playlist_tree.get_or_init(|| {
            guard("building the playlist tree", || {
                playlists::build(&self.index, false, true)
            })
            .unwrap_or_default()
        })
    }

    fn history_nodes(&self) -> &[PlaylistNode] {
        self.history_tree.get_or_init(|| {
            guard("building the history tree", || {
                playlists::build(&self.index, true, true)
            })
            .unwrap_or_default()
        })
    }

    /// Playlists with their paths, without evaluating any of them.
    pub(super) fn playlist_outline(&self) -> &[PlaylistNode] {
        self.outline.get_or_init(|| {
            guard("building the playlist outline", || {
                playlists::build(&self.index, false, false)
            })
            .unwrap_or_default()
        })
    }

    /// The rows of each library path: the key is the path in normal form
    /// (`path_map::normalize`), the rows are in collection order. Several
    /// rows under one key are tracks that share a library path. A row whose
    /// library path is empty, or normalises to nothing (`.`), has no key: it
    /// names no file. Built on first use.
    pub(super) fn rows_by_library_path(&self) -> Result<&HashMap<String, Vec<u32>>, LibraryError> {
        if let Some(built) = self.by_library_path.get() {
            return Ok(built);
        }
        let built = guard("indexing the library paths", || {
            let mut rows: HashMap<String, Vec<u32>> = HashMap::new();
            for at in 0..self.index.len() {
                let key = normalize(self.index.folder_path.get(at));
                if let (false, Ok(row)) = (key.is_empty(), u32::try_from(at)) {
                    rows.entry(key).or_default().push(row);
                }
            }
            rows
        })?;
        Ok(self.by_library_path.get_or_init(|| built))
    }

    /// The My Tag catalog ([`Self::my_tags`]), read on first use and kept:
    /// the copy does not change, so every later use, a track's
    /// `my_tags` included, names the tags from the same read.
    pub(super) fn my_tag_catalog(&self) -> Result<&[MyTagCategory], LibraryError> {
        if let Some(built) = self.my_tag_catalog.get() {
            return Ok(built);
        }
        let built = my_tags::catalog(&self.db)?;
        Ok(self.my_tag_catalog.get_or_init(|| built))
    }

    /// The private temp folder this copy lives in. For tests: it proves the
    /// folder is private and that dropping the copy removes it.
    #[doc(hidden)]
    #[must_use]
    pub fn temp_folder(&self) -> &Path {
        self.dir.path()
    }

    /// Counts of what the library holds: plain playlists, folders, smart
    /// playlists, and history sessions (not history folders). Read from the
    /// lists' own attributes: no smart playlist is evaluated.
    #[must_use]
    pub fn info(&self) -> LibraryInfo {
        let (playlists, folders, smart) = {
            let list = self.index.playlists();
            let folders = (0..list.len()).filter(|&i| list.is_folder(i)).count();
            let smart = (0..list.len()).filter(|&i| list.is_smart(i)).count();
            (list.len() - folders - smart, folders, smart)
        };
        let histories = {
            let list = self.index.histories();
            (0..list.len()).filter(|&i| !list.is_folder(i)).count()
        };
        LibraryInfo {
            schema_version: LIBRARY_SCHEMA_VERSION,
            source: self.source.clone(),
            tracks: self.index.len(),
            playlists,
            folders,
            smart_playlists: smart,
            histories,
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

    /// The track whose file is at `local_path`: the path map backwards
    /// (`PathMap::reverse`), then the library.
    ///
    /// `local_path` is taken as given and only normalised by its text
    /// (`path_map::normalize`): no working directory is joined (a head does
    /// that first, for a path `path_map::is_cwd_relative` says is one), no
    /// symlink is resolved and no file is touched, so a file that does not
    /// exist is still found. With no map, the path is matched as a library
    /// path.
    ///
    /// No track there is `UnknownLocalPath` (`not_found`). Several tracks
    /// there is `AmbiguousLocalPath`, and a track whose id is not a number is
    /// `UnaddressableTrack` (both `refused`): the lookup never guesses.
    pub fn track_by_local_path(&self, local_path: &Path) -> Result<TrackDetails, LibraryError> {
        lookup::track_by_local_path(self, local_path)
    }

    /// [`Self::track_by_local_path`] for many paths, in input order, never
    /// stopping at a failure. A failed outcome carries the library paths that
    /// were tried and, when the lookup was refused, the ids that matched.
    pub fn tracks_by_local_path<'a>(
        &'a self,
        paths: &'a [PathBuf],
    ) -> impl Iterator<Item = LocalTrackOutcome> + 'a {
        paths
            .iter()
            .map(move |path| lookup::local_outcome(self, path))
    }

    /// The whole collection against this copy's path map: which library
    /// prefixes the map covers and which it does not, and for the mapped
    /// tracks whether their local files are there. **Stat only**: no file or
    /// folder is opened, read or listed; unmapped tracks are never stat'ed.
    /// `options.stat_files = false` stats no mapped file or folder at all.
    ///
    /// Invalid options are `InvalidOptions` (a usage error;
    /// [`PathCheckOptions::validate`]). `PathReport.complete` is information
    /// only.
    pub fn check_paths(&self, options: &PathCheckOptions) -> Result<PathReport, LibraryError> {
        paths::check_paths(self, options)
    }

    /// The playlist tree, depth first, siblings by position.
    #[must_use]
    pub fn playlists(&self, with_tracks: bool) -> Vec<PlaylistNode> {
        playlists::present(self.playlist_nodes(), with_tracks)
    }

    /// The history tree, depth first, siblings by position.
    #[must_use]
    pub fn histories(&self, with_tracks: bool) -> Vec<PlaylistNode> {
        playlists::present(self.history_nodes(), with_tracks)
    }

    /// The library's key names, for an edit form's key list: the names an
    /// edit of the field `key` accepts (`edit_track`), each once, and no
    /// other.
    ///
    /// They are the edit's own read, the list a refused key edit names: the
    /// live `djmdKey` rows' names that upstream's writer can find, which
    /// takes the row named exactly as given, trimmed. So a NULL, empty or
    /// padded name is left out, and so is a deleted row's. In upstream's
    /// order, that of its app's key list: by each name's lowercase, a tie
    /// by the name itself. An empty table gives an empty list.
    pub fn key_names(&self) -> Result<Vec<String>, LibraryError> {
        edit::read::key_names(&self.db)
    }

    /// The colours a track can have, for an edit form's colour list: No
    /// Color (id 0, `name` `None`) first, then the eight colours in id
    /// order, 1 to 8. Upstream's app offers the same ids in the same order
    /// (its colour picker's `"0"` to `"8"`), and an edit of the field
    /// `color` accepts each id as its decimal text (`edit_track`).
    ///
    /// Each name is the one the library reads give a track of that colour
    /// (`TrackSummary::color`, through the same function): upstream's
    /// index's (`rbl_index::Library::color_name`), which upstream read from
    /// the library's `djmdColor` at open (`rbl_index::read_color_names`),
    /// so the library's own name where it has one, else rekordbox's stock
    /// one. Nothing is read here.
    #[must_use]
    pub fn colors(&self) -> Vec<ColorChoice> {
        let eight = self.index.color_names().len();
        (0..=eight)
            .filter_map(|id| u8::try_from(id).ok())
            .map(|id| ColorChoice {
                id,
                name: color_shown(&self.index, id),
            })
            .collect()
    }

    /// The My Tag catalog, for an edit form's My Tag list: the categories
    /// in their order, each with its tags in theirs, every one with its id
    /// and name as stored. Upstream's read
    /// (`rbl_db::export_info::my_tags`), grouped as upstream's app groups
    /// it for its Info tab: a row of `Attribute` 1 is a category, a row of
    /// `Attribute` 0 a tag of the category its `ParentID` names; a deleted
    /// row, a tag whose category is not listed and a row of any other
    /// `Attribute` are left out. Categories and tags each go by `Seq`, a
    /// tie by `ID`.
    ///
    /// Names are not unique, and nothing is merged: two tags of one name,
    /// also in one category, are two entries with their own ids, as
    /// upstream keeps them, and so are two categories of one name. An id
    /// names one tag; a head that takes a tag by `<category>/<name>` finds
    /// every entry with that category name and tag name, and refuses the
    /// name when it finds none or more than one.
    ///
    /// A library with no live category, or without the `djmdMyTag` table,
    /// gives an empty list. A read upstream fails is `Unreadable`.
    pub fn my_tags(&self) -> Result<Vec<MyTagCategory>, LibraryError> {
        self.my_tag_catalog().map(<[MyTagCategory]>::to_vec)
    }

    /// The ids of the My Tags the live track `id` has: the `MyTagID` of
    /// each live `djmdSongMyTag` row of the track, each once, in text order
    /// (`"10"` before `"9"`), as stored (read as text, NULL as empty).
    ///
    /// Unlike [`TrackDetails::my_tags`], which names only the tags the
    /// catalog lists, this gives **every live membership**: also one of a
    /// tag whose category is gone, of a deleted tag, or of an id
    /// `djmdMyTag` does not hold. They are the tags a My Tag edit starts
    /// from (`edit_my_tags`, its outcome's `before`): upstream's writer
    /// reads the same rows, and takes a tag by its own row alone. An id
    /// here that the catalog ([`Self::my_tags`]) does not list is either a
    /// live tag without a listed category, which an edit takes, or no live
    /// tag, which an edit refuses (`no My Tag <id>`).
    ///
    /// The SDK's own read of the private copy, with its errors surfaced: a
    /// read that fails is `Unreadable`, never "no tags" (upstream's details
    /// read gives the same ids for a well-formed library, but passes over
    /// what it cannot read). No live track with that id is `UnknownTrack`.
    /// A track with none has an empty list.
    pub fn track_my_tag_ids(&self, id: &str) -> Result<Vec<String>, LibraryError> {
        // The id as the library spells it: the index keys a row by its id
        // as a number, the memberships name it as text.
        let live = guard("looking up the track", || {
            self.index
                .row_of(id)
                .and_then(|row| self.index.ids.get(row as usize))
                .is_some_and(|found| found.to_string() == id)
        })?;
        if !live {
            return Err(LibraryError::UnknownTrack(id.to_string()));
        }
        edit::read::live_my_tag_ids(&self.db, id)
    }

    /// A track's cues, as upstream's app lists them in its cue panels
    /// (`track_cues`): its hot cues, memory cues and loops, in upstream's
    /// index order (by position, then by `Kind`), each with its id, the
    /// address a cue edit takes. [`TrackDetails::cues`] stays the counts.
    ///
    /// Upstream's reads: its index (`rbl_index::Library::cues_of`: id,
    /// position, end, kind, colours, the memory colour read as 0 to 7 or
    /// none) and each cue's comment (`rbl_db::details::cue_comments`); the
    /// loop's length in beats (`BeatLoopSize`, as stored) is the SDK's own
    /// read, which no read of upstream's gives. A hot colour is named by
    /// its place in upstream's app's picker (`Color 1` … `Color 16`) and
    /// given as upstream paints it (`rbl_anlz::cue_colour_drawn`). A cue
    /// whose id the index cannot read has an empty `id`: listed, not
    /// editable.
    ///
    /// No live track with that id (in its own decimal spelling) is
    /// `UnknownTrack`; a track with none has an empty list. A read that
    /// fails is `Unreadable`.
    pub fn cues(&self, track: &str) -> Result<Vec<CueInfo>, LibraryError> {
        cues::read(self, track)
    }

    /// One cue by its id (`CueInfo::id`, what a cue edit takes), with the
    /// id of its track: the cue as [`Self::cues`] lists it for that track.
    /// For a head that takes a cue id and needs its track (a dry run, a
    /// message), without listing every track's cues.
    ///
    /// The track is the one a cue edit finds for the cue, as upstream's
    /// writer finds it (`Writer::cue_owner`: the live `djmdCue` row with
    /// that `ID`, its `ContentID`). `None` when no cue the reads list has
    /// the id: an id the index cannot address (not a number from 1 below
    /// 2^32 in its own decimal spelling, `0` included), no live row with it,
    /// or a cue of a track that is not live. A cue edit refuses each of
    /// those (`not_found`).
    ///
    /// Reads only, on this private copy. A read that fails is `Unreadable`.
    pub fn cue(&self, id: &str) -> Result<Option<(String, CueInfo)>, LibraryError> {
        cues::read_one(self, id)
    }

    /// What a cue edit would do with `change` on this copy: the checks it
    /// makes before it writes, as a read, the same code, so a dry run and
    /// the edit cannot disagree (`docs/library.md`, *Cues*).
    ///
    /// They are upstream's app's rules, which live in its command layer
    /// and interface rather than in upstream's crates, so the SDK restates
    /// them, each with its source: a hot cue add on a pad that holds one is
    /// `pad_taken`; a memory add within 20 ms of a MEMORY entry is that
    /// entry ([`CueCheck::Matches`], nothing written), and with ten entries
    /// `memory_full`; a beat length other than `(n, 1)` or `(1, n)`, a
    /// colour outside the cue's list (memory 0 to 7, hot the picker's
    /// sixteen), a comment the app's one-line field cannot send (a line
    /// break, white space at either end), and a position (a loop's start)
    /// past the track's end (its `Length` and one second) are
    /// `invalid_value`;
    /// a pad move to the cue's own pad is [`CueCheck::Unchanged`]. A cue id
    /// the index cannot read, a cue no live row has, a cue of a track that
    /// is not live, and a track that is not live are `not_found`.
    ///
    /// Reads only. A read that fails is `Unreadable`; a refusal is
    /// [`CueCheck::WouldRefuse`], never an error.
    pub fn check_cue_change(&self, change: &CueChange) -> Result<CueCheck, LibraryError> {
        cues::check(&self.db, change)
    }

    /// One live track's raw columns that its details do not show
    /// (`FolderPath`, `FileNameL`, `rb_file_id`, `UUID`, `Analysed`,
    /// `AnalysisDataPath`, `ContentLink`, `AnalysisUpdated`,
    /// `TrackInfoUpdated`, `KeyID` and the key's name, `ImagePath`), read
    /// from this copy as stored: the read-back of an add
    /// (`docs/library-edits.md`). No live track with that id is
    /// `UnknownTrack`.
    pub fn row_snapshot(&self, id: &str) -> Result<RowSnapshot, LibraryError> {
        self.read_row_snapshot(id)
    }

    /// Every table of this copy (but SQLite's own) by name: its columns and
    /// every row as text, in key order. For the acceptance tooling, which
    /// diffs two libraries whole.
    #[doc(hidden)]
    pub fn tables(&self) -> Result<Vec<TableDump>, LibraryError> {
        self.read_tables()
    }

    /// SQLite's `PRAGMA quick_check` on this copy: whether the database file
    /// is consistent, as SQLite sees it. `["ok"]` when it finds nothing
    /// wrong; otherwise SQLite's report in its own words, one line per
    /// entry (problems in the b-trees come under a `*** in database main
    /// ***` heading line). SQLite stops after 100 problems.
    ///
    /// **What it checks**: the file's pages and b-trees. Every table and
    /// index b-tree is well formed, the rows of each rowid table are in key
    /// order, every page is used once (a page no tree reaches is
    /// `Page N: never used`), the free list is sound, every record is well
    /// formed, and no row breaks a `NOT NULL` constraint or holds a value
    /// its column's type rules out.
    ///
    /// **What it does not check**: the order of an index's entries, that
    /// each index's entries match its table's rows, and `UNIQUE`
    /// constraints (SQLite's slower `integrity_check` checks those);
    /// `CHECK` constraints (SQLite does not load them on a read-only open,
    /// which the copy is); and **nothing of rekordbox's own rules**. A
    /// library whose rows rekordbox would not accept (a playlist entry for a
    /// track that is gone, a track id that is not a number:
    /// [`Self::unaddressable_tracks`]) still says `["ok"]`.
    ///
    /// It runs on this private copy, decrypted, so it speaks of the file as
    /// it was copied: a library that was in use while it was copied may
    /// show problems that the library at rest does not have
    /// ([`library_in_use`](super::library_in_use)). A file too damaged to
    /// decrypt or to load never gets here: [`Self::open`] fails, as
    /// `unreadable`. A page that fails to decrypt during the check (its
    /// bytes changed) stops the check itself: that is `unreadable` too, not
    /// a line.
    ///
    /// The edits run it on a fresh copy after every write
    /// (`docs/library-edits.md`); [`check_library`](super::check_library)
    /// runs it beside the in-use read.
    pub fn quick_check(&self) -> Result<Vec<String>, LibraryError> {
        self.read_quick_check()
    }
}

/// Every live track's raw `Analysed` by id, and how many ids were not
/// numbers (read as 0, as the index does).
///
/// Read the way upstream's loader reads a numeric column (`rbl-index`
/// `load.rs`, `num`): NULL is 0, TEXT and REAL are parsed as a number and
/// truncated, a blob is 0. SQLite does the conversion here. A row with no id
/// is skipped, as the loader skips it.
fn read_analysed(db: &rbl_db::Library) -> Result<(HashMap<u64, i64>, usize), LibraryError> {
    let unreadable =
        |e: String| LibraryError::Unreadable(format!("cannot read the library copy: {e}"));
    guard("reading analysis state", || {
        let mut statement = db
            .connection()
            .prepare(
                "SELECT CAST(ID AS TEXT), \
                        CAST(CAST(COALESCE(Analysed, 0) AS REAL) AS INTEGER) \
                 FROM djmdContent WHERE rb_local_deleted = 0",
            )
            .map_err(|e| e.to_string())?;
        let rows = statement
            .query_map([], |r| {
                Ok((r.get::<_, Option<String>>(0)?, r.get::<_, i64>(1)?))
            })
            .map_err(|e| e.to_string())?;
        let mut out = HashMap::new();
        let mut unparsed = 0;
        for row in rows {
            let (id, analysed) = row.map_err(|e| e.to_string())?;
            let Some(id) = id else { continue };
            let parsed = id.parse::<u64>().ok();
            if parsed.is_none() {
                unparsed += 1;
            }
            out.insert(parsed.unwrap_or(0), analysed);
        }
        Ok::<_, String>((out, unparsed))
    })?
    .map_err(unreadable)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{fixture_library, LibrarySpec, FIXTURE_PASSPHRASE};

    fn open(spec: &LibrarySpec) -> (tempfile::TempDir, LibraryCopy) {
        let dir = tempfile::tempdir().unwrap();
        let master = fixture_library(dir.path(), spec).unwrap();
        let options = LibraryOptions {
            passphrase: Some(FIXTURE_PASSPHRASE.into()),
            ..LibraryOptions::default()
        };
        let copy = LibraryCopy::open(&master, &options).unwrap();
        (dir, copy)
    }

    #[test]
    fn rows_are_keyed_by_the_normalised_library_path() {
        let (_dir, copy) = open(&LibrarySpec::odd_paths());
        let rows = copy.rows_by_library_path().unwrap();
        // Every row is under the normal form of its path, alone; the row with
        // no path is under no key.
        let mut keyed = 0;
        for at in 0..copy.index.len() {
            let path = copy.index.folder_path.get(at);
            let row = u32::try_from(at).unwrap();
            if path.is_empty() {
                assert!(rows.values().all(|r| !r.contains(&row)), "row {at}");
            } else {
                assert_eq!(rows[&normalize(path)], [row], "{path}");
                keyed += 1;
            }
        }
        assert_eq!(keyed, 16);
        assert_eq!(rows.len(), 16);
        assert!(!rows.contains_key(""));
        // The odd rows, by the key a lookup would use.
        for key in [
            "/library-prefix/music/alpha/sunrise-groove.mp3",
            "C:/Music/Juliet/windows-track.wav",
            "no-slash.mp3",
            "/library-prefix/music/double/x.mp3",
            "/library-prefix/music/trailing",
        ] {
            assert_eq!(rows.get(key).map(Vec::len), Some(1), "{key}");
        }
        assert!(rows
            .keys()
            .any(|key| key.ends_with("/contents_1/odd/cloud.mp3")));
        // Built once.
        assert!(std::ptr::eq(rows, copy.rows_by_library_path().unwrap()));
    }

    #[test]
    fn rows_that_share_a_normal_form_share_a_key_in_collection_order() {
        let mut spec = LibrarySpec::default();
        // The first track's file again, written two other ways.
        for (id, title, path) in [
            (
                "10050",
                "Second Row",
                "/library-prefix/music//alpha/./sunrise-groove.mp3",
            ),
            (
                "10051",
                "Third Row",
                "/library-prefix/music/bravo/../alpha/sunrise-groove.mp3",
            ),
        ] {
            let mut t = spec.tracks[0].clone();
            t.id = id.into();
            t.title = title.into();
            t.path = path.into();
            t.cues.clear();
            spec.tracks.push(t);
        }
        let (_dir, copy) = open(&spec);
        let rows = copy.rows_by_library_path().unwrap();
        assert_eq!(
            rows["/library-prefix/music/alpha/sunrise-groove.mp3"],
            [0, 12, 13]
        );
        assert_eq!(rows.len(), 12);
    }
}
