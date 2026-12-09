//! Shape lock for the library surface: a hand-built value per type serialises
//! to exactly the fixture and round-trips. Any change here is a deliberate
//! fixture edit in the same PR (`docs/json-shape.md`, versioning rule). Needs
//! the feature `rekordbox`.
//!
//! `TrackDetails` flattens `TrackSummary` and sits inside an internally tagged
//! enum; serde buffers such values, so the round trip here is the proof they
//! survive it, with `mapped` absent (as SDK 0.2.0 wrote it) and present.
#![cfg(feature = "rekordbox")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::too_many_lines
)] // one data table

use rbx_sdk::library::{
    AnalysisState, ArtworkFormat, ArtworkImage, ArtworkImageReason, ArtworkImageRefusal,
    ColorChoice, CueInfo, CueInfoKind, CueSummary, FileCounts, FileExample, Holder, InUse,
    LibraryCheck, LibraryInfo, LibraryProvenance, LocalLookupFailure, LocalTrackOutcome,
    LookupFailure, MyTag, MyTagCategory, MyTagRef, PairReport, PathReport, PathState, PlaylistKind,
    PlaylistNode, PlaylistRef, RunningApp, SharedLocalPath, TrackDetails, TrackOutcome, TrackPage,
    TrackPath, TrackSummary, UnmappedPrefix, WriteChecks,
};
use rbx_sdk::tags::AudioFormat;
use rbx_sdk::{ErrorInfo, ErrorKind, LibraryError, LIBRARY_SCHEMA_VERSION};
use serde_json::Value;

const V: u32 = LIBRARY_SCHEMA_VERSION;

fn summary(id: &str, title: &str) -> TrackSummary {
    TrackSummary {
        schema_version: V,
        id: id.into(),
        position: 1,
        title: title.into(),
        artist: Some("Artist".into()),
        album: Some("Album".into()),
        genre: Some("House".into()),
        label: None,
        key: Some("Am".into()),
        bpm: Some(128.0),
        bpm_x100: Some(12800),
        duration_sec: 360,
        rating: 4,
        color: Some("Pink".into()),
        color_id: 1,
        date_added: Some("2026-01-05".into()),
        file_type: Some(AudioFormat::Mp3),
        file_size: 14_400_000,
        file_name: "a.mp3".into(),
        library_path: "/library-prefix/music/a.mp3".into(),
        local_path: "/music/a.mp3".into(),
        mapped: None,
        analysis: AnalysisState {
            analyzed: true,
            locked: false,
            has_analysis_file: true,
        },
    }
}

/// A summary read with a path map set: a pair matched its path.
fn mapped_summary() -> TrackSummary {
    TrackSummary {
        mapped: Some(true),
        ..summary("10000", "Mapped")
    }
}

/// A summary read with a path map set: no pair matched its path.
fn unmapped_summary() -> TrackSummary {
    TrackSummary {
        library_path: "C:\\Music\\Juliet\\b.wav".into(),
        local_path: "C:/Music/Juliet/b.wav".into(),
        mapped: Some(false),
        ..summary("10011", "Unmapped")
    }
}

fn bare_summary() -> TrackSummary {
    TrackSummary {
        schema_version: V,
        id: "10001".into(),
        position: 2,
        title: "Bare".into(),
        artist: None,
        album: None,
        genre: None,
        label: None,
        key: None,
        bpm: None,
        bpm_x100: None,
        duration_sec: 0,
        rating: 0,
        color: None,
        color_id: 0,
        date_added: None,
        file_type: None,
        file_size: 0,
        file_name: String::new(),
        library_path: String::new(),
        local_path: String::new(),
        mapped: None,
        analysis: AnalysisState {
            analyzed: false,
            locked: true,
            has_analysis_file: false,
        },
    }
}

fn details() -> TrackDetails {
    TrackDetails {
        summary: summary("10000", "Full"),
        album_artist: Some("Album Artist".into()),
        original_artist: Some("Original Artist".into()),
        composer: Some("Composer".into()),
        remixer: Some("Remixer".into()),
        lyricist: Some("Lyricist".into()),
        mix_name: Some("Extended".into()),
        comment: Some("A comment".into()),
        message: Some("A message".into()),
        year: Some(1999),
        release_date: Some("1999-05-04".into()),
        track_number: Some(3),
        disc_number: Some(2),
        bitrate_kbps: 320,
        sample_rate: 44100,
        bit_depth: 16,
        play_count: 7,
        date_created: Some("2026-01-01".into()),
        cues: CueSummary {
            hot_cues: 3,
            hot_letters: "ABD".into(),
            memory_cues: 1,
            loops: 1,
            active_loop: true,
        },
        playlists: vec![PlaylistRef {
            id: "900002".into(),
            name: "Warm-up".into(),
            path: vec!["Sets".into(), "Warm-up".into()],
        }],
        my_tags: vec![
            my_tag_ref("71", "Peak", "Situation"),
            my_tag_ref("67", "Warm-up", "Situation"),
        ],
        artwork_path: Some(
            "/PIONEER/Artwork/3f2/3f2a9c1e-8d4b-4c2a-9e1f-0b7d5a6c4e21/artwork.png".into(),
        ),
    }
}

fn my_tag_ref(id: &str, name: &str, category: &str) -> MyTagRef {
    MyTagRef {
        id: id.into(),
        name: name.into(),
        category: category.into(),
    }
}

fn my_tag(id: &str, name: &str) -> MyTag {
    MyTag {
        id: id.into(),
        name: name.into(),
    }
}

