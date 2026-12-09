//! Shape lock for the edit surface (the add, edit, My Tag edit, reload,
//! delete, playlist and cue outcomes, the read-back): a hand-built value of each type
//! serialises to exactly the fixture and round-trips. Any change here is a
//! deliberate fixture edit in the same PR (`docs/json-shape.md`, versioning
//! rule). Needs the feature `rekordbox` (the types exist without `write`).
#![cfg(feature = "rekordbox")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::too_many_lines)] // one data table

use std::collections::BTreeMap;

use rbx_sdk::library::PlaylistKind;
use rbx_sdk::library::{Holder, PlaylistRef};
use rbx_sdk::{
    AddFailure, AddOutcome, AddRefusal, AddRefusalReason, Added, AnalysedKey, AnalysisFileSummary,
    AnalysisFilesSummary, DeleteFailure, DeleteOutcome, DeleteRefusal, DeleteRefusalReason,
    Deleted, DeletedTrack, EditFailure, EditField, EditOutcome, EditRefusal, EditRefusalReason,
    Edited, ErrorInfo, ErrorKind, FieldValue, FolderSpelling, KeyNote, KeyNoteReason,
    LibraryPathFor, PairUsed, RowSnapshot, RunningApp, SpellingNote, WriteChecks, WrittenFile,
    EDIT_SCHEMA_VERSION,
};
use rbx_sdk::{
    CueEdited, CueFailure, CueInfo, CueInfoKind, CueOp, CueOutcome, CueRefusal, CueRefusalReason,
    CueTrack, PadShift, LIBRARY_SCHEMA_VERSION,
};
use rbx_sdk::{
    DeletedPlaylist, EditedPlaylist, PlaylistEdited, PlaylistFailure, PlaylistOp, PlaylistOutcome,
    PlaylistRefusal, PlaylistRefusalReason, PlaylistValue,
};
use rbx_sdk::{MyTagOp, MyTagRef, MyTagsEdited, MyTagsFailure, MyTagsOutcome, MyTagsRefusal};
use rbx_sdk::{
    NewLookupRow, ReloadChange, ReloadCover, ReloadFailure, ReloadOutcome, ReloadRefusal, Reloaded,
};
use serde_json::Value;

const ANALYSIS: &str = "/PIONEER/USBANLZ/1a2/b3c4d5-e6f7-4a8b-9c0d-1e2f3a4b5c6d/ANLZ0000.DAT";

fn written(extension: &str, size: u64, digit: char) -> WrittenFile {
    WrittenFile {
        path: ANALYSIS.replace("DAT", extension),
        size,
        sha256: std::iter::repeat_n(digit, 64).collect(),
    }
}

fn added_full() -> Added {
    Added {
        schema_version: EDIT_SCHEMA_VERSION,
        local_path: "/local/music/Caf\u{e9}/click 120.wav".into(),
        stored_path: "/Volumes/Music/Caf\u{e9}/click 120.wav".into(),
        pair: Some(PairUsed {
            index: 0,
            from: "/Volumes/Music".into(),
            to: "/local/music".into(),
        }),
        path_rewritten: true,
        id: "123456789".into(),
        uuid: "1a2b3c4d5-e6f7-4a8b-9c0d-1e2f3a4b5c6d".into(),
        row_only: false,
        analysis_path: Some(ANALYSIS.into()),
        files: vec![
            written("DAT", 1932, 'a'),
            written("EXT", 25_000, 'b'),
            written("2EX", 30_000, 'c'),
        ],
        bpm: Some(120.0),
        bpm_x100: Some(12000),
        key: Some("Am".into()),
        analysed_key: Some(AnalysedKey {
            classic: "Am".into(),
            camelot: "8A".into(),
        }),
        key_note: None,
        spelling_note: Some(SpellingNote {
            message: "the library spells /Volumes/Music/Caf\u{e9} another way (letter case \
                      or Unicode form); the path is stored as given"
                .into(),
            folders: vec![FolderSpelling {
                folder: "/Volumes/Music/Caf\u{e9}".into(),
                library: vec!["/Volumes/Music/Cafe\u{301}".into()],
                letter_case: false,
                unicode_form: true,
            }],
        }),
        length_sec: 90,
        beats: Some(180),
        first_beat_ms: Some(3),
        artwork_path: Some("/PIONEER/Artwork/0ab/0ab12345-6789/artwork.png".into()),
        overridden_checks: None,
    }
}

fn added_row_only() -> Added {
    Added {
        schema_version: EDIT_SCHEMA_VERSION,
        local_path: "/local/music/control.wav".into(),
        stored_path: "/local/music/control.wav".into(),
        pair: None,
        path_rewritten: false,
        id: "987654321".into(),
        uuid: "0f0e0d0c-0b0a-4908-8706-050403020100".into(),
        row_only: true,
        analysis_path: None,
        files: Vec::new(),
        bpm: None,
        bpm_x100: None,
        key: None,
        analysed_key: None,
        key_note: None,
        spelling_note: None,
        length_sec: 60,
        beats: None,
        first_beat_ms: None,
        artwork_path: None,
        overridden_checks: None,
    }
}

fn added_key_note() -> Added {
    Added {
        key: None,
        key_note: Some(KeyNote {
            reason: KeyNoteReason::NoMatchingRow,
            detected: Some("Am".into()),
            message: "the analysis found Am (8A), and the library has no key row for it in any \
                      notation: no key is written"
                .into(),
        }),
        spelling_note: None,
        ..added_full()
    }
}

/// A genre edited through a map: names before and after, ids as stored.
fn edited_mapped() -> Edited {
    Edited {
        schema_version: EDIT_SCHEMA_VERSION,
        id: "123456789".into(),
        title: "click 120".into(),
        field: EditField::Genre,
        value: "Techno".into(),
        column: "GenreID".into(),
        changed: true,
        before: Some(FieldValue::Text("House".into())),
        after: Some(FieldValue::Text("Techno".into())),
        stored_before: Some(FieldValue::Text("41".into())),
        stored_after: Some(FieldValue::Text("987654321".into())),
        stored_path: "/Volumes/Music/set/click 120.aiff".into(),
        local_path: "/local/music/set/click 120.aiff".into(),
        mapped: Some(true),
        artwork_files: None,
        artwork_files_kept: None,
        overridden_checks: None,
    }
}

/// The same genre edit, written with the write checks overridden: the
/// database's sidecar files beside it (another connection held them, so
/// the read-back found them too, and the checks named the program) and
/// rekordbox's agent running.
fn edited_overridden() -> Edited {
    Edited {
        overridden_checks: Some(WriteChecks {
            sidecars: vec!["master.db-shm".into(), "master.db-wal".into()],
            apps_running: vec![RunningApp::RekordboxAgent],
            holders: Some(vec![Holder {
                pid: 4121,
                name: "sqlitebrowser".into(),
            }]),
            holders_error: None,
        }),
        ..edited_mapped()
    }
}

/// A rating the track already had, no map: numbers, nothing written,
/// `mapped` absent.
fn edited_unchanged() -> Edited {
    Edited {
        field: EditField::Rating,
        value: "4".into(),
        column: "Rating".into(),
        changed: false,
        before: Some(FieldValue::Integer(4)),
        after: Some(FieldValue::Integer(4)),
        stored_before: Some(FieldValue::Integer(4)),
        stored_after: Some(FieldValue::Integer(4)),
        local_path: "/Volumes/Music/set/click 120.aiff".into(),
        mapped: None,
        ..edited_mapped()
    }
}

/// The analysis lock asked for on a track that already has it: the lock as
/// `analysis.locked` shows it (1), `Analysed` as stored, `changed: false`,
/// though upstream wrote the row again.
fn edited_analysis_lock() -> Edited {
    Edited {
        field: EditField::AnalysisLock,
        value: "1".into(),
        column: "Analysed".into(),
        changed: false,
        before: Some(FieldValue::Integer(1)),
        after: Some(FieldValue::Integer(1)),
        stored_before: Some(FieldValue::Integer(233)),
        stored_after: Some(FieldValue::Integer(233)),
        ..edited_unchanged()
    }
}

