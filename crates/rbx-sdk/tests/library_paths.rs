//! The path check (`LibraryCopy::check_paths`) on fixture libraries
//! (`testing::fixture_library`) against a music tree the test builds: the
//! library in one temp folder, the tree in another. Needs the feature
//! `rekordbox`.
//!
//! The classification of a stat, the stop rule and the mount point's two
//! answers are unit-tested with a fake stat in `src/library/paths.rs`; here
//! the check meets a real file system. That it opens nothing is
//! `tests/library_paths_no_open.rs`.
#![cfg(feature = "rekordbox")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::too_many_lines,
    clippy::panic
)]

use std::fs;
use std::path::{Path, PathBuf};

use rbx_sdk::library::{
    FileCounts, FileExample, PairReport, PathCheckOptions, PathReport, PathState, SharedLocalPath,
    TrackPath, UnmappedPrefix,
};
use rbx_sdk::path_map::normalize;
use rbx_sdk::testing::{audio_fixture, fixture_library, Fixture, LibrarySpec, FIXTURE_PASSPHRASE};
use rbx_sdk::{
    ErrorKind, LibraryCopy, LibraryError, LibraryOptions, PathMap, TrackQuery,
    LIBRARY_SCHEMA_VERSION, SDK_VERSION, UPSTREAM_TAG,
};
use PathState::{Error, Missing, Present, WrongKind};

/// Where the fixture library keeps its music.
const MUSIC: &str = "/library-prefix/music";

/// A fixture library in one temp folder and a place for local files in
/// another.
struct World {
    master: PathBuf,
    spec: LibrarySpec,
    local: tempfile::TempDir,
    _library: tempfile::TempDir,
}

impl World {
    fn new(spec: LibrarySpec) -> Self {
        let library = tempfile::tempdir().unwrap();
        let master = fixture_library(library.path(), &spec).unwrap();
        Self {
            master,
            spec,
            local: tempfile::tempdir().unwrap(),
            _library: library,
        }
    }

    /// A path under the local temp folder, as text.
    fn at(&self, relative: &str) -> String {
        let path = self.local.path().join(relative);
        path.to_str().unwrap().to_string()
    }

    /// The music tree's root: a folder in the local temp folder, so the two
    /// are on one device.
    fn music(&self) -> String {
        self.at("music")
    }

    fn open(&self, map: &str) -> LibraryCopy {
        let options = LibraryOptions {
            path_map: PathMap::parse(map).unwrap(),
            passphrase: Some(FIXTURE_PASSPHRASE.to_string()),
        };
        LibraryCopy::open(&self.master, &options).unwrap()
    }

    /// Every track's path below [`MUSIC`], in collection order.
    fn below_music(&self) -> Vec<String> {
        self.spec
            .tracks
            .iter()
            .filter_map(|t| {
                normalize(&t.path)
                    .strip_prefix(&format!("{MUSIC}/"))
                    .map(String::from)
            })
            .collect()
    }

    /// Writes a local file for every track below [`MUSIC`], under `root`,
    /// except those named.
    fn put_all_but(&self, root: &str, except: &[&str]) {
        for relative in self.below_music() {
            if !except.contains(&relative.as_str()) {
                put(&format!("{root}/{relative}"));
            }
        }
    }
}

/// Writes an audio fixture at `path` (its folder is made first): the
/// committed bytes of the format the name asks for.
fn put(path: &str) {
    let path = Path::new(path);
    let which = match path.extension().and_then(|e| e.to_str()) {
        Some("flac") => Fixture::Flac,
        Some("aiff") => Fixture::Aiff,
        Some("wav") => Fixture::Wav,
        Some("m4a") => Fixture::M4aAac,
        _ => Fixture::Mp3,
    };
    let folder = path.parent().unwrap();
    fs::create_dir_all(folder).unwrap();
    audio_fixture(folder, which, path.file_name().unwrap().to_str().unwrap()).unwrap();
}

fn options(f: impl FnOnce(&mut PathCheckOptions)) -> PathCheckOptions {
    let mut options = PathCheckOptions::default();
    f(&mut options);
    options
}

/// Enough examples to see every track.
fn every_example() -> PathCheckOptions {
    options(|o| o.examples = 100)
}