/// The My Tag catalog: a category whose two tags share a name (both kept,
/// told apart by id), and an empty category.
fn my_tag_catalog() -> Vec<MyTagCategory> {
    vec![
        MyTagCategory {
            schema_version: V,
            id: "1".into(),
            name: "Situation".into(),
            tags: vec![
                my_tag("71", "Peak"),
                my_tag("67", "Warm-up"),
                my_tag("72", "Peak"),
            ],
        },
        MyTagCategory {
            schema_version: V,
            id: "2".into(),
            name: "Empty Category".into(),
            tags: vec![],
        },
    ]
}

fn bare_details() -> TrackDetails {
    TrackDetails {
        summary: bare_summary(),
        album_artist: None,
        original_artist: None,
        composer: None,
        remixer: None,
        lyricist: None,
        mix_name: None,
        comment: None,
        message: None,
        year: None,
        release_date: None,
        track_number: None,
        disc_number: None,
        bitrate_kbps: 0,
        sample_rate: 0,
        bit_depth: 0,
        play_count: 0,
        date_created: None,
        cues: CueSummary {
            hot_cues: 0,
            hot_letters: String::new(),
            memory_cues: 0,
            loops: 0,
            active_loop: false,
        },
        playlists: vec![],
        my_tags: vec![],
        artwork_path: None,
    }
}

fn file_example(id: &str, name: &str, state: PathState, error: Option<&str>) -> FileExample {
    FileExample {
        id: id.into(),
        library_path: format!("/library-prefix/music/{name}"),
        local_path: format!("/local/music/{name}"),
        state,
        error: error.map(Into::into),
    }
}

fn provenance() -> LibraryProvenance {
    LibraryProvenance {
        sdk_version: "0.3.0-alpha.1".into(),
        upstream_tag: "v1.11.0".into(),
    }
}

/// A path check with files checked: a pair whose folder is there (an example
/// of each state, a mount point), one whose folder is missing and one whose
/// folder could not be stat'ed; two unmapped prefixes (one of them the `""`
/// of a path with no folder); a shared local path.
fn path_report() -> PathReport {
    let denied = "Permission denied (os error 13)";
    let stale = "Stale file handle (os error 116)";
    PathReport {
        schema_version: V,
        source: "master-copy.db".into(),
        path_map: "/library-prefix/music=/local/music;/library-prefix/other=/local/other;\
                   /library-prefix/stale=/local/stale"
            .into(),
        complete: false,
        tracks: 14,
        without_path: 1,
        mapped: 10,
        unmapped: 3,
        files_checked: true,
        stat_calls: 15,
        pairs: vec![
            PairReport {
                from: "/library-prefix/music".into(),
                to: "/local/music".into(),
                tracks: 7,
                root: Some(PathState::Present),
                root_error: None,
                mount_point: Some(true),
                files: Some(FileCounts {
                    present: 4,
                    missing: 1,
                    wrong_kind: 1,
                    error: 1,
                    examples: vec![
                        file_example("10000", "alpha/a.mp3", PathState::Present, None),
                        file_example("10002", "bravo/b.flac", PathState::Missing, None),
                        file_example("10005", "echo/c.wav", PathState::WrongKind, None),
                        file_example("10006", "echo/d.m4a", PathState::Error, Some(denied)),
                    ],
                }),
            },
            PairReport {
                from: "/library-prefix/other".into(),
                to: "/local/other".into(),
                tracks: 2,
                root: Some(PathState::Missing),
                root_error: None,
                mount_point: None,
                files: Some(FileCounts {
                    present: 0,
                    missing: 2,
                    wrong_kind: 0,
                    error: 0,
                    examples: vec![FileExample {
                        id: "10007".into(),
                        library_path: "/library-prefix/other/e.mp3".into(),
                        local_path: "/local/other/e.mp3".into(),
                        state: PathState::Missing,
                        error: None,
                    }],
                }),
            },
            PairReport {
                from: "/library-prefix/stale".into(),
                to: "/local/stale".into(),
                tracks: 1,
                root: Some(PathState::Error),
                root_error: Some(stale.into()),
                mount_point: None,
                files: Some(FileCounts {
                    present: 0,
                    missing: 0,
                    wrong_kind: 0,
                    error: 1,
                    examples: vec![FileExample {
                        id: "10009".into(),
                        library_path: "/library-prefix/stale/f.mp3".into(),
                        local_path: "/local/stale/f.mp3".into(),
                        state: PathState::Error,
                        error: Some(stale.into()),
                    }],
                }),
            },
        ],
        unmapped_prefixes: vec![
            UnmappedPrefix {
                prefix: "C:/Music".into(),
                tracks: 2,
                examples: vec![TrackPath {
                    id: "10011".into(),
                    library_path: "C:\\Music\\Juliet\\b.wav".into(),
                }],
            },
            UnmappedPrefix {
                prefix: String::new(),
                tracks: 1,
                examples: vec![TrackPath {
                    id: "10013".into(),
                    library_path: "no-slash.mp3".into(),
                }],
            },
        ],
        shared_local_paths: 1,
        shared_examples: vec![SharedLocalPath {
            local_path: "/local/music/alpha/a.mp3".into(),
            ids: vec!["10000".into(), "10001".into()],
        }],
        provenance: provenance(),
    }
}

