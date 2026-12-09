//! Read-only SQL on a library copy for the edit surface: the read-back
//! (`row_snapshot`, `tables`, `quick_check`), what an add reads before it
//! writes (live paths, key rows, the stored drives), what an edit reads
//! before and after its write (one column as stored, the key names, which
//! `LibraryCopy::key_names` gives too), what a delete reads before and
//! after (the raw row, the playlist entries of a track and of a playlist),
//! and what a playlist edit reads (the tree's rows, a node's children, a
//! playlist's entry rows and those upstream cannot read, the entries' and
//! the tracks' marks, the update counter, the tree as the reads show it). A
//! My Tag edit reads a track's `djmdSongMyTag` rows and the update counter,
//! each given tag's highest number and the other tracks' rows in four
//! values; `LibraryCopy::track_my_tag_ids` reads a track's live tag ids. A
//! cue edit reads a track's `djmdCue` rows column for column, the other
//! tracks' rows in four values (one a digest of every column), and the
//! update number upstream's next write takes.
//! Every write's read-back compares a mark of each table it is not expected
//! to change (`table_marks`). The copy's queries run on its own read-only
//! connection; an
//! edit's or a delete's before and after run on upstream's writer's
//! connection, between its writes. Every query only selects; nothing here
//! writes.

use super::model::{FieldValue, RowSnapshot, TableDump};
use super::names::{KeyRow, LibraryKeys};
use crate::error::LibraryError;
use crate::library::copy::LibraryCopy;
use crate::version::EDIT_SCHEMA_VERSION;

pub(super) fn unreadable(e: impl std::fmt::Display) -> LibraryError {
    LibraryError::Unreadable(format!("cannot read the library copy: {e}"))
}

/// Runs `$sql` with `$params` (an array or a tuple of values, `()` for none)
/// on `$conn` and gives every row as `$width` text values, NULL as `None`.
/// Every selected column must be text (`CAST(... AS TEXT)`). A macro so the
/// SQLite types are inferred, not named.
macro_rules! text_rows {
    ($conn:expr, $sql:expr, $params:expr, $width:expr) => {{
        let width: usize = $width;
        $crate::library::open::guard(
            "reading the library",
            || -> Result<Vec<Vec<Option<String>>>, $crate::error::LibraryError> {
                use $crate::library::edit::read::unreadable;
                let mut statement = $conn.prepare($sql).map_err(unreadable)?;
                let found = statement
                    .query_map($params, |r| {
                        let mut values = Vec::with_capacity(width);
                        for at in 0..width {
                            values.push(r.get::<_, Option<String>>(at)?);
                        }
                        Ok(values)
                    })
                    .map_err(unreadable)?;
                let mut out = Vec::new();
                for values in found {
                    out.push(values.map_err(unreadable)?);
                }
                Ok(out)
            },
        )
        .and_then(|inner| inner)
    }};
}
#[cfg(feature = "write")]
pub(crate) use text_rows;

/// A number column read as its text: an integer, or a real with no
/// fraction; anything else (NULL, other text) is `None`.
fn number(text: Option<&String>) -> Option<i64> {
    let text = text?.trim();
    text.parse::<i64>().ok().or_else(|| {
        let real: f64 = text.parse().ok()?;
        #[allow(clippy::cast_possible_truncation)]
        let whole = real as i64;
        // Exact on purpose: only a real with no fraction is a number here.
        #[allow(clippy::cast_precision_loss, clippy::float_cmp)]
        (real.is_finite() && whole as f64 == real).then_some(whole)
    })
}

/// An SQL identifier, quoted.
fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// The value at `at`, owned.
fn text(values: &[Option<String>], at: usize) -> Option<String> {
    values.get(at).cloned().flatten()
}

impl LibraryCopy {
    /// [`LibraryCopy::row_snapshot`].
    pub(in crate::library) fn read_row_snapshot(
        &self,
        id: &str,
    ) -> Result<RowSnapshot, LibraryError> {
        row_snapshot(&self.db, id)
    }