/// Runs the check; the report must survive a trip through JSON, and its
/// counts must add up.
fn check(copy: &LibraryCopy, options: &PathCheckOptions) -> PathReport {
    let report = copy.check_paths(options).unwrap();
    let json = serde_json::to_string(&report).unwrap();
    let back: PathReport = serde_json::from_str(&json).unwrap();
    assert_eq!(back, report, "the report round-trips through JSON");
    assert_eq!(report.schema_version, LIBRARY_SCHEMA_VERSION);
    assert_eq!(report.provenance.sdk_version, SDK_VERSION);
    assert_eq!(report.provenance.upstream_tag, UPSTREAM_TAG);
    assert_eq!(
        report.tracks,
        report.without_path + report.mapped + report.unmapped
    );
    assert_eq!(
        report.mapped,
        report.pairs.iter().map(|p| p.tracks).sum::<usize>()
    );
    assert_eq!(
        report.unmapped,
        report
            .unmapped_prefixes
            .iter()
            .map(|p| p.tracks)
            .sum::<usize>()
    );
    assert_eq!(report.files_checked, options.stat_files);
    for pair in &report.pairs {
        if let Some(files) = &pair.files {
            assert!(options.stat_files);
            let counted = files.present + files.missing + files.wrong_kind + files.error;
            assert_eq!(counted, pair.tracks, "{}", pair.from);
            assert!(pair.root.is_some());
        } else {
            assert!(!options.stat_files);
            assert_eq!((pair.root, pair.mount_point), (None, None));
        }
        assert_eq!(pair.root_error.is_some(), pair.root == Some(Error));
    }
    report
}

fn id(index: usize) -> String {
    (10_000 + index).to_string()
}

/// A file example of the track at `index` of the spec: its stored path, the
/// local path given, and the state.
fn example(w: &World, index: usize, local: &str, state: PathState) -> FileExample {
    FileExample {
        id: id(index),
        library_path: w.spec.tracks[index].path.clone(),
        local_path: local.to_string(),
        state,
        error: None,
    }
}

fn counts(pair: &PairReport) -> [usize; 4] {
    let files = pair.files.as_ref().unwrap();
    [files.present, files.missing, files.wrong_kind, files.error]
}

/// A pair's examples as (id, local path, state).
fn examples(pair: &PairReport) -> Vec<(&str, &str, PathState)> {
    let files = pair.files.as_ref().unwrap();
    files
        .examples
        .iter()
        .map(|e| (e.id.as_str(), e.local_path.as_str(), e.state))
        .collect()
}

/// A device id is compared only where the platform has one.
fn not_a_mount_point() -> Option<bool> {
    cfg!(unix).then_some(false)
}

/// The stats a pair costs when its root is a folder: the root, and its
/// parent where the platform has a device id to compare.
fn root_stats() -> usize {
    if cfg!(unix) {
        2
    } else {
        1
    }
}

/// A folder with mode 000 until dropped (so the temp folder can go).
#[cfg(unix)]
struct Locked(PathBuf);

#[cfg(unix)]
impl Locked {
    fn new(folder: &str) -> Self {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(folder, fs::Permissions::from_mode(0o000)).unwrap();
        Self(PathBuf::from(folder))
    }
}

#[cfg(unix)]
impl Drop for Locked {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o755));
    }
}