/// A key cleared: `null` shown and stored.
fn edited_cleared() -> Edited {
    Edited {
        field: EditField::Key,
        value: String::new(),
        column: "KeyID".into(),
        before: Some(FieldValue::Text("Am".into())),
        after: None,
        stored_before: Some(FieldValue::Text("7".into())),
        stored_after: None,
        ..edited_unchanged()
    }
}

const ARTWORK: &str = "/PIONEER/Artwork/3f2/3f2a9c1e-8d4b-4c2a-9e1f-0b7d5a6c4e21";

/// An artwork file as an artwork edit reports it.
fn artwork_file(name: &str, size: u64, digit: char) -> WrittenFile {
    WrittenFile {
        path: format!("{ARTWORK}/{name}"),
        size,
        sha256: std::iter::repeat_n(digit, 64).collect(),
    }
}

/// An artwork set on a track with none (`""` stored): the new path and the
/// three files upstream wrote, read back.
fn edited_artwork() -> Edited {
    Edited {
        field: EditField::Artwork,
        value: "/srv/covers/click.png".into(),
        column: "ImagePath".into(),
        changed: true,
        before: None,
        after: Some(FieldValue::Text(format!("{ARTWORK}/artwork.png"))),
        stored_before: Some(FieldValue::Text(String::new())),
        stored_after: Some(FieldValue::Text(format!("{ARTWORK}/artwork.png"))),
        artwork_files: Some(vec![
            artwork_file("artwork.png", 48_213, 'a'),
            artwork_file("artwork_m.jpg", 9120, 'b'),
            artwork_file("artwork_s.jpg", 2311, 'c'),
        ]),
        ..edited_mapped()
    }
}

/// An artwork clear: `""` stored, no file written (the old files stay).
fn edited_artwork_cleared() -> Edited {
    Edited {
        field: EditField::Artwork,
        value: String::new(),
        column: "ImagePath".into(),
        changed: true,
        before: Some(FieldValue::Text(format!("{ARTWORK}/artwork.png"))),
        after: None,
        stored_before: Some(FieldValue::Text(format!("{ARTWORK}/artwork.png"))),
        stored_after: Some(FieldValue::Text(String::new())),
        artwork_files: Some(Vec::new()),
        artwork_files_kept: Some(vec![
            format!("{ARTWORK}/artwork.png"),
            format!("{ARTWORK}/artwork_m.jpg"),
            format!("{ARTWORK}/artwork_s.jpg"),
        ]),
        ..edited_unchanged()
    }
}

fn tag(id: &str, name: &str, category: &str) -> MyTagRef {
    MyTagRef {
        id: id.into(),
        name: name.into(),
        category: category.into(),
    }
}

/// A My Tag added through a map: the track's tags before and after, named.
fn edited_my_tags_add() -> MyTagsEdited {
    MyTagsEdited {
        schema_version: EDIT_SCHEMA_VERSION,
        id: "123456789".into(),
        title: "click 120".into(),
        field: "my_tags".into(),
        op: MyTagOp::Add,
        tags: vec!["67".into()],
        changed: true,
        before: vec![tag("71", "Peak", "Situation")],
        after: vec![
            tag("71", "Peak", "Situation"),
            tag("67", "Warm-up", "Situation"),
        ],
        rows: 1,
        stored_path: "/Volumes/Music/set/click 120.aiff".into(),
        local_path: "/local/music/set/click 120.aiff".into(),
        mapped: Some(true),
        overridden_checks: None,
    }
}

/// A tag removed that the track did not have, no map, the write checks
/// overridden: nothing written, `mapped` absent, and a tag the catalog does
/// not list (an empty name and category).
fn edited_my_tags_unchanged() -> MyTagsEdited {
    let tags = vec![tag("71", "Peak", "Situation"), tag("99", "", "")];
    MyTagsEdited {
        op: MyTagOp::Remove,
        changed: false,
        before: tags.clone(),
        after: tags,
        rows: 0,
        local_path: "/Volumes/Music/set/click 120.aiff".into(),
        mapped: None,
        overridden_checks: Some(WriteChecks {
            sidecars: vec!["master.db-shm".into(), "master.db-wal".into()],
            apps_running: Vec::new(),
            holders: Some(Vec::new()),
            holders_error: None,
        }),
        ..edited_my_tags_add()
    }
}

/// One track removed through a map: its playlist, its analysis path.
fn deleted_mapped() -> Deleted {
    Deleted {
        schema_version: EDIT_SCHEMA_VERSION,
        tracks: vec![DeletedTrack {
            id: "123456789".into(),
            title: "click 120".into(),
            stored_path: "/Volumes/Music/set/click 120.aiff".into(),
            local_path: "/local/music/set/click 120.aiff".into(),
            mapped: Some(true),
            analysis_path: Some(ANALYSIS.into()),
            artwork_path: None,
            playlists: vec![PlaylistRef {
                id: "55".into(),
                name: "Warm-up".into(),
                path: vec!["Sets".into(), "Warm-up".into()],
            }],
        }],
        not_found: Vec::new(),
        rows: 2,
        overridden_checks: None,
    }
}

/// No map (`mapped` absent), artwork and no analysis, two playlists, and an
/// id that is not a live track.
fn deleted_unmapped() -> Deleted {
    Deleted {
        schema_version: EDIT_SCHEMA_VERSION,
        tracks: vec![DeletedTrack {
            id: "987654321".into(),
            title: "control".into(),
            stored_path: "/local/music/control.wav".into(),
            local_path: "/local/music/control.wav".into(),
            mapped: None,
            analysis_path: None,
            artwork_path: Some("/PIONEER/Artwork/0ab/0ab12345-6789/artwork.png".into()),
            playlists: vec![
                PlaylistRef {
                    id: "55".into(),
                    name: "Warm-up".into(),
                    path: vec!["Sets".into(), "Warm-up".into()],
                },
                PlaylistRef {
                    id: "57".into(),
                    name: "Loose".into(),
                    path: vec!["Loose".into()],
                },
            ],
        }],
        not_found: vec!["424242".into()],
        rows: 3,
        overridden_checks: None,
    }
}

fn warm_up() -> EditedPlaylist {
    EditedPlaylist {
        id: "55".into(),
        name: "Warm-up".into(),
        kind: PlaylistKind::Playlist,
        path: vec!["Sets".into(), "Warm-up".into()],
    }
}

/// A playlist made in a folder at an index: its two siblings numbered
/// again, so three rows.
fn playlist_created() -> PlaylistEdited {
    PlaylistEdited {
        schema_version: EDIT_SCHEMA_VERSION,
        op: PlaylistOp::Create,
        playlist: EditedPlaylist {
            id: "88".into(),
            ..warm_up()
        },
        changed: true,
        rows: 3,
        index: Some(1),
        before: None,
        after: None,
        removed: None,
        already_in_playlist: None,
        not_in_playlist: None,
        overridden_checks: None,
    }
}

/// A rename to the name the playlist had, with the write checks
/// overridden: not changed, not called, nothing written.
fn playlist_renamed_unchanged() -> PlaylistEdited {
    PlaylistEdited {
        schema_version: EDIT_SCHEMA_VERSION,
        op: PlaylistOp::Rename,
        playlist: warm_up(),
        changed: false,
        rows: 0,
        index: None,
        before: Some(PlaylistValue::Name("Warm-up".into())),
        after: Some(PlaylistValue::Name("Warm-up".into())),
        removed: None,
        already_in_playlist: None,
        not_in_playlist: None,
        overridden_checks: Some(WriteChecks {
            sidecars: vec!["master.db-shm".into(), "master.db-wal".into()],
            apps_running: vec![RunningApp::RekordboxAgent],
            holders: Some(vec![Holder {
                pid: 4121,
                name: "sqlitebrowser".into(),
            }]),
            holders_error: None,
        }),
    }
}

