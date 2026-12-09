//! A track's cues (`LibraryCopy::cues`) and the cue check
//! (`LibraryCopy::check_cue_change`): reads only.
//!
//! The list is upstream's app's (`track_cues`, `src-tauri/src/commands.rs:3548`
//! at `v1.11.0`): upstream's index (`rbl_index::Library::cues_of`, each
//! cue's id, position, end, kind and colours) with each cue's comment
//! (`rbl_db::details::cue_comments`), and the loop's length in beats.
//!
//! The check is the rules upstream's app applies before it calls upstream's
//! cue writer, which the SDK restates because they live in the app's command
//! layer and its interface, not in upstream's crates (`docs/library.md`,
//! *Cues*). Each is named with its source. It reads through any connection
//! to the library: the copy's here, upstream's writer's in the edit, so a
//! dry run and the edit run the same code on the same rows.
//!
//! Two reads are the SDK's own, because upstream gives them only inside its
//! writer: a track's `djmdCue` rows with their columns as stored
//! (`Writer::cue_rows`, `rbl-db/src/write.rs:3568`, whose rows' decodings
//! `CueRow::hot_kind` and `CueRow::memory_entry` are restated here on the
//! same columns, with upstream's tolerant number reading,
//! `rbl_db::details::number_value`, crate-private) and a cue's track
//! (`Writer::cue_owner`, `:3475`). `BeatLoopSize`, which no reader of
//! upstream's gives, comes from the first. Every query only selects.

use std::collections::HashMap;

use super::copy::LibraryCopy;
use super::edit::{
    trimmed_by_the_app, BeatLoop, CueChange, CueCheck, CueOp, CuePad, CueRefusalReason, PadShift,
};
use super::model::{CueInfo, CueInfoKind, HotCueColor};
use super::open::guard;
use crate::error::LibraryError;
use crate::version::LIBRARY_SCHEMA_VERSION;

/// The hot cue colours upstream's app's colour picker offers, in its order
/// (its labels `Color 1` to `Color 16`): `ColorTableIndex` values. A copy
/// of `HOT` in `src/views/player/CueColorMenu.tsx:10` at `v1.11.0`, re-read
/// at each upstream bump (decision 14). Upstream's crate takes any index up
/// to 64; the app sends only these, or none (its Reset). Public through
/// [`hot_cue_colors`].
pub(crate) const HOT_CUE_PICKER: [u8; 16] =
    [49, 56, 60, 62, 1, 3, 9, 15, 18, 22, 26, 30, 32, 38, 41, 46];

/// The hot cue colours upstream's app's colour picker offers, in its order:
/// the sixteen a hot cue's colour edit takes (`CueChange::Color`; none is
/// `None`, the picker's Reset), each with the label the picker shows
/// (`Color 1` to `Color 16`) and the colour upstream paints it in
/// (`rbl_anlz::cue_colour_drawn`), as [`CueInfo`] names a hot cue's colour.
///
/// The values are a copy of `HOT` in upstream's app's
/// `src/views/player/CueColorMenu.tsx:10` at `v1.11.0`, re-read at each
/// upstream bump: upstream's crate takes any index up to 64, and the app
/// sends only these. A memory cue takes `0` to `7` instead
/// (`CueInfo::color_name` names them). Needs no library.
#[must_use]
pub fn hot_cue_colors() -> Vec<HotCueColor> {
    HOT_CUE_PICKER
        .iter()
        .map(|&color| HotCueColor {
            color,
            color_name: picker_label(color).unwrap_or_default(),
            color_rgb: drawn_rgb(color),
        })
        .collect()
}

/// The memory cue colours' names, `djmdCue.Color` 0 to 7: upstream's app's
/// MEMORY colour menu (`MEMORY_CUE_COLOURS`, `src/lib/memoryCueColours.ts:31`),
/// as `rbl_index::Cue::memory_colour`'s documentation names them.
pub(crate) const MEMORY_COLOR_NAMES: [&str; 8] = [
    "Pink", "Red", "Orange", "Yellow", "Green", "Aqua", "Blue", "Purple",
];

/// The hot cue pads' `Kind`s in pad order, A to P: upstream's
/// `HOT_CUE_SLOTS` (`rbl-db/src/write.rs:896`), which `CueRow::hot_kind`
/// and `move_hot_cue` both use.
const HOT_CUE_SLOTS: [i64; 16] = [1, 2, 3, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17];

/// A memory add within this many milliseconds of an entry is that entry:
/// upstream's app's `memory_addition` (`src-tauri/src/cues.rs:197`).
const MEMORY_MATCH_MS: u32 = 20;

/// The MEMORY list's length: `memory_addition`'s ten (`cues.rs:270`).
const MEMORY_ENTRIES: usize = 10;

/// What a position may pass a track's `Length` (whole seconds) by: one
/// second, for the rounding of the length.
const LENGTH_SLACK_MS: u64 = 1000;

fn unreadable(e: impl std::fmt::Display) -> LibraryError {
    LibraryError::Unreadable(format!("cannot read the library copy: {e}"))
}

// ---------------------------------------------------------------------
// The SDK's own reads: a track's rows, a cue's track, a live track.
// ---------------------------------------------------------------------

/// One column as SQLite stores it.
#[derive(Debug, Clone, PartialEq)]
enum Stored {
    Null,
    Integer(i64),
    Real(f64),
    Text(String),
    Blob,
}

impl Stored {
    /// Upstream's tolerant reading of a number column
    /// (`rbl_db::details::number_value`, `details.rs:659`, and the index's
    /// `num`, `rbl-index/src/load.rs:85`): a real truncated (saturating, a
    /// NaN 0), a text parsed as a real after a trim (else 0), NULL and a
    /// blob 0.
    fn number(&self) -> i64 {
        match self {
            Self::Integer(n) => *n,
            Self::Real(f) => real_to_i64(*f),
            Self::Text(s) => s.trim().parse::<f64>().map_or(0, real_to_i64),
            Self::Null | Self::Blob => 0,
        }
    }

    /// What upstream's calls get from reading the column as an `i64`
    /// (`rusqlite`'s `get::<i64>`): an integer reads, anything else fails.
    fn as_integer(&self) -> Option<i64> {
        match self {
            Self::Integer(n) => Some(*n),
            _ => None,
        }
    }
}

/// `real_to_i64` of upstream's `details.rs`, as written there.
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
fn real_to_i64(f: f64) -> i64 {
    if f.is_nan() {
        0
    } else if f >= i64::MAX as f64 {
        i64::MAX
    } else if f <= i64::MIN as f64 {
        i64::MIN
    } else {
        f as i64
    }
}

/// The select list of one column as [`Stored`] reads it: its storage
/// class, then its value in the one of three columns its class fills.
fn stored(column: &str) -> String {
    format!(
        "typeof({column}), \
         CASE WHEN typeof({column}) = 'integer' THEN {column} END, \
         CASE WHEN typeof({column}) = 'real' THEN {column} END, \
         CASE WHEN typeof({column}) = 'text' THEN {column} END"
    )
}

/// A [`Stored`] from the four columns [`stored`] selects, from `$at` on.
macro_rules! stored_at {
    ($r:expr, $at:expr) => {{
        let at: usize = $at;
        let class: String = $r.get(at)?;
        match class.as_str() {
            "integer" => Stored::Integer($r.get(at + 1)?),
            "real" => Stored::Real($r.get(at + 2)?),
            "text" => Stored::Text($r.get(at + 3)?),
            "null" => Stored::Null,
            _ => Stored::Blob,
        }
    }};
}