/// The default library against a tree with a file in every state: most
/// there, one artist folder absent, one file absent in a folder that is
/// there, a folder where a file should be, and a folder that cannot be
/// looked into.
#[cfg(unix)]
#[test]
fn a_tree_with_files_in_every_state() {
    let w = World::new(LibrarySpec::default());
    let music = w.music();
    w.put_all_but(
        &music,
        &[
            "bravo/night-shift.flac",
            "charlie/afterglow.aiff",
            "delta/brass-parade.mp3",
        ],
    );
    // `bravo` is not there at all; `charlie` is, without its file; in
    // `delta` the track's path is a folder.
    fs::create_dir_all(format!("{music}/charlie")).unwrap();
    fs::create_dir_all(format!("{music}/delta/brass-parade.mp3")).unwrap();
    let _locked = Locked::new(&format!("{music}/echo"));
    // Root looks into a mode 000 folder all the same.
    let denied = fs::metadata(format!("{music}/echo/cold-water.wav")).is_err();
    if !denied {
        eprintln!("note: this user can stat inside a mode 000 folder; its files count present");
    }
    let echo = if denied { Error } else { Present };

    let map = format!("{MUSIC}={music}");
    let copy = w.open(&map);
    let report = check(&copy, &every_example());

    // Every track, in collection order.
    let states = [
        (0, "alpha/sunrise-groove.mp3", Present),
        (1, "alpha/deep-current.mp3", Present),
        (2, "bravo/night-shift.flac", Missing),
        (3, "charlie/afterglow.aiff", Missing),
        (4, "delta/brass-parade.mp3", WrongKind),
        (5, "echo/cold-water.wav", echo),
        (6, "echo/dry-land.m4a", echo),
        (7, "foxtrot/fast-lane.mp3", Present),
        (8, "golf/slow-burn.flac", Present),
        (9, "hotel/mid-tempo.mp3", Present),
        (10, "india/peak-hour.aiff", Present),
    ];
    let all: Vec<FileExample> = states
        .iter()
        .map(|&(index, relative, state)| FileExample {
            error: (state == Error).then(|| "Permission denied (os error 13)".to_string()),
            ..example(&w, index, &format!("{music}/{relative}"), state)
        })
        .collect();
    let count = |state| states.iter().filter(|s| s.2 == state).count();
    let expected = PathReport {
        schema_version: LIBRARY_SCHEMA_VERSION,
        source: w.master.display().to_string(),
        path_map: map.clone(),
        complete: false,
        tracks: 12,
        without_path: 0,
        mapped: 11,
        unmapped: 1,
        files_checked: true,
        // The root and its parent; nine artist folders; every file but the
        // one in the folder that is not there.
        stat_calls: 2 + 9 + 10,
        pairs: vec![PairReport {
            from: MUSIC.into(),
            to: music.clone(),
            tracks: 11,
            root: Some(Present),
            root_error: None,
            mount_point: Some(false),
            files: Some(FileCounts {
                present: count(Present),
                missing: 2,
                wrong_kind: 1,
                error: count(Error),
                examples: all.clone(),
            }),
        }],
        unmapped_prefixes: vec![UnmappedPrefix {
            prefix: "C:/Music".into(),
            tracks: 1,
            examples: vec![TrackPath {
                id: id(11),
                library_path: "C:\\Music\\Juliet\\windows-track.wav".into(),
            }],
        }],
        shared_local_paths: 0,
        shared_examples: vec![],
        provenance: copy.info().provenance,
    };
    assert_eq!(report, expected);
    if denied {
        assert_eq!(counts(&report.pairs[0]), [6, 2, 1, 2]);
    }

    // The default: three examples per state, still in collection order.
    let report = check(&copy, &PathCheckOptions::default());
    let mut kept = [0; 4];
    let capped: Vec<FileExample> = all
        .iter()
        .filter(|e| {
            let seen = &mut kept[e.state as usize];
            *seen += 1;
            *seen <= 3
        })
        .cloned()
        .collect();
    assert_eq!(report.pairs[0].files.as_ref().unwrap().examples, capped);
    assert_eq!(capped.len(), if denied { 8 } else { 6 });
    assert_eq!(report.stat_calls, 21);

    // What the check calls a track's paths is what the listing calls them.
    let listed = copy.tracks(&TrackQuery::default()).unwrap().tracks;
    for e in &all {
        let track = listed.iter().find(|t| t.id == e.id).unwrap();
        assert_eq!(
            (&track.library_path, &track.local_path),
            (&e.library_path, &e.local_path)
        );
    }
}

/// The odd rows: no path at all, no folder, a cloud path, and paths stored
/// with a doubled and a trailing slash.
#[test]
fn odd_paths_are_counted_where_they_belong() {
    let w = World::new(LibrarySpec::odd_paths());
    let music = w.music();
    w.put_all_but(&music, &["trailing"]);
    // The path stored with a trailing slash names a folder.
    fs::create_dir_all(format!("{music}/trailing")).unwrap();
    let copy = w.open(&format!("{MUSIC}={music}"));
    let report = check(&copy, &every_example());

    assert_eq!(
        (
            report.tracks,
            report.without_path,
            report.mapped,
            report.unmapped
        ),
        (17, 1, 13, 3)
    );
    // The doubled and the trailing slash map to local paths in normal form.
    let pair = &report.pairs[0];
    let files = pair.files.as_ref().unwrap();
    let doubled = files.examples.iter().find(|e| e.id == id(15)).unwrap();
    assert_eq!(
        *doubled,
        FileExample {
            id: id(15),
            library_path: "/library-prefix/music//double/x.mp3".into(),
            local_path: format!("{music}/double/x.mp3"),
            state: Present,
            error: None,
        }
    );
    let trailing = files.examples.iter().find(|e| e.id == id(16)).unwrap();
    assert_eq!(
        *trailing,
        FileExample {
            id: id(16),
            library_path: "/library-prefix/music/trailing/".into(),
            local_path: format!("{music}/trailing"),
            state: WrongKind,
            error: None,
        }
    );
    assert_eq!(counts(pair), [12, 0, 1, 0]);
    // The track without a path is in no pair and under no prefix.
    assert!(files.examples.iter().all(|e| e.id != id(14)));
    // Ten folders (`trailing` lies in the root itself) and thirteen files.
    assert_eq!(report.stat_calls, root_stats() + 10 + 13);
    assert!(!report.complete);

    // One track each, so by prefix: no folder first.
    let prefixes = &report.unmapped_prefixes;
    assert_eq!(prefixes.len(), 3);
    assert_eq!(
        prefixes[0],
        UnmappedPrefix {
            prefix: String::new(),
            tracks: 1,
            examples: vec![TrackPath {
                id: id(13),
                library_path: "no-slash.mp3".into()
            }],
        }
    );
    assert!(prefixes
        .iter()
        .any(|p| p.prefix == "C:/Music" && p.tracks == 1));
    // The cloud row is under whatever this machine resolves it to: the
    // first two folders of that.
    let cloud = prefixes
        .iter()
        .find(|p| p.examples[0].id == id(12))
        .unwrap();
    let resolved = normalize(&cloud.examples[0].library_path);
    assert!(
        resolved.ends_with("/contents_1/odd/cloud.mp3"),
        "{resolved}"
    );
    assert!(
        resolved.starts_with(&format!("{}/", cloud.prefix)),
        "{resolved} under {}",
        cloud.prefix
    );
    assert_eq!(cloud.prefix.matches('/').count(), 2, "{}", cloud.prefix);
}