/// A path check with `stat_files` off: nothing about files or folders, and
/// complete because nothing is unmapped.
fn path_report_unchecked() -> PathReport {
    PathReport {
        schema_version: V,
        source: "master-copy.db".into(),
        path_map: "/library-prefix=/local".into(),
        complete: true,
        tracks: 11,
        without_path: 0,
        mapped: 11,
        unmapped: 0,
        files_checked: false,
        stat_calls: 0,
        pairs: vec![PairReport {
            from: "/library-prefix".into(),
            to: "/local".into(),
            tracks: 11,
            root: None,
            root_error: None,
            mount_point: None,
            files: None,
        }],
        unmapped_prefixes: vec![],
        shared_local_paths: 0,
        shared_examples: vec![],
        provenance: provenance(),
    }
}

/// The failed outcome of a lookup, with the error the SDK really gives.
fn local_failure(error: &LibraryError, candidates: &[&str], ids: &[&str]) -> LocalTrackOutcome {
    let path = match error {
        LibraryError::UnknownLocalPath { path, .. }
        | LibraryError::AmbiguousLocalPath { path, .. }
        | LibraryError::UnaddressableTrack { path } => path.clone(),
        other => panic!("not a lookup error: {other}"),
    };
    LocalTrackOutcome::Failed(LocalLookupFailure {
        schema_version: V,
        local_path: path,
        error: error.info(),
        candidates: candidates.iter().map(ToString::to_string).collect(),
        ids: ids.iter().map(ToString::to_string).collect(),
    })
}

/// A library check that ran to the end: at rest and intact.
fn check_at_rest() -> LibraryCheck {
    LibraryCheck {
        schema_version: V,
        source: "master-copy.db".into(),
        at_rest_and_intact: true,
        in_use: Some(InUse {
            in_use: false,
            files: vec![],
        }),
        in_use_error: None,
        apps_running: vec![],
        apps_running_error: None,
        holders: None,
        holders_error: None,
        opened: true,
        error: None,
        tracks: Some(12),
        unaddressable_tracks: Some(0),
        quick_check: Some(vec!["ok".into()]),
        intact: Some(true),
        provenance: provenance(),
    }
}

/// A library in use whose copy has lost pages, and one track id that is
/// not a number; the program holding it named.
fn check_in_use_damaged() -> LibraryCheck {
    LibraryCheck {
        at_rest_and_intact: false,
        in_use: Some(InUse {
            in_use: true,
            files: vec!["master.db-shm".into(), "master.db-wal".into()],
        }),
        holders: Some(vec![Holder {
            pid: 4121,
            name: "sqlitebrowser".into(),
        }]),
        unaddressable_tracks: Some(1),
        quick_check: Some(vec![
            "*** in database main ***".into(),
            "Page 42: never used".into(),
            "Page 43: never used".into(),
        ]),
        intact: Some(false),
        ..check_at_rest()
    }
}

/// At rest and intact while rekordbox's agent and rbxport run: reported,
/// the verdict unchanged.
fn check_apps_running() -> LibraryCheck {
    LibraryCheck {
        apps_running: vec![RunningApp::RekordboxAgent, RunningApp::Rbxport],
        ..check_at_rest()
    }
}

/// In use, and the look for its holders failed: they are not known.
fn check_holders_unknown() -> LibraryCheck {
    LibraryCheck {
        at_rest_and_intact: false,
        in_use: Some(InUse {
            in_use: true,
            files: vec!["master.db-wal".into()],
        }),
        holders_error: Some(ErrorInfo {
            kind: ErrorKind::Unreadable,
            message: "unreadable: /usr/sbin/lsof did not answer within 5 s and was stopped".into(),
        }),
        ..check_at_rest()
    }
}

/// The process check failed: the programs running are not known.
fn check_apps_unknown() -> LibraryCheck {
    LibraryCheck {
        apps_running_error: Some(ErrorInfo {
            kind: ErrorKind::Internal,
            message: "internal: checking the programs running panicked: no message".into(),
        }),
        ..check_at_rest()
    }
}

/// A copy that opened, and a page that no longer decrypts stopped
/// `quick_check` itself.
fn check_stopped() -> LibraryCheck {
    LibraryCheck {
        at_rest_and_intact: false,
        error: Some(ErrorInfo {
            kind: ErrorKind::Unreadable,
            message: "unreadable: cannot read the library copy: SQL logic error".into(),
        }),
        quick_check: None,
        intact: Some(false),
        ..check_at_rest()
    }
}

/// A symlink: refused for the in-use answer, its copy checked all the
/// same.
fn check_link() -> LibraryCheck {
    LibraryCheck {
        source: "elsewhere/master.db".into(),
        at_rest_and_intact: false,
        in_use: None,
        in_use_error: Some(ErrorInfo {
            kind: ErrorKind::Refused,
            message: "a link: pass the file itself \
                      (the check would list the link's folder, not the file's)"
                .into(),
        }),
        ..check_at_rest()
    }
}

/// Nothing there: the folder cannot be listed and the copy cannot open.
fn check_not_opened() -> LibraryCheck {
    LibraryCheck {
        schema_version: V,
        source: "gone/master.db".into(),
        at_rest_and_intact: false,
        in_use: None,
        in_use_error: Some(ErrorInfo {
            kind: ErrorKind::NotFound,
            message: "not found: cannot list the folder of gone/master.db: \
                      No such file or directory (os error 2)"
                .into(),
        }),
        apps_running: vec![],
        apps_running_error: None,
        holders: None,
        holders_error: None,
        opened: false,
        error: Some(LibraryError::NotFound("gone/master.db".into()).info()),
        tracks: None,
        unaddressable_tracks: None,
        quick_check: None,
        intact: None,
        provenance: provenance(),
    }
}