    /// [`LibraryCopy::tables`].
    pub(in crate::library) fn read_tables(&self) -> Result<Vec<TableDump>, LibraryError> {
        let conn = self.db.connection();
        let names = text_rows!(
            conn,
            "SELECT CAST(name AS TEXT) FROM sqlite_master \
             WHERE type = 'table' AND name NOT LIKE 'sqlite\\_%' ESCAPE '\\' ORDER BY name",
            (),
            1
        )?;
        let mut out = Vec::with_capacity(names.len());
        for name in names.into_iter().filter_map(|row| text(&row, 0)) {
            // cid, name, pk: the columns in table order, the key's columns
            // in key order.
            let info = text_rows!(
                conn,
                &format!(
                    "SELECT CAST(cid AS TEXT), CAST(name AS TEXT), CAST(pk AS TEXT) \
                     FROM pragma_table_info({})",
                    quote_literal(&name)
                ),
                (),
                3
            )?;
            let columns: Vec<String> = info.iter().filter_map(|row| text(row, 1)).collect();
            let mut key: Vec<(i64, String)> = info
                .iter()
                .filter_map(|row| Some((number(row[2].as_ref())?, text(row, 1)?)))
                .filter(|(pk, _)| *pk > 0)
                .collect();
            key.sort();
            let order = if key.is_empty() {
                "rowid".to_string()
            } else {
                key.iter()
                    .map(|(_, column)| quoted(column))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            let select = columns
                .iter()
                .map(|column| {
                    let c = quoted(column);
                    format!(
                        "CASE typeof({c}) WHEN 'blob' THEN 'x''' || hex({c}) || '''' \
                         ELSE CAST({c} AS TEXT) END"
                    )
                })
                .collect::<Vec<_>>()
                .join(", ");
            let rows = if columns.is_empty() {
                Vec::new()
            } else {
                text_rows!(
                    conn,
                    &format!("SELECT {select} FROM {} ORDER BY {order}", quoted(&name)),
                    (),
                    columns.len()
                )?
            };
            out.push(TableDump {
                name,
                columns,
                rows,
            });
        }
        Ok(out)
    }

    /// [`LibraryCopy::quick_check`]. SQLite gives the problems of one
    /// b-tree pass as one row of several lines (under a `*** in database
    /// main ***` heading), and each other problem as a row: the rows are
    /// split into lines, in order, empty lines dropped.
    pub(in crate::library) fn read_quick_check(&self) -> Result<Vec<String>, LibraryError> {
        let found = text_rows!(
            self.db.connection(),
            "SELECT CAST(quick_check AS TEXT) FROM pragma_quick_check",
            (),
            1
        )?;
        Ok(found
            .into_iter()
            .filter_map(|row| text(&row, 0))
            .flat_map(|row| {
                row.lines()
                    .filter(|line| !line.is_empty())
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .collect())
    }

    /// Every live row's id and `FolderPath` (NULL as empty), in collection
    /// order.
    #[cfg_attr(not(feature = "write"), allow(dead_code))]
    pub(in crate::library) fn live_folder_paths(
        &self,
    ) -> Result<Vec<(String, String)>, LibraryError> {
        let found = text_rows!(
            self.db.connection(),
            "SELECT CAST(ID AS TEXT), CAST(FolderPath AS TEXT) FROM djmdContent \
             WHERE rb_local_deleted = 0 ORDER BY rowid",
            (),
            2
        )?;
        Ok(found
            .into_iter()
            .filter_map(|row| Some((text(&row, 0)?, text(&row, 1).unwrap_or_default())))
            .collect())
    }

    /// The live `djmdKey` rows with how many live tracks use each.
    #[cfg_attr(not(feature = "write"), allow(dead_code))]
    pub(in crate::library) fn key_rows(&self) -> Result<LibraryKeys, LibraryError> {
        let found = text_rows!(
            self.db.connection(),
            "SELECT CAST(k.ID AS TEXT), CAST(k.ScaleName AS TEXT), CAST(COUNT(c.ID) AS TEXT) \
             FROM djmdKey k \
             LEFT JOIN djmdContent c ON c.KeyID = k.ID AND c.rb_local_deleted = 0 \
             WHERE k.rb_local_deleted = 0 GROUP BY k.ID ORDER BY k.ID",
            (),
            3
        )?;
        Ok(LibraryKeys {
            rows: found
                .into_iter()
                .filter_map(|row| {
                    Some(KeyRow {
                        id: text(&row, 0)?,
                        name: text(&row, 1).unwrap_or_default(),
                        tracks: number(row[2].as_ref())
                            .and_then(|n| u64::try_from(n).ok())
                            .unwrap_or(0),
                    })
                })
                .collect(),
        })
    }

    /// `djmdProperty`'s `BaseDBDrive` and `CurrentDBDrive` as stored (the
    /// first row; empty values are `None`).
    #[cfg_attr(not(feature = "write"), allow(dead_code))]
    pub(in crate::library) fn stored_drives(
        &self,
    ) -> Result<(Option<String>, Option<String>), LibraryError> {
        let found = text_rows!(
            self.db.connection(),
            "SELECT CAST(BaseDBDrive AS TEXT), CAST(CurrentDBDrive AS TEXT) \
             FROM djmdProperty LIMIT 1",
            (),
            2
        )?;
        let non_empty = |v: Option<String>| v.filter(|s| !s.is_empty());
        Ok(found.first().map_or((None, None), |row| {
            (non_empty(text(row, 0)), non_empty(text(row, 1)))
        }))
    }
}

/// The raw columns of the live track `id` that its details do not show, on
/// any connection to the library (a copy's, or upstream's writer's). No
/// live track with that id is `UnknownTrack`.
pub(crate) fn row_snapshot(lib: &rbl_db::Library, id: &str) -> Result<RowSnapshot, LibraryError> {
    let found = text_rows!(
        lib.connection(),
        "SELECT CAST(c.FolderPath AS TEXT), CAST(c.FileNameL AS TEXT), \
                CAST(c.rb_file_id AS TEXT), CAST(c.UUID AS TEXT), \
                CAST(c.Analysed AS TEXT), CAST(c.AnalysisDataPath AS TEXT), \
                CAST(c.ContentLink AS TEXT), CAST(c.AnalysisUpdated AS TEXT), \
                CAST(c.TrackInfoUpdated AS TEXT), CAST(c.KeyID AS TEXT), \
                CAST(k.ScaleName AS TEXT), CAST(c.ImagePath AS TEXT) \
         FROM djmdContent c \
         LEFT JOIN djmdKey k ON k.ID = c.KeyID AND k.rb_local_deleted = 0 \
         WHERE c.ID = ?1 AND c.rb_local_deleted = 0",
        [id],
        12
    )?;
    let [row] = found.as_slice() else {
        return Err(if found.is_empty() {
            LibraryError::UnknownTrack(id.to_string())
        } else {
            LibraryError::Internal(format!("{} live rows have the id `{id}`", found.len()))
        });
    };
    Ok(RowSnapshot {
        schema_version: EDIT_SCHEMA_VERSION,
        id: id.to_string(),
        folder_path: text(row, 0),
        file_name_l: text(row, 1),
        rb_file_id: text(row, 2),
        uuid: text(row, 3),
        analysed: number(row[4].as_ref()),
        analysis_data_path: text(row, 5),
        content_link: number(row[6].as_ref()),
        analysis_updated: number(row[7].as_ref()),
        track_info_updated: number(row[8].as_ref()),
        key_id: text(row, 9),
        key_name: text(row, 10),
        image_path: text(row, 11),
    })
}

/// One live playlist entry (`djmdSongPlaylist`), as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PlaylistEntry {
    /// The entry's own id.
    pub id: String,
    pub playlist_id: String,
    pub content_id: String,
    /// `TrackNo`: `None` for NULL or a value that is not a number.
    pub track_no: Option<i64>,
}

fn playlist_entries(rows: Vec<Vec<Option<String>>>) -> Vec<PlaylistEntry> {
    rows.into_iter()
        .map(|row| PlaylistEntry {
            id: text(&row, 0).unwrap_or_default(),
            playlist_id: text(&row, 1).unwrap_or_default(),
            content_id: text(&row, 2).unwrap_or_default(),
            track_no: number(row[3].as_ref()),
        })
        .collect()
}

/// The live playlist entries of the track `id` (its id as stored), on any
/// connection to the library, by playlist, then number.
#[cfg_attr(not(feature = "write"), allow(dead_code))]
pub(crate) fn entries_of_track(
    lib: &rbl_db::Library,
    id: &str,
) -> Result<Vec<PlaylistEntry>, LibraryError> {
    let found = text_rows!(
        lib.connection(),
        "SELECT CAST(ID AS TEXT), CAST(PlaylistID AS TEXT), CAST(ContentID AS TEXT), \
                CAST(TrackNo AS TEXT) \
         FROM djmdSongPlaylist WHERE ContentID = ?1 AND rb_local_deleted = 0 \
         ORDER BY PlaylistID, TrackNo, ID",
        [id],
        4
    )?;
    Ok(playlist_entries(found))
}

/// Every live entry of the playlist `playlist_id`, on any connection to the
/// library, by number (ties by the entry's id).
#[cfg_attr(not(feature = "write"), allow(dead_code))]
pub(crate) fn entries_of_playlist(
    lib: &rbl_db::Library,
    playlist_id: &str,
) -> Result<Vec<PlaylistEntry>, LibraryError> {
    let found = text_rows!(
        lib.connection(),
        "SELECT CAST(ID AS TEXT), CAST(PlaylistID AS TEXT), CAST(ContentID AS TEXT), \
                CAST(TrackNo AS TEXT) \
         FROM djmdSongPlaylist WHERE PlaylistID = ?1 AND rb_local_deleted = 0 \
         ORDER BY TrackNo, ID",
        [playlist_id],
        4
    )?;
    Ok(playlist_entries(found))
}

/// One `djmdPlaylist` row as stored, live or not: what a playlist edit
/// reads around upstream's call and compares in its read-back. Every
/// column as text, NULL as `None`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NodeRow {
    /// `rb_local_deleted = 0`, as upstream's writer asks it.
    pub live: bool,
    pub seq: Option<String>,
    pub name: Option<String>,
    /// SQLite's type of `Name` (`text`, `null`, `blob`, ...).
    pub name_type: Option<String>,
    pub attribute: Option<String>,
    /// SQLite's type of `Attribute` (`integer`, `null`, `text`, ...).
    pub attribute_type: Option<String>,
    pub parent: Option<String>,
    /// SQLite's type of `ParentID` (`text`, `null`, `blob`, ...).
    pub parent_type: Option<String>,
    pub deleted: Option<String>,
    pub usn: Option<String>,
    pub updated_at: Option<String>,
    pub image_path: Option<String>,
    pub smart_list: Option<String>,
    /// `UUID`, `rb_data_status`, `rb_local_data_status`, `rb_local_synced`,
    /// `usn`, `created_at`: what no rename, renumbering or delete writes.
    pub rest: Vec<Option<String>>,
}

/// Every `djmdPlaylist` row, live or not, by its `ID` as text, on any
/// connection to the library. A row with no `ID` is left out: neither
/// upstream's writer nor the library reads can address it.
#[cfg_attr(not(feature = "write"), allow(dead_code))]
pub(crate) fn tree_rows(
    lib: &rbl_db::Library,
) -> Result<std::collections::BTreeMap<String, NodeRow>, LibraryError> {
    let found = text_rows!(
        lib.connection(),
        "SELECT CAST(ID AS TEXT), CAST(rb_local_deleted = 0 AS TEXT), CAST(Seq AS TEXT), \
                CAST(Name AS TEXT), typeof(Name), CAST(Attribute AS TEXT), typeof(Attribute), \
                CAST(ParentID AS TEXT), typeof(ParentID), CAST(rb_local_deleted AS TEXT), \
                CAST(rb_local_usn AS TEXT), CAST(updated_at AS TEXT), CAST(ImagePath AS TEXT), \
                CAST(SmartList AS TEXT), CAST(UUID AS TEXT), CAST(rb_data_status AS TEXT), \
                CAST(rb_local_data_status AS TEXT), CAST(rb_local_synced AS TEXT), \
                CAST(usn AS TEXT), CAST(created_at AS TEXT) \
         FROM djmdPlaylist",
        (),
        20
    )?;
    Ok(found
        .into_iter()
        .filter_map(|row| {
            let id = text(&row, 0)?;
            Some((
                id,
                NodeRow {
                    live: row[1].as_deref() == Some("1"),
                    seq: text(&row, 2),
                    name: text(&row, 3),
                    name_type: text(&row, 4),
                    attribute: text(&row, 5),
                    attribute_type: text(&row, 6),
                    parent: text(&row, 7),
                    parent_type: text(&row, 8),
                    deleted: text(&row, 9),
                    usn: text(&row, 10),
                    updated_at: text(&row, 11),
                    image_path: text(&row, 12),
                    smart_list: text(&row, 13),
                    rest: row[14..].to_vec(),
                },
            ))
        })
        .collect())
}

/// One `djmdSongPlaylist` row as stored, live or not: what a playlist
/// delete reads before and after it tombstones the row, and a member edit
/// before and after it adds, tombstones or numbers rows. Every column as
/// text, NULL as `None`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EntryRow {
    /// `rb_local_deleted = 0`, as upstream's writer asks it.
    pub live: bool,
    pub playlist_id: Option<String>,
    pub content_id: Option<String>,
    pub track_no: Option<String>,
    pub deleted: Option<String>,
    pub usn: Option<String>,
    pub updated_at: Option<String>,
    /// `UUID`, `rb_data_status`, `rb_local_data_status`, `rb_local_synced`,
    /// `usn`, `created_at`: what a delete, a remove or a reorder does not
    /// write.
    pub rest: Vec<Option<String>>,
}