/// Every pair's files there and nothing unmapped: complete.
#[test]
fn a_tree_that_holds_every_track_is_complete() {
    let w = World::new(LibrarySpec::default());
    let (music, windows) = (w.music(), w.at("windows"));
    w.put_all_but(&music, &[]);
    put(&format!("{windows}/Juliet/windows-track.wav"));
    let map = format!("{MUSIC}={music};C:\\Music={windows}");
    let copy = w.open(&map);
    let report = check(&copy, &every_example());

    assert!(report.complete);
    assert_eq!(
        (
            report.tracks,
            report.without_path,
            report.mapped,
            report.unmapped
        ),
        (12, 0, 12, 0)
    );
    assert_eq!(report.unmapped_prefixes, Vec::new());
    assert_eq!(report.shared_local_paths, 0);
    // The pairs print as the map stores them: backslashes read as `/`.
    assert_eq!(
        report.path_map,
        format!("{MUSIC}={music};C:/Music={windows}")
    );
    let pairs: Vec<(&str, &str, usize)> = report
        .pairs
        .iter()
        .map(|p| (p.from.as_str(), p.to.as_str(), p.tracks))
        .collect();
    assert_eq!(
        pairs,
        [
            (MUSIC, music.as_str(), 11),
            ("C:/Music", windows.as_str(), 1)
        ]
    );
    for pair in &report.pairs {
        assert_eq!(pair.root, Some(Present));
        assert_eq!(pair.mount_point, not_a_mount_point());
    }
    assert_eq!(counts(&report.pairs[0]), [11, 0, 0, 0]);
    assert_eq!(
        examples(&report.pairs[1]),
        [(
            id(11).as_str(),
            format!("{windows}/Juliet/windows-track.wav").as_str(),
            Present
        )]
    );
    // Per pair: the root and its parent, the folders, the files.
    assert_eq!(
        report.stat_calls,
        (root_stats() + 9 + 11) + (root_stats() + 1 + 1)
    );
}

/// A root that is not a folder settles its tracks with the one stat.
#[test]
fn a_root_that_is_a_file_or_is_not_there() {
    let w = World::new(LibrarySpec::default());
    let (file, nowhere) = (w.at("root-file"), w.at("nowhere"));
    put(&file);
    let copy = w.open(&format!("{MUSIC}/alpha={file};{MUSIC}={nowhere}"));
    let report = check(&copy, &every_example());

    // There, and not a folder: no file can exist under it.
    let plain = &report.pairs[0];
    assert_eq!(plain.root, Some(WrongKind));
    assert_eq!((&plain.root_error, plain.mount_point), (&None, None));
    assert_eq!(counts(plain), [0, 2, 0, 0]);
    assert_eq!(
        examples(plain),
        [
            (
                id(0).as_str(),
                format!("{file}/sunrise-groove.mp3").as_str(),
                Missing
            ),
            (
                id(1).as_str(),
                format!("{file}/deep-current.mp3").as_str(),
                Missing
            ),
        ]
    );
    // Not there.
    let absent = &report.pairs[1];
    assert_eq!(absent.root, Some(Missing));
    assert_eq!((&absent.root_error, absent.mount_point), (&None, None));
    assert_eq!(counts(absent), [0, 9, 0, 0]);
    assert!(absent
        .files
        .as_ref()
        .unwrap()
        .examples
        .iter()
        .all(|e| e.state == Missing && e.error.is_none()));
    // One stat per pair: no parent, no folder, no file.
    assert_eq!(report.stat_calls, 2);
    assert!(!report.complete);
}

