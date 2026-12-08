//! `add_track` on fixture libraries: the row, the stored path, the files,
//! the read-back, the refusals and a failure after the import. Feature
//! `write`; every library and every audio file is generated in a temp
//! folder.
#![cfg(feature = "write")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::too_many_lines
)]

mod edit_common;

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use edit_common::{
    add_track, added, analysis_files, click_wav, failed, granted, library, refused, row_only,
    rows_by_id, Lib,
};
use rbx_sdk::testing::{LibrarySpec, FIXTURE_PASSPHRASE};
use rbx_sdk::{
    is_importable, summarize_analysis, AddOutcome, AddRefusalReason, ErrorKind, EDIT_SCHEMA_VERSION,
};

/// `<from>=<the fixture's audio folder>`.
fn map_to_audio(lib: &Lib, from: &str) -> String {
    format!("{from}={}", lib.audio.display())
}

fn mtime_ns(path: &Path) -> i128 {
    let m = fs::metadata(path).unwrap();
    i128::from(m.mtime()) * 1_000_000_000 + i128::from(m.mtime_nsec())
}

#[test]
fn a_mapped_add_writes_the_row_the_files_and_reads_them_back() {
    let lib = library(&LibrarySpec::default());
    let local = click_wav(&lib.audio.join("set/click 120.wav"), 120.0, 20.0);
    let map = map_to_audio(&lib, "/Volumes/Music");
    let before_db = mtime_ns(&lib.master);
    let a = added(add_track(&lib.master, &local, &granted(Some(&map))));

    // The outcome.
    assert_eq!(a.schema_version, EDIT_SCHEMA_VERSION);
    assert_eq!(a.local_path, local.to_string_lossy());
    assert_eq!(a.stored_path, "/Volumes/Music/set/click 120.wav");
    let pair = a.pair.as_ref().unwrap();
    assert_eq!((pair.index, pair.from.as_str()), (0, "/Volumes/Music"));
    assert!(a.path_rewritten);
    assert!(!a.row_only);
    assert!((a.bpm.unwrap() - 120.0).abs() < 0.05, "{:?}", a.bpm);
    assert_eq!(a.bpm_x100, Some(12000));
    assert_eq!(a.length_sec, 20);
    let beats = a.beats.unwrap();
    assert!((38..=41).contains(&beats), "{beats} beats");
    assert!(a.first_beat_ms.unwrap() < 500, "{:?}", a.first_beat_ms);
    assert_eq!(a.artwork_path, None);
    assert_eq!(a.spelling_note, None);
    // A click track has no key; the library has key rows, none is made.
    assert!(a.key.is_none() || a.key_note.is_none(), "{a:?}");

    // The analysis path: rekordbox's, from the UUID.
    let analysis = a.analysis_path.clone().unwrap();
    let (head, tail) = a.uuid.split_at(3);
    assert_eq!(
        analysis,
        format!("/PIONEER/USBANLZ/{head}/{tail}/ANLZ0000.DAT")
    );
    assert_eq!(
        a.files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(),
        [
            analysis.clone(),
            analysis.replace(".DAT", ".EXT"),
            analysis.replace(".DAT", ".2EX"),
        ]
    );
    for f in &a.files {
        let on_disk = lib.share.join(f.path.trim_start_matches('/'));
        let meta = fs::metadata(&on_disk).unwrap();
        assert_eq!(meta.len(), f.size);
        assert_eq!(meta.mode() & 0o777, 0o600, "{}", f.path);
        assert_eq!(f.sha256.len(), 64);
        assert!(f.sha256.bytes().all(|b| b.is_ascii_hexdigit()));
    }
    let folder = lib
        .share
        .join(analysis.trim_start_matches('/'))
        .parent()
        .unwrap()
        .to_path_buf();
    assert_eq!(fs::metadata(&folder).unwrap().mode() & 0o777, 0o700);

    // The order: the three files, then the analysis columns.
    let dat = lib.share.join(analysis.trim_start_matches('/'));
    let times: Vec<i128> = ["DAT", "EXT", "2EX"]
        .iter()
        .map(|e| mtime_ns(&dat.with_extension(e)))
        .collect();
    assert!(times.windows(2).all(|w| w[0] <= w[1]), "{times:?}");
    assert!(before_db <= times[0]);
    assert!(times[2] <= mtime_ns(&lib.master));

    // The files, parsed back through the SDK's reader.
    let s = summarize_analysis(&lib.share, &analysis).unwrap();
    let sections: Vec<Vec<&str>> = s
        .files
        .iter()
        .map(|f| f.sections.iter().map(String::as_str).collect())
        .collect();
    assert_eq!(
        sections,
        [
            vec!["PPTH", "PVBR", "PQTZ", "PWAV", "PWV2", "PCOB", "PCOB"],
            vec!["PPTH", "PWV3", "PCOB", "PCOB", "PCO2", "PCO2", "PWV5", "PWV4"],
            vec!["PPTH", "PWV7", "PWV6", "PWVC"],
        ]
    );
    assert!(s
        .files
        .iter()
        .all(|f| f.ppth.as_deref() == Some("?/click 120.wav")));
    assert_eq!(s.beats, Some(beats));
    assert_eq!(s.first_beat_ms, a.first_beat_ms);
    assert_eq!(s.grid_bpm_x100, Some(12000));
    assert!(!s.has_3ex);
    // 20 s at 150 points a second; 1,200 overview columns.
    assert_eq!(s.waveforms["PWV7"], 3000);
    assert_eq!(s.waveforms["PWV6"], 1200);
    assert_eq!(s.waveforms["PWV5"], 3000);
    assert_eq!(s.waveforms["PWV3"], 3000);
    // Beat to beat, 500 ms on a 120 BPM click.
    let grid = rbl_anlz::Anlz::read(&dat).unwrap().beat_grid().unwrap();
    for w in grid.windows(2) {
        let step = i64::from(w[1].time_ms) - i64::from(w[0].time_ms);
        assert!((step - 500).abs() <= 2, "{step}");
    }

    // The row, through a fresh copy.
    let copy = lib.copy();
    let row = copy.row_snapshot(&a.id).unwrap();
    assert_eq!(row.folder_path.as_deref(), Some(a.stored_path.as_str()));
    assert_eq!(row.file_name_l.as_deref(), Some("click 120.wav"));
    assert_eq!(
        row.rb_file_id.as_deref(),
        Some(fs::metadata(&local).unwrap().ino().to_string().as_str())
    );
    assert_eq!(row.analysed, Some(105));
    assert_eq!(row.analysis_data_path.as_deref(), Some(analysis.as_str()));
    assert_eq!(row.content_link, Some(0x002c_0600));
    assert_eq!(row.analysis_updated, Some(1));
    assert_eq!(row.uuid.as_deref(), Some(a.uuid.as_str()));
    let details = copy.track(&a.id).unwrap();
    assert_eq!(details.summary.bpm_x100, Some(12000));
    assert_eq!(details.summary.duration_sec, 20);
    assert_eq!(details.summary.library_path, a.stored_path);
    assert_eq!(copy.quick_check().unwrap(), ["ok"]);
    assert_eq!(copy.info().tracks, 13);

    // Nothing but the library's folder changed, and no journal is left.
    let names: Vec<String> = fs::read_dir(lib.folder())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    let mut names = names;
    names.sort();
    assert_eq!(names, ["master.db", "share"]);
}