/// A folder deleted with a playlist (two entries) and an intelligent
/// playlist under it: three nodes and two entries.
fn playlist_deleted() -> PlaylistEdited {
    let sets = EditedPlaylist {
        id: "12".into(),
        name: "Sets".into(),
        kind: PlaylistKind::Folder,
        path: vec!["Sets".into()],
    };
    let removed = |n: &EditedPlaylist, track_count| DeletedPlaylist {
        id: n.id.clone(),
        name: n.name.clone(),
        kind: n.kind,
        path: n.path.clone(),
        track_count,
    };
    let fast = EditedPlaylist {
        id: "57".into(),
        name: "Fast".into(),
        kind: PlaylistKind::Smart,
        path: vec!["Sets".into(), "Fast".into()],
    };
    PlaylistEdited {
        schema_version: EDIT_SCHEMA_VERSION,
        op: PlaylistOp::Delete,
        playlist: sets.clone(),
        changed: true,
        rows: 5,
        index: None,
        before: None,
        after: None,
        removed: Some(vec![
            removed(&sets, 0),
            removed(&warm_up(), 2),
            removed(&fast, 0),
        ]),
        already_in_playlist: None,
        not_in_playlist: None,
        overridden_checks: None,
    }
}

/// Two tracks added to Warm-up (which holds `101` and `102`), one it held
/// passed over.
fn playlist_tracks_added() -> PlaylistEdited {
    let members =
        |ids: &[&str]| PlaylistValue::Members(ids.iter().map(|id| (*id).into()).collect());
    PlaylistEdited {
        schema_version: EDIT_SCHEMA_VERSION,
        op: PlaylistOp::AddTracks,
        playlist: warm_up(),
        changed: true,
        rows: 2,
        index: None,
        before: Some(members(&["101", "102"])),
        after: Some(members(&["101", "102", "103", "104"])),
        removed: None,
        already_in_playlist: Some(vec!["101".into()]),
        not_in_playlist: None,
        overridden_checks: None,
    }
}

/// A track removed from Warm-up, the one left numbered again (two rows),
/// a track not held named.
fn playlist_tracks_removed() -> PlaylistEdited {
    let members =
        |ids: &[&str]| PlaylistValue::Members(ids.iter().map(|id| (*id).into()).collect());
    PlaylistEdited {
        schema_version: EDIT_SCHEMA_VERSION,
        op: PlaylistOp::RemoveTracks,
        playlist: warm_up(),
        changed: true,
        rows: 2,
        index: None,
        before: Some(members(&["101", "102"])),
        after: Some(members(&["102"])),
        removed: None,
        already_in_playlist: None,
        not_in_playlist: Some(vec!["999".into()]),
        overridden_checks: None,
    }
}

/// A reorder of Warm-up to the order it has: every entry written all the
/// same.
fn playlist_reordered_unchanged() -> PlaylistEdited {
    let members = PlaylistValue::Members(vec!["101".into(), "102".into()]);
    PlaylistEdited {
        schema_version: EDIT_SCHEMA_VERSION,
        op: PlaylistOp::Reorder,
        playlist: warm_up(),
        changed: false,
        rows: 2,
        index: None,
        before: Some(members.clone()),
        after: Some(members),
        removed: None,
        already_in_playlist: None,
        not_in_playlist: Some(Vec::new()),
        overridden_checks: None,
    }
}

/// A reload through a map that changed the title and the artist (a new
/// artist row) and wrote the genre and the year again; the track had
/// artwork.
fn reloaded_changed() -> Reloaded {
    Reloaded {
        schema_version: EDIT_SCHEMA_VERSION,
        id: "123456789".into(),
        title: "click 120".into(),
        stored_path: "/srv/music/set/click 120.aiff".into(),
        file: "/srv/music/set/click 120.aiff".into(),
        local_path: "/local/music/set/click 120.aiff".into(),
        mapped: Some(true),
        changed: true,
        columns_written: 6,
        changes: vec![
            ReloadChange {
                column: "Title".into(),
                before: Some(FieldValue::Text("click 120".into())),
                after: Some(FieldValue::Text("Click (Extended)".into())),
                before_name: None,
                after_name: None,
            },
            ReloadChange {
                column: "ArtistID".into(),
                before: Some(FieldValue::Text("2001".into())),
                after: Some(FieldValue::Text("2002".into())),
                before_name: Some("Someone".into()),
                after_name: Some("Someone Else".into()),
            },
            ReloadChange {
                column: "TrackNo".into(),
                before: None,
                after: Some(FieldValue::Integer(3)),
                before_name: None,
                after_name: None,
            },
        ],
        new_rows: vec![NewLookupRow {
            table: "djmdArtist".into(),
            id: "2002".into(),
            name: "Someone Else".into(),
        }],
        cover: ReloadCover::Kept,
        artwork_files: Vec::new(),
        overridden_checks: None,
    }
}

/// The same file again, no map: nothing changed, the row written; a key the
/// library holds under another name made its own row before, so none now.
fn reloaded_unchanged() -> Reloaded {
    Reloaded {
        title: "Click (Extended)".into(),
        local_path: "/srv/music/set/click 120.aiff".into(),
        mapped: None,
        changed: false,
        columns_written: 6,
        changes: Vec::new(),
        new_rows: Vec::new(),
        ..reloaded_changed()
    }
}

/// A track with no artwork whose file has a JPEG cover: filed, and a key
/// the library names `Am` made its own `8A` row (decision 9).
fn reloaded_cover_written() -> Reloaded {
    let folder = "/PIONEER/Artwork/3f2/3f2a9c1e-8d4b-4c2a-9e1f-0b7d5a6c4e21";
    let file = |name: &str, size: u64, digit: char| WrittenFile {
        path: format!("{folder}/{name}"),
        size,
        sha256: std::iter::repeat_n(digit, 64).collect(),
    };
    Reloaded {
        changes: vec![
            ReloadChange {
                column: "KeyID".into(),
                before: Some(FieldValue::Text("7".into())),
                after: Some(FieldValue::Text("4101".into())),
                before_name: Some("Am".into()),
                after_name: Some("8A".into()),
            },
            ReloadChange {
                column: "ImagePath".into(),
                before: None,
                after: Some(FieldValue::Text(format!("{folder}/artwork.jpg"))),
                before_name: None,
                after_name: None,
            },
        ],
        new_rows: vec![NewLookupRow {
            table: "djmdKey".into(),
            id: "4101".into(),
            name: "8A".into(),
        }],
        cover: ReloadCover::Written,
        artwork_files: vec![
            file("artwork.jpg", 48_211, 'a'),
            file("artwork_m.jpg", 9_870, 'b'),
            file("artwork_s.jpg", 2_114, 'c'),
        ],
        ..reloaded_unchanged()
    }
}

fn click() -> CueTrack {
    CueTrack {
        id: "123456789".into(),
        title: "click 120".into(),
    }
}

/// A hot cue as `LibraryCopy::cues` gives it.
fn hot_cue(id: &str, pad: char) -> CueInfo {
    CueInfo {
        schema_version: LIBRARY_SCHEMA_VERSION,
        id: id.into(),
        kind: CueInfoKind::Hot,
        pad: Some(pad),
        position_ms: 8000,
        end_ms: None,
        active_loop: false,
        beats: None,
        color: Some(22),
        color_name: Some("Color 10".into()),
        color_rgb: Some("#28E214".into()),
        comment: "Drop".into(),
    }
}

/// A memory loop as `LibraryCopy::cues` gives it.
fn memory_loop(id: &str, active_loop: bool) -> CueInfo {
    CueInfo {
        schema_version: LIBRARY_SCHEMA_VERSION,
        id: id.into(),
        kind: CueInfoKind::Memory,
        pad: None,
        position_ms: 40_000,
        end_ms: Some(41_875),
        active_loop,
        beats: Some("4".into()),
        color: Some(4),
        color_name: Some("Green".into()),
        color_rgb: None,
        comment: String::new(),
    }
}

/// The pad move of `docs/json-shape.md`'s example: C to A, A and B shifted.
fn cue_pad_moved() -> CueEdited {
    CueEdited {
        schema_version: EDIT_SCHEMA_VERSION,
        op: CueOp::Pad,
        track: click(),
        cue: "4711".into(),
        changed: true,
        matched: None,
        rows: 3,
        before: Some(hot_cue("4711", 'C')),
        after: Some(hot_cue("4711", 'A')),
        shifted: Some(vec![
            PadShift {
                cue: "4702".into(),
                from: 'A',
                to: 'B',
            },
            PadShift {
                cue: "4705".into(),
                from: 'B',
                to: 'C',
            },
        ]),
        active_loop_cleared: None,
        overridden_checks: None,
    }
}

