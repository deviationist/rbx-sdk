//! End to end: the test-copy scripts (`scripts/testcopy/`), driving this
//! tool, on fixture libraries, inside their Landlock sandbox.
//!
//! A fixture library is the live stand-in (with rekordbox's other library
//! files and a share folder) and another the frozen copy's stand-in (with an
//! empty `-wal` and a `-shm`, as the golden tests' frozen copy has). The live
//! stand-in, its share folder and a music folder stand-in are the protected
//! list; the frozen stand-in is the base's source, which may not be inside a
//! protected folder. `RB_MASTER_DB`, `RB_CONFIG`, `RB_PATH_MAP` and
//! `RB_SHARE` point at the live stand-in in the scripts' environment.
//!
//! The run: take-base, new-work, add, pack, a simulated return (the outbox's
//! library copied to `returned/`), compare-returned (no difference),
//! discard-work. Before and after, every entry of the test's temp folder but
//! the test-copy root (the three stand-ins, the root's parent, the
//! passphrase file, the `--audio` file) is stat'ed (size, mtime, `ctime_ns`,
//! inode, link count, mode) and read, and an inotify watch on all of it must
//! see no write; no output names the live stand-in or the music folder, so
//! the `RB_*` values were ignored.
//!
//! Linux only. Needs `setpriv` with Landlock: without it the scripts exit 30
//! and this test fails; it does not skip.
#![cfg(target_os = "linux")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::too_many_lines
)]

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use rbx_sdk::testing::{
    click_track, fixture_library, write_wav_16, LibrarySpec, FIXTURE_PASSPHRASE,
};
use rustix::fs::inotify::{self, CreateFlags, WatchFlags};
use serde_json::Value;

const TOOL: &str = env!("CARGO_BIN_EXE_rbx-addtrack");
const PREFIX: &str = "/Volumes/RBX Test/rbx-addtrack";

fn scripts() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../scripts/testcopy")
        .canonicalize()
        .unwrap()
}

/// Every entry under `dir` (and `dir` itself): its stat and, for a file,
/// its bytes.
type Snapshot = BTreeMap<PathBuf, (u64, i128, i128, u64, u64, u32, Vec<u8>)>;

fn snapshot(dir: &Path) -> Snapshot {
    snapshot_except(dir, None)
}

/// [`snapshot`], leaving out `skip` and everything under it.
fn snapshot_except(dir: &Path, skip: Option<&Path>) -> Snapshot {
    let mut out = Snapshot::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(at) = stack.pop() {
        if Some(at.as_path()) == skip {
            continue;
        }
        let m = fs::symlink_metadata(&at).unwrap();
        let bytes = if m.is_file() {
            fs::read(&at).unwrap()
        } else {
            Vec::new()
        };
        out.insert(
            at.clone(),
            (
                m.len(),
                i128::from(m.mtime()) * 1_000_000_000 + i128::from(m.mtime_nsec()),
                i128::from(m.ctime()) * 1_000_000_000 + i128::from(m.ctime_nsec()),
                m.ino(),
                m.nlink(),
                m.mode(),
                bytes,
            ),
        );
        if m.is_dir() {
            for entry in fs::read_dir(&at).unwrap() {
                stack.push(entry.unwrap().path());
            }
        }
    }
    out
}

/// An inotify watch on every folder under the given ones, for every kind of
/// write.
struct Watch {
    fd: rustix::fd::OwnedFd,
    folders: Vec<PathBuf>,
}

impl Watch {
    /// Every folder under `dir` but `skip` and what is under it.
    fn new(dir: &Path, skip: &Path) -> Self {
        let fd = inotify::init(CreateFlags::NONBLOCK | CreateFlags::CLOEXEC).unwrap();
        let writes = WatchFlags::MODIFY
            | WatchFlags::ATTRIB
            | WatchFlags::CLOSE_WRITE
            | WatchFlags::MOVED_FROM
            | WatchFlags::MOVED_TO
            | WatchFlags::CREATE
            | WatchFlags::DELETE
            | WatchFlags::DELETE_SELF
            | WatchFlags::MOVE_SELF;
        let mut folders = Vec::new();
        for (path, _) in snapshot_except(dir, Some(skip)) {
            if path.is_dir() {
                inotify::add_watch(&fd, &path, writes).unwrap();
                folders.push(path);
            }
        }
        Self { fd, folders }
    }