/// `/proc/self/mountinfo`'s word on a mount this test can name: a `proc` or
/// `tmpfs` mount (never a network one) whose device is not its parent
/// mount's, with nothing mounted over it.
#[cfg(target_os = "linux")]
fn a_mount_point() -> Option<String> {
    let text = fs::read_to_string("/proc/self/mountinfo").ok()?;
    // id, parent id, device (major:minor), mount point, file system type.
    let mounts: Vec<[&str; 5]> = text
        .lines()
        .filter_map(|line| {
            let (before, after) = line.split_once(" - ")?;
            let fields: Vec<&str> = before.split(' ').collect();
            let kind = after.split(' ').next()?;
            Some([
                *fields.first()?,
                *fields.get(1)?,
                *fields.get(2)?,
                *fields.get(4)?,
                kind,
            ])
        })
        .collect();
    mounts
        .iter()
        .find(|[_, parent, device, point, kind]| {
            ["proc", "tmpfs"].contains(kind)
                && *point != "/"
                && !point.contains('\\')
                && mounts.iter().filter(|other| other[3] == *point).count() == 1
                && mounts
                    .iter()
                    .any(|above| above[0] == *parent && above[2] != *device)
                && fs::metadata(point).is_ok_and(|meta| meta.is_dir())
        })
        .map(|mount| mount[3].to_string())
}

/// `mount_point` on real devices: a folder in the temp tree is none, a
/// mount is one.
#[cfg(target_os = "linux")]
#[test]
fn a_root_on_another_device_is_a_mount_point() {
    let w = World::new(LibrarySpec::default());
    let music = w.music();
    fs::create_dir_all(&music).unwrap();
    let Some(mount) = a_mount_point() else {
        eprintln!("skipped: /proc/self/mountinfo names no proc or tmpfs mount to use");
        return;
    };
    // No track is under the second pair: its root is stat'ed all the same.
    let copy = w.open(&format!(
        "{MUSIC}={music};/library-prefix/elsewhere={mount}"
    ));
    let report = check(&copy, &PathCheckOptions::default());
    let plain = &report.pairs[0];
    assert_eq!(
        (plain.root, plain.mount_point),
        (Some(Present), Some(false))
    );
    let mounted = &report.pairs[1];
    assert_eq!(mounted.to, mount);
    assert_eq!(mounted.tracks, 0);
    assert_eq!(
        (mounted.root, mounted.mount_point),
        (Some(Present), Some(true)),
        "{mount}"
    );
    assert_eq!(counts(mounted), [0, 0, 0, 0]);
    // The first pair: its root, the parent, nine folders that are not
    // there. The second: its root and the parent.
    assert_eq!(report.stat_calls, (2 + 9) + 2);
}

/// The stat count of a layout written out: two per pair whose root is a
/// folder, one per distinct folder, one per file in a folder that is there.
#[test]
fn stat_calls_are_exact_for_a_known_layout() {
    let mut spec = LibrarySpec::default();
    for (track, path) in spec.tracks.iter_mut().zip([
        "/library-prefix/music/top.mp3",
        "/library-prefix/music/a/1.mp3",
        "/library-prefix/music/a/2.mp3",
        "/library-prefix/music/a/deep/3.mp3",
        "/library-prefix/music/gone/4.mp3",
        "/library-prefix/music/gone/5.mp3",
        "/library-prefix/other/b/6.mp3",
        // A second row for one file.
        "/library-prefix/music/a//1.mp3",
        // The rest are under no pair: never stat'ed.
        "/library-prefix/rest/8.mp3",
        "/library-prefix/rest/9.mp3",
        "/library-prefix/rest/10.mp3",
        "/library-prefix/rest/11.mp3",
    ]) {
        track.path = path.into();
    }
    let w = World::new(spec);
    let (music, other) = (w.music(), w.at("other"));
    for file in ["top.mp3", "a/1.mp3", "a/2.mp3", "a/deep/3.mp3"] {
        put(&format!("{music}/{file}"));
    }
    put(&format!("{other}/b/6.mp3"));
    // The unmapped tracks' files are there too, where no pair leads.
    put(&w.at("rest/8.mp3"));
    let copy = w.open(&format!("{MUSIC}={music};/library-prefix/other={other}"));
    let report = check(&copy, &every_example());

    assert_eq!((report.mapped, report.unmapped), (8, 4));
    assert_eq!(counts(&report.pairs[0]), [5, 2, 0, 0]);
    assert_eq!(counts(&report.pairs[1]), [1, 0, 0, 0]);
    // The first pair: the root and its parent; the folders `a`, `a/deep`
    // and `gone` (`top.mp3` lies in the root, already stat'ed); the files
    // `top.mp3`, `a/1.mp3` (once for its two rows), `a/2.mp3` and
    // `a/deep/3.mp3` (none under `gone`, which is not there).
    let first = root_stats() + 3 + 4;
    // The second: the root and its parent, `b`, `b/6.mp3`.
    let second = root_stats() + 1 + 1;
    assert_eq!(report.stat_calls, first + second);
    // The two rows for one file share a local path.
    assert_eq!(report.shared_local_paths, 1);
    assert_eq!(
        report.shared_examples,
        [SharedLocalPath {
            local_path: format!("{music}/a/1.mp3"),
            ids: vec![id(1), id(7)],
        }]
    );
    // Asking again costs the same: nothing is remembered between calls.
    assert_eq!(check(&copy, &every_example()), report);
}