fn cue_memory_matched() -> CueEdited {
    CueEdited {
        op: CueOp::Add,
        cue: "4720".into(),
        changed: false,
        matched: Some(true),
        rows: 0,
        before: None,
        // A memory cue point matches a memory cue point only.
        after: Some(CueInfo {
            end_ms: None,
            beats: None,
            ..memory_loop("4720", false)
        }),
        shifted: None,
        ..cue_pad_moved()
    }
}

fn cue_active_loop_on() -> CueEdited {
    CueEdited {
        op: CueOp::ActiveLoop,
        cue: "4720".into(),
        rows: 2,
        before: Some(memory_loop("4720", false)),
        after: Some(memory_loop("4720", true)),
        shifted: None,
        active_loop_cleared: Some(Some("4719".into())),
        overridden_checks: Some(WriteChecks {
            apps_running: vec![RunningApp::RekordboxAgent],
            holders: Some(vec![]),
            ..WriteChecks::default()
        }),
        ..cue_pad_moved()
    }
}

fn cue_active_loop_off() -> CueEdited {
    CueEdited {
        rows: 1,
        before: Some(memory_loop("4720", true)),
        after: Some(memory_loop("4720", false)),
        active_loop_cleared: Some(None),
        overridden_checks: None,
        ..cue_active_loop_on()
    }
}

fn cue_comment_again() -> CueEdited {
    CueEdited {
        op: CueOp::Comment,
        changed: false,
        rows: 1,
        before: Some(hot_cue("4711", 'C')),
        after: Some(hot_cue("4711", 'C')),
        shifted: None,
        ..cue_pad_moved()
    }
}

/// A memory loop added: `matched` false, one row (written twice).
fn cue_loop_added() -> CueEdited {
    CueEdited {
        op: CueOp::AddLoop,
        cue: "4720".into(),
        changed: true,
        matched: Some(false),
        rows: 1,
        before: None,
        after: Some(memory_loop("4720", false)),
        shifted: None,
        ..cue_pad_moved()
    }
}

fn cue_deleted() -> CueEdited {
    CueEdited {
        op: CueOp::Delete,
        rows: 1,
        before: Some(hot_cue("4711", 'C')),
        after: None,
        shifted: None,
        ..cue_pad_moved()
    }
}