#[test]
fn without_a_map_the_local_path_is_stored_and_no_update_runs() {
    let lib = library(&LibrarySpec::default());
    let local = click_wav(&lib.audio.join("a.wav"), 124.0, 12.0);
    let a = added(add_track(&lib.master, &local, &row_only(None)));
    assert_eq!(a.stored_path, local.to_string_lossy());
    assert_eq!(a.pair, None);
    assert!(!a.path_rewritten);
    // A map whose pair leaves the path as it is (the identity), and one
    // whose pair covers nothing here: no statement either.
    for (name, spec, pair) in [
        (
            "b.wav",
            format!("{0}={0}", lib.audio.display()),
            Some(0_usize),
        ),
        ("c.wav", "/Volumes/X=/somewhere/else".to_string(), None),
    ] {
        let local = click_wav(&lib.audio.join(name), 124.0, 12.0);
        let a = added(add_track(&lib.master, &local, &row_only(Some(&spec))));
        assert_eq!(a.stored_path, local.to_string_lossy(), "{spec}");
        assert_eq!(a.pair.map(|p| p.index), pair, "{spec}");
        assert!(!a.path_rewritten, "{spec}");
    }
}

#[test]
fn of_two_pairs_the_longest_to_wins() {
    let lib = library(&LibrarySpec::default());
    let local = click_wav(&lib.audio.join("deep/x.wav"), 124.0, 12.0);
    let spec = format!(
        "/Volumes/Deep={};/Volumes/Top={}",
        lib.audio.join("deep").display(),
        lib.audio.display()
    );
    let a = added(add_track(&lib.master, &local, &row_only(Some(&spec))));
    assert_eq!(a.stored_path, "/Volumes/Deep/x.wav");
    assert_eq!(a.pair.unwrap().index, 0);
    let other = click_wav(&lib.audio.join("top/y.wav"), 124.0, 12.0);
    let a = added(add_track(&lib.master, &other, &row_only(Some(&spec))));
    assert_eq!(a.stored_path, "/Volumes/Top/top/y.wav");
    assert_eq!(a.pair.unwrap().index, 1);
}

/// The row alone (the control track): no analysis, no files, `Analysed`
/// left as the import leaves it.
#[test]
fn the_row_alone_writes_no_analysis() {
    let lib = library(&LibrarySpec::default());
    let local = click_wav(&lib.audio.join("control.wav"), 120.0, 12.0);
    let map = map_to_audio(&lib, "/Volumes/Music");
    let a = added(add_track(&lib.master, &local, &row_only(Some(&map))));
    assert!(a.row_only);
    assert_eq!(
        (
            a.analysis_path.as_deref(),
            a.files.len(),
            a.bpm,
            a.beats,
            a.key_note.as_ref(),
            a.analysed_key.as_ref()
        ),
        (None, 0, None, None, None, None)
    );
    assert_eq!(analysis_files(&lib), Vec::<PathBuf>::new());
    let row = lib.copy().row_snapshot(&a.id).unwrap();
    assert_eq!(
        row.folder_path.as_deref(),
        Some("/Volumes/Music/control.wav")
    );
    assert_eq!(
        (row.analysed, row.analysis_data_path, row.content_link),
        (None, None, None)
    );
    assert_eq!(a.length_sec, 12);
}