/// Two pairs with one prefix (`.../music/` and `.../music`): the later
/// wins, and the earlier is listed with no tracks, its root stat'ed.
#[test]
fn a_shadowed_pair_is_listed_with_no_tracks() {
    let w = World::new(LibrarySpec::default());
    let (first, second) = (w.at("first"), w.at("second"));
    fs::create_dir_all(&first).unwrap();
    w.put_all_but(&second, &[]);
    let map = format!("{MUSIC}/={first};{MUSIC}={second}");
    let copy = w.open(&map);
    let report = check(&copy, &PathCheckOptions::default());

    assert_eq!(report.path_map, map);
    let earlier = &report.pairs[0];
    assert_eq!(
        (earlier.from.as_str(), earlier.to.as_str()),
        ("/library-prefix/music/", first.as_str())
    );
    assert_eq!(earlier.tracks, 0);
    assert_eq!(earlier.root, Some(Present));
    assert_eq!(earlier.mount_point, not_a_mount_point());
    assert_eq!(
        earlier.files,
        Some(FileCounts {
            present: 0,
            missing: 0,
            wrong_kind: 0,
            error: 0,
            examples: vec![],
        })
    );
    let later = &report.pairs[1];
    assert_eq!(later.tracks, 11);
    assert_eq!(counts(later), [11, 0, 0, 0]);
    assert!(examples(later)
        .iter()
        .all(|(_, local, _)| local.starts_with(&format!("{second}/"))));
    assert_eq!(report.stat_calls, root_stats() + (root_stats() + 9 + 11));
    // The Windows track is unmapped.
    assert!(!report.complete);
}

/// With no map every track is unmapped and nothing is stat'ed; with
/// `stat_files` off nothing is stat'ed either, and the report says only
/// what the map covers.
#[test]
fn no_map_and_no_stat() {
    let w = World::new(LibrarySpec::odd_paths());
    let music = w.music();
    w.put_all_but(&music, &[]);

    let copy = w.open("");
    let report = check(&copy, &PathCheckOptions::default());
    assert_eq!(report.path_map, "");
    assert_eq!(report.pairs, Vec::new());
    assert_eq!(
        (
            report.tracks,
            report.without_path,
            report.mapped,
            report.unmapped
        ),
        (17, 1, 0, 16)
    );
    assert_eq!(report.stat_calls, 0);
    assert!(!report.complete);
    // The prefixes are what a map has to cover.
    assert_eq!(report.unmapped_prefixes[0].prefix, MUSIC);
    assert_eq!(report.unmapped_prefixes[0].tracks, 13);

    // A map that leaves tracks out, files not checked.
    let unchecked = options(|o| o.stat_files = false);
    let copy = w.open(&format!("{MUSIC}={music}"));
    let report = check(&copy, &unchecked);
    assert!(!report.files_checked);
    assert_eq!(report.stat_calls, 0);
    assert_eq!(
        report.pairs,
        [PairReport {
            from: MUSIC.into(),
            to: music.clone(),
            tracks: 13,
            root: None,
            root_error: None,
            mount_point: None,
            files: None,
        }]
    );
    assert_eq!((report.mapped, report.unmapped), (13, 3));
    assert!(!report.complete, "three tracks are unmapped");

    // A map that covers every track with a path: complete, with no stat,
    // although none of these local files is there.
    let w = World::new(LibrarySpec::default());
    let copy = w.open(&format!(
        "{MUSIC}=/nowhere/music;C:\\Music=/nowhere/windows"
    ));
    let report = check(&copy, &unchecked);
    assert_eq!((report.mapped, report.unmapped), (12, 0));
    assert_eq!(report.stat_calls, 0);
    assert!(report.complete);
    // The same map with the files checked is not.
    let report = check(&copy, &PathCheckOptions::default());
    assert!(!report.complete);
    assert_eq!(report.stat_calls, 2);
    assert_eq!(report.pairs[0].root, Some(Missing));
}