fn built() -> Value {
    let reasons: Vec<Value> = [
        AddRefusalReason::ReadOnlyMode,
        AddRefusalReason::TargetUnsafe,
        AddRefusalReason::NotAtRest,
        AddRefusalReason::AppRunning,
        AddRefusalReason::ShareMissing,
        AddRefusalReason::NotAbsolute,
        AddRefusalReason::UnsupportedFormat,
        AddRefusalReason::Unreadable,
        AddRefusalReason::UnreadableTagKey,
        AddRefusalReason::DriveSubstitution,
        AddRefusalReason::AlreadyInLibrary,
    ]
    .iter()
    .map(|r| {
        assert_eq!(serde_json::to_value(r).unwrap(), Value::from(r.as_str()));
        serde_json::to_value(r).unwrap()
    })
    .collect();
    let notes: Vec<Value> = [KeyNoteReason::NoMatchingRow, KeyNoteReason::NotDetected]
        .iter()
        .map(|r| serde_json::to_value(r).unwrap())
        .collect();
    let outcomes: Vec<(&str, AddOutcome)> = vec![
        ("added_full", AddOutcome::Added(added_full())),
        ("added_row_only", AddOutcome::Added(added_row_only())),
        ("added_key_note", AddOutcome::Added(added_key_note())),
        (
            "refused_already_in_library",
            AddOutcome::Refused(AddRefusal {
                schema_version: EDIT_SCHEMA_VERSION,
                local_path: "/local/music/a.wav".into(),
                reason: AddRefusalReason::AlreadyInLibrary,
                message: "`/Volumes/Music/a.wav` is already in the library (ids 10003), compared \
                          in normal form, NFC and ignoring case"
                    .into(),
                ids: vec!["10003".into()],
            }),
        ),
        (
            "failed_after_the_import",
            AddOutcome::Failed(AddFailure {
                schema_version: EDIT_SCHEMA_VERSION,
                local_path: "/local/music/a.wav".into(),
                error: ErrorInfo {
                    kind: ErrorKind::Unreadable,
                    message: "making the analysis folder: Not a directory (os error 20)".into(),
                },
                library_changed: true,
            }),
        ),
    ];
    let mut out = serde_json::Map::new();
    for (name, outcome) in outcomes {
        let value = serde_json::to_value(&outcome).unwrap();
        let back: AddOutcome = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(back, outcome, "{name} round-trips");
        out.insert(name.into(), value);
    }
    let edits: Vec<(&str, EditOutcome)> = vec![
        ("edited_mapped", EditOutcome::Edited(edited_mapped())),
        ("edited_unchanged", EditOutcome::Edited(edited_unchanged())),
        ("edited_cleared", EditOutcome::Edited(edited_cleared())),
        (
            "edited_analysis_lock",
            EditOutcome::Edited(edited_analysis_lock()),
        ),
        (
            "edited_overridden",
            EditOutcome::Edited(edited_overridden()),
        ),
        (
            "edit_refused_app_running",
            EditOutcome::Refused(EditRefusal {
                schema_version: EDIT_SCHEMA_VERSION,
                id: "123456789".into(),
                field: EditField::Genre,
                value: "Techno".into(),
                reason: EditRefusalReason::AppRunning,
                message: "rekordbox's agent is running on this machine and may have this library \
                          open, though no program of yours on this machine has it open now: quit \
                          it, or override the write checks"
                    .into(),
            }),
        ),
        (
            "edit_refused_invalid_value",
            EditOutcome::Refused(EditRefusal {
                schema_version: EDIT_SCHEMA_VERSION,
                id: "123456789".into(),
                field: EditField::Year,
                value: "10000".into(),
                reason: EditRefusalReason::InvalidValue,
                message: "10000 is outside 0 to 9999".into(),
            }),
        ),
        (
            "edit_failed_after_the_call",
            EditOutcome::Failed(EditFailure {
                schema_version: EDIT_SCHEMA_VERSION,
                id: "123456789".into(),
                field: EditField::Genre,
                value: "Techno".into(),
                error: ErrorInfo {
                    kind: ErrorKind::Internal,
                    message: "the read-back of 123456789 shows genre as `House`, not `Techno`"
                        .into(),
                },
                library_changed: true,
                share_changed: None,
                share_files: None,
            }),
        ),
        ("edited_artwork", EditOutcome::Edited(edited_artwork())),
        (
            "edited_artwork_cleared",
            EditOutcome::Edited(edited_artwork_cleared()),
        ),
        (
            "edit_refused_share_missing",
            EditOutcome::Refused(EditRefusal {
                schema_version: EDIT_SCHEMA_VERSION,
                id: "123456789".into(),
                field: EditField::Artwork,
                value: "/srv/covers/click.png".into(),
                reason: EditRefusalReason::ShareMissing,
                message: "/copies/one/share is not a folder: make the library's share folder \
                          first"
                    .into(),
            }),
        ),
        (
            "edit_refused_artwork_image",
            EditOutcome::Refused(EditRefusal {
                schema_version: EDIT_SCHEMA_VERSION,
                id: "123456789".into(),
                field: EditField::Artwork,
                value: "/srv/covers/cover.gif".into(),
                reason: EditRefusalReason::InvalidValue,
                message: "/srv/covers/cover.gif is not a JPEG or PNG".into(),
            }),
        ),
        (
            "edit_failed_artwork_share_changed",
            EditOutcome::Failed(EditFailure {
                schema_version: EDIT_SCHEMA_VERSION,
                id: "123456789".into(),
                field: EditField::Artwork,
                value: "/srv/covers/click.png".into(),
                error: ErrorInfo {
                    kind: ErrorKind::Internal,
                    message: "editing the artwork: upstream refused: missing or duplicate local \
                              update counter"
                        .into(),
                },
                library_changed: true,
                share_changed: Some(true),
                share_files: Some(vec![
                    format!("{ARTWORK}/artwork.png"),
                    format!("{ARTWORK}/artwork_m.jpg"),
                    format!("{ARTWORK}/artwork_s.jpg"),
                ]),
            }),
        ),
        (
            "edit_failed_artwork_share_unlisted",
            EditOutcome::Failed(EditFailure {
                schema_version: EDIT_SCHEMA_VERSION,
                id: "123456789".into(),
                field: EditField::Artwork,
                value: "/srv/covers/click.png".into(),
                error: ErrorInfo {
                    kind: ErrorKind::Internal,
                    message: "editing the artwork panicked: no message".into(),
                },
                library_changed: true,
                share_changed: Some(true),
                share_files: None,
            }),
        ),
    ];
    for (name, outcome) in edits {
        let value = serde_json::to_value(&outcome).unwrap();
        let back: EditOutcome = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(back, outcome, "{name} round-trips");
        out.insert(name.into(), value);
    }
    let my_tags: Vec<(&str, MyTagsOutcome)> = vec![
        (
            "edited_my_tags_add",
            MyTagsOutcome::Edited(edited_my_tags_add()),
        ),
        (
            "edited_my_tags_unchanged",
            MyTagsOutcome::Edited(edited_my_tags_unchanged()),
        ),
        (
            "edit_my_tags_refused_invalid_value",
            MyTagsOutcome::Refused(MyTagsRefusal {
                schema_version: EDIT_SCHEMA_VERSION,
                id: "123456789".into(),
                field: "my_tags".into(),
                op: MyTagOp::Replace,
                tags: vec!["67".into(), "424242".into()],
                reason: EditRefusalReason::InvalidValue,
                message: "no My Tag 424242".into(),
            }),
        ),
        (
            "edit_my_tags_failed_after_the_call",
            MyTagsOutcome::Failed(MyTagsFailure {
                schema_version: EDIT_SCHEMA_VERSION,
                id: "123456789".into(),
                field: "my_tags".into(),
                op: MyTagOp::Add,
                tags: vec!["67".into()],
                error: ErrorInfo {
                    kind: ErrorKind::Internal,
                    message: "the read-back of 123456789 shows the My Tags {} in the track's \
                              details, not {67}"
                        .into(),
                },
                library_changed: true,
            }),
        ),
    ];
    for (name, outcome) in my_tags {
        let value = serde_json::to_value(&outcome).unwrap();
        let back: MyTagsOutcome = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(back, outcome, "{name} round-trips");
        out.insert(name.into(), value);
    }
    let ops: Vec<Value> = MyTagOp::ALL
        .iter()
        .map(|op| {
            let json = serde_json::to_value(op).unwrap();
            assert_eq!(json, Value::from(op.as_str()));
            assert_eq!(MyTagOp::parse(op.as_str()), Some(*op));
            assert_eq!(op.to_string(), op.as_str());
            json
        })
        .collect();
    out.insert("edit_my_tag_ops".into(), Value::Array(ops));
    let reloads: Vec<(&str, ReloadOutcome)> = vec![
        ("reloaded", ReloadOutcome::Reloaded(reloaded_changed())),
        (
            "reloaded_unchanged",
            ReloadOutcome::Reloaded(reloaded_unchanged()),
        ),
        (
            "reloaded_cover_written",
            ReloadOutcome::Reloaded(reloaded_cover_written()),
        ),
        (
            "reload_refused_file_unreachable",
            ReloadOutcome::Refused(ReloadRefusal {
                schema_version: EDIT_SCHEMA_VERSION,
                id: "10001".into(),
                reason: EditRefusalReason::FileUnreachable,
                message: "Reload Tag reads /Volumes/Music/set/a.aiff (the path the library \
                          resolves on this machine), and it is not a file here; the path map \
                          gives /srv/music/set/a.aiff for it, which is not read: Reload Tag reads \
                          the path the library resolves on this machine; the path map is not used"
                    .into(),
                file: Some("/Volumes/Music/set/a.aiff".into()),
            }),
        ),
        (
            "reload_refused_not_found",
            ReloadOutcome::Refused(ReloadRefusal {
                schema_version: EDIT_SCHEMA_VERSION,
                id: "424242".into(),
                reason: EditRefusalReason::NotFound,
                message: "no live track has the id `424242`".into(),
                file: None,
            }),
        ),
        (
            "reload_failed_share_changed",
            ReloadOutcome::Failed(ReloadFailure {
                schema_version: EDIT_SCHEMA_VERSION,
                id: "123456789".into(),
                error: ErrorInfo {
                    kind: ErrorKind::Internal,
                    message: "reloading the tags: database is locked".into(),
                },
                library_changed: true,
                share_changed: true,
                share_files: Some(vec![
                    "/PIONEER/Artwork/3f2/3f2a9c1e-8d4b-4c2a-9e1f-0b7d5a6c4e21/artwork.jpg".into(),
                ]),
            }),
        ),
        (
            "reload_failed_before_the_call",
            ReloadOutcome::Failed(ReloadFailure {
                schema_version: EDIT_SCHEMA_VERSION,
                id: "123456789".into(),
                error: ErrorInfo {
                    kind: ErrorKind::Unreadable,
                    message: "opening the library copy for writing: file is not a database".into(),
                },
                library_changed: false,
                share_changed: false,
                share_files: Some(Vec::new()),
            }),
        ),
        (
            "reload_failed_share_unlisted",
            ReloadOutcome::Failed(ReloadFailure {
                schema_version: EDIT_SCHEMA_VERSION,
                id: "123456789".into(),
                error: ErrorInfo {
                    kind: ErrorKind::Internal,
                    message: "reloading the tags panicked: boom".into(),
                },
                library_changed: true,
                share_changed: true,
                share_files: None,
            }),
        ),
    ];
    for (name, outcome) in reloads {
        let value = serde_json::to_value(&outcome).unwrap();
        let back: ReloadOutcome = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(back, outcome, "{name} round-trips");
        out.insert(name.into(), value);
    }
    let covers: Vec<Value> = [
        ReloadCover::Written,
        ReloadCover::Kept,
        ReloadCover::NoPicture,
        ReloadCover::PassedOver,
    ]
    .iter()
    .map(|c| {
        let json = serde_json::to_value(c).unwrap();
        assert_eq!(json, Value::from(c.as_str()));
        assert_eq!(c.to_string(), c.as_str());
        json
    })
    .collect();
    out.insert("reload_covers".into(), Value::Array(covers));
    let deletes: Vec<(&str, DeleteOutcome)> = vec![
        ("deleted_mapped", DeleteOutcome::Deleted(deleted_mapped())),
        (
            "deleted_unmapped",
            DeleteOutcome::Deleted(deleted_unmapped()),
        ),
        (
            "delete_refused_not_at_rest",
            DeleteOutcome::Refused(DeleteRefusal {
                schema_version: EDIT_SCHEMA_VERSION,
                ids: vec!["123456789".into(), "987654321".into()],
                reason: DeleteRefusalReason::NotAtRest,
                message: "/copies/a/master.db looks in use: its folder holds master.db-journal, \
                          the database's SQLite sidecar files, and it is open by sqlite3 (pid \
                          4121): close the program that has it open, or override the write \
                          checks"
                    .into(),
            }),
        ),
        (
            "delete_failed_after_the_call",
            DeleteOutcome::Failed(DeleteFailure {
                schema_version: EDIT_SCHEMA_VERSION,
                ids: vec!["123456789".into()],
                error: ErrorInfo {
                    kind: ErrorKind::Internal,
                    message: "after the delete 123456789 is still a live track".into(),
                },
                library_changed: true,
            }),
        ),
    ];
    for (name, outcome) in deletes {
        let value = serde_json::to_value(&outcome).unwrap();
        let back: DeleteOutcome = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(back, outcome, "{name} round-trips");
        out.insert(name.into(), value);
    }
    let playlists: Vec<(&str, PlaylistOutcome)> = vec![
        (
            "playlist_created",
            PlaylistOutcome::Edited(playlist_created()),
        ),
        (
            "playlist_renamed_unchanged",
            PlaylistOutcome::Edited(playlist_renamed_unchanged()),
        ),
        (
            "playlist_deleted",
            PlaylistOutcome::Edited(playlist_deleted()),
        ),
        (
            "playlist_refused_wrong_kind",
            PlaylistOutcome::Refused(PlaylistRefusal {
                schema_version: EDIT_SCHEMA_VERSION,
                op: PlaylistOp::Create,
                id: None,
                parent: Some("55".into()),
                reason: PlaylistRefusalReason::WrongKind,
                message: "the parent `55` (`Warm-up`) is a playlist, not a folder: only a folder \
                          holds playlists and folders, and upstream's app never puts a node in \
                          anything else, though its crate would"
                    .into(),
            }),
        ),
        (
            "playlist_refused_not_found",
            PlaylistOutcome::Refused(PlaylistRefusal {
                schema_version: EDIT_SCHEMA_VERSION,
                op: PlaylistOp::Delete,
                id: Some("424242".into()),
                parent: None,
                reason: PlaylistRefusalReason::NotFound,
                message: "the playlist or folder `424242` is not a live playlist or folder: no \
                          live node has that id"
                    .into(),
            }),
        ),
        (
            "playlist_tracks_added",
            PlaylistOutcome::Edited(playlist_tracks_added()),
        ),
        (
            "playlist_tracks_removed",
            PlaylistOutcome::Edited(playlist_tracks_removed()),
        ),
        (
            "playlist_reordered_unchanged",
            PlaylistOutcome::Edited(playlist_reordered_unchanged()),
        ),
        (
            "playlist_refused_track_held_twice",
            PlaylistOutcome::Refused(PlaylistRefusal {
                schema_version: EDIT_SCHEMA_VERSION,
                op: PlaylistOp::Reorder,
                id: Some("56".into()),
                parent: None,
                reason: PlaylistRefusalReason::InvalidValue,
                message: "the playlist `56` holds tracks more than once: `101` (upstream's \
                          reorder numbers a track's entries by the track, so they would share \
                          one number); nothing is reordered"
                    .into(),
            }),
        ),
        (
            "playlist_failed_partial_create",
            PlaylistOutcome::Failed(PlaylistFailure {
                schema_version: EDIT_SCHEMA_VERSION,
                op: PlaylistOp::Create,
                id: Some("88".into()),
                parent: Some("12".into()),
                error: ErrorInfo {
                    kind: ErrorKind::Internal,
                    message: "creating the playlist: upstream refused: local update counter \
                              overflow; the copy holds the new node `88`, last under `12`, not \
                              at index 0: upstream made it, then failed to move it there (the \
                              create is partial)"
                        .into(),
                },
                library_changed: true,
            }),
        ),
    ];
    for (name, outcome) in playlists {
        let value = serde_json::to_value(&outcome).unwrap();
        let back: PlaylistOutcome = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(back, outcome, "{name} round-trips");
        out.insert(name.into(), value);
    }
    let playlist_reasons: Vec<Value> = [
        PlaylistRefusalReason::ReadOnlyMode,
        PlaylistRefusalReason::TargetUnsafe,
        PlaylistRefusalReason::NotAtRest,
        PlaylistRefusalReason::AppRunning,
        PlaylistRefusalReason::NotFound,
        PlaylistRefusalReason::WrongKind,
        PlaylistRefusalReason::InvalidValue,
    ]
    .iter()
    .map(|r| {
        assert_eq!(serde_json::to_value(r).unwrap(), Value::from(r.as_str()));
        assert_eq!(r.to_string(), r.as_str());
        serde_json::to_value(r).unwrap()
    })
    .collect();
    out.insert(
        "playlist_refusal_reasons".into(),
        Value::Array(playlist_reasons),
    );
    let playlist_ops: Vec<Value> = [
        PlaylistOp::Create,
        PlaylistOp::Rename,
        PlaylistOp::Delete,
        PlaylistOp::AddTracks,
        PlaylistOp::RemoveTracks,
        PlaylistOp::Reorder,
    ]
    .iter()
    .map(|op| {
        assert_eq!(serde_json::to_value(op).unwrap(), Value::from(op.as_str()));
        assert_eq!(op.to_string(), op.as_str());
        serde_json::to_value(op).unwrap()
    })
    .collect();
    out.insert("playlist_ops".into(), Value::Array(playlist_ops));
    let cues: Vec<(&str, CueOutcome)> = vec![
        ("cue_pad_moved", CueOutcome::Edited(cue_pad_moved())),
        (
            "cue_memory_matched",
            CueOutcome::Edited(cue_memory_matched()),
        ),
        (
            "cue_active_loop_on",
            CueOutcome::Edited(cue_active_loop_on()),
        ),
        (
            "cue_active_loop_off",
            CueOutcome::Edited(cue_active_loop_off()),
        ),
        ("cue_comment_again", CueOutcome::Edited(cue_comment_again())),
        ("cue_deleted", CueOutcome::Edited(cue_deleted())),
        (
            "cue_refused_pad_taken",
            CueOutcome::Refused(CueRefusal {
                schema_version: EDIT_SCHEMA_VERSION,
                op: CueOp::Add,
                track: Some("123456789".into()),
                cue: None,
                reason: CueRefusalReason::PadTaken,
                message: "hot cue B is set (cue 4711): upstream's app adds no cue to a pad that \
                          holds one"
                    .into(),
            }),
        ),
        (
            "cue_refused_not_found",
            CueOutcome::Refused(CueRefusal {
                schema_version: EDIT_SCHEMA_VERSION,
                op: CueOp::Delete,
                track: None,
                cue: Some("4711".into()),
                reason: CueRefusalReason::NotFound,
                message: "no cue 4711: no live cue has that id".into(),
            }),
        ),
        (
            "cue_failed_after_the_call",
            CueOutcome::Failed(CueFailure {
                schema_version: EDIT_SCHEMA_VERSION,
                op: CueOp::Comment,
                track: None,
                cue: Some("4711".into()),
                error: ErrorInfo {
                    kind: ErrorKind::Internal,
                    message: "after the cue edit another table moved (its row count or its \
                              highest rb_local_usn): djmdContent"
                        .into(),
                },
                library_changed: true,
                partial_cue: None,
            }),
        ),
        ("cue_loop_added", CueOutcome::Edited(cue_loop_added())),
        (
            "cue_failed_partial_loop",
            CueOutcome::Failed(CueFailure {
                schema_version: EDIT_SCHEMA_VERSION,
                op: CueOp::AddLoop,
                track: Some("123456789".into()),
                cue: None,
                error: ErrorInfo {
                    kind: ErrorKind::Internal,
                    message: "adding the loop: the end refused; the loop's start was written as \
                              cue 4711 on pad C, with no end: the add is partial"
                        .into(),
                },
                library_changed: true,
                partial_cue: Some("4711".into()),
            }),
        ),
    ];
    for (name, outcome) in cues {
        let value = serde_json::to_value(&outcome).unwrap();
        let back: CueOutcome = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(back, outcome, "{name} round-trips");
        out.insert(name.into(), value);
    }
    let cue_reasons: Vec<Value> = [
        CueRefusalReason::ReadOnlyMode,
        CueRefusalReason::NotAtRest,
        CueRefusalReason::TargetUnsafe,
        CueRefusalReason::AppRunning,
        CueRefusalReason::NotFound,
        CueRefusalReason::InvalidValue,
        CueRefusalReason::WrongKind,
        CueRefusalReason::PadTaken,
        CueRefusalReason::MemoryFull,
    ]
    .iter()
    .map(|r| {
        assert_eq!(serde_json::to_value(r).unwrap(), Value::from(r.as_str()));
        assert_eq!(r.to_string(), r.as_str());
        serde_json::to_value(r).unwrap()
    })
    .collect();
    out.insert("cue_refusal_reasons".into(), Value::Array(cue_reasons));
    let delete_reasons: Vec<Value> = [
        DeleteRefusalReason::ReadOnlyMode,
        DeleteRefusalReason::TargetUnsafe,
        DeleteRefusalReason::NotAtRest,
        DeleteRefusalReason::AppRunning,
    ]
    .iter()
    .map(|r| {
        assert_eq!(serde_json::to_value(r).unwrap(), Value::from(r.as_str()));
        assert_eq!(r.to_string(), r.as_str());
        serde_json::to_value(r).unwrap()
    })
    .collect();
    out.insert(
        "delete_refusal_reasons".into(),
        Value::Array(delete_reasons),
    );
    let edit_reasons: Vec<Value> = [
        EditRefusalReason::ReadOnlyMode,
        EditRefusalReason::TargetUnsafe,
        EditRefusalReason::NotAtRest,
        EditRefusalReason::AppRunning,
        EditRefusalReason::NotFound,
        EditRefusalReason::InvalidValue,
        EditRefusalReason::ShareMissing,
        EditRefusalReason::FileUnreachable,
        EditRefusalReason::UnsupportedFormat,
        EditRefusalReason::Unreadable,
    ]
    .iter()
    .map(|r| {
        assert_eq!(serde_json::to_value(r).unwrap(), Value::from(r.as_str()));
        serde_json::to_value(r).unwrap()
    })
    .collect();
    out.insert("edit_refusal_reasons".into(), Value::Array(edit_reasons));
    let fields: Vec<Value> = EditField::ALL
        .iter()
        .map(|f| {
            let json = serde_json::to_value(f).unwrap();
            assert_eq!(json, Value::from(f.as_str()));
            assert_eq!(EditField::parse(f.as_str()), Some(*f));
            assert_eq!(f.to_string(), f.as_str());
            json
        })
        .collect();
    out.insert("edit_fields".into(), Value::Array(fields));
    let mapped = LibraryPathFor {
        path: "/Volumes/Music/a.wav".into(),
        pair_index: Some(1),
    };
    let unmapped = LibraryPathFor {
        path: "/local/music/a.wav".into(),
        pair_index: None,
    };
    for (name, value) in [
        ("library_path_for_mapped", mapped),
        ("library_path_for_unmapped", unmapped),
    ] {
        let json = serde_json::to_value(&value).unwrap();
        assert_eq!(
            serde_json::from_value::<LibraryPathFor>(json.clone()).unwrap(),
            value
        );
        out.insert(name.into(), json);
    }
    let row = RowSnapshot {
        schema_version: EDIT_SCHEMA_VERSION,
        id: "123456789".into(),
        folder_path: Some("/Volumes/Music/a.wav".into()),
        file_name_l: Some("a.wav".into()),
        rb_file_id: Some("4251371".into()),
        uuid: Some("1a2b3c4d5-e6f7-4a8b-9c0d-1e2f3a4b5c6d".into()),
        analysed: Some(105),
        analysis_data_path: Some(ANALYSIS.into()),
        content_link: Some(2_885_120),
        analysis_updated: Some(1),
        track_info_updated: None,
        key_id: Some("7".into()),
        key_name: Some("Am".into()),
        image_path: None,
    };
    let json = serde_json::to_value(&row).unwrap();
    assert_eq!(
        serde_json::from_value::<RowSnapshot>(json.clone()).unwrap(),
        row
    );
    out.insert("row_snapshot".into(), json);
    let file = |extension: &str, sections: &[&str], size: u64| AnalysisFileSummary {
        extension: extension.into(),
        path: ANALYSIS.replace("DAT", extension),
        present: true,
        size: Some(size),
        sections: sections.iter().map(ToString::to_string).collect(),
        ppth: Some("?/a.wav".into()),
    };
    let summary = AnalysisFilesSummary {
        schema_version: EDIT_SCHEMA_VERSION,
        analysis_path: ANALYSIS.into(),
        files: vec![
            file(
                "DAT",
                &["PPTH", "PVBR", "PQTZ", "PWAV", "PWV2", "PCOB", "PCOB"],
                1932,
            ),
            file(
                "EXT",
                &[
                    "PPTH", "PWV3", "PCOB", "PCOB", "PCO2", "PCO2", "PWV5", "PWV4",
                ],
                25_000,
            ),
            AnalysisFileSummary {
                present: false,
                size: None,
                sections: Vec::new(),
                ppth: None,
                ..file("2EX", &[], 0)
            },
        ],
        beats: Some(180),
        first_beat_ms: Some(3),
        grid_bpm_x100: Some(12000),
        waveforms: BTreeMap::from([
            ("PWAV".to_string(), 400),
            ("PWV2".to_string(), 100),
            ("PWV3".to_string(), 13_500),
            ("PWV4".to_string(), 1200),
            ("PWV5".to_string(), 13_500),
        ]),
        has_3ex: true,
    };
    let json = serde_json::to_value(&summary).unwrap();
    assert_eq!(
        serde_json::from_value::<AnalysisFilesSummary>(json.clone()).unwrap(),
        summary
    );
    out.insert("analysis_files_summary".into(), json);
    out.insert("refusal_reasons".into(), Value::Array(reasons));
    out.insert("key_note_reasons".into(), Value::Array(notes));
    serde_json::json!({ "edit": out })
}