/// Every column the stored-path statement does not own equals a plain
/// import of the same file (but what upstream makes fresh per import).
#[test]
fn every_other_column_equals_a_plain_import() {
    let lib = library(&LibrarySpec::default());
    let plain = library(&LibrarySpec::default());
    let local = click_wav(&lib.audio.join("same.wav"), 120.0, 12.0);
    let map = map_to_audio(&lib, "/Volumes/Music");
    let a = added(add_track(&lib.master, &local, &row_only(Some(&map))));

    // Upstream's own import into the second fixture.
    let location = rbl_db::LibraryLocation {
        master_db: plain.master.clone(),
        share_root: plain.share.clone(),
        passphrase: FIXTURE_PASSPHRASE.into(),
        is_real_install: false,
    };
    let mut writer =
        rbl_db::write::Writer::open(location, plain.root.path().join("backups")).unwrap();
    writer.disable_automatic_backups();
    let plain_id = writer.import_file(&local).unwrap();
    drop(writer);

    let ours = rows_by_id(&lib.copy(), "djmdContent")
        .remove(&a.id)
        .unwrap();
    let theirs = rows_by_id(&plain.copy(), "djmdContent")
        .remove(&plain_id)
        .unwrap();
    let fresh = [
        "ID",
        "UUID",
        "MasterSongID",
        "StockDate",
        "DateCreated",
        "rb_local_usn",
        "usn",
        "created_at",
        "updated_at",
        "ImagePath",
    ];
    let mut compared = 0;
    for (column, value) in &ours {
        if column == "FolderPath" {
            assert_eq!(value.as_deref(), Some("/Volumes/Music/same.wav"));
            assert_eq!(
                theirs[column].as_deref(),
                Some(local.to_string_lossy().as_ref())
            );
        } else if !fresh.contains(&column.as_str()) {
            assert_eq!(value, &theirs[column], "column {column}");
            compared += 1;
        }
    }
    assert!(compared > 40, "{compared} columns compared");
    assert_eq!(
        ours["rb_file_id"].as_deref(),
        Some(fs::metadata(&local).unwrap().ino().to_string().as_str())
    );
}

/// A sidecar file of the database of each kind, two hard links, a missing
/// or linked share folder, a linked target: refused before anything is
/// written.
#[test]
fn the_target_guards() {
    let lib = library(&LibrarySpec::default());
    let local = click_wav(&lib.audio.join("g.wav"), 120.0, 12.0);
    let options = granted(None);
    let folder = lib.folder();
    let before = lib.state();
    let check = |reason: AddRefusalReason, what: &str| {
        let r = refused(add_track(&lib.master, &local, &options));
        assert_eq!(r.reason, reason, "{what}: {}", r.message);
        assert_eq!(r.schema_version, EDIT_SCHEMA_VERSION);
        assert_eq!(r.local_path, local.to_string_lossy());
    };

    for name in [
        "master.db-wal",
        "master.db-shm",
        "master.db-journal",
        "MASTER.DB-WAL",
    ] {
        // Any size counts, empty (as a program that stopped leaves them) or
        // not.
        for bytes in [&b""[..], b"in use"] {
            fs::write(folder.join(name), bytes).unwrap();
            check(AddRefusalReason::NotAtRest, name);
            let r = refused(add_track(&lib.master, &local, &options));
            assert!(r.message.contains(name), "{}", r.message);
            fs::remove_file(folder.join(name)).unwrap();
        }
    }

    let link = lib.root.path().join("hard.db");
    fs::hard_link(&lib.master, &link).unwrap();
    check(AddRefusalReason::TargetUnsafe, "two hard links");
    fs::remove_file(&link).unwrap();

    let moved = lib.root.path().join("share-aside");
    fs::rename(&lib.share, &moved).unwrap();
    check(AddRefusalReason::ShareMissing, "no share folder");
    fs::write(&lib.share, b"").unwrap();
    check(AddRefusalReason::ShareMissing, "share is a file");
    fs::remove_file(&lib.share).unwrap();
    std::os::unix::fs::symlink(&moved, &lib.share).unwrap();
    check(AddRefusalReason::ShareMissing, "share is a link");
    fs::remove_file(&lib.share).unwrap();
    fs::rename(&moved, &lib.share).unwrap();

    // The target given through a link, or a folder, or nothing.
    let elsewhere = lib.root.path().join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    let linked = elsewhere.join("master.db");
    std::os::unix::fs::symlink(&lib.master, &linked).unwrap();
    fs::create_dir(elsewhere.join("share")).unwrap();
    let r = refused(add_track(&linked, &local, &options));
    assert_eq!(r.reason, AddRefusalReason::TargetUnsafe, "{}", r.message);
    let r = refused(add_track(&elsewhere, &local, &options));
    assert_eq!(r.reason, AddRefusalReason::TargetUnsafe, "{}", r.message);
    let r = refused(add_track(&elsewhere.join("none.db"), &local, &options));
    assert_eq!(r.reason, AddRefusalReason::TargetUnsafe, "{}", r.message);

    assert_eq!(lib.state(), before, "the library is untouched");
}