fn node(
    id: &str,
    parent: Option<&str>,
    name: &str,
    kind: PlaylistKind,
    ids: Option<Vec<&str>>,
) -> PlaylistNode {
    PlaylistNode {
        schema_version: V,
        id: id.into(),
        parent_id: parent.map(Into::into),
        name: name.into(),
        kind,
        // Fixture parents are all the folder `Sets`.
        path: parent.map_or_else(|| vec![name.into()], |_| vec!["Sets".into(), name.into()]),
        position: 1,
        track_count: ids.as_ref().map_or(3, Vec::len),
        track_ids: ids.map(|v| v.into_iter().map(Into::into).collect()),
    }
}

/// A track's cue list: a memory cue point with a colour, a hot cue with a
/// picker colour and a comment, the Active Loop with its beats, and a cue
/// whose id the index cannot read.
fn cue_list() -> Vec<CueInfo> {
    let cue = |id: &str, kind, pad, position_ms| CueInfo {
        schema_version: V,
        id: String::from(id),
        kind,
        pad,
        position_ms,
        end_ms: None,
        active_loop: false,
        beats: None,
        color: None,
        color_name: None,
        color_rgb: None,
        comment: String::new(),
    };
    vec![
        CueInfo {
            color: Some(3),
            color_name: Some("Yellow".into()),
            ..cue("4702", CueInfoKind::Memory, None, 500)
        },
        CueInfo {
            color: Some(22),
            color_name: Some("Color 10".into()),
            color_rgb: Some("#28E214".into()),
            comment: "Drop".into(),
            ..cue("4711", CueInfoKind::Hot, Some('C'), 8000)
        },
        CueInfo {
            end_ms: Some(41_875),
            active_loop: true,
            beats: Some("4".into()),
            ..cue("4720", CueInfoKind::Memory, None, 40_000)
        },
        cue("", CueInfoKind::Memory, None, 60_000),
    ]
}