/// Runs `$sql` with `$params` on `$lib`'s connection and maps each row with
/// `$map`, every error `Unreadable`.
macro_rules! select {
    ($lib:expr, $sql:expr, $params:expr, $map:expr) => {{
        guard("reading the library", || -> Result<Vec<_>, LibraryError> {
            let mut statement = $lib.connection().prepare($sql).map_err(unreadable)?;
            let found = statement.query_map($params, $map).map_err(unreadable)?;
            let mut out = Vec::new();
            for row in found {
                out.push(row.map_err(unreadable)?);
            }
            Ok(out)
        })
        .and_then(|inner| inner)
    }};
}

/// One `djmdCue` row of a track, each column the rules read as stored.
#[derive(Debug, Clone, PartialEq)]
struct CueRow {
    /// `ID` as text (NULL as empty).
    id: String,
    /// `rb_local_deleted` is the integer 0: upstream's `CueRow` takes a row
    /// as live only then.
    live: bool,
    kind: Stored,
    in_ms: Stored,
    out_ms: Stored,
    color: Stored,
    color_table: Stored,
    beat_loop: Stored,
    /// `Comment`, NULL as empty.
    comment: String,
    /// `Comment` is stored as text: a NULL (or another class) is not the
    /// empty comment upstream writes for `""`.
    comment_text: bool,
}

impl CueRow {
    /// `Kind` read as the index and upstream's `CueRow` read it.
    fn kind_number(&self) -> u8 {
        u8::try_from(self.kind.number()).unwrap_or(0)
    }

    /// Upstream's `CueRow::hot_kind` (`write.rs:923`): a live hot cue's
    /// `Kind`, the index's numeric reading; `None` for a deleted row and a
    /// `Kind` that names no pad.
    fn hot_kind(&self) -> Option<u8> {
        let kind = self.kind_number();
        (self.live && HOT_CUE_SLOTS.contains(&i64::from(kind))).then_some(kind)
    }

    /// Upstream's `CueRow::memory_entry` (`write.rs:936`): a live memory
    /// row's id, start and end, a negative or NULL point read as 0.
    fn memory_entry(&self) -> Option<(&str, u32, u32)> {
        let point = |value: &Stored| u32::try_from(value.number().max(0)).unwrap_or(0);
        (self.live && matches!(self.kind_number(), 0 | 4))
            .then(|| (self.id.as_str(), point(&self.in_ms), point(&self.out_ms)))
    }
}

/// Every `djmdCue` row of the track `id`, deleted ones too, by `ID`: the
/// rows upstream's `Writer::cue_rows` reads (`ContentID = ?1`), with the
/// columns the rules need.
fn cue_rows(lib: &rbl_db::Library, track: &str) -> Result<Vec<CueRow>, LibraryError> {
    let sql = format!(
        "SELECT COALESCE(CAST(ID AS TEXT), ''), \
                (typeof(rb_local_deleted) = 'integer' AND rb_local_deleted = 0), \
                {}, {}, {}, {}, {}, {}, \
                CAST(COALESCE(Comment, '') AS TEXT), typeof(Comment) = 'text' \
         FROM djmdCue WHERE ContentID = ?1 ORDER BY ID",
        stored("Kind"),
        stored("InMsec"),
        stored("OutMsec"),
        stored("Color"),
        stored("ColorTableIndex"),
        stored("BeatLoopSize"),
    );
    select!(lib, &sql, [track], |r| {
        Ok(CueRow {
            id: r.get(0)?,
            live: r.get(1)?,
            kind: stored_at!(r, 2),
            in_ms: stored_at!(r, 6),
            out_ms: stored_at!(r, 10),
            color: stored_at!(r, 14),
            color_table: stored_at!(r, 18),
            beat_loop: stored_at!(r, 22),
            comment: r.get(26)?,
            comment_text: r.get(27)?,
        })
    })
}

/// The track a live cue belongs to, as upstream's `Writer::cue_owner`
/// reads it (`write.rs:3475`); `None` for a cue that is not there, or one
/// that names no track.
fn cue_owner(lib: &rbl_db::Library, cue: &str) -> Result<Option<String>, LibraryError> {
    let found = select!(
        lib,
        "SELECT CAST(ContentID AS TEXT) FROM djmdCue WHERE ID = ?1 AND rb_local_deleted = 0",
        [cue],
        |r| r.get::<_, Option<String>>(0)
    )?;
    Ok(found.into_iter().next().flatten())
}

/// A live track: what upstream's `has_track` finds (`write.rs:3995`), with
/// its `Length` in seconds and whether its `UUID` is text.
struct LiveTrack {
    id: String,
    length_sec: i64,
    /// `UUID` is stored as text: upstream's `add_cue` reads it as a string
    /// (`write.rs:3232-3241`) and refuses `no track` for a track whose
    /// `UUID` is NULL or not text.
    uuid_text: bool,
}

impl LiveTrack {
    /// The last millisecond a cue may be at: the track's length and one
    /// second; `None` for a track whose length is not known (0).
    fn last_ms(&self) -> Option<u64> {
        u64::try_from(self.length_sec)
            .ok()
            .filter(|&sec| sec > 0)
            .map(|sec| sec.saturating_mul(1000).saturating_add(LENGTH_SLACK_MS))
    }
}

fn live_track(lib: &rbl_db::Library, id: &str) -> Result<Option<LiveTrack>, LibraryError> {
    let sql = format!(
        "SELECT {}, typeof(UUID) = 'text' FROM djmdContent WHERE ID = ?1 AND rb_local_deleted = 0",
        stored("Length")
    );
    let found = select!(lib, &sql, [id], |r| Ok((stored_at!(r, 0), r.get(4)?)))?;
    Ok(found
        .into_iter()
        .next()
        .map(|(length, uuid_text): (Stored, bool)| LiveTrack {
            id: id.to_string(),
            length_sec: length.number(),
            uuid_text,
        }))
}

// ---------------------------------------------------------------------
// The list.
// ---------------------------------------------------------------------

/// [`LibraryCopy::cues`].
pub(super) fn read(copy: &LibraryCopy, track: &str) -> Result<Vec<CueInfo>, LibraryError> {
    // The id as the library spells it: the index keys a row by its id as a
    // number, the cue rows name it as text.
    let row = guard("looking up the track", || {
        copy.index.row_of(track).filter(|&row| {
            copy.index
                .ids
                .get(row as usize)
                .is_some_and(|found| found.to_string() == track)
        })
    })?;
    let Some(row) = row else {
        return Err(LibraryError::UnknownTrack(track.to_string()));
    };
    let comments = guard("reading the cue comments", || {
        rbl_db::details::cue_comments(copy.db.connection(), track)
    })?
    .map_err(unreadable)?;
    let beats: HashMap<String, Option<String>> = cue_rows(&copy.db, track)?
        .into_iter()
        .filter(|row| row.live)
        .map(|row| (row.id, beats_shown(&row.beat_loop)))
        .collect();
    let cues = guard("reading the track's cues", || copy.index.cues_of(row))?;
    Ok(cues
        .iter()
        .map(|cue| {
            let id = cue.id.to_string();
            info(
                cue,
                comments.get(&id).cloned().unwrap_or_default(),
                beats.get(&id).cloned().flatten(),
            )
        })
        .collect())
}