/// Only the database's own sidecar files count: rekordbox's other library
/// files and another database's sidecar files beside the copy refuse
/// nothing. The add goes ahead, reads back (its listing narrowed the same
/// way) and leaves them as they were.
#[test]
fn rekordbox_files_and_other_sidecar_files_do_not_refuse() {
    let lib = library(&LibrarySpec::default());
    let local = click_wav(&lib.audio.join("o.wav"), 120.0, 8.0);
    let folder = lib.folder();
    let others = [
        "other.db-WAL",
        "networkAnalyze6.db-journal",
        "masterPlaylists6.xml",
        "automixPlaylist6.xml",
        "networkAnalyze6.db",
        "networkRecommend.db",
        "master.backup.db",
        "master.backup2.db",
    ];
    for name in others {
        fs::write(folder.join(name), name.as_bytes()).unwrap();
    }
    let a = added(add_track(&lib.master, &local, &row_only(None)));
    assert_eq!(a.overridden_checks, None);
    assert_eq!(lib.copy().track(&a.id).unwrap().summary.title, "o");
    for name in others {
        assert_eq!(
            fs::read(folder.join(name)).unwrap(),
            name.as_bytes(),
            "{name}"
        );
    }
}

#[test]
fn the_local_file_guards() {
    let lib = library(&LibrarySpec::default());
    let before = lib.state();
    let options = granted(None);
    let audio = &lib.audio;
    fs::write(audio.join("notes.txt"), b"not audio").unwrap();
    fs::create_dir(audio.join("folder.wav")).unwrap();
    fs::write(audio.join("junk.wav"), b"RIFF but not really").unwrap();
    let cases: [(PathBuf, AddRefusalReason); 5] = [
        (
            PathBuf::from("relative/a.wav"),
            AddRefusalReason::NotAbsolute,
        ),
        (audio.join("missing.wav"), AddRefusalReason::Unreadable),
        (audio.join("notes.txt"), AddRefusalReason::UnsupportedFormat),
        (
            audio.join("folder.wav"),
            AddRefusalReason::UnsupportedFormat,
        ),
        (audio.join("junk.wav"), AddRefusalReason::Unreadable),
    ];
    for (local, reason) in cases {
        let r = refused(add_track(&lib.master, &local, &options));
        assert_eq!(r.reason, reason, "{}: {}", local.display(), r.message);
        assert_eq!(r.ids, Vec::<String>::new());
    }
    assert_eq!(lib.state(), before, "the library is untouched");
}

/// The file picker's rule is the add's: for each of upstream's formats, in
/// either case, and for names it does not import, `is_importable` says yes
/// exactly when the add does not refuse the file for its format
/// (`unsupported_format`). The files are not audio, so an importable one
/// stops later, for its tags or its decode, before anything is written. A
/// real file with an upper-case extension is added. A folder named like an
/// audio file passes the name rule and is refused as not a regular file.
#[test]
fn the_add_refuses_a_format_exactly_when_is_importable_says_no() {
    let lib = library(&LibrarySpec::default());
    let options = granted(None);
    let mut names: Vec<String> = Vec::new();
    for ext in rbl_db::import::AUDIO_EXTENSIONS {
        names.push(format!("lower.{ext}"));
        names.push(format!("upper.{}", ext.to_ascii_uppercase()));
    }
    for name in [
        "notes.txt",
        "clip.mp4",
        "song.wma",
        "song.mp3.part",
        "wav",
        ".wav",
    ] {
        names.push(name.to_string());
    }
    let before = lib.state();
    let mut importable = 0;
    for name in &names {
        let local = lib.audio.join(name);
        fs::write(&local, b"not audio").unwrap();
        let format_refused = match add_track(&lib.master, &local, &options) {
            AddOutcome::Refused(r) => r.reason == AddRefusalReason::UnsupportedFormat,
            AddOutcome::Failed(f) => {
                assert!(!f.library_changed, "{name}: {:?}", f.error);
                false
            }
            AddOutcome::Added(a) => panic!("{name}: junk added as {}", a.id),
        };
        assert_eq!(is_importable(&local), !format_refused, "{name}");
        importable += usize::from(is_importable(&local));
    }
    assert_eq!(importable, 2 * rbl_db::import::AUDIO_EXTENSIONS.len());
    assert_eq!(lib.state(), before, "the library is untouched");

    let local = click_wav(&lib.audio.join("Real.WAV"), 120.0, 12.0);
    assert!(is_importable(&local));
    added(add_track(&lib.master, &local, &options));

    let folder = lib.audio.join("folder.mp3");
    fs::create_dir(&folder).unwrap();
    assert!(is_importable(&folder));
    let r = refused(add_track(&lib.master, &folder, &options));
    assert_eq!(r.reason, AddRefusalReason::UnsupportedFormat);
    assert!(
        r.message.ends_with("is not a regular file"),
        "{}",
        r.message
    );
}