fn built() -> Value {
    let info = LibraryInfo {
        schema_version: V,
        source: "master-copy.db".into(),
        tracks: 12,
        playlists: 4,
        folders: 2,
        smart_playlists: 1,
        histories: 2,
        provenance: LibraryProvenance {
            sdk_version: "0.2.0-alpha.1".into(),
            upstream_tag: "v1.11.0".into(),
        },
    };
    let page = TrackPage {
        total: 12,
        tracks: vec![summary("10000", "One"), bare_summary()],
    };
    let outcomes = [
        ("track_found", TrackOutcome::Found(details())),
        ("track_found_bare", TrackOutcome::Found(bare_details())),
        (
            "track_failed",
            TrackOutcome::Failed(LookupFailure {
                schema_version: V,
                id: "999".into(),
                error: ErrorInfo {
                    kind: ErrorKind::NotFound,
                    message: "no track with id `999`".into(),
                },
            }),
        ),
    ];
    let mut out = serde_json::Map::new();
    out.insert("info".into(), serde_json::to_value(&info).unwrap());
    assert_eq!(
        serde_json::from_value::<LibraryInfo>(out["info"].clone()).unwrap(),
        info
    );
    out.insert("page".into(), serde_json::to_value(&page).unwrap());
    assert_eq!(
        serde_json::from_value::<TrackPage>(out["page"].clone()).unwrap(),
        page
    );
    out.insert(
        "summary".into(),
        serde_json::to_value(summary("10000", "One")).unwrap(),
    );
    for (name, s) in [
        ("summary_mapped", mapped_summary()),
        ("summary_unmapped", unmapped_summary()),
    ] {
        let value = serde_json::to_value(&s).unwrap();
        let back: TrackSummary = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(back, s, "{name} round-trips");
        out.insert(name.into(), value);
    }
    for (name, report) in [
        ("path_report", path_report()),
        ("path_report_unchecked", path_report_unchecked()),
    ] {
        let value = serde_json::to_value(&report).unwrap();
        let back: PathReport = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(back, report, "{name} round-trips");
        out.insert(name.into(), value);
    }
    for (name, check) in [
        ("check_at_rest", check_at_rest()),
        ("check_in_use_damaged", check_in_use_damaged()),
        ("check_stopped", check_stopped()),
        ("check_not_opened", check_not_opened()),
        ("check_link", check_link()),
        ("check_apps_running", check_apps_running()),
        ("check_apps_unknown", check_apps_unknown()),
        ("check_holders_unknown", check_holders_unknown()),
    ] {
        let value = serde_json::to_value(&check).unwrap();
        let back: LibraryCheck = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(back, check, "{name} round-trips");
        out.insert(name.into(), value);
    }
    let in_use = InUse {
        in_use: true,
        files: vec!["master.db-journal".into()],
    };
    let value = serde_json::to_value(&in_use).unwrap();
    assert_eq!(
        serde_json::from_value::<InUse>(value.clone()).unwrap(),
        in_use
    );
    out.insert("in_use".into(), value);
    // The write checks: clear (the holders not looked for), what a library
    // in use with programs running gives, a program running and nothing
    // holding the file, and a look for the holders that failed.
    for (name, checks) in [
        ("write_checks_clear", WriteChecks::default()),
        (
            "write_checks_found",
            WriteChecks {
                sidecars: vec!["master.db-shm".into(), "master.db-wal".into()],
                apps_running: vec![RunningApp::Rekordbox, RunningApp::Rbxport],
                holders: Some(vec![
                    Holder {
                        pid: 612,
                        name: "rekordbox".into(),
                    },
                    Holder {
                        pid: 4121,
                        name: "sqlitebrowser".into(),
                    },
                ]),
                holders_error: None,
            },
        ),
        (
            "write_checks_none_holding",
            WriteChecks {
                apps_running: vec![RunningApp::RekordboxAgent],
                holders: Some(vec![]),
                ..WriteChecks::default()
            },
        ),
        (
            "write_checks_holders_unknown",
            WriteChecks {
                sidecars: vec!["master.db-wal".into()],
                holders_error: Some(ErrorInfo {
                    kind: ErrorKind::NotFound,
                    message: "not found: cannot run /usr/sbin/lsof: No such file or directory \
                              (os error 2)"
                        .into(),
                }),
                ..WriteChecks::default()
            },
        ),
    ] {
        let value = serde_json::to_value(&checks).unwrap();
        assert_eq!(
            serde_json::from_value::<WriteChecks>(value.clone()).unwrap(),
            checks,
            "{name} round-trips"
        );
        out.insert(name.into(), value);
    }
    let apps: Vec<Value> = [
        RunningApp::Rekordbox,
        RunningApp::RekordboxAgent,
        RunningApp::Rbxport,
    ]
    .iter()
    .map(|app| {
        let json = serde_json::to_value(app).unwrap();
        assert_eq!(json, Value::from(app.as_str()));
        assert_eq!(app.to_string(), app.as_str());
        json
    })
    .collect();
    out.insert("running_apps".into(), Value::Array(apps));
    // The artwork image check: an image it took, one it refused.
    let image = ArtworkImage {
        schema_version: V,
        path: "/srv/covers/click.png".into(),
        format: ArtworkFormat::Png,
        size: 48_213,
        mtime_ns: 1_796_000_000_123_456_789,
        sha256: "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08".into(),
        width: 300,
        height: 100,
    };
    let value = serde_json::to_value(&image).unwrap();
    assert_eq!(
        serde_json::from_value::<ArtworkImage>(value.clone()).unwrap(),
        image
    );
    out.insert("artwork_image".into(), value);
    let refusal = ArtworkImageRefusal {
        reason: ArtworkImageReason::WrongSignature,
        message: "/srv/covers/click.jpg is named as a JPEG but does not start as one".into(),
    };
    let value = serde_json::to_value(&refusal).unwrap();
    assert_eq!(
        serde_json::from_value::<ArtworkImageRefusal>(value.clone()).unwrap(),
        refusal
    );
    out.insert("artwork_image_refused".into(), value);
    // The colour list: No Color, a stock name, a library's own.
    let colors = vec![
        ColorChoice { id: 0, name: None },
        ColorChoice {
            id: 1,
            name: Some("Pink".into()),
        },
        ColorChoice {
            id: 8,
            name: Some("Late Night".into()),
        },
    ];
    let value = serde_json::to_value(&colors).unwrap();
    assert_eq!(
        serde_json::from_value::<Vec<ColorChoice>>(value.clone()).unwrap(),
        colors
    );
    out.insert("colors".into(), value);
    let cues = cue_list();
    let value = serde_json::to_value(&cues).unwrap();
    assert_eq!(
        serde_json::from_value::<Vec<CueInfo>>(value.clone()).unwrap(),
        cues
    );
    out.insert("cues".into(), value);
    let catalog = my_tag_catalog();
    let value = serde_json::to_value(&catalog).unwrap();
    assert_eq!(
        serde_json::from_value::<Vec<MyTagCategory>>(value.clone()).unwrap(),
        catalog
    );
    out.insert("my_tags".into(), value);
    let local = [
        (
            "local_found",
            LocalTrackOutcome::Found(TrackDetails {
                summary: mapped_summary(),
                ..details()
            }),
        ),
        (
            "local_failed_not_found",
            local_failure(
                &LibraryError::UnknownLocalPath {
                    path: "/elsewhere/a.mp3".into(),
                    covered: false,
                },
                &["/elsewhere/a.mp3"],
                &[],
            ),
        ),
        (
            "local_failed_ambiguous",
            local_failure(
                &LibraryError::AmbiguousLocalPath {
                    path: "/m/same.mp3".into(),
                    ids: vec!["10012".into(), "10013".into()],
                },
                &[
                    "/library-prefix/music/alpha/same.mp3",
                    "/library-prefix/music/bravo/same.mp3",
                    "/m/same.mp3",
                ],
                &["10012", "10013"],
            ),
        ),
        (
            "local_failed_unaddressable",
            local_failure(
                &LibraryError::UnaddressableTrack {
                    path: "/local/music/a.mp3".into(),
                },
                &["/library-prefix/music/a.mp3", "/local/music/a.mp3"],
                &["0"],
            ),
        ),
    ];
    for (name, outcome) in local {
        let value = serde_json::to_value(&outcome).unwrap();
        let back: LocalTrackOutcome = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(back, outcome, "{name} round-trips");
        out.insert(name.into(), value);
    }
    // A found track read with a map set: `mapped` goes through the flatten
    // inside the tagged enum too.
    let found_mapped = TrackOutcome::Found(TrackDetails {
        summary: unmapped_summary(),
        ..bare_details()
    });
    let value = serde_json::to_value(&found_mapped).unwrap();
    assert_eq!(
        serde_json::from_value::<TrackOutcome>(value.clone()).unwrap(),
        found_mapped
    );
    out.insert("track_found_unmapped".into(), value);
    out.insert("details".into(), serde_json::to_value(details()).unwrap());
    assert_eq!(
        serde_json::from_value::<TrackDetails>(out["details"].clone()).unwrap(),
        details()
    );
    for (name, outcome) in outcomes {
        let value = serde_json::to_value(&outcome).unwrap();
        let back: TrackOutcome = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(back, outcome, "{name} round-trips");
        out.insert(name.into(), value);
    }
    let nodes = [
        (
            "node_folder",
            node("900001", None, "Sets", PlaylistKind::Folder, None),
        ),
        (
            "node_playlist_with_tracks",
            node(
                "900002",
                Some("900001"),
                "Warm-up",
                PlaylistKind::Playlist,
                Some(vec!["10000", "10001", "10000"]),
            ),
        ),
        (
            "node_smart",
            node("900006", None, "Fast", PlaylistKind::Smart, None),
        ),
    ];
    for (name, n) in nodes {
        let value = serde_json::to_value(&n).unwrap();
        let back: PlaylistNode = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(back, n, "{name} round-trips");
        out.insert(name.into(), value);
    }
    Value::Object(out)
}