/// Every `djmdSongPlaylist` row of the playlist `playlist_id`, live or
/// not, by its `ID` as text, on any connection to the library. A row with
/// no `ID` is left out.
#[cfg_attr(not(feature = "write"), allow(dead_code))]
pub(crate) fn entry_rows(
    lib: &rbl_db::Library,
    playlist_id: &str,
) -> Result<std::collections::BTreeMap<String, EntryRow>, LibraryError> {
    let found = text_rows!(
        lib.connection(),
        "SELECT CAST(ID AS TEXT), CAST(rb_local_deleted = 0 AS TEXT), CAST(PlaylistID AS TEXT), \
                CAST(ContentID AS TEXT), CAST(TrackNo AS TEXT), CAST(rb_local_deleted AS TEXT), \
                CAST(rb_local_usn AS TEXT), CAST(updated_at AS TEXT), CAST(UUID AS TEXT), \
                CAST(rb_data_status AS TEXT), CAST(rb_local_data_status AS TEXT), \
                CAST(rb_local_synced AS TEXT), CAST(usn AS TEXT), CAST(created_at AS TEXT) \
         FROM djmdSongPlaylist WHERE PlaylistID = ?1",
        [playlist_id],
        14
    )?;
    Ok(found
        .into_iter()
        .filter_map(|row| {
            let id = text(&row, 0)?;
            Some((
                id,
                EntryRow {
                    live: row[1].as_deref() == Some("1"),
                    playlist_id: text(&row, 2),
                    content_id: text(&row, 3),
                    track_no: text(&row, 4),
                    deleted: text(&row, 5),
                    usn: text(&row, 6),
                    updated_at: text(&row, 7),
                    rest: row[8..].to_vec(),
                },
            ))
        })
        .collect())
}

/// The entry rows of the playlist `playlist_id` that upstream's member
/// calls cannot read, on any connection to the library: a row whose `ID` is
/// not stored as text (live or not: a row with no text `ID` cannot be
/// addressed, by upstream's reads or by [`entry_rows`]), and a live row
/// whose `ContentID` is not text or whose `TrackNo` is not an integer
/// (upstream reads them as text and as a whole number, and fails on
/// anything else). Each as `ID` (its text, or `NULL`) with what is wrong,
/// by `ID`.
#[cfg_attr(not(feature = "write"), allow(dead_code))]
pub(crate) fn malformed_entries(
    lib: &rbl_db::Library,
    playlist_id: &str,
) -> Result<Vec<String>, LibraryError> {
    let found = text_rows!(
        lib.connection(),
        "SELECT COALESCE(CAST(ID AS TEXT), 'NULL'), typeof(ID), typeof(ContentID), \
                typeof(TrackNo), CAST(rb_local_deleted = 0 AS TEXT) \
         FROM djmdSongPlaylist WHERE PlaylistID = ?1 \
           AND (typeof(ID) != 'text' OR (rb_local_deleted = 0 \
                AND (typeof(ContentID) != 'text' OR typeof(TrackNo) != 'integer'))) \
         ORDER BY ID",
        [playlist_id],
        5
    )?;
    Ok(found
        .into_iter()
        .map(|row| {
            let at = |i: usize| text(&row, i).unwrap_or_default();
            let mut wrong = Vec::new();
            if at(1) != "text" {
                wrong.push(format!("ID {}", at(1)));
            }
            if at(4) == "1" {
                if at(2) != "text" {
                    wrong.push(format!("ContentID {}", at(2)));
                }
                if at(3) != "integer" {
                    wrong.push(format!("TrackNo {}", at(3)));
                }
            }
            format!("`{}` ({})", at(0), wrong.join(", "))
        })
        .collect())
}

/// The live children of `parent` (a node's `ID`, or upstream's `root`), on
/// any connection to the library, in upstream's order: by `Seq`, then by
/// `ID` (its `children_with_seq` and `move_to`). An `index` of a create
/// counts in this list.
#[cfg_attr(not(feature = "write"), allow(dead_code))]
pub(crate) fn children_of(
    lib: &rbl_db::Library,
    parent: &str,
) -> Result<Vec<String>, LibraryError> {
    let found = text_rows!(
        lib.connection(),
        "SELECT CAST(ID AS TEXT) FROM djmdPlaylist \
         WHERE ParentID = ?1 AND rb_local_deleted = 0 ORDER BY Seq, ID",
        [parent],
        1
    )?;
    Ok(found.into_iter().filter_map(|row| text(&row, 0)).collect())
}

/// `djmdSongPlaylist` in three numbers: what a playlist edit that writes no
/// track entry must leave as they were (and, by [`content_marks`],
/// `djmdContent`'s).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct EntryMarks {
    /// Every row, live or not.
    pub rows: u64,
    pub live: u64,
    /// The highest `rb_local_usn`. Upstream gives each row it writes a USN
    /// above every one in use, so a row above this was written since.
    pub top_usn: Option<i64>,
}

/// [`EntryMarks`] on any connection to the library.
#[cfg_attr(not(feature = "write"), allow(dead_code))]
pub(crate) fn entry_marks(lib: &rbl_db::Library) -> Result<EntryMarks, LibraryError> {
    marks_of(lib, "djmdSongPlaylist")
}

/// `djmdContent` in the three numbers of [`EntryMarks`] (every row, the live
/// ones, the highest `rb_local_usn`), on any connection to the library: what
/// an edit that writes no track must leave as they were.
#[cfg_attr(not(feature = "write"), allow(dead_code))]
pub(crate) fn content_marks(lib: &rbl_db::Library) -> Result<EntryMarks, LibraryError> {
    marks_of(lib, "djmdContent")
}

/// A table's rows, live rows and highest `rb_local_usn`. `table` is one of
/// the SDK's own names, never input.
#[cfg_attr(not(feature = "write"), allow(dead_code))]
fn marks_of(lib: &rbl_db::Library, table: &'static str) -> Result<EntryMarks, LibraryError> {
    let found = text_rows!(
        lib.connection(),
        &format!(
            "SELECT CAST(COUNT(*) AS TEXT), \
                    CAST(COALESCE(SUM(rb_local_deleted = 0), 0) AS TEXT), \
                    CAST(MAX(rb_local_usn) AS TEXT) \
             FROM {}",
            quoted(table)
        ),
        (),
        3
    )?;
    let row = found.first().cloned().unwrap_or_default();
    let count = |at: usize| {
        number(row.get(at).and_then(Option::as_ref))
            .and_then(|n| u64::try_from(n).ok())
            .ok_or_else(|| LibraryError::Internal(format!("{table} cannot be counted")))
    };
    let top_usn = match row.get(2).cloned().flatten() {
        None => None,
        Some(text) => Some(number(Some(&text)).ok_or_else(|| {
            LibraryError::Internal(format!(
                "{table}'s highest rb_local_usn `{text}` is not a whole number"
            ))
        })?),
    };
    Ok(EntryMarks {
        rows: count(0)?,
        live: count(1)?,
        top_usn,
    })
}

/// The `djmdContent` rows whose `rb_local_usn` is above `top_usn` (every
/// row with one, for `None`), by `ID`: the tracks written since
/// [`content_marks`] gave it.
#[cfg_attr(not(feature = "write"), allow(dead_code))]
pub(crate) fn content_written_since(
    lib: &rbl_db::Library,
    top_usn: Option<i64>,
) -> Result<Vec<String>, LibraryError> {
    let found = text_rows!(
        lib.connection(),
        "SELECT CAST(ID AS TEXT) FROM djmdContent \
         WHERE rb_local_usn IS NOT NULL AND (?1 IS NULL OR rb_local_usn > ?1) ORDER BY ID",
        [top_usn],
        1
    )?;
    Ok(found.into_iter().filter_map(|row| text(&row, 0)).collect())
}