#[test]
fn drive_substitution_as_stored_is_refused_before_the_import() {
    let lib = library(&LibrarySpec::default());
    set_drives(&lib, "/Volumes/Music/", "/Volumes/Music 1/");
    let local = click_wav(&lib.audio.join("d.wav"), 120.0, 12.0);
    let before = lib.state();
    let r = refused(add_track(&lib.master, &local, &granted(None)));
    assert_eq!(
        r.reason,
        AddRefusalReason::DriveSubstitution,
        "{}",
        r.message
    );
    assert_eq!(lib.state(), before);
}

/// Equal stored drives pass step 5; where the copy sits on its own mount,
/// upstream computes a substitution from it, and step 7 refuses.
#[test]
fn drive_substitution_computed_at_the_write_is_refused() {
    let Some(root) = temp_on_its_own_mount() else {
        eprintln!("no temp folder on a mount of its own here: the step-7 case is not run");
        return;
    };
    let lib = edit_common::library_in(root, &LibrarySpec::default());
    set_drives(&lib, "/Volumes/Music/", "/Volumes/Music/");
    let local = click_wav(&lib.audio.join("d.wav"), 120.0, 12.0);
    let before = lib.state();
    let r = refused(add_track(&lib.master, &local, &row_only(None)));
    assert_eq!(
        r.reason,
        AddRefusalReason::DriveSubstitution,
        "{}",
        r.message
    );
    assert!(r.message.contains("where this copy sits"), "{}", r.message);
    assert_eq!(lib.state(), before, "library unchanged");
}

/// A temp folder whose file system is mounted apart from `/`.
fn temp_on_its_own_mount() -> Option<tempfile::TempDir> {
    let root_dev = fs::metadata("/").ok()?.dev();
    for base in [std::env::temp_dir(), PathBuf::from("/dev/shm")] {
        if fs::metadata(&base).is_ok_and(|m| m.dev() != root_dev) {
            if let Ok(dir) = tempfile::tempdir_in(&base) {
                return Some(dir);
            }
        }
    }
    None
}

/// Sets `djmdProperty`'s drives in a fixture (test setup, before any add).
fn set_drives(lib: &Lib, base: &str, current: &str) {
    let location = rbl_db::LibraryLocation {
        master_db: lib.master.clone(),
        share_root: lib.share.clone(),
        passphrase: FIXTURE_PASSPHRASE.into(),
        is_real_install: false,
    };
    let db = rbl_db::Library::open(location, rbl_db::OpenMode::ReadWrite).unwrap();
    db.connection()
        .execute(
            "UPDATE djmdProperty SET BaseDBDrive = ?1, CurrentDBDrive = ?2",
            [base, current],
        )
        .unwrap();
}

#[test]
fn a_second_add_and_a_case_or_form_twin_are_refused() {
    let lib = library(&LibrarySpec::default());
    let map = map_to_audio(&lib, "/Volumes/Music");
    let first = click_wav(&lib.audio.join("Caf\u{e9}/Track.wav"), 120.0, 12.0);
    let a = added(add_track(&lib.master, &first, &row_only(Some(&map))));
    let before = lib.state();
    // The same file again, its name in another case, its folder in NFD.
    let twins = [
        first.clone(),
        click_wav(&lib.audio.join("Caf\u{e9}/track.wav"), 120.0, 12.0),
        click_wav(&lib.audio.join("Cafe\u{301}/Track.wav"), 120.0, 12.0),
        click_wav(&lib.audio.join("CAF\u{c9}/TRACK.WAV"), 120.0, 12.0),
    ];
    for twin in &twins {
        let r = refused(add_track(&lib.master, twin, &row_only(Some(&map))));
        assert_eq!(
            r.reason,
            AddRefusalReason::AlreadyInLibrary,
            "{}",
            twin.display()
        );
        assert_eq!(r.ids, std::slice::from_ref(&a.id));
    }
    // Without the map the local path is the stored path: the import's own
    // spelling, refused as well (a live row has it once added that way).
    let b = added(add_track(&lib.master, &twins[1], &row_only(None)));
    let r = refused(add_track(&lib.master, &twins[1], &row_only(None)));
    assert_eq!(r.ids, [b.id]);
    let after = lib.state();
    assert_ne!(after, before, "the unmapped add went in");
}