/// [`LibraryCopy::cue`]: the live cue `cue` and its track, as [`read`]
/// lists it. An id the index cannot address (not a decimal from 1 below
/// 2^32 in its own spelling), no live row with the id, a cue of a track
/// that is not live, and a row the list does not give by that id are all
/// `None`: a cue edit refuses each (`not_found`). The track is found as a
/// cue edit finds it (upstream's `Writer::cue_owner`).
pub(super) fn read_one(
    copy: &LibraryCopy,
    cue: &str,
) -> Result<Option<(String, CueInfo)>, LibraryError> {
    if cue_id(cue).is_some() {
        return Ok(None);
    }
    let Some(track) = cue_owner(&copy.db, cue)? else {
        return Ok(None);
    };
    let listed = match read(copy, &track) {
        Ok(listed) => listed,
        Err(LibraryError::UnknownTrack(_)) => return Ok(None),
        Err(e) => return Err(e),
    };
    Ok(listed
        .into_iter()
        .find(|info| info.id == cue)
        .map(|info| (track, info)))
}

/// A track's live cues as [`read`] gives them, decoded from its `djmdCue`
/// rows as stored, on any connection to the library (the writer's, in a cue
/// edit, which has no index of its own): upstream's index reads each live
/// row of a live track with `read_cue` (`rbl-index/src/load.rs:464`),
/// restated here on the same columns and its tolerant number reading
/// (`num`): the id a decimal below 2^32 or 0, `Kind`, `InMsec` and
/// `OutMsec` (negative as 0), `ColorTableIndex`, and `Color` (NULL as -1)
/// for a memory cue, 0 to 7 or none. The comment is the row's `Comment`,
/// the beats its `BeatLoopSize`, found by the id as [`read`] finds them. In
/// the rows' order; a cue edit's read-back
/// compares this with [`read`] on the reopened copy, as sets. The track is
/// not looked up: the caller has.
///
/// Each cue comes with its row's `ID` as stored (as text, NULL as empty):
/// how a cue edit finds the row it named, also one whose id the index reads
/// as 0 (a MEMORY entry a memory add matched may be one).
#[cfg_attr(not(feature = "write"), allow(dead_code))]
pub(crate) fn decoded_rows(
    lib: &rbl_db::Library,
    track: &str,
) -> Result<Vec<(String, CueInfo)>, LibraryError> {
    let rows: Vec<CueRow> = cue_rows(lib, track)?
        .into_iter()
        .filter(|row| row.live)
        .collect();
    // The comment and the beats by the id the index gives, as [`read`]
    // looks them up: a cue whose id the index reads as 0 gets none (but a
    // row's whose `ID` is "0").
    let by_id: HashMap<&str, &CueRow> = rows.iter().map(|row| (row.id.as_str(), row)).collect();
    Ok(rows
        .iter()
        .map(|row| {
            let point = |value: &Stored| u32::try_from(value.number().max(0)).unwrap_or(0);
            let mut cue = rbl_index::Cue {
                id: row.id.parse::<u32>().unwrap_or(0),
                position_ms: point(&row.in_ms),
                out_ms: point(&row.out_ms),
                kind: row.kind_number(),
                colour: u8::try_from(row.color_table.number()).unwrap_or(0),
                memory_colour: None,
            };
            if cue.is_memory() {
                let color = match row.color {
                    Stored::Null => -1,
                    ref other => other.number(),
                };
                cue.memory_colour = u8::try_from(color).ok().filter(|value| *value <= 7);
            }
            let named = by_id.get(cue.id.to_string().as_str());
            let info = info(
                &cue,
                named.map(|row| row.comment.clone()).unwrap_or_default(),
                named.and_then(|row| beats_shown(&row.beat_loop)),
            );
            (row.id.clone(), info)
        })
        .collect())
}

/// One cue as upstream's app's `track_cues` gives it, with the SDK's names.
fn info(cue: &rbl_index::Cue, comment: String, beats: Option<String>) -> CueInfo {
    let memory = cue.is_memory();
    let (color, color_name, color_rgb) = if memory {
        // The index's reading of `Color`: 0 to 7, anything else none. The
        // app reads the same through `memory_cue_colours`, which fails the
        // whole list on a NULL or a non-integer `Color`; the index does not.
        let color = cue.memory_colour;
        let name = color
            .and_then(|value| MEMORY_COLOR_NAMES.get(usize::from(value)))
            .map(ToString::to_string);
        (color, name, None)
    } else {
        // 0 is no colour: the app's `cue_colour_css` (`dto.rs:344`).
        let color = Some(cue.colour).filter(|&value| value != 0);
        (
            color,
            color.and_then(picker_label),
            color.and_then(drawn_rgb),
        )
    };
    CueInfo {
        schema_version: LIBRARY_SCHEMA_VERSION,
        // The app's: an id the index cannot read is 0, shown with no id.
        id: if cue.id == 0 {
            String::new()
        } else {
            cue.id.to_string()
        },
        kind: if memory {
            CueInfoKind::Memory
        } else {
            CueInfoKind::Hot
        },
        pad: cue.hot_letter(),
        position_ms: cue.position_ms,
        end_ms: (cue.out_ms > 0).then_some(cue.out_ms),
        active_loop: cue.is_active_loop(),
        beats,
        color,
        color_name,
        color_rgb,
        comment,
    }
}

/// A hot colour's label in the app's picker, `Color 1` to `Color 16`.
fn picker_label(index: u8) -> Option<String> {
    HOT_CUE_PICKER
        .iter()
        .position(|&value| value == index)
        .map(|at| format!("Color {}", at + 1))
}

/// A hot colour as upstream paints it (`rbl_anlz::cue_colour_drawn`, the
/// app's `cue_colour_css`).
fn drawn_rgb(index: u8) -> Option<String> {
    rbl_anlz::cue_colour_drawn(index).map(|[r, g, b]| format!("#{r:02X}{g:02X}{b:02X}"))
}

/// `BeatLoopSize` as stored, `(numerator << 16) | denominator`
/// (`add_beat_loop`, `write.rs:3351`): `"4"` for `(4, 1)`, `"1/2"` for
/// `(1, 2)`, any other pair as it is; `None` for 0, NULL, or a value that
/// is no such pair.
fn beats_shown(stored: &Stored) -> Option<String> {
    let value = u32::try_from(stored.number()).ok().filter(|&v| v != 0)?;
    let (numerator, denominator) = (value >> 16, value & 0xFFFF);
    Some(if denominator == 1 {
        numerator.to_string()
    } else {
        format!("{numerator}/{denominator}")
    })
}

// ---------------------------------------------------------------------
// The check.
// ---------------------------------------------------------------------

fn refused(reason: CueRefusalReason, message: impl Into<String>) -> CueCheck {
    CueCheck::WouldRefuse {
        reason,
        message: message.into(),
    }
}

/// An edit by cue, without its cue.
enum ByCue<'a> {
    Pad(char),
    Color(Option<u8>),
    Comment(&'a str),
    ActiveLoop(bool),
    Delete,
}

/// [`LibraryCopy::check_cue_change`], on any connection to the library:
/// the arguments, then what must exist, then the app's rules in its order;
/// then, for a change upstream's call would write, the update number it
/// takes ([`update_number`]).
pub(crate) fn check(lib: &rbl_db::Library, change: &CueChange) -> Result<CueCheck, LibraryError> {
    let checked = rules(lib, change)?;
    if matches!(checked, CueCheck::WouldWrite { .. }) {
        let numbers = if matches!(change, CueChange::AddLoop { .. }) {
            2
        } else {
            1
        };
        if let Some(refusal) = update_number(lib, numbers)? {
            return Ok(refusal);
        }
    }
    Ok(checked)
}