/// Every column of the live track `id`'s `djmdContent` row, by name, as
/// stored: a value as its type and text (`integer:7`, `text:abc`, `real:1.5`,
/// a blob as `blob:<hex>`), NULL as `None`; on any connection to the
/// library. What a write that changes a few columns compares the rest by.
/// No live track with that id is `UnknownTrack`.
#[cfg_attr(not(feature = "write"), allow(dead_code))]
pub(crate) fn content_row(
    lib: &rbl_db::Library,
    id: &str,
) -> Result<std::collections::BTreeMap<String, Option<String>>, LibraryError> {
    let conn = lib.connection();
    let columns: Vec<String> = text_rows!(
        conn,
        "SELECT CAST(name AS TEXT) FROM pragma_table_info('djmdContent') ORDER BY cid",
        (),
        1
    )?
    .into_iter()
    .filter_map(|row| text(&row, 0))
    .collect();
    if columns.is_empty() {
        return Err(LibraryError::Internal("djmdContent has no columns".into()));
    }
    let select = columns
        .iter()
        .map(|column| {
            let c = quoted(column);
            format!(
                "CASE typeof({c}) WHEN 'null' THEN NULL \
                 WHEN 'blob' THEN 'blob:' || hex({c}) \
                 ELSE typeof({c}) || ':' || CAST({c} AS TEXT) END"
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    let found = text_rows!(
        conn,
        &format!("SELECT {select} FROM djmdContent WHERE ID = ?1 AND rb_local_deleted = 0"),
        [id],
        columns.len()
    )?;
    let [row] = found.as_slice() else {
        return Err(if found.is_empty() {
            LibraryError::UnknownTrack(id.to_string())
        } else {
            LibraryError::Internal(format!("{} live rows have the id `{id}`", found.len()))
        });
    };
    Ok(columns.into_iter().zip(row.iter().cloned()).collect())
}

/// Every row of `table` (one of the SDK's own names, never input), every
/// column by name as stored, as [`content_row`] gives them (`integer:7`,
/// `text:abc`, NULL as `None`), by the row's `rowid`, on any connection to
/// the library: what a reload compares the lookup tables by, row for row.
#[cfg_attr(not(feature = "write"), allow(dead_code))]
pub(crate) fn table_rows(
    lib: &rbl_db::Library,
    table: &'static str,
) -> Result<
    std::collections::BTreeMap<i64, std::collections::BTreeMap<String, Option<String>>>,
    LibraryError,
> {
    let conn = lib.connection();
    let columns: Vec<String> = text_rows!(
        conn,
        &format!(
            "SELECT CAST(name AS TEXT) FROM pragma_table_info({}) ORDER BY cid",
            quote_literal(table)
        ),
        (),
        1
    )?
    .into_iter()
    .filter_map(|row| text(&row, 0))
    .collect();
    if columns.is_empty() {
        return Err(LibraryError::Internal(format!("{table} has no columns")));
    }
    let select = columns
        .iter()
        .map(|column| {
            let c = quoted(column);
            format!(
                "CASE typeof({c}) WHEN 'null' THEN NULL \
                 WHEN 'blob' THEN 'blob:' || hex({c}) \
                 ELSE typeof({c}) || ':' || CAST({c} AS TEXT) END"
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    let found = text_rows!(
        conn,
        &format!(
            "SELECT CAST(rowid AS TEXT), {select} FROM {} ORDER BY rowid",
            quoted(table)
        ),
        (),
        columns.len() + 1
    )?;
    let mut out = std::collections::BTreeMap::new();
    for row in found {
        let rowid = number(row[0].as_ref())
            .ok_or_else(|| LibraryError::Internal(format!("{table} has a row without a rowid")))?;
        let values = columns
            .iter()
            .cloned()
            .zip(row[1..].iter().cloned())
            .collect();
        out.insert(rowid, values);
    }
    Ok(out)
}

/// The `djmdSongPlaylist` rows whose `rb_local_usn` is above `top_usn`
/// (every row with one, for `None`), by `ID`: the rows written since
/// [`entry_marks`] gave it.
#[cfg_attr(not(feature = "write"), allow(dead_code))]
pub(crate) fn entries_written_since(
    lib: &rbl_db::Library,
    top_usn: Option<i64>,
) -> Result<Vec<String>, LibraryError> {
    let found = text_rows!(
        lib.connection(),
        "SELECT CAST(ID AS TEXT) FROM djmdSongPlaylist \
         WHERE rb_local_usn IS NOT NULL AND (?1 IS NULL OR rb_local_usn > ?1) ORDER BY ID",
        [top_usn],
        1
    )?;
    Ok(found.into_iter().filter_map(|row| text(&row, 0)).collect())
}

/// The playlist tree as the library reads show it (`LibraryCopy::playlists`
/// without members), on any connection to the library: upstream's index
/// reads the tree (`rbl_index::reload_playlists`) and the reads' own code
/// builds it. On the writer's connection it is what the reads would show
/// of the session's state.
#[cfg_attr(not(feature = "write"), allow(dead_code))]
pub(crate) fn outline(
    lib: &rbl_db::Library,
) -> Result<Vec<crate::library::model::PlaylistNode>, LibraryError> {
    let lists = crate::library::open::guard("reading the playlist tree", || {
        rbl_index::reload_playlists(lib, &rbl_index::Library::default())
    })?
    .map_err(unreadable)?;
    let index = rbl_index::Library::default();
    index.set_playlists(lists);
    crate::library::open::guard("building the playlist tree", || {
        crate::library::playlists::build(&index, false, false)
    })
}

/// One `djmdContent` column of a live track as stored, and the row's
/// bookkeeping an unchanged edit must leave as it was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StoredColumn {
    /// Text, an integer, or `None` for NULL (a real or a blob as its text).
    pub value: Option<FieldValue>,
    pub rb_local_usn: Option<String>,
    pub updated_at: Option<String>,
}

/// `column` of the live track `id` as stored, on any connection to the
/// library (a copy's, or upstream's writer's). `column` is one of the
/// SDK's own names (`EditField::column`), never input.
#[cfg_attr(not(feature = "write"), allow(dead_code))]
pub(crate) fn stored_column(
    lib: &rbl_db::Library,
    id: &str,
    column: &'static str,
) -> Result<StoredColumn, LibraryError> {
    let c = quoted(column);
    let found = text_rows!(
        lib.connection(),
        &format!(
            "SELECT typeof({c}), CAST({c} AS TEXT), CAST(rb_local_usn AS TEXT), \
                    CAST(updated_at AS TEXT) \
             FROM djmdContent WHERE ID = ?1 AND rb_local_deleted = 0"
        ),
        [id],
        4
    )?;
    let [row] = found.as_slice() else {
        return Err(if found.is_empty() {
            LibraryError::UnknownTrack(id.to_string())
        } else {
            LibraryError::Internal(format!("{} live rows have the id `{id}`", found.len()))
        });
    };
    let value = match (row[0].as_deref(), text(row, 1)) {
        (Some("null") | None, _) | (_, None) => None,
        (Some("integer"), Some(v)) => Some(
            v.parse::<i64>()
                .map_or(FieldValue::Text(v), FieldValue::Integer),
        ),
        (_, Some(v)) => Some(FieldValue::Text(v)),
    };
    Ok(StoredColumn {
        value,
        rb_local_usn: text(row, 2),
        updated_at: text(row, 3),
    })
}

/// `Analysed` of the live track `id` as the library reads read it, on any
/// connection to the library: the expression of `LibraryCopy`'s
/// `read_analysed` (NULL is 0, text and a real are truncated to a whole
/// number), so its bit 7 is the track's `analysis.locked`. No live track
/// with that id is `UnknownTrack`.
#[cfg_attr(not(feature = "write"), allow(dead_code))]
pub(crate) fn analysed(lib: &rbl_db::Library, id: &str) -> Result<i64, LibraryError> {
    let found = text_rows!(
        lib.connection(),
        "SELECT CAST(CAST(CAST(COALESCE(Analysed, 0) AS REAL) AS INTEGER) AS TEXT) \
         FROM djmdContent WHERE ID = ?1 AND rb_local_deleted = 0",
        [id],
        1
    )?;
    let [row] = found.as_slice() else {
        return Err(if found.is_empty() {
            LibraryError::UnknownTrack(id.to_string())
        } else {
            LibraryError::Internal(format!("{} live rows have the id `{id}`", found.len()))
        });
    };
    text(row, 0)
        .and_then(|v| v.parse::<i64>().ok())
        .ok_or_else(|| LibraryError::Internal(format!("`Analysed` of {id} is not a number")))
}

/// One `djmdSongMyTag` row (a track's membership of a My Tag), as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SongMyTag {
    /// The row's own id.
    pub id: String,
    /// `MyTagID`: the tag.
    pub tag: String,
    /// `TrackNo`: `None` for NULL or a value that is not a number.
    pub track_no: Option<i64>,
    /// `rb_local_deleted = 0`, as upstream reads a live row.
    pub live: bool,
    pub rb_local_usn: Option<i64>,
    pub updated_at: Option<String>,
}

/// Every `djmdSongMyTag` row of the track `id` (its id as stored, as
/// upstream's My Tag calls match it), live and tombstoned, by row id, on any
/// connection to the library. A failed read is an error, never "no rows".
#[cfg_attr(not(feature = "write"), allow(dead_code))]
pub(crate) fn song_my_tags(
    lib: &rbl_db::Library,
    id: &str,
) -> Result<Vec<SongMyTag>, LibraryError> {
    let found = text_rows!(
        lib.connection(),
        "SELECT CAST(ID AS TEXT), CAST(MyTagID AS TEXT), CAST(TrackNo AS TEXT), \
                CAST((rb_local_deleted = 0) AS TEXT), CAST(rb_local_usn AS TEXT), \
                CAST(updated_at AS TEXT) \
         FROM djmdSongMyTag WHERE ContentID = ?1 ORDER BY ID",
        [id],
        6
    )?;
    Ok(found
        .into_iter()
        .map(|row| SongMyTag {
            id: text(&row, 0).unwrap_or_default(),
            tag: text(&row, 1).unwrap_or_default(),
            track_no: number(row[2].as_ref()),
            live: row[3].as_deref() == Some("1"),
            rb_local_usn: number(row[4].as_ref()),
            updated_at: text(&row, 5),
        })
        .collect())
}

/// The update counter, `agentRegistry.localUpdateCount`'s `int_1`, on any
/// connection to the library: `None` when the row is missing or its value
/// is not a number. Two rows is an error (upstream refuses to write then).
#[cfg_attr(not(feature = "write"), allow(dead_code))]
pub(crate) fn update_counter(lib: &rbl_db::Library) -> Result<Option<i64>, LibraryError> {
    let found = text_rows!(
        lib.connection(),
        "SELECT CAST(int_1 AS TEXT) FROM agentRegistry WHERE registry_id = 'localUpdateCount'",
        (),
        1
    )?;
    match found.as_slice() {
        [] => Ok(None),
        [row] => Ok(number(row[0].as_ref())),
        _ => Err(LibraryError::Internal(format!(
            "{} rows of agentRegistry are the local update counter",
            found.len()
        ))),
    }
}

/// The names a key edit accepts, once each, in upstream's order:
/// `LibraryCopy::key_names`, and the list a refused key edit names.
///
/// Upstream's `touch_key` (`crates/rbl-db/src/write.rs`) trims the name it
/// is given and takes the live `djmdKey` row (`rb_local_deleted = 0`) whose
/// `ScaleName` equals that text, reading the row's `ID` as text; empty
/// clears the key. So a live row's name is accepted when it is text, not
/// empty and has no spaces around it, and the row's `ID` is text: a NULL,
/// empty, padded or BLOB name (a BLOB never equals text), or a row whose
/// `ID` is NULL or not text (upstream cannot read it), can never be used,
/// and is left out. Only a hand-edited library has the last two.
///
/// The order is that of upstream's app's key list (`track_lookups` in
/// `src-tauri/src/details.rs`, pinned by `key_order_is_upstreams`): by each
/// name's lowercase (`str::to_lowercase`); a tie, which upstream leaves to
/// its unstable sort, goes by the name itself. Upstream's list also holds
/// deleted rows' names and a name once per row, which the edit refuses or
/// repeats; this one holds each accepted name once.
pub(crate) fn key_names(lib: &rbl_db::Library) -> Result<Vec<String>, LibraryError> {
    // `ScaleName` is selected without a cast: the `WHERE` keeps text only.
    let found = text_rows!(
        lib.connection(),
        "SELECT DISTINCT ScaleName FROM djmdKey \
         WHERE rb_local_deleted = 0 AND typeof(ScaleName) = 'text' AND typeof(ID) = 'text'",
        (),
        1
    )?;
    let mut names: Vec<String> = found
        .into_iter()
        .filter_map(|row| text(&row, 0))
        .filter(|name| !name.is_empty() && name.trim() == name)
        .collect();
    names.sort_by_cached_key(|name| (name.to_lowercase(), name.clone()));
    Ok(names)
}

// ---------------------------------------------------------------------
// A track's live My Tag ids, and what a My Tag edit's read-back compares
// beyond the track's own rows.
// ---------------------------------------------------------------------

/// The `MyTagID` of each live `djmdSongMyTag` row of the track `id` (its id
/// as stored), each once, in text order (`"10"` before `"9"`), on any
/// connection to the library: `LibraryCopy::track_my_tag_ids`. An id is
/// given as stored, read as text (NULL as empty), whether or not
/// `djmdMyTag` has a live tag or category for it. A failed read is an
/// error, never "no tags".
pub(crate) fn live_my_tag_ids(
    lib: &rbl_db::Library,
    id: &str,
) -> Result<Vec<String>, LibraryError> {
    let found = text_rows!(
        lib.connection(),
        "SELECT DISTINCT COALESCE(CAST(MyTagID AS TEXT), '') FROM djmdSongMyTag \
         WHERE ContentID = ?1 AND rb_local_deleted = 0",
        [id],
        1
    )?;
    let ids: std::collections::BTreeSet<String> = found
        .into_iter()
        .map(|row| text(&row, 0).unwrap_or_default())
        .collect();
    Ok(ids.into_iter().collect())
}

/// For each of `tags`, the highest `TrackNo` of that tag's live
/// `djmdSongMyTag` rows, any track's (0 when it has none), as upstream's
/// My Tag call reads it before it numbers a new row one past it
/// (`COALESCE(MAX(TrackNo), 0)`), on any connection to the library. `None`
/// for a highest value that is not a whole number.
#[cfg_attr(not(feature = "write"), allow(dead_code))]
pub(crate) fn my_tag_top_numbers(
    lib: &rbl_db::Library,
    tags: &[String],
) -> Result<std::collections::BTreeMap<String, Option<i64>>, LibraryError> {
    let mut out = std::collections::BTreeMap::new();
    for tag in tags {
        if out.contains_key(tag) {
            continue;
        }
        let found = text_rows!(
            lib.connection(),
            "SELECT CAST(COALESCE(MAX(TrackNo), 0) AS TEXT) FROM djmdSongMyTag \
             WHERE MyTagID = ?1 AND rb_local_deleted = 0",
            [tag.as_str()],
            1
        )?;
        let top = found.first().and_then(|row| number(row[0].as_ref()));
        out.insert(tag.clone(), top);
    }
    Ok(out)
}

/// The `djmdSongMyTag` rows of every track but one, in four values: what a
/// My Tag edit of that track must leave as they were.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OtherSongMyTags {
    /// Every such row, live or not.
    pub rows: u64,
    pub live: u64,
    /// The highest `rb_local_usn` and `updated_at`, as text. Upstream
    /// stamps both on every row it writes.
    pub top_usn: Option<String>,
    pub top_updated_at: Option<String>,
}

/// [`OtherSongMyTags`] for the rows that are not the track `id`'s (a NULL
/// `ContentID` is not its), on any connection to the library.
#[cfg_attr(not(feature = "write"), allow(dead_code))]
pub(crate) fn other_song_my_tags(
    lib: &rbl_db::Library,
    id: &str,
) -> Result<OtherSongMyTags, LibraryError> {
    let found = text_rows!(
        lib.connection(),
        "SELECT CAST(COUNT(*) AS TEXT), CAST(COALESCE(SUM(rb_local_deleted = 0), 0) AS TEXT), \
                CAST(MAX(rb_local_usn) AS TEXT), CAST(MAX(updated_at) AS TEXT) \
         FROM djmdSongMyTag WHERE ContentID IS NOT ?1",
        [id],
        4
    )?;
    let row = found.first().cloned().unwrap_or_default();
    let count = |at: usize| {
        number(row.get(at).and_then(Option::as_ref))
            .and_then(|n| u64::try_from(n).ok())
            .ok_or_else(|| LibraryError::Internal("djmdSongMyTag cannot be counted".into()))
    };
    Ok(OtherSongMyTags {
        rows: count(0)?,
        live: count(1)?,
        top_usn: text(&row, 2),
        top_updated_at: text(&row, 3),
    })
}

// ---------------------------------------------------------------------
// A track's cue rows, and what a cue edit's read-back compares beyond
// them: the other tracks' cue rows, and the update number upstream gives.
// ---------------------------------------------------------------------

/// A table's columns, in table order. `table` is one of the SDK's own
/// names, never input.
#[cfg_attr(not(feature = "write"), allow(dead_code))]
fn columns_of(lib: &rbl_db::Library, table: &'static str) -> Result<Vec<String>, LibraryError> {
    let columns: Vec<String> = text_rows!(
        lib.connection(),
        &format!(
            "SELECT CAST(name AS TEXT) FROM pragma_table_info({}) ORDER BY cid",
            quote_literal(table)
        ),
        (),
        1
    )?
    .into_iter()
    .filter_map(|row| text(&row, 0))
    .collect();
    if columns.is_empty() {
        return Err(LibraryError::Internal(format!("{table} has no columns")));
    }
    Ok(columns)
}

/// The select list of `columns`, each as [`content_row`] gives a value
/// (`integer:7`, `text:abc`, a blob as `blob:<hex>`, NULL as NULL).
#[cfg_attr(not(feature = "write"), allow(dead_code))]
fn typed_select(columns: &[String]) -> String {
    columns
        .iter()
        .map(|column| {
            let c = quoted(column);
            format!(
                "CASE typeof({c}) WHEN 'null' THEN NULL \
                 WHEN 'blob' THEN 'blob:' || hex({c}) \
                 ELSE typeof({c}) || ':' || CAST({c} AS TEXT) END"
            )
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// One table row: every column by name, as [`content_row`] gives it.
pub(crate) type TypedRow = std::collections::BTreeMap<String, Option<String>>;

/// Every `djmdCue` row of the track `track` (`ContentID = ?1`, as
/// upstream's `Writer::cue_rows` selects them), deleted ones too, every
/// column as stored ([`TypedRow`]), by `rowid`, on any connection to the
/// library: what a cue edit compares before and after its call, row for row
/// and column for column.
#[cfg_attr(not(feature = "write"), allow(dead_code))]
pub(crate) fn cue_rows(
    lib: &rbl_db::Library,
    track: &str,
) -> Result<std::collections::BTreeMap<i64, TypedRow>, LibraryError> {
    let columns = columns_of(lib, "djmdCue")?;
    let found = text_rows!(
        lib.connection(),
        &format!(
            "SELECT CAST(rowid AS TEXT), {} FROM djmdCue WHERE ContentID = ?1 ORDER BY rowid",
            typed_select(&columns)
        ),
        [track],
        columns.len() + 1
    )?;
    let mut out = std::collections::BTreeMap::new();
    for row in found {
        let rowid = number(row[0].as_ref())
            .ok_or_else(|| LibraryError::Internal("djmdCue has a row without a rowid".into()))?;
        out.insert(
            rowid,
            columns
                .iter()
                .cloned()
                .zip(row[1..].iter().cloned())
                .collect(),
        );
    }
    Ok(out)
}

/// The `djmdCue` rows of every track but one, in four values: what a cue
/// edit of that track must leave as they were.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OtherCues {
    /// Every such row, live or not.
    pub rows: u64,
    pub live: u64,
    /// The highest `rb_local_usn`, as text.
    pub top_usn: Option<String>,
    /// FNV-1a 64 over every column of every such row as stored, in `rowid`
    /// order: a row changed in any column, added or taken out, moves it.
    pub digest: u64,
}

/// [`OtherCues`] for the rows that are not the track `track`'s (`ContentID
/// IS NOT ?1`: a NULL `ContentID` is not its), on any connection to the
/// library. The rows are read one at a time and folded into the digest,
/// never held together.
#[cfg_attr(not(feature = "write"), allow(dead_code))]
pub(crate) fn other_cues(lib: &rbl_db::Library, track: &str) -> Result<OtherCues, LibraryError> {
    let found = text_rows!(
        lib.connection(),
        "SELECT CAST(COUNT(*) AS TEXT), CAST(COALESCE(SUM(rb_local_deleted = 0), 0) AS TEXT), \
                CAST(MAX(rb_local_usn) AS TEXT) \
         FROM djmdCue WHERE ContentID IS NOT ?1",
        [track],
        3
    )?;
    let row = found.first().cloned().unwrap_or_default();
    let count = |at: usize| {
        number(row.get(at).and_then(Option::as_ref))
            .and_then(|n| u64::try_from(n).ok())
            .ok_or_else(|| LibraryError::Internal("djmdCue cannot be counted".into()))
    };
    let columns = columns_of(lib, "djmdCue")?;
    let width = columns.len();
    let sql = format!(
        "SELECT {} FROM djmdCue WHERE ContentID IS NOT ?1 ORDER BY rowid",
        typed_select(&columns)
    );
    let digest = crate::library::open::guard(
        "reading the other tracks' cues",
        || -> Result<u64, LibraryError> {
            use crate::fnv::{fnv1a64_on, FNV_START};
            let mut statement = lib.connection().prepare(&sql).map_err(unreadable)?;
            let mut rows = statement.query([track]).map_err(unreadable)?;
            let mut digest = FNV_START;
            while let Some(r) = rows.next().map_err(unreadable)? {
                for at in 0..width {
                    let value: Option<String> = r.get(at).map_err(unreadable)?;
                    // A value's presence and length before its bytes, so no
                    // two rows run together the same way.
                    digest = match value {
                        None => fnv1a64_on(digest, &[0]),
                        Some(value) => {
                            let length = u64::try_from(value.len()).unwrap_or(u64::MAX);
                            let digest = fnv1a64_on(digest, &[1]);
                            let digest = fnv1a64_on(digest, &length.to_le_bytes());
                            fnv1a64_on(digest, value.as_bytes())
                        }
                    };
                }
            }
            Ok(digest)
        },
    )
    .and_then(|inner| inner)?;
    Ok(OtherCues {
        rows: count(0)?,
        live: count(1)?,
        top_usn: text(&row, 2),
        digest,
    })
}

/// The tables whose highest `rb_local_usn` upstream's update number is
/// above: its `USN_TABLES` (`crates/rbl-db/src/write.rs:102` at `v1.11.0`,
/// pinned against upstream's source). `djmdCue` is not one of them.
pub(crate) const USN_TABLES: [&str; 5] = [
    "djmdMixerParam",
    "djmdContent",
    "djmdPlaylist",
    "djmdSongPlaylist",
    "djmdSongHotCueBanklist",
];

/// The update number upstream's next write takes, as its `next_usn`
/// (`write.rs:7027`) finds it, on any connection to the library: one past
/// the highest of the update counter (NULL as 0) and each of its
/// `USN_TABLES`' highest `rb_local_usn` (a table that is not there passes,
/// one with none is 0). `Err` with the reason where upstream's write would
/// fail before it writes: no counter row, or more than one (its
/// `set_counter` refuses them), a counter or a highest `rb_local_usn` not
/// stored as an integer (it reads them as `i64`), or no number above the
/// highest.
pub(crate) fn next_update_number(
    lib: &rbl_db::Library,
) -> Result<Result<i64, String>, LibraryError> {
    let conn = lib.connection();
    let counter = text_rows!(
        conn,
        "SELECT typeof(COALESCE(int_1, 0)), CAST(COALESCE(int_1, 0) AS TEXT) FROM agentRegistry \
         WHERE registry_id = 'localUpdateCount'",
        (),
        2
    )?;
    let integer = |row: &[Option<String>]| -> Option<i64> {
        (row[0].as_deref() == Some("integer"))
            .then(|| row[1].as_deref().and_then(|v| v.parse().ok()))
            .flatten()
    };
    let mut highest = match counter.as_slice() {
        [] => {
            return Ok(Err(
                "agentRegistry has no localUpdateCount row (the update counter)".to_string(),
            ))
        }
        [row] => match integer(row) {
            Some(n) => n,
            None => {
                return Ok(Err(format!(
                    "the update counter (agentRegistry.int_1 of localUpdateCount) is stored as {}, \
                     not an integer",
                    row[0].as_deref().unwrap_or("nothing")
                )))
            }
        },
        rows => {
            return Ok(Err(format!(
                "agentRegistry has {} localUpdateCount rows (the update counter), not one",
                rows.len()
            )))
        }
    };
    for table in USN_TABLES {
        let exists = text_rows!(
            conn,
            "SELECT CAST(COUNT(*) AS TEXT) FROM sqlite_master WHERE type = 'table' AND name = ?1",
            [table],
            1
        )?;
        if exists.first().and_then(|row| number(row[0].as_ref())) == Some(0) {
            continue;
        }
        let top = text_rows!(
            conn,
            &format!(
                "SELECT typeof(COALESCE(MAX(rb_local_usn), 0)), \
                        CAST(COALESCE(MAX(rb_local_usn), 0) AS TEXT) FROM {}",
                quoted(table)
            ),
            (),
            2
        )?;
        match top.first().and_then(|row| integer(row)) {
            Some(top) => highest = highest.max(top),
            None => {
                return Ok(Err(format!(
                    "{table}'s highest rb_local_usn is stored as {}, not an integer",
                    top.first()
                        .and_then(|row| row[0].as_deref())
                        .unwrap_or("nothing")
                )))
            }
        }
    }
    Ok(highest
        .checked_add(1)
        .ok_or_else(|| "the update counter is at its highest and cannot go one higher".into()))
}

// ---------------------------------------------------------------------
// Other tables unchanged: what a write's read-back compares over the
// tables the write is not expected to change. Shared by the edits; each
// names the tables its upstream call writes.
// ---------------------------------------------------------------------

/// One table in two values: a write that leaves the table alone leaves
/// both as they were.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TableMark {
    /// Every row.
    pub rows: u64,
    /// The highest `rb_local_usn`, as text: `None` for a table without the
    /// column, and for one where no row has a value. Upstream stamps every
    /// row it writes with an update number above the counter's, so a row
    /// written since moves it.
    pub top_usn: Option<String>,
}

/// A [`TableMark`] of every table of the library (but SQLite's own and the
/// tables named in `written`, which are not read), by name, on any
/// connection to the library. One pass over each table.
///
/// A write takes the marks in its writer's session before upstream's call
/// and again on the reopened copy, with `written` the tables that call is
/// expected to change, and compares them with [`tables_moved`]: a row
/// added to or removed from another table, or one written there with a
/// new update number, shows.
#[cfg_attr(not(feature = "write"), allow(dead_code))]
pub(crate) fn table_marks(
    lib: &rbl_db::Library,
    written: &[&str],
) -> Result<std::collections::BTreeMap<String, TableMark>, LibraryError> {
    let conn = lib.connection();
    // name, and whether the table has the column.
    let tables = text_rows!(
        conn,
        "SELECT CAST(m.name AS TEXT), \
                CAST((SELECT COUNT(*) FROM pragma_table_info(m.name) \
                      WHERE name = 'rb_local_usn') AS TEXT) \
         FROM sqlite_master m \
         WHERE m.type = 'table' AND m.name NOT LIKE 'sqlite\\_%' ESCAPE '\\' ORDER BY m.name",
        (),
        2
    )?;
    let mut out = std::collections::BTreeMap::new();
    for row in tables {
        let Some(name) = text(&row, 0) else { continue };
        if written.contains(&name.as_str()) {
            continue;
        }
        let top = if row[1].as_deref() == Some("0") {
            "NULL"
        } else {
            "CAST(MAX(rb_local_usn) AS TEXT)"
        };
        let found = text_rows!(
            conn,
            &format!(
                "SELECT CAST(COUNT(*) AS TEXT), {top} FROM {}",
                quoted(&name)
            ),
            (),
            2
        )?;
        let mark = found.first().cloned().unwrap_or_default();
        let rows = number(mark.first().and_then(Option::as_ref))
            .and_then(|n| u64::try_from(n).ok())
            .ok_or_else(|| LibraryError::Internal(format!("{name} cannot be counted")))?;
        out.insert(
            name,
            TableMark {
                rows,
                top_usn: text(&mark, 1),
            },
        );
    }
    Ok(out)
}

/// The tables whose [`TableMark`] is not the one before, by name: a table
/// that moved, one that is new and one that is gone. Empty when no table
/// outside the write's own moved.
#[cfg_attr(not(feature = "write"), allow(dead_code))]
pub(crate) fn tables_moved(
    before: &std::collections::BTreeMap<String, TableMark>,
    after: &std::collections::BTreeMap<String, TableMark>,
) -> Vec<String> {
    let names: std::collections::BTreeSet<&String> = before.keys().chain(after.keys()).collect();
    names
        .into_iter()
        .filter(|name| before.get(*name) != after.get(*name))
        .cloned()
        .collect()
}

/// An SQL string literal, quoted.
fn quote_literal(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::LibraryOptions;
    use crate::testing::{fixture_library, LibrarySpec, FIXTURE_PASSPHRASE};

    fn open() -> (tempfile::TempDir, LibraryCopy) {
        let dir = tempfile::tempdir().unwrap();
        let master = fixture_library(dir.path(), &LibrarySpec::default()).unwrap();
        let options = LibraryOptions {
            passphrase: Some(FIXTURE_PASSPHRASE.into()),
            ..LibraryOptions::default()
        };
        (dir, LibraryCopy::open(&master, &options).unwrap())
    }

    /// The update number upstream's next write takes: one past the
    /// highest of the counter and its `USN_TABLES`' highest `rb_local_usn`
    /// (a table above the counter wins; `djmdCue`, not one of them, does
    /// not count), or why upstream's would fail.
    #[test]
    fn the_next_update_number_is_upstreams() {
        use crate::testing::fixture_sql;
        let dir = tempfile::tempdir().unwrap();
        let master = fixture_library(dir.path(), &LibrarySpec::default()).unwrap();
        let next = |sql: &str| {
            fixture_sql(&master, sql).unwrap();
            let copy = LibraryCopy::open(
                &master,
                &LibraryOptions {
                    passphrase: Some(FIXTURE_PASSPHRASE.into()),
                    ..LibraryOptions::default()
                },
            )
            .unwrap();
            next_update_number(&copy.db).unwrap()
        };
        assert_eq!(
            next("UPDATE agentRegistry SET int_1 = 7000 WHERE registry_id = 'localUpdateCount';"),
            Ok(7001)
        );
        assert_eq!(
            next("UPDATE djmdSongPlaylist SET rb_local_usn = 9000 WHERE rowid = 1;"),
            Ok(9001)
        );
        assert_eq!(
            next("UPDATE djmdCue SET rb_local_usn = 50000 WHERE ID = '9001';"),
            Ok(9001)
        );
        let why = next("UPDATE djmdPlaylist SET rb_local_usn = 'x' WHERE ID = '900001';");
        assert!(
            why.as_ref().is_err_and(|w| w.contains("djmdPlaylist")),
            "{why:?}"
        );
        let why = next(
            "UPDATE djmdPlaylist SET rb_local_usn = 1 WHERE ID = '900001';
             UPDATE agentRegistry SET int_1 = 9223372036854775807 \
             WHERE registry_id = 'localUpdateCount';",
        );
        assert!(
            why.as_ref().is_err_and(|w| w.contains("one higher")),
            "{why:?}"
        );
    }

    #[test]
    fn numbers_are_read_from_their_text() {
        assert_eq!(number(Some(&"105".to_string())), Some(105));
        assert_eq!(number(Some(&" -3 ".to_string())), Some(-3));
        assert_eq!(number(Some(&"2.0".to_string())), Some(2));
        assert_eq!(number(Some(&"2.5".to_string())), None);
        assert_eq!(number(Some(&"x".to_string())), None);
        assert_eq!(number(None), None);
        assert_eq!(quoted("a\"b"), "\"a\"\"b\"");
        assert_eq!(quote_literal("it's"), "'it''s'");
    }

    #[test]
    fn a_fixture_row_reads_back_raw() {
        let (_dir, copy) = open();
        let s = copy.read_row_snapshot("10000").unwrap();
        assert_eq!(
            s.folder_path.as_deref(),
            Some("/library-prefix/music/alpha/sunrise-groove.mp3")
        );
        assert_eq!(s.file_name_l.as_deref(), Some("sunrise-groove.mp3"));
        assert_eq!(s.analysed, Some(105));
        assert_eq!(s.key_name.as_deref(), Some("Am"));
        assert_eq!(
            s.analysis_data_path.as_deref(),
            Some("/PIONEER/USBANLZ/fix00/ANLZ0000.DAT")
        );
        assert_eq!(s.content_link, None);
        assert!(matches!(
            copy.read_row_snapshot("424242"),
            Err(LibraryError::UnknownTrack(_))
        ));
    }

    #[test]
    fn the_tables_come_back_whole_in_key_order() {
        let (_dir, copy) = open();
        let tables = copy.read_tables().unwrap();
        let names: Vec<&str> = tables.iter().map(|t| t.name.as_str()).collect();
        let mut sorted = names.clone();
        sorted.sort_unstable();
        assert_eq!(names, sorted);
        for want in ["djmdContent", "djmdKey", "djmdProperty", "agentRegistry"] {
            assert!(names.contains(&want), "{want} in {names:?}");
        }
        let content = tables.iter().find(|t| t.name == "djmdContent").unwrap();
        assert_eq!(content.rows.len(), 12);
        let id = content.columns.iter().position(|c| c == "ID").unwrap();
        let ids: Vec<&str> = content
            .rows
            .iter()
            .map(|r| r[id].as_deref().unwrap())
            .collect();
        let mut in_order = ids.clone();
        in_order.sort_unstable();
        assert_eq!(ids, in_order);
        assert!(content
            .rows
            .iter()
            .all(|r| r.len() == content.columns.len()));
        assert_eq!(copy.read_quick_check().unwrap(), ["ok"]);
    }

    /// The key list's order is upstream's app's: `track_lookups` sorts its
    /// key names by their lowercase. rbl-db is found as
    /// `messages_are_upstreams` finds it (`cargo metadata --offline`); the
    /// app's source sits two folders above its manifest, in the same
    /// checkout. A bump that changes the sort fails here.
    #[test]
    fn key_order_is_upstreams() {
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
            .find(|p| p["name"] == "rbl-db")
            .expect("rbl-db in the dependency graph")["manifest_path"]
            .as_str()
            .unwrap()
            .to_string();
        let source = std::path::Path::new(&manifest)
            .parent()
            .unwrap()
            .join("../../src-tauri/src/details.rs");
        let text = std::fs::read_to_string(&source)
            .unwrap_or_else(|e| panic!("reading {}: {e}", source.display()));
        let sort = "sort_unstable_by_key(|n| n.to_lowercase())";
        assert!(
            text.contains(sort),
            "upstream's {} no longer says {sort}",
            source.display()
        );
    }

    fn open_at(master: &std::path::Path) -> LibraryCopy {
        let options = LibraryOptions {
            passphrase: Some(FIXTURE_PASSPHRASE.into()),
            ..LibraryOptions::default()
        };
        LibraryCopy::open(master, &options).unwrap()
    }

    const MEMBERSHIP: &str = "INSERT INTO djmdSongMyTag (ID, MyTagID, ContentID, TrackNo, UUID, \
         rb_local_deleted, rb_local_usn, created_at, updated_at) VALUES";

    /// The marks: every table but SQLite's own and the ones named, each
    /// with its row count and highest `rb_local_usn`; a row added, removed
    /// or written elsewhere names its table, and a table the write names
    /// is not read.
    #[test]
    fn a_table_that_moved_is_named() {
        let dir = tempfile::tempdir().unwrap();
        let master = fixture_library(dir.path(), &LibrarySpec::default()).unwrap();
        let before = table_marks(&open_at(&master).db, &[]).unwrap();
        assert_eq!(before["djmdContent"].rows, 12);
        assert!(before.keys().all(|name| !name.starts_with("sqlite_")));
        for want in ["agentRegistry", "djmdCue", "djmdMyTag", "djmdSongMyTag"] {
            assert!(before.contains_key(want), "{want}");
        }
        assert_eq!(tables_moved(&before, &before), Vec::<String>::new());
        let narrowed = table_marks(&open_at(&master).db, &["djmdContent", "nothing"]).unwrap();
        assert!(!narrowed.contains_key("djmdContent"));
        assert_eq!(narrowed.len() + 1, before.len());
        assert_eq!(tables_moved(&before, &narrowed), ["djmdContent"]);
        assert_eq!(tables_moved(&narrowed, &before), ["djmdContent"]);

        // A row written (a new update number), a row added, a row removed,
        // and a table without the column, added to.
        crate::testing::fixture_sql(
            &master,
            &format!(
                "UPDATE djmdContent SET rb_local_usn = 999999 WHERE ID = '10003'; \
                 {MEMBERSHIP} ('m1', '700002', '10001', 1, 'm1', 0, 3, 'a', 'a'); \
                 DELETE FROM djmdMyTag WHERE ID = '700003'; \
                 CREATE TABLE plain (n INTEGER); INSERT INTO plain VALUES (1);"
            ),
        )
        .unwrap();
        let after = table_marks(&open_at(&master).db, &[]).unwrap();
        assert_eq!(
            tables_moved(&before, &after),
            ["djmdContent", "djmdMyTag", "djmdSongMyTag", "plain"]
        );
        assert_eq!(after["djmdContent"].rows, 12);
        assert_eq!(after["djmdContent"].top_usn.as_deref(), Some("999999"));
        assert_eq!(
            after["plain"],
            TableMark {
                rows: 1,
                top_usn: None
            }
        );
        let but = table_marks(&open_at(&master).db, &["djmdContent", "djmdSongMyTag"]).unwrap();
        let narrowed = table_marks(&open_at(&master).db, &["djmdContent", "djmdSongMyTag"]);
        assert_eq!(but, narrowed.unwrap());
        let mut before_but = before.clone();
        before_but.remove("djmdContent");
        before_but.remove("djmdSongMyTag");
        assert_eq!(tables_moved(&before_but, &but), ["djmdMyTag", "plain"]);
    }

    /// A track's live tag ids, each once, in text order, as stored; the
    /// highest live number per tag; the other tracks' rows in four values.
    #[test]
    fn the_my_tag_rows_as_an_edit_and_the_reads_read_them() {
        let dir = tempfile::tempdir().unwrap();
        let master = fixture_library(dir.path(), &LibrarySpec::default()).unwrap();
        let copy = open_at(&master);
        assert_eq!(
            live_my_tag_ids(&copy.db, "10001").unwrap(),
            Vec::<String>::new()
        );
        let none = other_song_my_tags(&copy.db, "10001").unwrap();
        assert_eq!((none.rows, none.live), (0, 0));
        assert_eq!((none.top_usn, none.top_updated_at), (None, None));
        drop(copy);
        crate::testing::fixture_sql(
            &master,
            &format!(
                "{MEMBERSHIP} ('m1', '9', '10001', 4, 'm1', 0, 3, 'a', 'b'), \
                 ('m2', '10', '10001', 2, 'm2', 0, 4, 'a', 'c'), \
                 ('m3', '9', '10001', 7, 'm3', 0, 5, 'a', 'd'), \
                 ('m4', '700002', '10001', 9, 'm4', 1, 6, 'a', 'e'), \
                 ('m5', NULL, '10001', 1, 'm5', 0, 7, 'a', 'f'), \
                 ('m6', '9', '10002', 8, 'm6', 0, 8, 'a', 'g'), \
                 ('m7', '700002', '10002', 12, 'm7', 1, 9, 'a', 'h'), \
                 ('m8', '700003', NULL, 2.5, 'm8', 0, 2, 'a', 'i');"
            ),
        )
        .unwrap();
        let copy = open_at(&master);
        // Text order: "10" before "9"; NULL as empty; the tombstoned out.
        assert_eq!(live_my_tag_ids(&copy.db, "10001").unwrap(), ["", "10", "9"]);
        assert_eq!(live_my_tag_ids(&copy.db, "10002").unwrap(), ["9"]);
        assert_eq!(
            live_my_tag_ids(&copy.db, "424242").unwrap(),
            Vec::<String>::new()
        );
        let tags: Vec<String> = ["9", "700002", "10", "9", "none", "700003"]
            .iter()
            .map(ToString::to_string)
            .collect();
        let tops = my_tag_top_numbers(&copy.db, &tags).unwrap();
        let top = |tag: &str| tops[tag];
        // Any track's live rows; a tombstoned row does not count; a tag
        // with no live row is 0; a number that is not whole is none.
        assert_eq!(top("9"), Some(8));
        assert_eq!(top("10"), Some(2));
        assert_eq!(top("700002"), Some(0));
        assert_eq!(top("none"), Some(0));
        assert_eq!(top("700003"), None);
        assert_eq!(tops.len(), 5);
        // The rows that are not 10001's: 10002's two and the NULL one.
        let others = other_song_my_tags(&copy.db, "10001").unwrap();
        assert_eq!((others.rows, others.live), (3, 2));
        assert_eq!(others.top_usn.as_deref(), Some("9"));
        assert_eq!(others.top_updated_at.as_deref(), Some("i"));
        let others = other_song_my_tags(&copy.db, "10002").unwrap();
        assert_eq!((others.rows, others.live), (6, 5));
        assert_eq!(others.top_usn.as_deref(), Some("7"));
    }

    /// A read of the memberships that fails is an error, never "no tags":
    /// here the table lacks its `MyTagID` column, on upstream's own
    /// connection (a copy of such a library does not open).
    #[test]
    fn memberships_that_cannot_be_read_are_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let master = fixture_library(dir.path(), &LibrarySpec::default()).unwrap();
        crate::testing::fixture_sql(
            &master,
            "ALTER TABLE djmdSongMyTag RENAME COLUMN MyTagID TO MyTagGone;",
        )
        .unwrap();
        let location = rbl_db::LibraryLocation {
            master_db: master.clone(),
            share_root: dir.path().join("share"),
            passphrase: FIXTURE_PASSPHRASE.into(),
            is_real_install: false,
        };
        let db = rbl_db::Library::open(location, rbl_db::OpenMode::ReadOnly).unwrap();
        for read in [
            live_my_tag_ids(&db, "10000").map(|_| ()),
            my_tag_top_numbers(&db, &["700002".to_string()]).map(|_| ()),
            song_my_tags(&db, "10000").map(|_| ()),
        ] {
            assert!(matches!(read, Err(LibraryError::Unreadable(_))), "{read:?}");
        }
        // Upstream's details read gives no My Tag then, and no error.
        assert_eq!(db.track_details("10000").unwrap().unwrap().my_tags, [""; 0]);
    }

    #[test]
    fn keys_paths_and_drives_as_an_add_reads_them() {
        let (_dir, copy) = open();
        let keys = copy.key_rows().unwrap();
        let am = keys.rows.iter().find(|r| r.name == "Am").unwrap();
        assert_eq!(am.tracks, 1);
        let eight_a = keys.rows.iter().find(|r| r.name == "8A").unwrap();
        assert_eq!(eight_a.tracks, 2);
        let paths = copy.live_folder_paths().unwrap();
        assert_eq!(paths.len(), 12);
        assert_eq!(paths[11].1, "C:\\Music\\Juliet\\windows-track.wav");
        assert_eq!(copy.stored_drives().unwrap(), (None, None));
    }
}