#[test]
fn serialises_to_the_fixture_and_round_trips() {
    let fixture: Value = serde_json::from_str(include_str!("fixtures/schema-library-v1.json"))
        .expect("fixture parses");
    assert_eq!(built(), fixture);
}

/// Without a path map a summary has the keys SDK 0.2.0 wrote, plus
/// `color_id` (added after version 1 was set, an additive field): `mapped`
/// is absent, not `null`. The details add their own keys, `my_tags` (also
/// added after version 1 was set, an additive field) among them. Both key
/// sets are written out here.
#[test]
fn a_summary_has_the_0_2_0_keys_and_color_id_and_the_details_add_my_tags() {
    let keys = |v: &Value| -> Vec<String> { v.as_object().unwrap().keys().cloned().collect() };
    let summary_keys = [
        "album",
        "analysis",
        "artist",
        "bpm",
        "bpm_x100",
        "color",
        "color_id",
        "date_added",
        "duration_sec",
        "file_name",
        "file_size",
        "file_type",
        "genre",
        "id",
        "key",
        "label",
        "library_path",
        "local_path",
        "position",
        "rating",
        "schema_version",
        "title",
    ];
    for s in [summary("10000", "One"), bare_summary()] {
        assert_eq!(s.mapped, None);
        assert_eq!(keys(&serde_json::to_value(&s).unwrap()), summary_keys);
    }
    // The details and the found outcome add only their own keys.
    let details_keys = [
        "album_artist",
        "artwork_path",
        "bit_depth",
        "bitrate_kbps",
        "comment",
        "composer",
        "cues",
        "date_created",
        "disc_number",
        "lyricist",
        "message",
        "mix_name",
        "my_tags",
        "original_artist",
        "play_count",
        "playlists",
        "release_date",
        "remixer",
        "sample_rate",
        "track_number",
        "year",
    ];
    let mut expected: Vec<&str> = summary_keys.iter().chain(&details_keys).copied().collect();
    expected.sort_unstable();
    assert_eq!(keys(&serde_json::to_value(details()).unwrap()), expected);
    expected.push("status");
    expected.sort_unstable();
    let found = serde_json::to_value(TrackOutcome::Found(details())).unwrap();
    assert_eq!(keys(&found), expected);
    // With a map the one new key is `mapped`, a boolean.
    for (s, flag) in [(mapped_summary(), true), (unmapped_summary(), false)] {
        let value = serde_json::to_value(&s).unwrap();
        assert_eq!(value["mapped"], Value::Bool(flag));
        assert_eq!(keys(&value).len(), summary_keys.len() + 1);
    }
}

/// JSON written by SDK 0.2.0 (no `mapped` key) still reads, as `None`: in a
/// summary, and in details inside the tagged outcome (a golden baseline).
#[test]
fn json_without_mapped_reads_as_none() {
    let mut value = serde_json::to_value(TrackOutcome::Found(TrackDetails {
        summary: mapped_summary(),
        ..details()
    }))
    .unwrap();
    assert_eq!(value["mapped"], Value::Bool(true));
    value.as_object_mut().unwrap().remove("mapped");
    let TrackOutcome::Found(read) = serde_json::from_value::<TrackOutcome>(value).unwrap() else {
        panic!("a found outcome");
    };
    assert_eq!(read.summary.mapped, None);
    assert_eq!(read.summary.title, "Mapped");

    let mut value = serde_json::to_value(unmapped_summary()).unwrap();
    value.as_object_mut().unwrap().remove("mapped");
    let read: TrackSummary = serde_json::from_value(value).unwrap();
    assert_eq!(read.mapped, None);
}

/// `color_id` came after version 1 was set, as an additive field: JSON
/// written before it (no `color_id` key) still reads, as 0, in a summary
/// and in details inside the tagged outcome (a golden baseline).
#[test]
fn json_without_color_id_reads_as_0() {
    let mut value = serde_json::to_value(TrackOutcome::Found(details())).unwrap();
    assert_eq!(value["color_id"], Value::from(1));
    value.as_object_mut().unwrap().remove("color_id").unwrap();
    let TrackOutcome::Found(read) = serde_json::from_value::<TrackOutcome>(value).unwrap() else {
        panic!("a found outcome");
    };
    assert_eq!(read.summary.color_id, 0);
    assert_eq!(
        read,
        TrackDetails {
            summary: TrackSummary {
                color_id: 0,
                ..summary("10000", "Full")
            },
            ..details()
        }
    );

    let mut value = serde_json::to_value(summary("10000", "One")).unwrap();
    value.as_object_mut().unwrap().remove("color_id").unwrap();
    let read: TrackSummary = serde_json::from_value(value).unwrap();
    assert_eq!(read.color_id, 0);
    assert_eq!(read.color.as_deref(), Some("Pink"));
}