    /// The events seen so far, as text.
    fn events(&self) -> Vec<String> {
        let mut buf = [std::mem::MaybeUninit::<u8>::uninit(); 8192];
        let mut reader = inotify::Reader::new(&self.fd, &mut buf);
        let mut out = Vec::new();
        loop {
            match reader.next() {
                Ok(event) => out.push(format!(
                    "{:?} {:?} (watch {})",
                    event.events(),
                    event.file_name(),
                    event.wd()
                )),
                Err(rustix::io::Errno::AGAIN) => break,
                Err(e) => panic!("inotify read failed: {e}"),
            }
        }
        out
    }
}

struct World {
    tmp: tempfile::TempDir,
    live: PathBuf,
    frozen: PathBuf,
    music: PathBuf,
    root: PathBuf,
    pass: PathBuf,
}

impl Drop for World {
    /// Bases are read-only; make them writable so the temp folder goes.
    fn drop(&mut self) {
        for (path, _) in snapshot(self.tmp.path()) {
            if let Ok(m) = fs::symlink_metadata(&path) {
                if !m.file_type().is_symlink() {
                    let _ =
                        fs::set_permissions(&path, fs::Permissions::from_mode(m.mode() | 0o700));
                }
            }
        }
    }
}

fn world() -> World {
    world_with(&LibrarySpec::default())
}

/// The frozen stand-in holds `frozen_spec`.
fn world_with(frozen_spec: &LibrarySpec) -> World {
    let tmp = tempfile::tempdir().unwrap();
    let t = tmp.path().canonicalize().unwrap();
    // The live stand-in: a library in use, with its share folder.
    let live = t.join("live");
    fs::create_dir(&live).unwrap();
    fixture_library(&live, &LibrarySpec::default()).unwrap();
    fs::create_dir_all(live.join("share/PIONEER/USBANLZ")).unwrap();
    fs::write(
        live.join("masterPlaylists6.xml"),
        "<?xml version=\"1.0\"?>\n",
    )
    .unwrap();
    fs::write(live.join("networkAnalyze6.db"), b"not a database").unwrap();
    fs::write(live.join("config.toml"), "library = \"here\"\n").unwrap();
    // The frozen copy's stand-in, with the leftovers the real one has.
    let frozen = t.join("frozen");
    fs::create_dir(&frozen).unwrap();
    fixture_library(&frozen, frozen_spec).unwrap();
    // A copy of the file alone: the fixture's share folder is not part of it.
    if frozen.join("share").exists() {
        fs::remove_dir_all(frozen.join("share")).unwrap();
    }
    fs::write(frozen.join("master.db-wal"), b"").unwrap();
    fs::write(frozen.join("master.db-shm"), vec![0_u8; 32_768]).unwrap();
    // The music folder stand-in.
    let music = t.join("music");
    fs::create_dir_all(music.join("Artist")).unwrap();
    fs::write(music.join("Artist/track.mp3"), b"ID3 not real audio").unwrap();
    // The test-copy root, made once, as the operator makes it.
    let root = t.join("state/testcopy");
    fs::create_dir_all(&root).unwrap();
    let pass = t.join("passphrase");
    fs::write(&pass, format!("{FIXTURE_PASSPHRASE}\n")).unwrap();
    World {
        tmp,
        live,
        frozen,
        music,
        root,
        pass,
    }
}

impl World {
    /// Runs one script with the test's environment: the test-copy variables,
    /// and the `RB_*` variables pointing at the live stand-in.
    fn script(&self, name: &str, args: &[&str]) -> Output {
        let protected = format!(
            "{}:{}:{}",
            self.live.display(),
            self.live.join("share").display(),
            self.music.display()
        );
        Command::new("bash")
            .arg(scripts().join(name))
            .args(args)
            .env("RBX_TESTCOPY_DIR", &self.root)
            .env("RBX_TESTCOPY_PROTECTED", protected)
            .env("RBX_TESTCOPY_PARTIAL_SUFFIXES", ".part:.partial")
            .env("RB_MASTER_DB", self.live.join("master.db"))
            .env("RB_CONFIG", self.live.join("config.toml"))
            .env(
                "RB_PATH_MAP",
                format!("/Volumes/Music={}", self.music.display()),
            )
            .env("RB_SHARE", self.live.join("share"))
            .output()
            .unwrap()
    }

    fn pass(&self) -> &str {
        self.pass.to_str().unwrap()
    }