/// How deep unmapped paths are grouped, and how many examples are kept.
#[test]
fn prefix_depth_and_examples() {
    let w = World::new(LibrarySpec::default());
    let copy = w.open("");
    let prefixes = |depth: usize| -> Vec<(String, usize)> {
        check(&copy, &options(|o| o.prefix_depth = depth))
            .unmapped_prefixes
            .into_iter()
            .map(|p| (p.prefix, p.tracks))
            .collect()
    };
    let named = |list: &[(&str, usize)]| -> Vec<(String, usize)> {
        list.iter().map(|&(p, n)| (p.to_string(), n)).collect()
    };
    assert_eq!(prefixes(1), named(&[("/library-prefix", 11), ("C:", 1)]));
    assert_eq!(prefixes(2), named(&[(MUSIC, 11), ("C:/Music", 1)]));
    // Most tracks first, then by prefix.
    assert_eq!(
        prefixes(3),
        named(&[
            ("/library-prefix/music/alpha", 2),
            ("/library-prefix/music/echo", 2),
            ("/library-prefix/music/bravo", 1),
            ("/library-prefix/music/charlie", 1),
            ("/library-prefix/music/delta", 1),
            ("/library-prefix/music/foxtrot", 1),
            ("/library-prefix/music/golf", 1),
            ("/library-prefix/music/hotel", 1),
            ("/library-prefix/music/india", 1),
            ("C:/Music/Juliet", 1),
        ])
    );
    // Deeper than the paths go: each track's own folder.
    assert_eq!(prefixes(9), prefixes(3));
    assert_eq!(PathCheckOptions::default().prefix_depth, 2);

    // A depth of 0 is refused before anything is looked at.
    let error = copy
        .check_paths(&options(|o| o.prefix_depth = 0))
        .unwrap_err();
    assert!(matches!(error, LibraryError::InvalidOptions(_)), "{error}");
    assert_eq!(error.info().kind, ErrorKind::InvalidOptions);
    assert!(error.is_usage());

    // Examples: none, one, and the default three, in collection order.
    let ids = |examples: usize| -> Vec<String> {
        let report = check(&copy, &options(|o| o.examples = examples));
        assert_eq!(report.unmapped_prefixes[0].tracks, 11);
        report.unmapped_prefixes[0]
            .examples
            .iter()
            .map(|e| e.id.clone())
            .collect()
    };
    assert_eq!(ids(0), Vec::<String>::new());
    assert_eq!(ids(1), [id(0)]);
    assert_eq!(ids(3), [id(0), id(1), id(2)]);

    // The same for a pair's files and for shared local paths.
    let music = w.music();
    put(&format!("{music}/alpha/sunrise-groove.mp3"));
    let copy = w.open(&format!("{MUSIC}={music}"));
    let report = check(&copy, &options(|o| o.examples = 0));
    assert_eq!(counts(&report.pairs[0]), [1, 10, 0, 0]);
    assert_eq!(examples(&report.pairs[0]).len(), 0);
    assert_eq!(report.unmapped_prefixes[0].examples, Vec::new());
    let report = check(&copy, &options(|o| o.examples = 1));
    let local = format!("{music}/alpha/sunrise-groove.mp3");
    let absent = format!("{music}/alpha/deep-current.mp3");
    assert_eq!(
        examples(&report.pairs[0]),
        [
            (id(0).as_str(), local.as_str(), Present),
            (id(1).as_str(), absent.as_str(), Missing),
        ]
    );
}

/// Two library folders mapped onto one local folder: the tracks that land
/// on one local path are counted and named.
#[test]
fn a_many_to_one_map_shares_local_paths() {
    let mut spec = LibrarySpec::default();
    spec.tracks[0].path = format!("{MUSIC}/alpha/same.mp3");
    spec.tracks[2].path = format!("{MUSIC}/bravo/same.mp3");
    spec.tracks[4].path = format!("{MUSIC}/bravo/also.mp3");
    spec.tracks[6].path = format!("{MUSIC}/alpha/also.mp3");
    let w = World::new(spec);
    let merged = w.at("merged");
    put(&format!("{merged}/same.mp3"));
    let map = format!("{MUSIC}/alpha={merged};{MUSIC}/bravo={merged}");
    let copy = w.open(&map);
    let report = check(&copy, &every_example());

    assert_eq!(report.shared_local_paths, 2);
    // By local path; the ids in collection order.
    assert_eq!(
        report.shared_examples,
        [
            SharedLocalPath {
                local_path: format!("{merged}/also.mp3"),
                ids: vec![id(4), id(6)],
            },
            SharedLocalPath {
                local_path: format!("{merged}/same.mp3"),
                ids: vec![id(0), id(2)],
            },
        ]
    );
    // `alpha`: same.mp3, deep-current.mp3, also.mp3. `bravo`: same.mp3,
    // also.mp3.
    assert_eq!(report.pairs[0].tracks, 3);
    assert_eq!(counts(&report.pairs[0]), [1, 2, 0, 0]);
    assert_eq!(report.pairs[1].tracks, 2);
    assert_eq!(counts(&report.pairs[1]), [1, 1, 0, 0]);
    // Each pair on its own: its root, the parent and its files (the root is
    // their folder).
    assert_eq!(report.stat_calls, (root_stats() + 3) + (root_stats() + 2));
    assert_eq!((report.mapped, report.unmapped), (5, 7));

    // One example is one shared path.
    let report = check(&copy, &options(|o| o.examples = 1));
    assert_eq!(report.shared_local_paths, 2);
    assert_eq!(report.shared_examples.len(), 1);
    assert_eq!(
        report.shared_examples[0].local_path,
        format!("{merged}/also.mp3")
    );
}