/// Upstream's `next_usn` (`write.rs:7027`), which every call that writes
/// runs inside its transaction, after its own refusals, and which fails
/// (nothing written) on an update counter or a highest `rb_local_usn` of
/// its `USN_TABLES` that is not stored as an integer, or that cannot go one
/// higher; `set_counter` then fails on a counter row that is not exactly
/// one. Refused here, `invalid_value`, naming the column, so a dry run says
/// what the edit does. A call that writes nothing (an Active Loop in its
/// state, a pad move to its own pad) does not reach it.
///
/// A loop add (`add_beat_loop`, `write.rs:3351`) takes `numbers` 2: its
/// second transaction, the loop's end, runs `next_usn` again after the
/// first committed the start, one above it. A counter whose first number is
/// the highest an `i64` holds would leave the start written with no end,
/// so it is refused too, before anything is written.
fn update_number(lib: &rbl_db::Library, numbers: i64) -> Result<Option<CueCheck>, LibraryError> {
    let message = match super::edit::read::next_update_number(lib)? {
        Ok(next) if next.checked_add(numbers - 1).is_some() => return Ok(None),
        Ok(next) => format!(
            "the update number upstream's call takes is {next}, the highest there is: a loop add \
             takes two, and upstream's second transaction (the loop's end) would fail to number \
             its write after the first wrote the loop's start"
        ),
        Err(why) => {
            format!("{why}: upstream's call would fail to number its write, before it writes")
        }
    };
    Ok(Some(refused(CueRefusalReason::InvalidValue, message)))
}

/// The cue check without the update number.
fn rules(lib: &rbl_db::Library, change: &CueChange) -> Result<CueCheck, LibraryError> {
    if let Some(refusal) = arguments(change) {
        return Ok(refusal);
    }
    let (cue, edit) = match change {
        CueChange::Add {
            track,
            pad,
            position_ms,
        } => return add(lib, track, *pad, *position_ms, None),
        CueChange::AddLoop {
            track,
            pad,
            in_ms,
            out_ms,
            ..
        } => return add(lib, track, *pad, *in_ms, Some(*out_ms)),
        CueChange::Pad { cue, pad } => (cue, ByCue::Pad(*pad)),
        CueChange::Color { cue, color } => (cue, ByCue::Color(*color)),
        CueChange::Comment { cue, comment } => (cue, ByCue::Comment(comment)),
        CueChange::ActiveLoop { cue, on } => (cue, ByCue::ActiveLoop(*on)),
        CueChange::Delete { cue } => (cue, ByCue::Delete),
    };
    // What must exist: the cue (upstream's app looks it up first,
    // `owner_of`, `cues.rs:283`), then its track, live. The second is the
    // SDK's: `owner_of` does not look at the track, but the app's views show
    // only a live track's cues (its index holds only live tracks' cues,
    // `rbl-index/src/load.rs`, `read_cues`), so no edit it sends names a cue
    // of another.
    let Some(owner) = cue_owner(lib, cue)? else {
        return Ok(refused(
            CueRefusalReason::NotFound,
            format!("no cue {cue}: no live cue has that id"),
        ));
    };
    let Some(track) = live_track(lib, &owner)? else {
        return Ok(refused(
            CueRefusalReason::NotFound,
            format!(
                "cue {cue} belongs to track {owner}, which is not a live track: upstream's app \
                 edits only a live track's cues"
            ),
        ));
    };
    let rows = cue_rows(lib, &track.id)?;
    let Some(row) = rows.iter().find(|row| row.live && row.id == *cue) else {
        return Ok(refused(
            CueRefusalReason::NotFound,
            format!("no cue {cue} among track {}'s cues", track.id),
        ));
    };
    let written = |op, written_again| CueCheck::WouldWrite {
        op,
        track: track.id.clone(),
        cue: Some(row.id.clone()),
        shifted: Vec::new(),
        active_loop_cleared: None,
        written_again,
    };
    Ok(match edit {
        ByCue::Pad(pad) => pad_move(&track, &rows, row, pad),
        ByCue::Color(color) => color_change(&track, row, color),
        // Upstream's `set_cue_comment` writes also on no change, as the app
        // calls it (`Player.tsx:870` saves on Enter, unchanged too).
        // A NULL `Comment` becomes `''` for `""`: a change.
        ByCue::Comment(comment) => {
            written(CueOp::Comment, row.comment_text && row.comment == comment)
        }
        ByCue::ActiveLoop(on) => active_loop(&track, &rows, row, on),
        ByCue::Delete => written(CueOp::Delete, false),
    })
}

// ---------------------------------------------------------------- step 3

/// What needs no library: the ids, the letter, a loop's ends, the beat
/// pair, the colour, the comment. [`check`] runs it first; a cue edit runs
/// it alone before it opens the copy for writing, too.
pub(crate) fn arguments(change: &CueChange) -> Option<CueCheck> {
    match change {
        CueChange::Add { track, pad, .. } => track_id(track).or_else(|| pad_letter(*pad)),
        CueChange::AddLoop {
            track,
            pad,
            in_ms,
            out_ms,
            beats,
        } => track_id(track)
            .or_else(|| pad_letter(*pad))
            .or_else(|| loop_ends(*in_ms, *out_ms))
            .or_else(|| beats.and_then(beat_pair)),
        CueChange::Pad { cue, pad } => cue_id(cue).or_else(|| letter(*pad)),
        CueChange::Color { cue, color } => cue_id(cue).or_else(|| color.and_then(color_listed)),
        CueChange::Comment { cue, comment } => cue_id(cue).or_else(|| comment_sent(comment)),
        CueChange::ActiveLoop { cue, .. } | CueChange::Delete { cue } => cue_id(cue),
    }
}

/// A track id in its own decimal spelling, as the library reads address a
/// track (the index keys a row by its id as a number).
fn track_id(id: &str) -> Option<CueCheck> {
    (!id.parse::<u64>().is_ok_and(|n| n.to_string() == id)).then(|| {
        refused(
            CueRefusalReason::NotFound,
            format!(
                "the track id `{id}` is not a number in its own decimal spelling: the library \
                 reads cannot address such a track"
            ),
        )
    })
}

/// A cue id the index reads (`rbl_index::Cue::id`, `rbl-index/src/lib.rs:281`,
/// read by `read_cue`, `load.rs`): a decimal below 2^32, in its own
/// spelling; 0 is the index's mark of an id it cannot read (the app shows
/// such a cue with no controls, `dto.rs:312`).
fn cue_id(id: &str) -> Option<CueCheck> {
    let readable = id
        .parse::<u32>()
        .is_ok_and(|n| n != 0 && n.to_string() == id);
    (!readable).then(|| {
        refused(
            CueRefusalReason::NotFound,
            format!(
                "the cue id `{id}` is not one the library reads give (a number from 1 below \
                 2^32, in its own decimal spelling): no cue they list has it"
            ),
        )
    })
}

/// A hot cue letter's `Kind`, `A` to `P` in any case: upstream's
/// `rbl_index::Cue::kind_of_letter` (`rbl-index/src/lib.rs:435`), as the
/// app's `CueKind::number` (`cues.rs:44`).
fn kind_of(letter: char) -> Option<u8> {
    rbl_index::Cue::kind_of_letter(letter)
}

fn letter(pad: char) -> Option<CueCheck> {
    kind_of(pad).is_none().then(|| {
        refused(
            CueRefusalReason::InvalidValue,
            format!("{pad:?} is not a hot cue pad: rekordbox has A to P"),
        )
    })
}

fn pad_letter(pad: CuePad) -> Option<CueCheck> {
    match pad {
        CuePad::Memory => None,
        CuePad::Hot(pad) => letter(pad),
    }
}

/// A loop ends after it starts: upstream's `add_beat_loop` refuses
/// otherwise (`write.rs:3351`), and the app's rules skip such a loop.
fn loop_ends(in_ms: u32, out_ms: u32) -> Option<CueCheck> {
    (out_ms <= in_ms).then(|| {
        refused(
            CueRefusalReason::InvalidValue,
            format!("a loop has to end after it starts: {in_ms} ms to {out_ms} ms"),
        )
    })
}