#[test]
fn folders_the_library_spells_another_way_are_reported_not_changed() {
    let lib = library(&LibrarySpec::default());
    let map = map_to_audio(&lib, "/Volumes/Music");
    let nfc = click_wav(&lib.audio.join("Caf\u{e9}/one.wav"), 120.0, 12.0);
    added(add_track(&lib.master, &nfc, &row_only(Some(&map))));
    let rock = click_wav(&lib.audio.join("Rock/one.wav"), 120.0, 12.0);
    added(add_track(&lib.master, &rock, &row_only(Some(&map))));

    let nfd = click_wav(&lib.audio.join("Cafe\u{301}/two.wav"), 120.0, 12.0);
    let a = added(add_track(&lib.master, &nfd, &row_only(Some(&map))));
    assert_eq!(a.stored_path, "/Volumes/Music/Cafe\u{301}/two.wav");
    let note = a.spelling_note.unwrap();
    assert_eq!(note.folders.len(), 1);
    let f = &note.folders[0];
    assert_eq!(f.folder, "/Volumes/Music/Cafe\u{301}");
    assert_eq!(f.library, ["/Volumes/Music/Caf\u{e9}"]);
    assert!(f.unicode_form && !f.letter_case);

    let upper = click_wav(&lib.audio.join("ROCK/two.wav"), 120.0, 12.0);
    let a = added(add_track(&lib.master, &upper, &row_only(Some(&map))));
    assert_eq!(a.stored_path, "/Volumes/Music/ROCK/two.wav");
    let f = &a.spelling_note.unwrap().folders[0];
    assert_eq!(f.library, ["/Volumes/Music/Rock"]);
    assert!(f.letter_case && !f.unicode_form);
    // Stored as mapped, and read back that way.
    let row = lib.copy().row_snapshot(&a.id).unwrap();
    assert_eq!(
        row.folder_path.as_deref(),
        Some("/Volumes/Music/ROCK/two.wav")
    );
}

/// Puts a folder's mode back on drop, so a failed assertion leaves a
/// removable temp folder.
struct Mode(PathBuf, u32);
impl Drop for Mode {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(self.1));
    }
}

/// A failure after the import is `failed` with `library_changed`: here the
/// analysis folder cannot be made (`USBANLZ` is not writable), so the row
/// is in and its analysis columns are not.
#[test]
fn a_failure_after_the_import_says_the_library_changed() {
    use std::os::unix::fs::PermissionsExt;
    if rustix::process::geteuid().is_root() {
        eprintln!("running as root, a folder's mode does not stop a write: not run");
        return;
    }
    let lib = library(&LibrarySpec::default());
    let usbanlz = lib.share.join("PIONEER/USBANLZ");
    fs::set_permissions(&usbanlz, fs::Permissions::from_mode(0o500)).unwrap();
    let _restore = Mode(usbanlz.clone(), 0o755);
    let local = click_wav(&lib.audio.join("f.wav"), 120.0, 12.0);
    let map = map_to_audio(&lib, "/Volumes/Music");
    let f = failed(add_track(&lib.master, &local, &granted(Some(&map))));
    assert!(f.library_changed);
    assert_eq!(f.schema_version, EDIT_SCHEMA_VERSION);
    assert!(
        f.error.message.contains("analysis folder"),
        "{}",
        f.error.message
    );
    // The row went in with the stored path; no analysis was registered,
    // so the files come before the columns.
    let copy = lib.copy();
    assert_eq!(copy.info().tracks, 13);
    let row = copy
        .tracks_by_local_path(&[PathBuf::from("/Volumes/Music/f.wav")])
        .next()
        .unwrap();
    let rbx_sdk::LocalTrackOutcome::Found(details) = row else {
        panic!("the row is not there: {row:?}");
    };
    let snap = copy.row_snapshot(&details.summary.id).unwrap();
    assert_eq!(snap.analysed, None);
    assert_eq!(snap.analysis_data_path, None);
}

/// The share's folders an add writes under must be plain folders: a link
/// (which the import's artwork would be written through) or a file is
/// refused before anything is written.
#[test]
fn a_link_or_a_file_under_the_share_is_refused() {
    let lib = library(&LibrarySpec::default());
    let local = click_wav(&lib.audio.join("s.wav"), 120.0, 12.0);
    let outside = lib.root.path().join("outside");
    fs::create_dir(&outside).unwrap();
    let pioneer = lib.share.join("PIONEER");
    let cases: [(&str, bool); 4] = [
        ("PIONEER", true),
        ("PIONEER/Artwork", true),
        ("PIONEER/USBANLZ", true),
        ("PIONEER/USBANLZ", false),
    ];
    for (name, link) in cases {
        if fs::symlink_metadata(&pioneer).is_ok() {
            fs::remove_dir_all(&pioneer).unwrap();
        }
        fs::create_dir_all(pioneer.join("USBANLZ")).unwrap();
        let at = lib.share.join(name);
        if at.exists() {
            fs::remove_dir_all(&at).unwrap();
        }
        if link {
            std::os::unix::fs::symlink(&outside, &at).unwrap();
        } else {
            fs::write(&at, b"a file").unwrap();
        }
        let before = lib.state();
        let r = refused(add_track(&lib.master, &local, &granted(None)));
        assert_eq!(
            r.reason,
            AddRefusalReason::TargetUnsafe,
            "{name}: {}",
            r.message
        );
        assert!(r.message.contains("not a plain folder"), "{}", r.message);
        assert_eq!(lib.state(), before, "{name}");
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 0, "{name}");
        if link {
            fs::remove_file(&at).unwrap();
        }
    }
}

/// An MP3 in the fixture's audio folder whose tags hold a PNG cover, so
/// upstream's import files it under `share/PIONEER/Artwork/<b>/<uuid>/`.
fn covered_mp3(lib: &Lib, name: &str) -> PathBuf {
    use rbx_sdk::testing::{audio_fixture, tag_with_lofty, Fixture};
    use rbx_sdk::TagField;
    let local = audio_fixture(&lib.audio, Fixture::Mp3, name).unwrap();
    tag_with_lofty(
        &local,
        &[(TagField::Title, "Covered")],
        Some(&edit_common::decodable_png()),
    )
    .unwrap();
    local
}