/// `analysed_key` came after version 1 was set, as an additive field: an
/// outcome written before it reads with `None`.
#[test]
fn an_added_written_before_analysed_key_reads_without_it() {
    let mut value = serde_json::to_value(AddOutcome::Added(added_full())).unwrap();
    value
        .as_object_mut()
        .unwrap()
        .remove("analysed_key")
        .unwrap();
    let back: AddOutcome = serde_json::from_value(value).unwrap();
    let want = Added {
        analysed_key: None,
        ..added_full()
    };
    assert_eq!(back, AddOutcome::Added(want));
}

/// `overridden_checks` came after version 1 was set, as an additive field:
/// an outcome written before it reads with `None`, each of the three.
#[test]
fn an_outcome_written_before_overridden_checks_reads_without_it() {
    let without = |mut value: Value| {
        value
            .as_object_mut()
            .unwrap()
            .remove("overridden_checks")
            .unwrap();
        value
    };
    let added = without(serde_json::to_value(AddOutcome::Added(added_full())).unwrap());
    assert_eq!(
        serde_json::from_value::<AddOutcome>(added).unwrap(),
        AddOutcome::Added(added_full())
    );
    let edited = without(serde_json::to_value(EditOutcome::Edited(edited_overridden())).unwrap());
    assert_eq!(
        serde_json::from_value::<EditOutcome>(edited).unwrap(),
        EditOutcome::Edited(edited_mapped())
    );
    let deleted = without(serde_json::to_value(DeleteOutcome::Deleted(deleted_mapped())).unwrap());
    assert_eq!(
        serde_json::from_value::<DeleteOutcome>(deleted).unwrap(),
        DeleteOutcome::Deleted(deleted_mapped())
    );
}