/// `my_tags` came after version 1 was set, as an additive field: track
/// details written before it (no `my_tags` key) still read, with no My Tag,
/// also inside the tagged outcome (a golden baseline).
#[test]
fn json_without_my_tags_reads_as_none() {
    let mut value = serde_json::to_value(TrackOutcome::Found(details())).unwrap();
    assert_eq!(value["my_tags"][1]["name"], "Warm-up");
    value.as_object_mut().unwrap().remove("my_tags").unwrap();
    let TrackOutcome::Found(read) = serde_json::from_value::<TrackOutcome>(value).unwrap() else {
        panic!("a found outcome");
    };
    assert_eq!(
        read,
        TrackDetails {
            my_tags: vec![],
            ..details()
        }
    );
}

/// `artwork_path` came after version 1 was set, as an additive field: track
/// details written before it (no `artwork_path` key) still read, with no
/// artwork, also inside the tagged outcome (a golden baseline). A track
/// without artwork has the key, `null`.
#[test]
fn json_without_artwork_path_reads_as_none() {
    let mut value = serde_json::to_value(TrackOutcome::Found(details())).unwrap();
    assert_eq!(
        value["artwork_path"],
        "/PIONEER/Artwork/3f2/3f2a9c1e-8d4b-4c2a-9e1f-0b7d5a6c4e21/artwork.png"
    );
    value
        .as_object_mut()
        .unwrap()
        .remove("artwork_path")
        .unwrap();
    let TrackOutcome::Found(read) = serde_json::from_value::<TrackOutcome>(value).unwrap() else {
        panic!("a found outcome");
    };
    assert_eq!(
        read,
        TrackDetails {
            artwork_path: None,
            ..details()
        }
    );
    let bare = serde_json::to_value(bare_details()).unwrap();
    assert_eq!(bare["artwork_path"], Value::Null);
}

/// The artwork image check's reasons and formats have their JSON names.
#[test]
fn artwork_image_reasons_and_formats_have_their_json_names() {
    for (reason, name) in [
        (ArtworkImageReason::NotAbsolute, "not_absolute"),
        (ArtworkImageReason::NotJpegOrPng, "not_jpeg_or_png"),
        (ArtworkImageReason::NotAFile, "not_a_file"),
        (ArtworkImageReason::TooLarge, "too_large"),
        (ArtworkImageReason::WrongSignature, "wrong_signature"),
        (ArtworkImageReason::Undecodable, "undecodable"),
        (ArtworkImageReason::Unreadable, "unreadable"),
    ] {
        assert_eq!(serde_json::to_value(reason).unwrap(), Value::from(name));
        assert_eq!(reason.as_str(), name);
    }
    for (format, name) in [(ArtworkFormat::Jpeg, "jpeg"), (ArtworkFormat::Png, "png")] {
        assert_eq!(serde_json::to_value(format).unwrap(), Value::from(name));
    }
}

/// The catalog's and a track's My Tags: every field present, a category
/// with no tag has an empty `tags`, a track with none an empty `my_tags`.
#[test]
fn my_tag_fields_are_always_present() {
    let catalog = serde_json::to_value(my_tag_catalog()).unwrap();
    assert_eq!(
        catalog[1],
        serde_json::json!({ "schema_version": V, "id": "2", "name": "Empty Category", "tags": [] })
    );
    assert_eq!(
        catalog[0]["tags"][2],
        serde_json::json!({ "id": "72", "name": "Peak" })
    );
    let details = serde_json::to_value(details()).unwrap();
    assert_eq!(
        details["my_tags"][0],
        serde_json::json!({ "id": "71", "name": "Peak", "category": "Situation" })
    );
    let bare = serde_json::to_value(bare_details()).unwrap();
    assert_eq!(bare["my_tags"], Value::Array(vec![]));
}

/// Every field of the path-check and lookup types is present in the JSON,
/// `null` when empty: none is left out.
#[test]
fn path_check_and_lookup_fields_are_always_present() {
    let report = serde_json::to_value(path_report_unchecked()).unwrap();
    let pair = &report["pairs"][0];
    for key in ["root", "root_error", "mount_point", "files"] {
        assert!(pair.get(key).is_some_and(Value::is_null), "{key}");
    }
    assert_eq!(report["unmapped_prefixes"], Value::Array(vec![]));
    assert_eq!(report["shared_examples"], Value::Array(vec![]));
    let checked = serde_json::to_value(path_report()).unwrap();
    let example = &checked["pairs"][0]["files"]["examples"][0];
    assert!(example.get("error").is_some_and(Value::is_null));
    assert_eq!(checked["unmapped_prefixes"][1]["prefix"], "");
    let failed = serde_json::to_value(local_failure(
        &LibraryError::UnknownLocalPath {
            path: "/local/a.mp3".into(),
            covered: true,
        },
        &[],
        &[],
    ))
    .unwrap();
    assert_eq!(failed["status"], "failed");
    assert_eq!(failed["candidates"], Value::Array(vec![]));
    assert_eq!(failed["ids"], Value::Array(vec![]));
    assert_eq!(failed["error"]["kind"], "not_found");
    assert_eq!(
        failed["error"]["message"],
        "no track at local path `/local/a.mp3`"
    );
}