    /// take-base, new-work and add (with any `--audio` files); the working
    /// copy.
    fn take_and_add(&self, outputs: &mut Vec<String>, audio: &[&Path]) -> PathBuf {
        let frozen_db = self.frozen.join("master.db");
        let out = self.script(
            "take-base.sh",
            &[
                "--db",
                frozen_db.to_str().unwrap(),
                "--name",
                "e2e",
                "--tool",
                TOOL,
                "--settle-secs",
                "0",
                "--passphrase-file",
                self.pass(),
            ],
        );
        ok(&out);
        outputs.push(text(&out));
        let out = self.script("new-work.sh", &["--base", "e2e", "--label", "accept"]);
        let work = ok(&out);
        outputs.push(text(&out));
        let mut args = vec![
            "--work",
            work.to_str().unwrap(),
            "--tool",
            TOOL,
            "--library-prefix",
            PREFIX,
            "--passphrase-file",
            self.pass(),
        ];
        for a in audio {
            args.extend(["--audio", a.to_str().unwrap()]);
        }
        let out = self.script("add.sh", &args);
        outputs.push(text(&out));
        assert!(out.status.success(), "{}", text(&out));
        work
    }
}

fn text(out: &Output) -> String {
    format!(
        "exit {:?}\n--- stdout\n{}\n--- stderr\n{}",
        out.status.code(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

fn ok(out: &Output) -> PathBuf {
    assert!(out.status.success(), "{}", text(out));
    PathBuf::from(
        String::from_utf8_lossy(&out.stdout)
            .trim()
            .lines()
            .last()
            .unwrap_or(""),
    )
}

fn json(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

/// Every file under `dir`, as text.
fn texts(dir: &Path) -> Vec<(PathBuf, String)> {
    snapshot(dir)
        .into_iter()
        .filter(|(p, _)| p.is_file())
        .map(|(p, s)| (p, String::from_utf8_lossy(&s.6).into_owned()))
        .collect()
}

#[test]
fn the_scripts_add_pack_and_compare_without_writing_anything_outside_the_root() {
    let w = world();
    let t = w.tmp.path().canonicalize().unwrap();

    // An --audio file: a real WAV the operator could give, outside the root.
    let extra = t.join("extra/real track.wav");
    fs::create_dir_all(extra.parent().unwrap()).unwrap();
    write_wav_16(&extra, 44_100, 1, &click_track(100.0, 20.0, 44_100)).unwrap();

    // Everything in the test's temp folder but the test-copy root: the three
    // stand-ins, the root's parent, the passphrase, the --audio file.
    let before = snapshot_except(&t, Some(&w.root));
    let watch = Watch::new(&t, &w.root);
    let mut outputs = Vec::new();

    // The live library is never a source: protected, and in use.
    let live_db = w.live.join("master.db");
    let refused = w.script(
        "take-base.sh",
        &[
            "--db",
            live_db.to_str().unwrap(),
            "--name",
            "live",
            "--tool",
            TOOL,
            "--settle-secs",
            "0",
        ],
    );
    assert_eq!(refused.status.code(), Some(1), "{}", text(&refused));
    assert!(
        String::from_utf8_lossy(&refused.stderr).contains("is inside the protected"),
        "{}",
        text(&refused)
    );
    assert!(!w.root.join("bases/live").exists());

    // take-base from the frozen stand-in, new-work, add.
    let work = w.take_and_add(&mut outputs, &[&extra]);
    let base = w.root.join("bases/e2e");
    let frozen_db = w.frozen.join("master.db");
    assert!(
        outputs[0].contains("was denied (self-test passed)"),
        "{}",
        outputs[0]
    );
    let mut names: Vec<String> = fs::read_dir(&base)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(
        names,
        ["SHA256SUMS", "base.json", "master.db"],
        "the leftovers are never copied"
    );
    for (path, s) in snapshot(&base) {
        assert_eq!(s.5 & 0o222, 0, "{} is writable", path.display());
        if path.is_file() {
            assert_eq!(s.4, 1, "{} has one link", path.display());
        }
    }
    let base_json = json(&base.join("base.json"));
    assert_eq!(base_json["tracks"], 12);
    assert_eq!(base_json["source"], frozen_db.to_str().unwrap());
    assert_eq!(
        fs::read(base.join("master.db")).unwrap(),
        fs::read(&frozen_db).unwrap()
    );
    let leftovers = base_json["source_leftovers_not_copied"]
        .as_object()
        .unwrap();
    assert!(leftovers.contains_key("-wal") && leftovers.contains_key("-shm"));
    assert!(work.starts_with(w.root.join("work")));
    assert!(work.join("library/share/PIONEER/USBANLZ").is_dir());
    let report = json(&work.join("reports/accept-report.json"));
    assert_eq!(report["ok"], true, "{report:#}");
    let tracks = report["tracks"].as_array().unwrap();
    assert_eq!(tracks.len(), 9, "{report:#}");
    assert_eq!(report["refusals"].as_array().unwrap().len(), 2);
    let key = &report["key_track"];
    assert_eq!(key["new_row"], true, "the fixture lacks most keys");
    assert_eq!(report["djmd_key_rows_made"][0], key["expect_name"]);
    for t in tracks {
        assert!(
            t["stored_path"].as_str().unwrap().starts_with(PREFIX),
            "{t:#}"
        );
    }
    let marker = fs::read_to_string(work.join(".rbx-work")).unwrap();
    assert!(
        marker.contains("state=ready") && marker.contains("adds=9"),
        "{marker}"
    );

    // pack.
    let out = w.script("pack.sh", &["--work", work.to_str().unwrap()]);
    let outbox = ok(&out);
    outputs.push(text(&out));
    assert_eq!(outbox, work.join("outbox"));
    assert_eq!(
        fs::read(outbox.join("library/master.db")).unwrap(),
        fs::read(work.join("library/master.db")).unwrap()
    );
    let checklist = fs::read_to_string(outbox.join("CHECKLIST.txt")).unwrap();
    assert!(
        checklist.contains("Use a separate user account"),
        "{checklist}"
    );
    assert!(
        checklist.contains("12 + 9 added = 21 tracks"),
        "{checklist}"
    );
    for t in tracks {
        let stored = t["stored_path"].as_str().unwrap();
        assert!(checklist.contains(stored), "{stored} in the checklist");
        assert!(
            outbox
                .join("audio")
                .join(stored.trim_start_matches('/'))
                .is_file(),
            "{stored}"
        );
    }
    let sums = Command::new("sha256sum")
        .args(["--quiet", "-c", "SHA256SUMS"])
        .current_dir(&outbox)
        .output()
        .unwrap();
    assert!(sums.status.success(), "{}", text(&sums));

    // The operator's copy back, simulated: the outbox's library, unchanged.
    let returned = work.join("returned");
    fs::copy(outbox.join("library/master.db"), returned.join("master.db")).unwrap();
    let status = Command::new("cp")
        .args(["-R", "--"])
        .arg(outbox.join("library/share"))
        .arg(returned.join("share"))
        .status()
        .unwrap();
    assert!(status.success());

    // compare-returned: no difference.
    let out = w.script(
        "compare-returned.sh",
        &[
            "--work",
            work.to_str().unwrap(),
            "--tool",
            TOOL,
            "--passphrase-file",
            w.pass(),
        ],
    );
    outputs.push(text(&out));
    assert!(out.status.success(), "{}", text(&out));
    let shown = String::from_utf8_lossy(&out.stdout);
    assert!(shown.contains("identical: yes"), "{shown}");
    // Shown with --nocapture: what the operator reads.
    eprintln!(
        "{}\n{checklist}\n{shown}",
        fs::read_to_string(work.join("reports/accept-summary.txt")).unwrap()
    );

    // Nothing names the live stand-in or the music folder: the RB_* values
    // never reached the tool.
    let mut written = texts(&work);
    written.extend(texts(&base));
    written.extend(
        outputs
            .iter()
            .map(|o| (PathBuf::from("<output>"), o.clone())),
    );
    for (path, body) in &written {
        for banned in [&w.live, &w.music] {
            let banned = banned.to_str().unwrap();
            assert!(!body.contains(banned), "{} names {banned}", path.display());
        }
    }

    // discard-work.
    let out = w.script("discard-work.sh", &["--work", work.to_str().unwrap()]);
    assert!(out.status.success(), "{}", text(&out));
    assert!(!work.exists());

    // Nothing outside the root was written.
    assert_eq!(
        watch.events(),
        Vec::<String>::new(),
        "watched {:?}",
        watch.folders
    );
    let after = snapshot_except(&t, Some(&w.root));
    assert_eq!(
        before.keys().collect::<Vec<_>>(),
        after.keys().collect::<Vec<_>>()
    );
    for (path, s) in &before {
        assert_eq!(Some(s), after.get(path), "{} changed", path.display());
    }
    // Every run's temp folder is gone.
    let left: Vec<_> = fs::read_dir(w.root.join("tmp")).unwrap().collect();
    assert!(left.is_empty(), "{left:?}");
}

/// A library with one track per name in `keys`, in that order.
fn keyed_spec(keys: &[String]) -> LibrarySpec {
    let mut spec = LibrarySpec::default();
    let model = spec.tracks[0].clone();
    spec.tracks = keys
        .iter()
        .enumerate()
        .map(|(i, key)| {
            let mut t = model.clone();
            t.id = format!("{}", 7_000_001 + i);
            t.title = format!("keyed {i}");
            t.path = format!("/Volumes/Music/keyed/{i}.mp3");
            t.key = Some(key.clone());
            t.cues.clear();
            t
        })
        .collect();
    spec
}

const ROOTS: [&str; 12] = [
    "C", "Db", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B",
];

/// Every classic key name, minor then major per root (the keys' order).
fn classic_names() -> Vec<String> {
    ROOTS
        .iter()
        .flat_map(|r| [format!("{r}m"), (*r).to_string()])
        .collect()
}

/// take-base, new-work and add on a library of `keys`; the report and the
/// key track's outcome as the report has it.
fn key_scenario(keys: &[String]) -> (Value, Value) {
    let w = world_with(&keyed_spec(keys));
    let mut outputs = Vec::new();
    let work = w.take_and_add(&mut outputs, &[]);
    let report = json(&work.join("reports/accept-report.json"));
    assert_eq!(report["ok"], true, "{report:#}");
    let key_track = report["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["stored_path"].as_str().unwrap().contains("/keys/"))
        .unwrap()
        .clone();
    (report, key_track)
}

/// A base that has a row for every key (the usual real library): the key
/// track is tagged in the other notation and ends on the existing row, and
/// no `djmdKey` row is made.
#[test]
fn with_every_key_in_the_library_the_key_track_ends_on_an_existing_row() {
    let mut keys = classic_names();
    // A key held by two rows, in both notations.
    keys.push("8A".into());
    let (report, key_track) = key_scenario(&keys);
    let key = &report["key_track"];
    assert_eq!(key["new_row"], false, "{key:#}");
    assert_eq!(key["tag"], "5A", "Cm, held by one row, tagged in Camelot");
    assert_eq!(key["expect_name"], "Cm");
    assert_eq!(report["djmd_key_rows_made"], serde_json::json!([]));
    assert_eq!(key_track["key"], "Cm", "{key_track:#}");
}

/// A Camelot library that lacks C minor: the tag is classic (`Cm`), and the
/// row made is named in Camelot (`5A`).
#[test]
fn in_a_camelot_library_the_new_key_row_is_named_in_camelot() {
    let keys: Vec<String> = ["8A", "9A", "10A", "11A", "8B", "9B"]
        .iter()
        .map(ToString::to_string)
        .collect();
    let (report, key_track) = key_scenario(&keys);
    let key = &report["key_track"];
    assert_eq!(key["new_row"], true, "{key:#}");
    assert_eq!(key["tag"], "Cm");
    assert_eq!(key["expect_name"], "5A");
    assert_eq!(report["djmd_key_rows_made"], serde_json::json!(["5A"]));
    assert_eq!(key_track["key"], "5A", "{key_track:#}");
}

/// Every key held by two rows, classic and Camelot: the classic names carry
/// more tracks (the library is classic), except C minor, whose Camelot row
/// `5A` carries more than `Cm`. The tag (`5A`) goes to the row in the
/// library's notation (`Cm`), then the analysis moves the track to the row
/// most tracks use (`5A`), which the tool predicts; no row is made.
#[test]
fn with_two_rows_of_a_key_the_track_ends_where_the_analysis_puts_it() {
    let classic = classic_names();
    let camelot = [
        "5A", "8B", "12A", "3B", "7A", "10B", "2A", "5B", "9A", "12B", "4A", "7B", "11A", "2B",
        "6A", "9B", "1A", "4B", "8A", "11B", "3A", "6B", "10A", "1B",
    ];
    let mut keys = Vec::new();
    for (n, name) in classic.iter().enumerate() {
        let (classic_tracks, camelot_tracks) = if n == 0 { (1, 3) } else { (2, 1) };
        keys.extend(std::iter::repeat_n(name.clone(), classic_tracks));
        keys.extend(std::iter::repeat_n(camelot[n].to_string(), camelot_tracks));
    }
    let (report, key_track) = key_scenario(&keys);
    let key = &report["key_track"];
    assert_eq!(key["new_row"], false, "{key:#}");
    assert_eq!(key["tag"], "5A");
    assert_eq!(
        key["expect_name"], "5A",
        "the analysed key's row, most tracks"
    );
    assert_eq!(report["djmd_key_rows_made"], serde_json::json!([]));
    assert_eq!(key_track["key"], "5A", "{key_track:#}");
}