/// `artwork_files`, `share_changed` and `share_files` came after version 1
/// was set, as additive fields: absent for every field but `artwork`, and
/// an outcome written before them reads with `None`.
#[test]
fn the_artwork_fields_are_absent_for_other_fields_and_read_without_them() {
    let edited = serde_json::to_value(EditOutcome::Edited(edited_mapped())).unwrap();
    assert!(edited.get("artwork_files").is_none(), "{edited}");
    assert!(edited.get("artwork_files_kept").is_none(), "{edited}");
    let artwork = serde_json::to_value(EditOutcome::Edited(edited_artwork())).unwrap();
    assert!(
        artwork.get("artwork_files_kept").is_none(),
        "a set on a track with no artwork keeps none: {artwork}"
    );
    let mut artwork = serde_json::to_value(EditOutcome::Edited(edited_artwork())).unwrap();
    artwork
        .as_object_mut()
        .unwrap()
        .remove("artwork_files")
        .unwrap();
    assert_eq!(
        serde_json::from_value::<EditOutcome>(artwork).unwrap(),
        EditOutcome::Edited(Edited {
            artwork_files: None,
            ..edited_artwork()
        })
    );
    let failed = built()["edit"]["edit_failed_after_the_call"].clone();
    assert!(failed.get("share_changed").is_none(), "{failed}");
    assert!(failed.get("share_files").is_none(), "{failed}");
}