/// A pair upstream's app makes (`beat_fraction`, `cues.rs:384`), by its own
/// arithmetic: its interface sends a length in beats as a number, `n` or
/// `1 / n`, and the app takes a whole number from 1 as `(n, 1)`, and less
/// than one beat as `(1, m)` when `1 / beats` is a whole `m` in `f64`. So
/// `(1, n)` is taken for the `n` whose `1 / (1 / n)` comes back whole (every
/// power of two, which is what the interface sends; not 49, the first that
/// does not). Upstream's crate takes any pair without a zero.
fn beat_pair(beats: BeatLoop) -> Option<CueCheck> {
    let BeatLoop {
        numerator,
        denominator,
    } = beats;
    let made = if denominator == 1 {
        numerator >= 1
    } else {
        numerator == 1 && denominator >= 2 && one_over_comes_back(denominator)
    };
    (!made).then(|| {
        refused(
            CueRefusalReason::InvalidValue,
            format!(
                "{numerator}/{denominator} is not a beat loop length upstream's app makes: a \
                 whole number of beats (n/1) or one over a whole number (1/n) that its \
                 arithmetic gives back"
            ),
        )
    })
}

/// `beat_fraction`'s test for a length under one beat, on `1 / n` as the
/// interface sends it: `1 / beats` whole and within `u16`, and `n` again.
// Exact on purpose, as the app's `fract() == 0.0`.
#[allow(clippy::float_cmp)]
fn one_over_comes_back(n: u16) -> bool {
    let beats = 1.0 / f64::from(n);
    let back = 1.0 / beats;
    back.fract() == 0.0 && (1.0..=f64::from(u16::MAX)).contains(&back) && back == f64::from(n)
}

/// A colour in one of the two lists: a memory colour (0 to 7) or one of
/// the picker's sixteen. Checked against the cue's kind once it is read.
fn color_listed(color: u8) -> Option<CueCheck> {
    (color > 7 && !HOT_CUE_PICKER.contains(&color)).then(|| {
        refused(
            CueRefusalReason::InvalidValue,
            format!(
                "{color} is no cue colour upstream's app offers: a memory cue takes 0 to 7, a hot \
                 cue one of {HOT_CUE_PICKER:?}"
            ),
        )
    })
}

/// A comment upstream's app sends: its name field is an `<input>`, which
/// drops line breaks (CR and LF) from what is typed or pasted, and it trims
/// what it saves with JavaScript's `trim` (`Player.tsx:850`, `:870`). So no
/// CR or LF, and nothing that trim takes off at either end; any other
/// character inside, a tab or another control character included, is
/// taken, as the field keeps it. Empty clears.
fn comment_sent(comment: &str) -> Option<CueCheck> {
    let why = if comment.contains(['\r', '\n']) {
        "holds a line break: upstream's app never sends one (its name field is one line of \
         text, and drops CR and LF)"
    } else if comment.starts_with(trimmed_by_the_app) || comment.ends_with(trimmed_by_the_app) {
        "begins or ends with white space, which upstream's app trims off before it saves a \
         comment: pass it trimmed"
    } else {
        return None;
    };
    Some(refused(
        CueRefusalReason::InvalidValue,
        format!("the comment {comment:?} {why}"),
    ))
}

// ---------------------------------------------------------------- an add

/// What the app's `memory_addition` finds (`cues.rs:197`).
enum Memory<'a> {
    /// An entry within 20 ms: that one is the cue.
    Existing(&'a str),
    /// Ten entries already.
    Full,
}

/// Upstream's app's `memory_addition`, as written there: a point matches a
/// live memory point whose start is within 20 ms, a loop a live memory
/// loop whose start and end are each within 20 ms, the nearest first (a
/// tie by id); with no match, ten entries (Kind 0 and 4, points and loops)
/// are a full list.
fn memory_addition(rows: &[CueRow], start: u32, end: Option<u32>) -> Option<Memory<'_>> {
    let mut count = 0_usize;
    let mut nearest: Option<(&str, u32)> = None;
    for (id, from, to) in rows.iter().filter_map(CueRow::memory_entry) {
        count += 1;
        let distance = from.abs_diff(start);
        if distance > MEMORY_MATCH_MS {
            continue;
        }
        let out_distance = match end {
            Some(out) if to > from && to.abs_diff(out) <= MEMORY_MATCH_MS => to.abs_diff(out),
            None if to <= from => 0,
            _ => continue,
        };
        let distance = distance + out_distance;
        if nearest.is_none_or(|(old, delta)| (distance, id) < (delta, old)) {
            nearest = Some((id, distance));
        }
    }
    nearest
        .map(|(id, _)| Memory::Existing(id))
        .or_else(|| (count >= MEMORY_ENTRIES).then_some(Memory::Full))
}

/// An add: the track live, its start inside it, then the app's
/// `apply_recorded` (`cues.rs:227`): the pad (`:241-258`), then the 20 ms
/// match and the ten (`:260-276`).
fn add(
    lib: &rbl_db::Library,
    track_id: &str,
    pad: CuePad,
    start: u32,
    end: Option<u32>,
) -> Result<CueCheck, LibraryError> {
    let op = if end.is_some() {
        CueOp::AddLoop
    } else {
        CueOp::Add
    };
    let Some(track) = live_track(lib, track_id)? else {
        return Ok(refused(
            CueRefusalReason::NotFound,
            format!("no live track {track_id}"),
        ));
    };
    if !track.uuid_text {
        return Ok(refused(
            CueRefusalReason::NotFound,
            format!(
                "track {track_id}'s UUID is not stored as text: upstream's add reads it as one \
                 and refuses the track (`no track {track_id}`)"
            ),
        ));
    }
    // The start only: the app's deck sends a playhead inside the track, but
    // does not clamp a loop's end (`beatLoopRange`, `src/lib/player.ts:1089`;
    // a pad or MEMORY pressed while that loop plays sends it,
    // `useHotCues.ts:186`, `useMemoryCues.ts:98-107`).
    let last = start;
    if let Some(bound) = track.last_ms().filter(|&bound| u64::from(last) > bound) {
        return Ok(refused(
            CueRefusalReason::InvalidValue,
            format!(
                "{last} ms is past the end of track {track_id} ({} s long; up to {bound} ms is \
                 taken, for rounding): upstream's app adds a cue only inside a track",
                track.length_sec
            ),
        ));
    }
    let rows = cue_rows(lib, track_id)?;
    match pad {
        CuePad::Hot(letter) => {
            let kind = kind_of(letter);
            let holders: Vec<&str> = rows
                .iter()
                .filter(|row| kind.is_some() && row.hot_kind() == kind)
                .map(|row| row.id.as_str())
                .collect();
            if !holders.is_empty() {
                return Ok(refused(
                    CueRefusalReason::PadTaken,
                    format!(
                        "hot cue {} is set (cue {}): upstream's app adds no cue to a pad that \
                         holds one",
                        letter.to_ascii_uppercase(),
                        holders.join(", cue ")
                    ),
                ));
            }
        }
        CuePad::Memory => match memory_addition(&rows, start, end) {
            Some(Memory::Existing(id)) => {
                return Ok(CueCheck::Matches {
                    cue: id.to_string(),
                })
            }
            Some(Memory::Full) => {
                return Ok(refused(
                    CueRefusalReason::MemoryFull,
                    format!(
                        "track {track_id} has {MEMORY_ENTRIES} memory cues or loops: upstream's \
                         app holds no more"
                    ),
                ))
            }
            None => {}
        },
    }
    Ok(CueCheck::WouldWrite {
        op,
        track: track.id,
        cue: None,
        shifted: Vec::new(),
        active_loop_cleared: None,
        written_again: false,
    })
}