/// Links every name upstream can pick for a first-level folder
/// (`000` to `fff`, lower-case hex) in `folder` to `outside`.
fn link_every_bucket(folder: &Path, outside: &Path) {
    fs::create_dir_all(folder).unwrap();
    for n in 0..0x1000 {
        std::os::unix::fs::symlink(outside, folder.join(format!("{n:03x}"))).unwrap();
    }
}

/// Upstream pin, why the share guard looks at `Artwork`'s three-character
/// folders: upstream's own import files a file's embedded cover in
/// `PIONEER/Artwork/<b>/<uuid>/`, `<b>` the first three characters of a
/// UUID it picks in the call, and makes the folders with a
/// `create_dir_all` that follows a link. With every such name a link to a
/// folder outside the share, the cover lands outside.
#[test]
fn upstream_files_a_cover_through_a_linked_artwork_folder() {
    let lib = library(&LibrarySpec::default());
    let local = covered_mp3(&lib, "through.mp3");
    let outside = lib.root.path().join("outside");
    fs::create_dir(&outside).unwrap();
    link_every_bucket(&lib.share.join("PIONEER/Artwork"), &outside);
    let location = rbl_db::LibraryLocation {
        master_db: lib.master.clone(),
        share_root: lib.share.clone(),
        passphrase: FIXTURE_PASSPHRASE.into(),
        is_real_install: false,
    };
    let mut writer =
        rbl_db::write::Writer::open(location, lib.root.path().join("backups")).unwrap();
    writer.disable_automatic_backups();
    let id = writer.import_file(&local).unwrap();
    drop(writer);
    let art = lib.copy().row_snapshot(&id).unwrap().image_path.unwrap();
    let uuid = art
        .strip_prefix("/PIONEER/Artwork/")
        .and_then(|rest| rest.split('/').nth(1))
        .unwrap();
    assert!(
        outside.join(uuid).join("artwork.png").is_file(),
        "the cover went through the link: {art}"
    );
}

/// The share guard in front of the add: a link, a file or an upper-case
/// link among `Artwork`'s three-character entries is refused
/// `target_unsafe` before anything is written, and the link's target stays
/// empty; with every name upstream could pick linked (the pin above, where
/// upstream's own import writes through), the add is refused too. Other
/// names are not looked at: the add goes ahead and files its cover in a
/// plain folder.
#[test]
fn a_linked_artwork_folder_is_refused() {
    let lib = library(&LibrarySpec::default());
    let local = covered_mp3(&lib, "guarded.mp3");
    let artwork = lib.share.join("PIONEER/Artwork");
    let outside = lib.root.path().join("outside");
    fs::create_dir(&outside).unwrap();
    fs::create_dir_all(&artwork).unwrap();
    for case in ["3f2 link", "0a1 file", "ABC link"] {
        let (name, kind) = case.split_once(' ').unwrap();
        let at = artwork.join(name);
        if kind == "link" {
            std::os::unix::fs::symlink(&outside, &at).unwrap();
        } else {
            fs::write(&at, b"a file").unwrap();
        }
        let before = lib.state();
        let r = refused(add_track(&lib.master, &local, &row_only(None)));
        assert_eq!(
            r.reason,
            AddRefusalReason::TargetUnsafe,
            "{case}: {}",
            r.message
        );
        assert_eq!(
            r.message,
            format!(
                "{} is not a plain folder (a link or a file): upstream files artwork in a \
                 folder of that name, and nothing is written through it",
                at.display()
            ),
            "{case}"
        );
        assert_eq!(lib.state(), before, "{case}");
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 0, "{case}");
        fs::remove_file(&at).unwrap();
    }

    // Every name upstream could pick, linked.
    link_every_bucket(&artwork, &outside);
    let before = lib.state();
    let r = refused(add_track(&lib.master, &local, &row_only(None)));
    assert_eq!(r.reason, AddRefusalReason::TargetUnsafe, "{}", r.message);
    assert!(r.message.contains("(and 4095 more)"), "{}", r.message);
    assert_eq!(lib.state(), before);
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
    for n in 0..0x1000 {
        fs::remove_file(artwork.join(format!("{n:03x}"))).unwrap();
    }

    // Names upstream never picks.
    for name in ["misc", "abcd"] {
        std::os::unix::fs::symlink(&outside, artwork.join(name)).unwrap();
    }
    let a = added(add_track(&lib.master, &local, &row_only(None)));
    let art = a.artwork_path.unwrap();
    let bucket = &art.strip_prefix("/PIONEER/Artwork/").unwrap()[..3];
    assert!(
        fs::symlink_metadata(artwork.join(bucket))
            .unwrap()
            .file_type()
            .is_dir(),
        "{art}"
    );
    assert!(lib.share.join(art.trim_start_matches('/')).is_file());
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
}