/// The stat follows links: a link to a file is the file, a link to
/// nothing is not there, and a root may be a link to a folder.
#[cfg(unix)]
#[test]
fn links_are_what_they_point_at() {
    use std::os::unix::fs::symlink;
    let w = World::new(LibrarySpec::default());
    let (real, music) = (w.at("real"), w.music());
    put(&format!("{real}/alpha/sunrise-groove.mp3"));
    fs::create_dir_all(format!("{real}/bravo")).unwrap();
    symlink(&real, &music).unwrap();
    symlink(
        "sunrise-groove.mp3",
        format!("{real}/alpha/deep-current.mp3"),
    )
    .unwrap();
    symlink("nowhere.flac", format!("{real}/bravo/night-shift.flac")).unwrap();
    symlink("alpha", format!("{real}/charlie")).unwrap();
    symlink("../alpha", format!("{real}/charlie/afterglow.aiff")).unwrap();
    let copy = w.open(&format!("{MUSIC}={music}"));
    let report = check(&copy, &every_example());

    let pair = &report.pairs[0];
    assert_eq!((pair.root, pair.mount_point), (Some(Present), Some(false)));
    let got = examples(pair);
    let state = |index: usize| got.iter().find(|e| e.0 == id(index)).unwrap().2;
    assert_eq!(state(0), Present);
    assert_eq!(state(1), Present, "a link to a file");
    assert_eq!(state(2), Missing, "a link to nothing");
    assert_eq!(
        state(3),
        WrongKind,
        "a link to a folder, in a linked folder"
    );
    assert_eq!(counts(pair), [2, 8, 1, 0]);
    // The local paths are the map's, not the links' targets.
    assert!(got.iter().all(|e| e.1.starts_with(&format!("{music}/"))));
}

/// 3,000 tracks in 300 folders, every file there: one stat per folder and
/// one per file, after the root's two. The time is printed, not asserted:
/// it is a local disk's, a floor for what a network mount costs.
#[test]
fn three_thousand_tracks_cost_one_stat_each_and_one_per_folder() {
    const TRACKS: usize = 3_000;
    const FOLDERS: usize = 300;
    let base = LibrarySpec::default().tracks;
    let tracks = (0..TRACKS)
        .map(|n| {
            let mut track = base[n % base.len()].clone();
            track.id = id(n);
            track.title = format!("Scale {n}");
            track.path = format!("{MUSIC}/folder-{:03}/track-{n:04}.mp3", n % FOLDERS);
            track.cues.clear();
            track
        })
        .collect();
    let w = World::new(LibrarySpec { tracks });
    let music = w.music();
    for folder in 0..FOLDERS {
        fs::create_dir_all(format!("{music}/folder-{folder:03}")).unwrap();
    }
    // Empty files: the check only stats them.
    for relative in w.below_music() {
        fs::File::create(format!("{music}/{relative}")).unwrap();
    }
    let copy = w.open(&format!("{MUSIC}={music}"));

    let started = std::time::Instant::now();
    let timed = copy.check_paths(&PathCheckOptions::default()).unwrap();
    let elapsed = started.elapsed();
    let report = check(&copy, &PathCheckOptions::default());
    assert_eq!(report, timed);

    assert_eq!(
        (report.tracks, report.mapped, report.unmapped),
        (TRACKS, TRACKS, 0)
    );
    assert_eq!(counts(&report.pairs[0]), [TRACKS, 0, 0, 0]);
    assert_eq!(report.stat_calls, root_stats() + FOLDERS + TRACKS);
    assert!(report.complete);
    assert_eq!(report.pairs[0].files.as_ref().unwrap().examples.len(), 3);
    eprintln!(
        "path check, local disk: {TRACKS} tracks in {FOLDERS} folders, {} stat calls, {elapsed:.1?}",
        report.stat_calls
    );

    // The same collection with nothing there: the root's one stat.
    let copy = w.open(&format!("{MUSIC}={music}-absent"));
    let report = check(&copy, &PathCheckOptions::default());
    assert_eq!(counts(&report.pairs[0]), [0, TRACKS, 0, 0]);
    assert_eq!(report.stat_calls, 1);
}