// ------------------------------------------------------- an edit by cue

/// A cue whose `Kind` upstream's call reads as an integer, which fails on
/// anything stored otherwise; or one whose `Kind` is an integer the index
/// and upstream's call read as two different kinds. The index (and so
/// [`LibraryCopy::cues`], what a head shows) reads `Kind` as a `u8` and an
/// integer outside it (256, -1) as 0, a memory cue (`rbl-index`'s
/// `read_cue`); upstream's `set_cue_colour`, `move_hot_cue` and
/// `set_active_loop` read it as an `i64`, so the same row is a hot cue to
/// `set_cue_colour`, which would write a memory colour asked for it into
/// `ColorTableIndex`. A change whose meaning hangs on the kind (a colour, a
/// pad move, an Active Loop) is refused for such a row, naming the stored
/// `Kind`; a delete does not read it.
fn kind_unusable(row: &CueRow) -> Option<CueCheck> {
    let Some(kind) = row.kind.as_integer() else {
        return Some(refused(
            CueRefusalReason::InvalidValue,
            format!(
                "cue {}'s Kind is not stored as an integer ({:?}): upstream's call cannot read it",
                row.id, row.kind
            ),
        ));
    };
    (i64::from(row.kind_number()) != kind).then(|| {
        refused(
            CueRefusalReason::InvalidValue,
            format!(
                "cue {}'s Kind is stored as {kind}: the library reads list it as Kind {} (a \
                 memory cue), while upstream's call reads {kind}, so the two disagree on what \
                 the cue is",
                row.id,
                row.kind_number()
            ),
        )
    })
}

/// The pad of a hot cue `Kind`, by upstream's `move_hot_cue` (`write.rs:3410`).
fn slot_of(kind: i64) -> Option<usize> {
    HOT_CUE_SLOTS.iter().position(|&k| k == kind)
}

fn pad_name(slot: usize) -> char {
    u8::try_from(slot)
        .ok()
        .and_then(|slot| b'A'.checked_add(slot))
        .map_or('?', char::from)
}

/// A pad move: upstream's `move_hot_cue`'s refusals (`write.rs:3410`) in
/// its order, then the cues it shifts, by its rule.
fn pad_move(track: &LiveTrack, rows: &[CueRow], row: &CueRow, pad: char) -> CueCheck {
    if let Some(refusal) = kind_unusable(row) {
        return refusal;
    }
    let kind = row.kind.number();
    let Some(from) = slot_of(kind) else {
        let what = match kind {
            0 => "a memory cue: it has no hot cue pad".to_string(),
            4 => "the track's Active Loop, a memory loop: it has no hot cue pad".to_string(),
            _ => format!("not on a hot cue pad (Kind {kind})"),
        };
        return refused(
            CueRefusalReason::WrongKind,
            format!("cue {} is {what}", row.id),
        );
    };
    let to = kind_of(pad)
        .and_then(|kind| slot_of(i64::from(kind)))
        .unwrap_or(from);
    if from == to {
        // Upstream writes nothing for it; the app never sends it.
        return CueCheck::Unchanged {
            op: CueOp::Pad,
            track: track.id.clone(),
            cue: row.id.clone(),
        };
    }
    // Every live row upstream's shift reads (`Kind > 0`), as an integer.
    let read = |row: &&CueRow| {
        row.live
            && match &row.kind {
                Stored::Null => false,
                Stored::Real(value) => *value > 0.0,
                Stored::Integer(value) => *value > 0,
                Stored::Text(_) | Stored::Blob => true,
            }
    };
    if let Some(odd) = rows
        .iter()
        .filter(read)
        .find(|row| row.kind.as_integer().is_none())
    {
        return refused(
            CueRefusalReason::InvalidValue,
            format!(
                "cue {}'s Kind on track {} is not stored as an integer ({:?}): upstream's pad \
                 move cannot read the track's hot cues",
                odd.id, track.id, odd.kind
            ),
        );
    }
    // Each other cue upstream's shift moves, as it moves it: two cues on
    // one pad (a library the app keeps as it is, `cue_hot_slots_tests.rs:283`)
    // both move, as the app's HOT CUE drag sends it (`useHotCues.ts:211`).
    let mut shifted: Vec<(usize, PadShift)> = rows
        .iter()
        .filter(read)
        .filter(|other| other.id != row.id)
        .filter_map(|other| {
            let slot = slot_of(other.kind.as_integer()?)?;
            let target = if from < to && slot > from && slot <= to {
                slot - 1
            } else if from > to && slot >= to && slot < from {
                slot + 1
            } else {
                return None;
            };
            Some((
                slot,
                PadShift {
                    cue: other.id.clone(),
                    from: pad_name(slot),
                    to: pad_name(target),
                },
            ))
        })
        .collect();
    shifted.sort_by_key(|(slot, _)| *slot);
    CueCheck::WouldWrite {
        op: CueOp::Pad,
        track: track.id.clone(),
        cue: Some(row.id.clone()),
        shifted: shifted.into_iter().map(|(_, shift)| shift).collect(),
        active_loop_cleared: None,
        written_again: false,
    }
}

/// A colour: against the cue's kind as upstream's `set_cue_colour` reads it
/// (`write.rs:3283`: Kind 0 and 4 are memory cues, any other a hot cue),
/// in the lists upstream's app's menu offers (`CueColorMenu.tsx`).
fn color_change(track: &LiveTrack, row: &CueRow, color: Option<u8>) -> CueCheck {
    if let Some(refusal) = kind_unusable(row) {
        return refusal;
    }
    let memory = matches!(row.kind.number(), 0 | 4);
    if let Some(value) = color {
        if memory && value > 7 {
            return refused(
                CueRefusalReason::InvalidValue,
                format!(
                    "cue {} is a memory cue: its colour is 0 to 7, not {value}",
                    row.id
                ),
            );
        }
        if !memory && !HOT_CUE_PICKER.contains(&value) {
            return refused(
                CueRefusalReason::InvalidValue,
                format!(
                    "cue {} is a hot cue: its colour is one of upstream's app's picker, \
                     {HOT_CUE_PICKER:?}, not {value}",
                    row.id
                ),
            );
        }
    }
    // The value upstream writes (memory `Color`, none 255; hot
    // `ColorTableIndex`, none 0), against the one stored: a NULL, a -1 or a
    // value out of range with none asked is a change.
    let (stored, written) = if memory {
        (&row.color, color.map_or(255, i64::from))
    } else {
        (&row.color_table, color.map_or(0, i64::from))
    };
    CueCheck::WouldWrite {
        op: CueOp::Color,
        track: track.id.clone(),
        cue: Some(row.id.clone()),
        shifted: Vec::new(),
        active_loop_cleared: None,
        // Upstream writes the row also when it holds the value.
        written_again: stored.as_integer() == Some(written),
    }
}