/// The analysis folders likewise: with every name a new row's UUID could
/// start with linked in `USBANLZ`, an add with analysis is refused
/// `target_unsafe` before anything is written, not failed after the import
/// when it comes to make its analysis folder (`library_changed: true`).
#[test]
fn a_linked_analysis_folder_is_refused_before_the_import() {
    let lib = library(&LibrarySpec::default());
    let local = click_wav(&lib.audio.join("u.wav"), 120.0, 12.0);
    let outside = lib.root.path().join("outside");
    fs::create_dir(&outside).unwrap();
    let usbanlz = lib.share.join("PIONEER/USBANLZ");
    link_every_bucket(&usbanlz, &outside);
    let before = lib.state();
    let r = refused(add_track(&lib.master, &local, &granted(None)));
    assert_eq!(r.reason, AddRefusalReason::TargetUnsafe, "{}", r.message);
    assert!(
        r.message.starts_with(&format!(
            "{} (and 4095 more) is not a plain folder (a link or a file): upstream files \
             analysis files in a folder of that name",
            usbanlz.join("000").display()
        )),
        "{}",
        r.message
    );
    assert_eq!(lib.state(), before);
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
}

/// A path the import already holds as a row (added without a map), added
/// again through a map: refused before the import, not a failure after it.
#[test]
fn a_file_already_in_at_its_local_path_is_refused_when_mapped() {
    let lib = library(&LibrarySpec::default());
    let local = click_wav(&lib.audio.join("twice.wav"), 120.0, 12.0);
    let first = added(add_track(&lib.master, &local, &row_only(None)));
    assert_eq!(first.stored_path, local.to_string_lossy());
    let before = lib.state();
    let map = map_to_audio(&lib, "/Volumes/Music");
    let r = refused(add_track(&lib.master, &local, &row_only(Some(&map))));
    assert_eq!(
        r.reason,
        AddRefusalReason::AlreadyInLibrary,
        "{}",
        r.message
    );
    assert_eq!(r.ids, std::slice::from_ref(&first.id));
    assert_eq!(lib.state(), before);
}

/// A local path that is not UTF-8, or that holds a backslash (read as a
/// folder separator by the library), cannot be stored as given: refused
/// `unreadable` before anything is written.
#[test]
fn a_path_that_cannot_be_stored_as_given_is_refused() {
    use std::os::unix::ffi::OsStrExt;
    let lib = library(&LibrarySpec::default());
    let samples = rbx_sdk::testing::click_track(120.0, 8.0, 44_100);
    let not_utf8 = lib.audio.join(std::ffi::OsStr::from_bytes(b"caf\xe9.wav"));
    let backslash = lib.audio.join("left\\right.wav");
    // macOS's file systems refuse a name that is not UTF-8 (EILSEQ), so no
    // such path can exist there to be refused.
    let mut cases = vec![(&backslash, "backslash")];
    if !cfg!(target_os = "macos") {
        cases.insert(0, (&not_utf8, "not UTF-8"));
    }
    for (path, _) in &cases {
        edit_common::wav(path, &samples);
        assert!(path.is_file());
    }
    let before = lib.state();
    for (path, says) in cases {
        for options in [granted(None), row_only(None)] {
            let r = refused(add_track(&lib.master, path, &options));
            assert_eq!(r.reason, AddRefusalReason::Unreadable, "{}", r.message);
            assert!(r.message.contains(says), "{}", r.message);
        }
    }
    assert_eq!(lib.state(), before);
}

/// A failure before the import changes nothing: a decode failure, and a
/// map that would rename the file.
#[test]
fn a_failure_before_the_import_changes_nothing() {
    let lib = library(&LibrarySpec::default());
    let silent = edit_common::wav(&lib.audio.join("silence.wav"), &vec![0.0; 44_100 * 5]);
    let before = lib.state();
    let f = failed(add_track(&lib.master, &silent, &granted(None)));
    assert!(!f.library_changed, "{f:?}");
    assert_eq!(f.error.kind, ErrorKind::Unsupported, "{f:?}");
    let renaming = format!("/Volumes/x.wav={}", silent.display());
    let f = failed(add_track(&lib.master, &silent, &row_only(Some(&renaming))));
    assert!(!f.library_changed);
    assert_eq!(f.error.kind, ErrorKind::InvalidOptions, "{f:?}");
    assert_eq!(lib.state(), before);
}

/// The embedded artwork of the local file is imported into the share, as
/// upstream's import does.
#[test]
fn artwork_comes_from_the_local_file() {
    use rbx_sdk::testing::{audio_fixture, tag_with_lofty, Fixture};
    use rbx_sdk::TagField;
    let lib = library(&LibrarySpec::default());
    let local = audio_fixture(&lib.audio, Fixture::Mp3, "cover.mp3").unwrap();
    tag_with_lofty(
        &local,
        &[(TagField::Title, "Covered"), (TagField::Artist, "Someone")],
        Some(&edit_common::decodable_png()),
    )
    .unwrap();
    let a = added(add_track(&lib.master, &local, &row_only(None)));
    let art = a.artwork_path.unwrap();
    assert!(art.starts_with("/PIONEER/Artwork/"), "{art}");
    assert!(lib.share.join(art.trim_start_matches('/')).is_file());
    let details = lib.copy().track(&a.id).unwrap();
    assert_eq!(details.summary.title, "Covered");
}