#[test]
fn serialises_to_the_fixture_and_round_trips() {
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/schema-edit-v1.json")).expect("fixture parses");
    assert_eq!(built(), fixture);
}

/// Every `schema_version` in the fixture is the surface's constant, so a
/// bump of the constant is a fixture edit too.
#[test]
fn every_schema_version_in_the_fixture_is_the_constant() {
    fn walk(value: &Value, found: &mut usize) {
        match value {
            Value::Object(map) => {
                for (key, v) in map {
                    if key == "schema_version" {
                        assert_eq!(v.as_u64(), Some(u64::from(EDIT_SCHEMA_VERSION)));
                        *found += 1;
                    }
                    // A cue outcome's `before` and `after` are the library
                    // surface's cues, with that surface's version.
                    if key == "before" || key == "after" {
                        if let Some(inner) = v.get("schema_version") {
                            assert_eq!(inner.as_u64(), Some(u64::from(LIBRARY_SCHEMA_VERSION)));
                            continue;
                        }
                    }
                    walk(v, found);
                }
            }
            Value::Array(items) => items.iter().for_each(|v| walk(v, found)),
            _ => {}
        }
    }
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/schema-edit-v1.json")).expect("fixture parses");
    let mut found = 0;
    walk(&fixture, &mut found);
    // 5 add outcomes, the row snapshot, the summary, 14 edit outcomes (6
    // of them artwork's), 4 My Tag edit outcomes, 8 reload outcomes, 4
    // delete outcomes, 10 playlist outcomes and 11 cue outcomes.
    assert_eq!(found, 58);
}

/// A playlist outcome gives each operation's own fields only: `index` for
/// a create, `before` and `after` for a rename and a member edit (names, or
/// tracks), `removed` for a delete, `already_in_playlist` for an add,
/// `not_in_playlist` for a remove and a reorder; an outcome without them
/// reads with `None`. A refusal names the node or the
/// parent as given, and neither for a create at the top.
#[test]
fn a_playlist_outcome_has_its_operations_fields_only() {
    let keys = |outcome: PlaylistOutcome| -> Vec<String> {
        let value = serde_json::to_value(outcome).unwrap();
        let mut keys: Vec<String> = value.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        keys
    };
    let common = [
        "changed",
        "op",
        "overridden_checks",
        "playlist",
        "rows",
        "schema_version",
        "status",
    ];
    let with = |more: &[&str]| -> Vec<String> {
        let mut all: Vec<String> = common.iter().chain(more).map(ToString::to_string).collect();
        all.sort();
        all
    };
    assert_eq!(
        keys(PlaylistOutcome::Edited(playlist_created())),
        with(&["index"])
    );
    assert_eq!(
        keys(PlaylistOutcome::Edited(playlist_renamed_unchanged())),
        with(&["after", "before"])
    );
    assert_eq!(
        keys(PlaylistOutcome::Edited(playlist_deleted())),
        with(&["removed"])
    );
    assert_eq!(
        keys(PlaylistOutcome::Edited(playlist_tracks_added())),
        with(&["after", "already_in_playlist", "before"])
    );
    for remove_or_reorder in [playlist_tracks_removed(), playlist_reordered_unchanged()] {
        assert_eq!(
            keys(PlaylistOutcome::Edited(remove_or_reorder)),
            with(&["after", "before", "not_in_playlist"])
        );
    }
    // Members are an array, a name a string; each reads back as itself.
    let added = serde_json::to_value(PlaylistOutcome::Edited(playlist_tracks_added())).unwrap();
    assert!(added["before"].is_array());
    let renamed =
        serde_json::to_value(PlaylistOutcome::Edited(playlist_renamed_unchanged())).unwrap();
    assert!(renamed["before"].is_string());
    for value in [added, renamed] {
        let back: PlaylistOutcome = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(serde_json::to_value(back).unwrap(), value);
    }
    let at_top = PlaylistOutcome::Refused(PlaylistRefusal {
        schema_version: EDIT_SCHEMA_VERSION,
        op: PlaylistOp::Create,
        id: None,
        parent: None,
        reason: PlaylistRefusalReason::ReadOnlyMode,
        message: "read-only".into(),
    });
    assert_eq!(
        keys(at_top.clone()),
        ["message", "op", "reason", "schema_version", "status"]
    );
    let back: PlaylistOutcome =
        serde_json::from_value(serde_json::to_value(&at_top).unwrap()).unwrap();
    assert_eq!(back, at_top);
}

/// A field name that is not an edit field parses to nothing; `mapped`
/// missing (an edit's, a deleted track's) reads as `None`.
#[test]
fn other_field_names_and_a_missing_mapped() {
    for name in [
        "bpm",
        "album_artist",
        "mix_name",
        "Title",
        "originalArtist",
        "",
    ] {
        assert_eq!(EditField::parse(name), None, "{name}");
    }
    let value = serde_json::to_value(EditOutcome::Edited(edited_unchanged())).unwrap();
    assert!(value.get("mapped").is_none());
    let back: EditOutcome = serde_json::from_value(value).unwrap();
    assert_eq!(back, EditOutcome::Edited(edited_unchanged()));
    let value = serde_json::to_value(DeleteOutcome::Deleted(deleted_unmapped())).unwrap();
    assert!(value["tracks"][0].get("mapped").is_none());
    let back: DeleteOutcome = serde_json::from_value(value).unwrap();
    assert_eq!(back, DeleteOutcome::Deleted(deleted_unmapped()));
}

/// A cue outcome gives each change's own fields only: `matched` for a
/// memory add, `shifted` for a pad move, `active_loop_cleared` for an
/// Active Loop change (`null` when none was cleared, which is not its
/// absence); `before` and `after` always, `null` before an add and after a
/// delete. An outcome without the optional fields reads with `None`.
#[test]
fn a_cue_outcome_has_its_changes_fields_only() {
    let value = |e: CueEdited| serde_json::to_value(CueOutcome::Edited(e)).unwrap();
    let moved = value(cue_pad_moved());
    assert!(moved.get("matched").is_none() && moved.get("active_loop_cleared").is_none());
    assert_eq!(moved["shifted"][0]["from"], "A");
    let matched = value(cue_memory_matched());
    assert_eq!(matched["matched"], true);
    assert!(matched["before"].is_null() && matched.get("shifted").is_none());
    let off = value(cue_active_loop_off());
    assert!(off["active_loop_cleared"].is_null());
    let on = value(cue_active_loop_on());
    assert_eq!(on["active_loop_cleared"], "4719");
    for v in [off, on] {
        let back: CueOutcome = serde_json::from_value(v.clone()).unwrap();
        assert_eq!(serde_json::to_value(back).unwrap(), v);
    }
    assert!(value(cue_deleted())["after"].is_null());
    let added = value(cue_loop_added());
    assert_eq!(
        (&added["op"], &added["matched"]),
        (&"add_loop".into(), &false.into())
    );
    assert!(added["before"].is_null() && added.get("shifted").is_none());
    // `partial_cue`: present only on a partial loop add; a failure without
    // it reads with `None`.
    let failed = built()["edit"]["cue_failed_after_the_call"].clone();
    assert!(failed.get("partial_cue").is_none(), "{failed}");
    let partial = built()["edit"]["cue_failed_partial_loop"].clone();
    assert_eq!(partial["partial_cue"], "4711");
    match serde_json::from_value(failed).unwrap() {
        CueOutcome::Failed(f) => assert_eq!(f.partial_cue, None),
        other => unreachable!("not failed: {other:?}"),
    }
    let mut bare = value(cue_comment_again());
    let object = bare.as_object_mut().unwrap();
    assert!(object.get("shifted").is_none());
    object.remove("overridden_checks");
    let back = match serde_json::from_value(bare).unwrap() {
        CueOutcome::Edited(back) => back,
        other => unreachable!("not edited: {other:?}"),
    };
    assert_eq!(
        (back.matched, back.shifted, back.active_loop_cleared),
        (None, None, None)
    );
}