/// Every field of a library check is present in the JSON, `null` when it
/// has nothing to say: none is left out.
#[test]
fn library_check_fields_are_always_present() {
    let keys = |v: &Value| -> Vec<String> { v.as_object().unwrap().keys().cloned().collect() };
    let all = [
        "apps_running",
        "apps_running_error",
        "at_rest_and_intact",
        "error",
        "holders",
        "holders_error",
        "in_use",
        "in_use_error",
        "intact",
        "opened",
        "provenance",
        "quick_check",
        "schema_version",
        "source",
        "tracks",
        "unaddressable_tracks",
    ];
    for check in [check_at_rest(), check_not_opened()] {
        assert_eq!(keys(&serde_json::to_value(&check).unwrap()), all);
    }
    let none = serde_json::to_value(check_not_opened()).unwrap();
    for key in [
        "in_use",
        "tracks",
        "unaddressable_tracks",
        "quick_check",
        "intact",
        "holders",
        "holders_error",
        "apps_running_error",
    ] {
        assert!(none[key].is_null(), "{key}");
    }
    assert_eq!(none["apps_running"], Value::Array(vec![]));
    assert_eq!(none["at_rest_and_intact"], Value::Bool(false));
    let rest = serde_json::to_value(check_at_rest()).unwrap();
    assert_eq!(rest["at_rest_and_intact"], Value::Bool(true));
    assert!(rest["in_use_error"].is_null() && rest["error"].is_null());
    assert_eq!(rest["in_use"]["files"], Value::Array(vec![]));
}

/// `apps_running`, `holders` and `holders_error` came after version 1 was
/// set, as additive fields: a check written before them reads with none
/// running and the holders `None`. So does write checks' `holders_error`.
#[test]
fn a_check_written_before_apps_running_reads_without_it() {
    let mut value = serde_json::to_value(check_apps_running()).unwrap();
    let object = value.as_object_mut().unwrap();
    object.remove("apps_running").unwrap();
    object.remove("apps_running_error").unwrap();
    object.remove("holders").unwrap();
    object.remove("holders_error").unwrap();
    let back: LibraryCheck = serde_json::from_value(value).unwrap();
    assert_eq!(back, check_at_rest());

    let checks = WriteChecks {
        sidecars: vec!["master.db-wal".into()],
        holders: Some(vec![]),
        ..WriteChecks::default()
    };
    let mut value = serde_json::to_value(&checks).unwrap();
    value
        .as_object_mut()
        .unwrap()
        .remove("holders_error")
        .unwrap();
    assert_eq!(
        serde_json::from_value::<WriteChecks>(value).unwrap(),
        checks
    );
}

#[test]
fn path_states_have_their_json_names() {
    let states: Vec<Value> = [
        PathState::Present,
        PathState::Missing,
        PathState::WrongKind,
        PathState::Error,
    ]
    .iter()
    .map(|s| serde_json::to_value(s).unwrap())
    .collect();
    assert_eq!(states, ["present", "missing", "wrong_kind", "error"]);
}

/// `track_ids` is absent unless asked for, never `null`.
#[test]
fn track_ids_is_absent_without_tracks() {
    let value = serde_json::to_value(node("1", None, "x", PlaylistKind::Folder, None)).unwrap();
    assert!(value.get("track_ids").is_none());
}

/// Every `schema_version` in the fixture is the surface's constant, nested
/// ones included.
#[test]
fn every_schema_version_in_the_fixture_is_the_constant() {
    fn walk(value: &Value, found: &mut usize) {
        match value {
            Value::Object(map) => {
                for (key, v) in map {
                    if key == "schema_version" {
                        assert_eq!(v.as_u64(), Some(u64::from(LIBRARY_SCHEMA_VERSION)));
                        *found += 1;
                    }
                    walk(v, found);
                }
            }
            Value::Array(items) => items.iter().for_each(|v| walk(v, found)),
            _ => {}
        }
    }
    let fixture: Value = serde_json::from_str(include_str!("fixtures/schema-library-v1.json"))
        .expect("fixture parses");
    let mut found = 0;
    walk(&fixture, &mut found);
    assert!(found >= 10, "{found}");
}

#[test]
fn playlist_kinds_have_their_json_names() {
    let kinds: Vec<Value> = [
        PlaylistKind::Folder,
        PlaylistKind::Playlist,
        PlaylistKind::Smart,
    ]
    .iter()
    .map(|k| serde_json::to_value(k).unwrap())
    .collect();
    assert_eq!(kinds, ["folder", "playlist", "smart"]);
}

/// Every field of a cue is present, `null` when empty; the kinds have their
/// JSON names.
#[test]
fn cue_fields_are_always_present() {
    let keys = |v: &Value| -> Vec<String> { v.as_object().unwrap().keys().cloned().collect() };
    let all = [
        "active_loop",
        "beats",
        "color",
        "color_name",
        "color_rgb",
        "comment",
        "end_ms",
        "id",
        "kind",
        "pad",
        "position_ms",
        "schema_version",
    ];
    let cues = serde_json::to_value(cue_list()).unwrap();
    for cue in cues.as_array().unwrap() {
        assert_eq!(keys(cue), all);
    }
    let bare = &cues[3];
    for key in ["beats", "color", "color_name", "color_rgb", "end_ms", "pad"] {
        assert!(bare[key].is_null(), "{key}");
    }
    assert_eq!(bare["id"], "");
    assert_eq!(bare["comment"], "");
    assert_eq!(cues[1]["pad"], "C");
    for (kind, name) in [(CueInfoKind::Memory, "memory"), (CueInfoKind::Hot, "hot")] {
        assert_eq!(serde_json::to_value(kind).unwrap(), Value::from(name));
        assert_eq!(kind.as_str(), name);
    }
}