/// The Active Loop: upstream's `set_active_loop`'s refusals (`write.rs:3523`)
/// on the columns it reads as integers, then the state.
fn active_loop(track: &LiveTrack, rows: &[CueRow], row: &CueRow, on: bool) -> CueCheck {
    if let Some(refusal) = kind_unusable(row) {
        return refusal;
    }
    let point = |value: &Stored| match value {
        Stored::Null => Some(None),
        Stored::Integer(n) => Some(Some(*n)),
        _ => None,
    };
    let (Some(in_ms), Some(out_ms)) = (point(&row.in_ms), point(&row.out_ms)) else {
        return refused(
            CueRefusalReason::InvalidValue,
            format!(
                "cue {}'s InMsec or OutMsec is not stored as an integer: upstream's call cannot \
                 read it",
                row.id
            ),
        );
    };
    let kind = row.kind.number();
    if kind != 0 && kind != 4 {
        return refused(
            CueRefusalReason::WrongKind,
            format!(
                "cue {} is a hot cue: only a memory loop can be the Active Loop",
                row.id
            ),
        );
    }
    if out_ms.unwrap_or(-1) <= in_ms.unwrap_or(0) {
        return refused(
            CueRefusalReason::WrongKind,
            format!(
                "cue {} is a memory cue point, not a loop: only a memory loop can be the Active \
                 Loop",
                row.id
            ),
        );
    }
    if (kind == 4) == on {
        return CueCheck::Unchanged {
            op: CueOp::ActiveLoop,
            track: track.id.clone(),
            cue: row.id.clone(),
        };
    }
    // Turning one on puts the track's Active Loop back to 0 (upstream's
    // `Kind = 4` in SQL, so a `Kind` stored as 4); rekordbox keeps one a
    // track, so the first by id is named.
    let cleared = on
        .then(|| {
            rows.iter()
                .find(|other| {
                    other.live && other.id != row.id && other.kind.as_integer() == Some(4)
                })
                .map(|other| other.id.clone())
        })
        .flatten();
    CueCheck::WouldWrite {
        op: CueOp::ActiveLoop,
        track: track.id.clone(),
        cue: Some(row.id.clone()),
        shifted: Vec::new(),
        active_loop_cleared: cleared,
        written_again: false,
    }
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;

    use super::*;
    use crate::testing::{fixture_library, fixture_sql, LibrarySpec, FIXTURE_PASSPHRASE};

    /// The rules read a row as upstream's app reads it: the SDK's own read
    /// of a track's rows gives, row for row, what upstream's writer's
    /// `cue_rows` gives through `CueRow::hot_kind` and
    /// `CueRow::memory_entry`, also for rows stored oddly. Upstream's writer
    /// is opened on a fixture in a temp folder and only read.
    #[test]
    fn rows_decode_as_upstreams_cue_rows() {
        let dir = tempfile::tempdir().unwrap();
        let master = fixture_library(dir.path(), &LibrarySpec::default()).unwrap();
        let track = "10000";
        let odd: [(&str, &str, &str, &str, &str); 17] = [
            ("8001", "1.75", "1000", "-1", "0"),
            ("8002", "'7'", "1000", "NULL", "0"),
            ("8003", "'x'", "1000", "NULL", "0"),
            ("8004", "NULL", "1000", "NULL", "0"),
            ("8005", "99", "1000", "NULL", "0"),
            ("8006", "-1", "1000", "NULL", "0"),
            ("8007", "4", "30000", "32000", "0"),
            ("8008", "0", "NULL", "NULL", "0"),
            ("8009", "0", "-1", "-1", "0"),
            ("8010", "0", "4294967296", "NULL", "0"),
            ("8011", "0", "30000.9", "-1", "0"),
            ("8012", "0", "'30000.9'", "'-1'", "0"),
            ("8013", "0", "x'01'", "x'02'", "0"),
            ("8014", "0", "1000", "2000", "1"),
            ("8015", "2", "1000", "NULL", "1"),
            ("8016", "0", "1000", "2000", "NULL"),
            ("8017", "4.5", "1000", "3000", "0"),
        ];
        let mut sql = String::new();
        for (id, kind, in_ms, out_ms, deleted) in odd {
            writeln!(
                sql,
                "INSERT INTO djmdCue (ID, ContentID, InMsec, OutMsec, Kind, Color, \
                 ColorTableIndex, Comment, rb_local_deleted, created_at, updated_at) VALUES \
                 ('{id}', '{track}', {in_ms}, {out_ms}, {kind}, -1, 0, '', {deleted}, \
                 '2026-01-01', '2026-01-01');"
            )
            .unwrap();
        }
        fixture_sql(&master, &sql).unwrap();
        let location = rbl_db::LibraryLocation {
            master_db: master.clone(),
            share_root: dir.path().join("share"),
            passphrase: FIXTURE_PASSPHRASE.into(),
            is_real_install: false,
        };
        let mut writer = rbl_db::write::Writer::open(location, dir.path().join("backups")).unwrap();
        writer.disable_automatic_backups();
        let upstream = writer.cue_rows(track).unwrap();
        let ours = cue_rows(writer.library(), track).unwrap();
        assert_eq!(ours.len(), upstream.len());
        assert_eq!(ours.len(), 4 + odd.len());
        for (mine, theirs) in ours.iter().zip(&upstream) {
            // The same row: upstream's `CueRow` keeps its id private, so it
            // is read from its `Debug`, which starts with it.
            assert!(
                format!("{theirs:?}").starts_with(&format!("CueRow {{ id: {:?},", mine.id)),
                "{mine:?} against {theirs:?}"
            );
            assert_eq!(mine.hot_kind(), theirs.hot_kind(), "{mine:?}");
            assert_eq!(mine.memory_entry(), theirs.memory_entry(), "{mine:?}");
        }
        // The odd rows read as the app's own tests read them.
        let row = |id: &str| ours.iter().find(|row| row.id == id).unwrap();
        assert_eq!(row("8001").hot_kind(), Some(1));
        assert_eq!(row("8002").kind, Stored::Integer(7));
        assert_eq!(row("8003").kind, Stored::Text("x".into()));
        assert_eq!(row("8010").memory_entry(), Some(("8010", 0, 0)));
        assert_eq!(row("8011").memory_entry(), Some(("8011", 30_000, 0)));
        assert_eq!(row("8012").memory_entry(), Some(("8012", 30_000, 0)));
        assert_eq!(row("8013").memory_entry(), Some(("8013", 0, 0)));
        assert_eq!(row("8014").memory_entry(), None);
        assert_eq!(row("8016").memory_entry(), None);
        assert_eq!(row("8017").memory_entry(), Some(("8017", 1000, 3000)));
    }

    /// The rows read as the index reads them ([`decoded_rows`], what a cue edit
    /// gives as a cue before it): the same cues as the list (the index's),
    /// also for rows stored oddly: a `Kind` stored as a real or text, NULL
    /// and negative points, a NULL `Color`, an id the index cannot read,
    /// deleted rows, comments and beats.
    /// A `Kind` stored as an integer outside a `u8` (256, -1): the index
    /// reads it as 0, a memory cue, and lists it so; upstream's calls read
    /// the `i64`, so to `set_cue_colour` it is a hot cue (a memory colour
    /// asked for it, 3, is in the picker, and would go to
    /// `ColorTableIndex`). Every change whose meaning hangs on the kind (a
    /// colour, a pad move, an Active Loop) is refused, `invalid_value`,
    /// naming the stored `Kind`; a delete, which reads no kind, is taken.
    #[test]
    fn a_kind_the_index_and_upstream_read_apart_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let master = fixture_library(dir.path(), &LibrarySpec::default()).unwrap();
        fixture_sql(
            &master,
            "INSERT INTO djmdCue (ID, ContentID, InMsec, OutMsec, Kind, Color, \
             ColorTableIndex, Comment, rb_local_deleted, created_at, updated_at) VALUES \
             ('8101', '10003', 1000, 3000, 256, -1, 0, '', 0, '2026-01-01', '2026-01-01'), \
             ('8102', '10003', 5000, 7000, -1, -1, 0, '', 0, '2026-01-01', '2026-01-01');",
        )
        .unwrap();
        let options = crate::library::model::LibraryOptions {
            passphrase: Some(FIXTURE_PASSPHRASE.into()),
            ..Default::default()
        };
        let copy = LibraryCopy::open(&master, &options).unwrap();
        // The reads list both as memory loops.
        let listed = copy.cues("10003").unwrap();
        assert_eq!(listed.len(), 2);
        assert!(listed
            .iter()
            .all(|cue| cue.kind == CueInfoKind::Memory && cue.pad.is_none()));
        for (cue, stored) in [("8101", "256"), ("8102", "-1")] {
            for change in [
                CueChange::Color {
                    cue: cue.into(),
                    color: Some(3),
                },
                CueChange::Color {
                    cue: cue.into(),
                    color: None,
                },
                CueChange::Pad {
                    cue: cue.into(),
                    pad: 'A',
                },
                CueChange::ActiveLoop {
                    cue: cue.into(),
                    on: true,
                },
            ] {
                let CueCheck::WouldRefuse { reason, message } =
                    copy.check_cue_change(&change).unwrap()
                else {
                    panic!("{change:?}: not refused");
                };
                assert_eq!(reason, CueRefusalReason::InvalidValue, "{message}");
                assert!(
                    message.contains(&format!("cue {cue}'s Kind is stored as {stored}")),
                    "{message}"
                );
            }
            assert!(matches!(
                copy.check_cue_change(&CueChange::Delete { cue: cue.into() })
                    .unwrap(),
                CueCheck::WouldWrite {
                    op: CueOp::Delete,
                    ..
                }
            ));
        }
        // A `Kind` inside a `u8` reads alike: 0 and 4 memory, the rest hot.
        for kind in [0_i64, 4, 1, 17, 99, 255] {
            let row = CueRow {
                id: "1".into(),
                live: true,
                kind: Stored::Integer(kind),
                in_ms: Stored::Integer(0),
                out_ms: Stored::Null,
                color: Stored::Null,
                color_table: Stored::Integer(0),
                beat_loop: Stored::Null,
                comment: String::new(),
                comment_text: true,
            };
            assert_eq!(kind_unusable(&row), None, "{kind}");
        }
    }

    #[test]
    fn rows_decode_as_the_index_reads_them() {
        let dir = tempfile::tempdir().unwrap();
        let master = fixture_library(dir.path(), &LibrarySpec::default()).unwrap();
        let rows: [(&str, &str, &str, &str, &str, &str, &str); 12] = [
            ("8001", "1.75", "1000", "-1", "NULL", "22", "0"),
            ("8002", "'7'", "1000", "NULL", "3", "NULL", "0"),
            ("8003", "0", "NULL", "NULL", "NULL", "0", "0"),
            ("8004", "0", "-5", "-1", "-1", "0", "0"),
            ("8005", "4", "30000", "32000", "9", "0", "0"),
            ("8006", "0", "'30000.9'", "'-1'", "'2'", "0", "0"),
            ("8007", "2", "1000", "NULL", "-1", "64", "1"),
            ("8008", "99", "1000", "NULL", "-1", "0", "0"),
            ("x8009", "0", "1000", "NULL", "4", "0", "0"),
            ("4294967296", "3", "1000", "NULL", "-1", "1", "0"),
            ("8011", "0", "40000", "48000", "255", "0", "0"),
            ("8012", "17", "1000", "NULL", "-1", "300", "0"),
        ];
        let mut sql = String::new();
        for (id, kind, in_ms, out_ms, color, table, deleted) in rows {
            writeln!(
                sql,
                "INSERT INTO djmdCue (ID, ContentID, InMsec, OutMsec, Kind, Color, \
                 ColorTableIndex, Comment, BeatLoopSize, rb_local_deleted, created_at, \
                 updated_at) VALUES ('{id}', '10005', {in_ms}, {out_ms}, {kind}, {color}, \
                 {table}, 'c {id}', {}, {deleted}, '2026-01-01', '2026-01-01');",
                (4 << 16) | 1
            )
            .unwrap();
        }
        fixture_sql(&master, &sql).unwrap();
        let copy = LibraryCopy::open(
            &master,
            &crate::library::model::LibraryOptions {
                passphrase: Some(FIXTURE_PASSPHRASE.into()),
                ..Default::default()
            },
        )
        .unwrap();
        let sorted = |mut cues: Vec<CueInfo>| {
            cues.sort_by_cached_key(|cue| format!("{cue:?}"));
            cues
        };
        for track in ["10000", "10001", "10002", "10003", "10005"] {
            let listed = read(&copy, track).unwrap();
            let rows: Vec<CueInfo> = decoded_rows(&copy.db, track)
                .unwrap()
                .into_iter()
                .map(|(_, info)| info)
                .collect();
            assert_eq!(sorted(rows), sorted(listed.clone()), "{track}");
            if track == "10005" {
                assert_eq!(listed.len(), 11, "{listed:#?}");
            }
        }
    }

    #[test]
    fn stored_numbers_read_as_upstream_reads_them() {
        assert_eq!(Stored::Integer(-1).number(), -1);
        assert_eq!(Stored::Real(5.9).number(), 5);
        assert_eq!(Stored::Real(f64::NAN).number(), 0);
        assert_eq!(Stored::Real(1e30).number(), i64::MAX);
        assert_eq!(Stored::Text(" 7 ".into()).number(), 7);
        assert_eq!(Stored::Text("7.5".into()).number(), 7);
        assert_eq!(Stored::Text("x".into()).number(), 0);
        assert_eq!(Stored::Null.number(), 0);
        assert_eq!(Stored::Blob.number(), 0);
    }

    #[test]
    fn beats_are_shown_as_stored() {
        let shown = |value: i64| beats_shown(&Stored::Integer(value));
        assert_eq!(shown((4 << 16) | 1).as_deref(), Some("4"));
        assert_eq!(shown((1 << 16) | 2).as_deref(), Some("1/2"));
        assert_eq!(shown((3 << 16) | 2).as_deref(), Some("3/2"));
        assert_eq!(shown(0), None);
        assert_eq!(shown(-5), None);
        assert_eq!(beats_shown(&Stored::Null), None);
    }

    #[test]
    fn the_picker_labels_its_sixteen_and_no_other() {
        assert_eq!(picker_label(49).as_deref(), Some("Color 1"));
        assert_eq!(picker_label(22).as_deref(), Some("Color 10"));
        assert_eq!(picker_label(46).as_deref(), Some("Color 16"));
        assert_eq!(picker_label(21), None);
        assert_eq!(picker_label(0), None);
        assert_eq!(drawn_rgb(22).as_deref(), Some("#28E214"));
    }

    /// `(1, n)` as the app's `beat_fraction` gives it back from `1 / n`:
    /// every power of two, and not 49, the first that does not.
    #[test]
    fn one_over_n_is_taken_as_the_app_takes_it() {
        for n in [2, 3, 4, 8, 16, 32, 48, 64, 1024, 32_768] {
            assert!(one_over_comes_back(n), "{n}");
        }
        assert!(!one_over_comes_back(49));
        assert!((2..49).all(one_over_comes_back));
        let pair = |numerator, denominator| {
            beat_pair(BeatLoop {
                numerator,
                denominator,
            })
            .is_none()
        };
        assert!(pair(1, 64) && pair(1, 1) && pair(65_535, 1));
        assert!(!pair(1, 49) && !pair(3, 2) && !pair(0, 1) && !pair(1, 0));
    }

    #[test]
    fn pad_names_run_a_to_p() {
        assert_eq!(pad_name(0), 'A');
        assert_eq!(pad_name(15), 'P');
        for (slot, kind) in HOT_CUE_SLOTS.iter().enumerate() {
            let letter = pad_name(slot);
            assert_eq!(kind_of(letter).map(i64::from), Some(*kind), "{letter}");
        }
    }
}
