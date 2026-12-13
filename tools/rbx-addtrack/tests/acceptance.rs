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
//! The empty fixture base (`make-fixture-base.sh`) gets the same watch: the
//! local loop on it (new-work, the tool's `add`, `readback` and `diff`, each
//! run in the scripts' sandbox, then discard-work), and `add.sh` and
//! `compare-returned.sh` on it with no `--passphrase-file`.
//!
//! So does the end-to-end fixture flow on the populated base
//! (`--shape default`): add (the analysed click tracks), edit (the fields,
//! the analysis lock, My Tags), playlists, artwork (with an inotify watch on
//! the working copy's `audio/` and `images/`, which must see no write),
//! Reload Tag (the same watch on what was there, and the script's own on the
//! reload tracks' folder), cues (the same watch on `audio/`, `images/` and the
//! share folder), the USB export to the working copy's `usb/` (the same watch
//! on `images/` and the folders of `audio/` there before), delete, each
//! followed by the tool's `quick-check` and `readback`, then `readback` and
//! `diff` against the base (docs/plans/edit-delete-tracks.md, *The end-to-end
//! flow*; docs/plans/more-edits.md, *Test copies and the end-to-end flow* and
//! its cycles 2 and 3; docs/plans/usb-export.md, *Test copies and the
//! end-to-end flow (cycle 4)*).
//!
//! The USB export on its own, on the empty fixture base: `usb.sh` on one
//! working copy, its `usb/` taken as a stick's copy with `take-stick.sh`,
//! and `usb.sh --stick` on a second working copy.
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

// ---- the empty fixture base ------------------------------------------------

/// The write rights the scripts' sandbox grants under the root, read from
/// `lib/sandbox.sh` (`TC_RIGHTS`): one list for the scripts and this test.
fn sandbox_rights() -> String {
    let text = fs::read_to_string(scripts().join("lib/sandbox.sh")).unwrap();
    text.lines()
        .find_map(|l| l.strip_prefix("TC_RIGHTS="))
        .unwrap()
        .to_string()
}

impl World {
    /// One command run as the scripts run the tool inside their sandbox
    /// (`tc_tool` after `tc_sandbox`): only `PATH`, `LANG`, a new `TMPDIR`
    /// under `<root>/tmp/` and an empty `XDG_CONFIG_HOME`, through `setpriv`
    /// with Landlock write access to the root (and `/dev/null`) only, under
    /// `umask 077`. The run's folder is removed after it.
    fn sandboxed(&self, program: &str, args: &[&str]) -> Output {
        let rights = sandbox_rights();
        let run = tempfile::Builder::new()
            .prefix("run.")
            .tempdir_in(self.root.join("tmp"))
            .unwrap();
        let (tmp, config) = (run.path().join("tmp"), run.path().join("config"));
        fs::create_dir(&tmp).unwrap();
        fs::create_dir(&config).unwrap();
        Command::new("setpriv")
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap())
            .env("LANG", "C.UTF-8")
            .env("TMPDIR", &tmp)
            .env("XDG_CONFIG_HOME", &config)
            .arg("--landlock-access")
            .arg(format!("fs:{rights}"))
            .arg("--landlock-rule")
            .arg(format!("path-beneath:{rights}:{}", self.root.display()))
            .args(["--landlock-rule", "path-beneath:write-file:/dev/null", "--"])
            // The scripts' umask inside the sandbox (`_tc_inside`).
            .args(["sh", "-c", "umask 077 && exec \"$@\"", "sh", program])
            .args(args)
            .output()
            .unwrap()
    }

    /// make-fixture-base under `name` (the empty shape); the base, checked.
    fn fixture_base(&self, name: &str) -> PathBuf {
        self.fixture_base_shaped(name, "empty")
    }

    /// make-fixture-base under `name` with `--shape <shape>`; the base,
    /// checked.
    fn fixture_base_shaped(&self, name: &str, shape: &str) -> PathBuf {
        let mut args = vec!["--name", name, "--tool", TOOL];
        if shape != "empty" {
            args.extend(["--shape", shape]);
        }
        let out = self.script("make-fixture-base.sh", &args);
        let base = ok(&out);
        assert_eq!(base, self.root.join("bases").join(name));
        assert!(
            text(&out).contains("was denied (self-test passed)"),
            "{}",
            text(&out)
        );
        let mut names: Vec<String> = fs::read_dir(&base)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(
            names,
            [
                "SHA256SUMS",
                "base.json",
                "fixture.json",
                "fixture.passphrase",
                "master.db",
                "share"
            ]
        );
        for (path, s) in snapshot(&base) {
            assert_eq!(s.5 & 0o222, 0, "{} is writable", path.display());
            if path.is_file() {
                assert_eq!(s.4, 1, "{} has one link", path.display());
            }
        }
        assert_eq!(
            fs::read_dir(base.join("share/PIONEER/USBANLZ"))
                .unwrap()
                .count(),
            0
        );
        let sums = Command::new("sha256sum")
            .args(["--quiet", "-c", "SHA256SUMS"])
            .current_dir(&base)
            .output()
            .unwrap();
        assert!(sums.status.success(), "{}", text(&sums));
        let base_json = json(&base.join("base.json"));
        assert_eq!(base_json["fixture"], true, "{base_json:#}");
        assert_eq!(base_json["shape"], shape, "{base_json:#}");
        let tracks = if shape == "empty" { 0 } else { 40 };
        assert_eq!(base_json["tracks"], tracks);
        assert_eq!(
            base_json["passphrase"],
            "rbl_db::fixture::FIXTURE_PASSPHRASE"
        );
        assert_eq!(base_json["passphrase_file"], "fixture.passphrase");
        let made = &base_json["made_by"];
        assert_eq!(made, &json(&base.join("fixture.json")));
        assert_eq!(made["upstream_tag"], rbx_sdk::UPSTREAM_TAG);
        assert_eq!(made["tool_version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(made["shape"]["name"], shape);
        assert_eq!(made["counts"]["tracks"], tracks);
        assert_eq!(made["counts"]["table_rows"]["djmdContent"], tracks);
        assert_eq!(made["track_ids"].as_array().unwrap().len(), tracks);
        assert_eq!(made["counts"]["table_rows"]["djmdKey"], 0);
        assert_eq!(
            fs::read_to_string(base.join("fixture.passphrase")).unwrap(),
            format!("{FIXTURE_PASSPHRASE}\n")
        );
        base
    }

    /// new-work on `base`; the working copy, carrying the base's passphrase.
    fn fixture_work(&self, base: &Path, label: &str) -> PathBuf {
        let name = base.file_name().unwrap().to_str().unwrap();
        let out = self.script("new-work.sh", &["--base", name, "--label", label]);
        let work = ok(&out);
        let marker = fs::read_to_string(work.join(".rbx-work")).unwrap();
        assert!(marker.contains("fixture=1\n"), "{marker}");
        assert_eq!(
            fs::read(work.join("fixture.passphrase")).unwrap(),
            fs::read(base.join("fixture.passphrase")).unwrap()
        );
        work
    }
}

/// The tool's JSON from a sandboxed run that must succeed with `code`.
fn tool_json(out: &Output, code: i32) -> Value {
    assert_eq!(out.status.code(), Some(code), "{}", text(out));
    serde_json::from_slice(&out.stdout).unwrap()
}

/// The local loop on an empty fixture base, every step in the sandbox:
/// make-fixture-base (and a refused second one of the same name), new-work,
/// one analysed click track and one row-only track added with the tool, the
/// read-back of both, the diff against the base (exactly the added rows and
/// files), discard-work. Nothing outside the root is written.
#[test]
fn an_empty_fixture_base_takes_the_local_loop() {
    let w = world();
    let t = w.tmp.path().canonicalize().unwrap();
    // The audio, outside the root: only read.
    let audio = t.join("audio in");
    fs::create_dir(&audio).unwrap();
    let click = audio.join("click 124 bpm.wav");
    let control = audio.join("control.wav");
    write_wav_16(&click, 44_100, 1, &click_track(124.0, 30.0, 44_100)).unwrap();
    write_wav_16(&control, 44_100, 1, &click_track(125.0, 10.0, 44_100)).unwrap();

    let before = snapshot_except(&t, Some(&w.root));
    let watch = Watch::new(&t, &w.root);

    let base = w.fixture_base("empty");
    let made = snapshot(&base);
    let again = w.script("make-fixture-base.sh", &["--name", "empty", "--tool", TOOL]);
    assert_eq!(again.status.code(), Some(1), "{}", text(&again));
    assert!(text(&again).contains("bases are never written again"));
    assert_eq!(snapshot(&base), made, "the base is untouched");

    let work = w.fixture_work(&base, "loop");

    // The tool's runs below are confined like the scripts' own.
    let probe = t.join("outside-probe");
    let denied = w.sandboxed("touch", &[probe.to_str().unwrap()]);
    assert!(!denied.status.success(), "{}", text(&denied));
    assert!(!probe.exists());

    let db = work.join("library/master.db");
    let db = db.to_str().unwrap();
    let pass = work.join("fixture.passphrase");
    let pass = pass.to_str().unwrap();
    let map = format!("{PREFIX}={}", audio.display());
    let add = |extra: &[&str], file: &Path| -> Value {
        let mut args = vec![
            "add",
            "--db",
            db,
            "--path-map",
            &map,
            "--passphrase-file",
            pass,
        ];
        args.extend(extra);
        args.extend(["--json", "--", file.to_str().unwrap()]);
        tool_json(&w.sandboxed(TOOL, &args), 0)["outcomes"][0].clone()
    };
    let analysed = add(&[], &click);
    let row_only = add(&["--row-only"], &control);
    for (o, name) in [(&analysed, "click 124 bpm.wav"), (&row_only, "control.wav")] {
        assert_eq!(o["status"], "added", "{o:#}");
        assert_eq!(o["stored_path"], format!("{PREFIX}/{name}"), "{o:#}");
    }
    assert_eq!(analysed["row_only"], false);
    assert_eq!(
        analysed["files"].as_array().unwrap().len(),
        3,
        "{analysed:#}"
    );
    assert!(analysed["beats"].as_u64().unwrap() > 0);
    assert!((analysed["bpm"].as_f64().unwrap() - 124.0).abs() <= 0.5);
    assert_eq!(row_only["row_only"], true);
    assert_eq!(row_only["files"], serde_json::json!([]));
    let (id_a, id_r) = (
        analysed["id"].as_str().unwrap(),
        row_only["id"].as_str().unwrap(),
    );

    // The read-back matches what the adds wrote.
    let back = tool_json(
        &w.sandboxed(
            TOOL,
            &[
                "readback",
                "--db",
                db,
                "--passphrase-file",
                pass,
                "--json",
                "--",
                id_a,
                id_r,
            ],
        ),
        0,
    );
    let (ta, tr) = (&back["tracks"][0], &back["tracks"][1]);
    assert_eq!(ta["row"]["folder_path"], analysed["stored_path"], "{ta:#}");
    assert_eq!(ta["row"]["analysed"], 105);
    assert_eq!(ta["row"]["analysis_data_path"], analysed["analysis_path"]);
    assert_eq!(ta["row"]["key_name"], analysed["key"]);
    assert_eq!(ta["analysis"]["beats"], analysed["beats"]);
    let sizes = |files: &Value| -> Vec<u64> {
        files
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["size"].as_u64().unwrap())
            .collect()
    };
    assert_eq!(sizes(&ta["analysis"]["files"]), sizes(&analysed["files"]));
    for f in ta["analysis"]["files"].as_array().unwrap() {
        assert_eq!(f["present"], true, "{f:#}");
        assert_eq!(f["ppth"], "?/click 124 bpm.wav");
    }
    assert_eq!(tr["row"]["folder_path"], row_only["stored_path"], "{tr:#}");
    assert_eq!(tr["row"]["analysis_data_path"], Value::Null);
    assert_eq!(tr["row"]["analysed"], Value::Null);
    assert!(tr.get("analysis").is_none());

    // The diff against the base: the two rows, the analysed key's row (the
    // base's djmdKey table is empty, so the analysis names a new one), the
    // update counter, and the analysed track's three files; nothing else.
    let against = base.join("master.db");
    let diff = tool_json(
        &w.sandboxed(
            TOOL,
            &[
                "diff",
                "--db",
                db,
                "--against",
                against.to_str().unwrap(),
                "--passphrase-file",
                pass,
                "--json",
            ],
        ),
        1,
    );
    assert_eq!(diff["identical"], false);
    assert_eq!(diff["tables_only_in_db"], serde_json::json!([]));
    assert_eq!(diff["tables_only_in_against"], serde_json::json!([]));
    let tables: BTreeMap<&str, &Value> = diff["tables"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| (t["name"].as_str().unwrap(), t))
        .collect();
    // The tool's own word on the analysed key: a key, or none detected.
    assert!(
        analysed["key"].is_string() || analysed["key_note"]["reason"] == "not_detected",
        "{analysed:#}"
    );
    let key = analysed["key"].as_str();
    let mut want = vec!["agentRegistry", "djmdContent"];
    if key.is_some() {
        want.push("djmdKey");
    }
    assert_eq!(tables.keys().copied().collect::<Vec<_>>(), want, "{diff:#}");
    for t in tables.values() {
        assert_eq!(t["rows_removed"], serde_json::json!([]), "{t:#}");
        assert_eq!(t["columns_added"], serde_json::json!([]), "{t:#}");
        assert_eq!(t["columns_removed"], serde_json::json!([]), "{t:#}");
    }
    let column = |table: &str, name: &str| -> Vec<String> {
        let mut v: Vec<String> = tables[table]["rows_added"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r[name].as_str().unwrap().to_string())
            .collect();
        v.sort();
        v
    };
    let mut ids = vec![id_a.to_string(), id_r.to_string()];
    ids.sort();
    assert_eq!(column("djmdContent", "ID"), ids);
    assert_eq!(tables["djmdContent"]["rows_changed"], serde_json::json!([]));
    if let Some(key) = key {
        assert_eq!(column("djmdKey", "ScaleName"), [key]);
        assert_eq!(tables["djmdKey"]["rows_changed"], serde_json::json!([]));
    }
    let counter = &tables["agentRegistry"];
    assert_eq!(counter["rows_added"], serde_json::json!([]));
    let changed = counter["rows_changed"].as_array().unwrap();
    assert_eq!(changed.len(), 1, "{counter:#}");
    assert_eq!(changed[0]["key"], "localUpdateCount");
    let mut columns: Vec<&String> = changed[0]["columns"].as_object().unwrap().keys().collect();
    columns.sort();
    assert_eq!(columns, ["int_1", "updated_at"]);
    let files = diff["analysis"].as_array().unwrap();
    assert_eq!(files.len(), 1, "{diff:#}");
    assert_eq!(files[0]["id"], id_a);
    let by_ext: BTreeMap<&str, &Value> = files[0]["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| (f["extension"].as_str().unwrap(), f))
        .collect();
    for (written, ext) in analysed["files"]
        .as_array()
        .unwrap()
        .iter()
        .zip(["DAT", "EXT", "2EX"])
    {
        assert_eq!(by_ext[ext]["db"]["sha256"], written["sha256"], "{ext}");
        assert_eq!(by_ext[ext]["against"], Value::Null, "{ext}");
    }
    assert_eq!(by_ext["3EX"]["db"], Value::Null);
    assert_eq!(by_ext["3EX"]["against"], Value::Null);

    // discard-work; the base stays as made.
    let out = w.script("discard-work.sh", &["--work", work.to_str().unwrap()]);
    assert!(out.status.success(), "{}", text(&out));
    assert!(!work.exists());
    assert_eq!(snapshot(&base), made);

    // Nothing outside the root was written; every run's temp folder is gone.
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
    let left: Vec<_> = fs::read_dir(w.root.join("tmp")).unwrap().collect();
    assert!(left.is_empty(), "{left:?}");
}

/// add.sh and compare-returned.sh on a fixture base's working copy, with no
/// `--passphrase-file`: the working copy's own is used. The acceptance set
/// passes on the empty library: its first analysed click track makes the
/// analysed key's row (the table is empty), and the key track the row its
/// tag names, in the library's notation.
#[test]
fn add_and_compare_returned_use_a_fixture_base_s_own_passphrase() {
    let w = world();
    let t = w.tmp.path().canonicalize().unwrap();
    let before = snapshot_except(&t, Some(&w.root));
    let watch = Watch::new(&t, &w.root);

    let base = w.fixture_base("empty");
    let work = w.fixture_work(&base, "accept");
    let w_str = work.to_str().unwrap();
    let out = w.script(
        "add.sh",
        &["--work", w_str, "--tool", TOOL, "--library-prefix", PREFIX],
    );
    assert!(out.status.success(), "{}", text(&out));
    let report = json(&work.join("reports/accept-report.json"));
    assert_eq!(report["ok"], true, "{report:#}");
    assert_eq!(report["tracks"].as_array().unwrap().len(), 8, "{report:#}");
    let key = &report["key_track"];
    assert_eq!(key["new_row"], true, "{key:#}");
    // The first add (an analysed click track), as the tool printed it: it
    // found a key, which makes that key's row in the empty table, or found
    // none.
    let first = json(&work.join("reports/add-0.json"))["outcomes"][0].clone();
    assert_eq!(first["row_only"], false, "{first:#}");
    assert!(
        first["key"].is_string() || first["key_note"]["reason"] == "not_detected",
        "{first:#}"
    );
    let made = report["djmd_key_rows_made"].clone();
    if let Some(found) = first["key"].as_str() {
        let mut want = vec![key["expect_name"].as_str().unwrap(), found];
        want.sort_unstable();
        want.dedup();
        assert_eq!(made, serde_json::json!(want));
    } else {
        assert!(
            made.as_array().unwrap().contains(&key["expect_name"]),
            "{made:#}"
        );
    }

    // The library comes back unchanged; compare-returned needs no flag either.
    let returned = work.join("returned");
    fs::copy(work.join("library/master.db"), returned.join("master.db")).unwrap();
    let status = Command::new("cp")
        .args(["-R", "--"])
        .arg(work.join("library/share"))
        .arg(returned.join("share"))
        .status()
        .unwrap();
    assert!(status.success());
    let out = w.script("compare-returned.sh", &["--work", w_str, "--tool", TOOL]);
    assert!(out.status.success(), "{}", text(&out));
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("identical: yes"),
        "{}",
        text(&out)
    );

    let out = w.script("discard-work.sh", &["--work", w_str]);
    assert!(out.status.success(), "{}", text(&out));
    assert_eq!(
        watch.events(),
        Vec::<String>::new(),
        "watched {:?}",
        watch.folders
    );
    let after = snapshot_except(&t, Some(&w.root));
    assert_eq!(before, after);
}

// ---- the end-to-end fixture flow ---------------------------------------------

impl World {
    /// The tool's `quick-check` of `db`, confined as the scripts confine it:
    /// it must pass; the live track count.
    fn quick_check(&self, db: &str, pass: &str) -> u64 {
        let q = tool_json(
            &self.sandboxed(
                TOOL,
                &[
                    "quick-check",
                    "--db",
                    db,
                    "--passphrase-file",
                    pass,
                    "--json",
                ],
            ),
            0,
        );
        assert_eq!(q["ok"], true, "{q:#}");
        q["tracks"].as_u64().unwrap()
    }

    /// The tool's `readback` of `ids`, confined; each id's entry by id.
    fn readback(&self, db: &str, pass: &str, ids: &[&str], code: i32) -> BTreeMap<String, Value> {
        let mut args = vec![
            "readback",
            "--db",
            db,
            "--passphrase-file",
            pass,
            "--json",
            "--",
        ];
        args.extend(ids);
        let back = tool_json(&self.sandboxed(TOOL, &args), code);
        back["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| (t["id"].as_str().unwrap().to_string(), t.clone()))
            .collect()
    }
}

/// The flow the plan asks for, on the populated fixture base, all inside the
/// sandbox: make-fixture-base `--shape default`, new-work, add.sh (the
/// analysed click tracks, the key track, the row-only control), edit.sh (the
/// edit set, the key tag, the analysis lock, My Tags, the in-use case),
/// playlist.sh (a folder, a playlist in it and one before it, two added
/// tracks and a base track added, reordered, one removed, the playlist
/// renamed, the refusals, the folder deleted, the in-use case), artwork.sh
/// (the PNG on an added track twice, `UPPER.JPEG` on the base's first
/// track, cleared and cleared again, the refused images, the link in the
/// share, the in-use case; `audio/` and `images/` watched), reload.sh (its
/// two tracks added with no path map, a reload with nothing to change, after
/// edits, after a clear of the artwork, a key the library names otherwise,
/// an added and a base track refused `file_unreachable`, an unknown id; the
/// audio watched), cues.sh (the survey; hot cues, a taken pad, a memory cue
/// and two memory loops, each matched again, the MEMORY list to ten and an
/// eleventh refused, a hot loop, pad moves, colours and comments, the Active
/// Loop, deletes, the refusals, the in-use case, on the analysed WAV; the
/// audio, the images and the share watched), usb.sh (its tracks added with
/// no path map and its playlists, then the nine export steps to the working
/// copy's `usb/`, master.db unchanged by each; the images and the audio
/// there before watched), delete.sh (an
/// added track and a base track in a playlist and a history session, then
/// the same ids again, and the in-use case), with `quick-check` and
/// `readback` after each; then `readback` and `diff` against the base, which
/// allows usb.sh's tracks, playlists and key rows and nothing an export
/// would write; discard-work. Nothing outside the root is written, and no
/// output names the live stand-in or the music folder.
#[test]
fn the_end_to_end_flow_adds_analyses_edits_and_deletes_on_the_populated_base() {
    let w = world();
    let t = w.tmp.path().canonicalize().unwrap();
    let before = snapshot_except(&t, Some(&w.root));
    let watch = Watch::new(&t, &w.root);
    let mut outputs = Vec::new();

    // 1. The populated base; 2. a working copy of it.
    let base = w.fixture_base_shaped("populated", "default");
    let base_made = snapshot(&base);
    let base_json = json(&base.join("base.json"));
    let base_ids: Vec<String> = base_json["made_by"]["track_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i.as_str().unwrap().to_string())
        .collect();
    let work = w.fixture_work(&base, "flow");
    let w_str = work.to_str().unwrap();
    let db = work.join("library/master.db");
    let db = db.to_str().unwrap();
    let pass = work.join("fixture.passphrase");
    let pass = pass.to_str().unwrap();
    assert_eq!(w.quick_check(db, pass), 40);

    // 3. add.sh: the analysed click tracks and their analysis files, the
    // key track, the row-only control; then quick-check and readback.
    let out = w.script(
        "add.sh",
        &["--work", w_str, "--tool", TOOL, "--library-prefix", PREFIX],
    );
    outputs.push(text(&out));
    assert!(out.status.success(), "{}", text(&out));
    let accept = json(&work.join("reports/accept-report.json"));
    assert_eq!(accept["ok"], true, "{accept:#}");
    let added: Vec<&Value> = accept["tracks"].as_array().unwrap().iter().collect();
    assert_eq!(added.len(), 8, "{accept:#}");
    let added_ids: Vec<&str> = added.iter().map(|t| t["id"].as_str().unwrap()).collect();
    assert_eq!(w.quick_check(db, pass), 48);
    for (id, t) in w.readback(db, pass, &added_ids, 0) {
        let want = added.iter().find(|a| a["id"] == id.as_str()).unwrap();
        assert_eq!(t["row"]["folder_path"], want["stored_path"], "{t:#}");
        if want["row_only"] == false {
            assert_eq!(t["row"]["analysed"], 105, "{t:#}");
            assert_eq!(t["analysis"]["beats"], want["beats"], "{t:#}");
        }
    }

    // 4. edit.sh; then quick-check and readback of the tracks it edited.
    let out = w.script("edit.sh", &["--work", w_str, "--tool", TOOL]);
    outputs.push(text(&out));
    assert!(out.status.success(), "{}", text(&out));
    let edits = json(&work.join("reports/edit-report.json"));
    assert_eq!(edits["ok"], true, "{edits:#}");
    let plan = json(&work.join("reports/edit-plan.json"));
    let steps: Vec<&str> = edits["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        steps,
        [
            "in-use",
            "every-field-added",
            "every-field-base",
            "same-value",
            "empty-values",
            "new-artist",
            "refusals",
            "unknown-id",
            "key-tag",
            "key-tag-wav",
            "lock",
            "lock-again",
            "unlock",
            "lock-refusals",
            "my-tags-add",
            "my-tags-add-again",
            "my-tags-replace",
            "my-tags-add-both",
            "my-tags-remove",
            "my-tags-clear",
            "my-tags-clear-again",
            "my-tags-base",
            "my-tags-unknown-track",
            "my-tags-unknown-tag",
            "my-tags-category"
        ]
    );
    let in_use = &edits["steps"][0]["outcomes"][0];
    assert_eq!(in_use["reason"], "not_at_rest", "{in_use:#}");
    assert!(!work.join("library/master.db-journal").exists());
    let tag = &edits["steps"][8]["key_tag"];
    assert_eq!(tag["write"]["status"], "written", "{tag:#}");
    assert_eq!(tag["read"]["key"], tag["write"]["key"], "{tag:#}");
    assert_eq!(
        edits["steps"][9]["key_tag"]["write"]["status"],
        "unsupported"
    );
    let wav = plan["tracks"]["wav"]["id"].as_str().unwrap();
    let aiff = plan["tracks"]["aiff"]["id"].as_str().unwrap();
    assert_eq!(plan["tracks"]["base"][0], base_ids[0].as_str());
    assert_eq!(w.quick_check(db, pass), 48);
    let back = w.readback(db, pass, &[wav, aiff, &base_ids[0]], 0);
    assert_eq!(back[wav]["details"]["title"], "rbx-edit title");
    assert_eq!(back[wav]["details"]["artist"], Value::Null, "emptied");
    assert_eq!(back[wav]["details"]["key"], plan["key_rows"][0]);
    assert_eq!(back[aiff]["details"]["key"], tag["write"]["key"]);
    assert_eq!(back[&base_ids[0]]["details"]["genre"], "rbx-edit Genre");
    assert_eq!(back[&base_ids[0]]["details"]["rating"], 4);
    // The lock set and cleared again, Analysed's other bits kept; the added
    // track's My Tags all taken off again, the base track holding both of
    // the fixture's tags.
    assert_eq!(back[wav]["details"]["analysis"]["locked"], false);
    assert_eq!(back[wav]["row"]["analysed"], 105, "{:#}", back[wav]);
    assert_eq!(back[wav]["details"]["my_tags"], serde_json::json!([]));
    let mut tags: Vec<(&str, &str)> = back[&base_ids[0]]["details"]["my_tags"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| (t["category"].as_str().unwrap(), t["name"].as_str().unwrap()))
        .collect();
    tags.sort_unstable();
    assert_eq!(tags, [("Situation", "Peak"), ("Situation", "Warm-up")]);
    let marker = fs::read_to_string(work.join(".rbx-work")).unwrap();
    assert!(
        marker.contains("state=ready") && marker.contains("adds=8"),
        "{marker}"
    );

    // 5. playlist.sh: two added tracks and a base track (one edit.sh
    // edited); then quick-check, the tree (the folder and both playlists
    // gone again) and readback (every track stays).
    let listed = [wav, aiff, base_ids[0].as_str()];
    let mut args = vec!["--work", w_str, "--tool", TOOL];
    args.extend(listed);
    let out = w.script("playlist.sh", &args);
    outputs.push(text(&out));
    assert!(out.status.success(), "{}", text(&out));
    let lists = json(&work.join("reports/playlist-report.json"));
    assert_eq!(lists["ok"], true, "{lists:#}");
    let steps: Vec<&str> = lists["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        steps,
        [
            "in-use",
            "create-folder",
            "create-playlist",
            "create-first",
            "add",
            "add-again",
            "reorder",
            "reorder-same",
            "remove",
            "remove-again",
            "rename",
            "rename-same",
            "add-to-folder",
            "create-under-playlist",
            "unknown-track",
            "unknown-playlist",
            "padded-name",
            "delete-folder",
            "delete-again"
        ]
    );
    let in_use = &lists["steps"][0]["outcome"];
    assert_eq!(in_use["reason"], "not_at_rest", "{in_use:#}");
    assert!(!work.join("library/master.db-journal").exists());
    let folder_gone = &lists["steps"][17]["outcome"];
    let nodes_gone: Vec<(&str, &str)> = folder_gone["removed"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| (n["kind"].as_str().unwrap(), n["name"].as_str().unwrap()))
        .collect();
    assert_eq!(
        nodes_gone,
        [
            ("folder", "rbx-playlist Folder"),
            ("playlist", "rbx-playlist First"),
            ("playlist", "rbx-playlist Renamed")
        ],
        "{folder_gone:#}"
    );
    assert_eq!(w.quick_check(db, pass), 48);
    let tree = tool_json(
        &w.sandboxed(
            TOOL,
            &[
                "playlist",
                "--db",
                db,
                "--passphrase-file",
                pass,
                "--json",
                "list",
            ],
        ),
        0,
    );
    let names: Vec<&str> = tree["playlists"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["name"].as_str().unwrap())
        .collect();
    assert!(
        !names.iter().any(|n| n.starts_with("rbx-playlist")),
        "{names:?}"
    );
    let back = w.readback(db, pass, &listed, 0);
    assert_eq!(back.len(), 3);
    let marker = fs::read_to_string(work.join(".rbx-work")).unwrap();
    assert!(
        marker.contains("state=ready") && marker.contains("playlists=9"),
        "{marker}"
    );

    // 6. artwork.sh, with audio/ and images/ watched: an image given is only
    // read, and so is every audio file. Then quick-check and readback: the
    // added track shows the second folder's PNG, the base track none.
    let quiet = [
        Watch::new(&work.join("audio"), &work.join("-")),
        Watch::new(&work.join("images"), &work.join("-")),
    ];
    let out = w.script("artwork.sh", &["--work", w_str, "--tool", TOOL]);
    outputs.push(text(&out));
    assert!(out.status.success(), "{}", text(&out));
    for q in &quiet {
        assert_eq!(q.events(), Vec::<String>::new(), "watched {:?}", q.folders);
    }
    let art = json(&work.join("reports/artwork-report.json"));
    assert_eq!(art["ok"], true, "{art:#}");
    let steps: Vec<&str> = art["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        steps,
        [
            "image-checks",
            "in-use",
            "set",
            "set-again",
            "upper",
            "clear",
            "clear-again",
            "refusals",
            "trap"
        ]
    );
    assert_eq!(art["tracks"]["added"], wav, "{art:#}");
    assert_eq!(art["tracks"]["base"], base_ids[0].as_str(), "{art:#}");
    assert!(!work.join("library/master.db-journal").exists());
    assert!(fs::read_dir(work.join("trap")).unwrap().next().is_none());
    let outcome = |step: usize| &art["steps"][step]["outcomes"][0];
    let second = outcome(3)["after"].as_str().unwrap();
    assert!(second.ends_with("/artwork.png"), "{second}");
    assert_ne!(outcome(2)["after"], outcome(3)["after"], "a new folder");
    assert!(
        outcome(4)["after"]
            .as_str()
            .unwrap()
            .ends_with("/artwork.jpeg"),
        "{art:#}"
    );
    assert_eq!(outcome(6)["changed"], false, "{art:#}");
    let refused: Vec<&str> = art["steps"][7]["outcomes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["reason"].as_str().unwrap())
        .collect();
    assert_eq!(refused, ["invalid_value"; 8], "{art:#}");
    assert_eq!(outcome(8)["reason"], "target_unsafe", "{art:#}");
    let links: Vec<PathBuf> = snapshot(&work.join("library/share"))
        .into_keys()
        .filter(|p| p.is_symlink())
        .collect();
    assert!(links.is_empty(), "{links:?}");
    assert_eq!(w.quick_check(db, pass), 48);
    let back = w.readback(db, pass, &[wav, &base_ids[0]], 0);
    assert_eq!(back[wav]["details"]["artwork_path"], second);
    let files: Vec<(&str, u64, u64)> = back[wav]["artwork"]["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            (
                f["name"].as_str().unwrap(),
                f["width"].as_u64().unwrap(),
                f["height"].as_u64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        files,
        [
            ("artwork.png", 300, 100),
            ("artwork_m.jpg", 240, 240),
            ("artwork_s.jpg", 80, 80)
        ]
    );
    assert_eq!(
        back[&base_ids[0]]["details"]["artwork_path"],
        Value::Null,
        "cleared"
    );
    let marker = fs::read_to_string(work.join(".rbx-work")).unwrap();
    assert!(
        marker.contains("state=ready") && marker.contains("artworks=4"),
        "{marker}"
    );

    // 7. reload.sh on an added track (the key track, stored under the
    // library prefix) and the base's first track, whose files are not here.
    // Every folder of audio/ there before and images/ are watched; the
    // script watches the folder of its own two tracks (reports/reload-watch.json).
    let mut quiet = vec![Watch::new(&work.join("images"), &work.join("-"))];
    for entry in fs::read_dir(work.join("audio")).unwrap() {
        let sub = entry.unwrap().path();
        if sub.is_dir() {
            quiet.push(Watch::new(&sub, &work.join("-")));
        }
    }
    let out = w.script(
        "reload.sh",
        &["--work", w_str, "--tool", TOOL, aiff, &base_ids[0]],
    );
    outputs.push(text(&out));
    assert!(out.status.success(), "{}", text(&out));
    for q in &quiet {
        assert_eq!(q.events(), Vec::<String>::new(), "watched {:?}", q.folders);
    }
    let rel = json(&work.join("reports/reload-report.json"));
    assert_eq!(rel["ok"], true, "{rel:#}");
    assert_eq!(rel["watch"]["events"], serde_json::json!([]), "{rel:#}");
    let steps: Vec<&str> = rel["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    let unreachable_added = format!("unreachable-{aiff}");
    let unreachable_base = format!("unreachable-{}", base_ids[0]);
    assert_eq!(
        steps,
        [
            "in-use",
            "reload",
            "after-edits",
            "after-clear",
            "key",
            unreachable_added.as_str(),
            unreachable_base.as_str(),
            "unknown"
        ]
    );
    assert!(!work.join("library/master.db-journal").exists());
    let reloaded = |step: usize| &rel["steps"][step]["outcome"];
    assert_eq!(reloaded(1)["changed"], false, "{rel:#}");
    assert_eq!(reloaded(3)["cover"], "written", "{rel:#}");
    let other = rel["key"]["other"].as_str().unwrap();
    assert_eq!(
        reloaded(4)["new_rows"],
        serde_json::json!([{ "table": "djmdKey", "id": reloaded(4)["new_rows"][0]["id"], "name": other }]),
        "{rel:#}"
    );
    // The added track's refusal names its local path through the map, which
    // is not read.
    let local = Path::new(
        added.iter().find(|t| t["id"] == aiff).unwrap()["local_path"]
            .as_str()
            .unwrap(),
    );
    assert!(
        reloaded(5)["message"]
            .as_str()
            .unwrap()
            .contains(local.to_str().unwrap()),
        "{rel:#}"
    );
    assert_eq!(reloaded(7)["reason"], "not_found");
    let reload_ids: Vec<String> = ["reload", "key"]
        .iter()
        .map(|n| rel["tracks"][n]["id"].as_str().unwrap().to_string())
        .collect();
    for (n, id) in ["reload", "key"].iter().zip(&reload_ids) {
        let stored = rel["tracks"][n]["file"].as_str().unwrap();
        assert!(stored.starts_with(work.join("audio/reload").to_str().unwrap()));
        let back = w.readback(db, pass, &[id], 0);
        assert_eq!(back[id]["row"]["folder_path"], stored, "{:#}", back[id]);
    }
    assert_eq!(w.quick_check(db, pass), 50);
    let marker = fs::read_to_string(work.join(".rbx-work")).unwrap();
    assert!(
        marker.contains("state=ready")
            && marker.contains("reloads=4")
            && marker.contains("adds=10"),
        "{marker}"
    );

    // 8. cues.sh on the track it takes when none is given (the analysed WAV,
    // as edit.sh picks it), with audio/, images/ and the share folder
    // watched: a cue edit writes no file. Then quick-check and readback: the
    // hot cues on A and D, the hot loop on C, the memory cue, the half-beat
    // loop and the seven memory fills stay; the hot cue on B and the 4-beat
    // loop are deleted.
    let quiet = [
        Watch::new(&work.join("audio"), &work.join("-")),
        Watch::new(&work.join("images"), &work.join("-")),
        Watch::new(&work.join("library/share"), &work.join("-")),
    ];
    let out = w.script("cues.sh", &["--work", w_str, "--tool", TOOL]);
    outputs.push(text(&out));
    assert!(out.status.success(), "{}", text(&out));
    for q in &quiet {
        assert_eq!(q.events(), Vec::<String>::new(), "watched {:?}", q.folders);
    }
    let cue_report = json(&work.join("reports/cue-report.json"));
    assert_eq!(cue_report["ok"], true, "{cue_report:#}");
    assert_eq!(cue_report["track"], wav, "{cue_report:#}");
    assert_eq!(
        cue_report["pads"],
        serde_json::json!(["A", "B", "C", "D", "E"])
    );
    let steps: Vec<&str> = cue_report["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    let mut want: Vec<String> = [
        "in-use",
        "hot-1",
        "hot-2",
        "hot-4",
        "pad-taken",
        "memory",
        "memory-again",
        "memory-loop-4",
        "memory-loop-half",
        "memory-loop-again",
    ]
    .iter()
    .map(ToString::to_string)
    .collect();
    want.extend((1..=7).map(|k| format!("memory-fill-{k}")));
    want.extend(
        [
            "memory-full",
            "hot-loop",
            "pad-move",
            "pad-back",
            "pad-own",
            "pad-memory",
            "color-hot",
            "color-hot-again",
            "color-hot-none",
            "color-memory",
            "color-memory-again",
            "comment-hot",
            "comment-hot-again",
            "comment-memory",
            "comment-clear",
            "active-on",
            "active-other",
            "active-off",
            "active-off-again",
            "active-point",
            "active-hot",
            "active-hot-loop",
            "delete-hot",
            "delete-loop",
            "delete-again",
            "past-p",
            "beats-3-2",
            "loop-no-length",
            "hot-color-outside",
            "comment-newline",
            "past-end",
            "unknown-cue",
        ]
        .iter()
        .map(ToString::to_string),
    );
    assert_eq!(steps, want);
    assert!(!work.join("library/master.db-journal").exists());
    let cue_step = |name: &str| {
        &cue_report["steps"][steps.iter().position(|s| *s == name).unwrap()]["outcome"]
    };
    assert_eq!(cue_step("in-use")["reason"], "not_at_rest");
    assert_eq!(cue_step("memory-again")["matched"], true);
    assert_eq!(cue_step("memory-again")["cue"], cue_step("memory")["cue"]);
    assert_eq!(cue_step("memory-loop-again")["matched"], true);
    assert_eq!(
        cue_step("memory-loop-again")["cue"],
        cue_step("memory-loop-4")["cue"]
    );
    assert_eq!(cue_step("memory-loop-4")["after"]["beats"], "4");
    assert_eq!(cue_step("memory-loop-half")["after"]["beats"], "1/2");
    assert_eq!(cue_step("hot-loop")["after"]["beats"], Value::Null);
    assert_eq!(cue_step("memory-full")["reason"], "memory_full");
    // The Active Loop: on at the 4-beat loop, on at the half-beat loop (the
    // first cleared), off.
    assert_eq!(
        cue_step("active-other")["active_loop_cleared"],
        cue_step("memory-loop-4")["cue"]
    );
    assert_eq!(cue_step("active-off-again")["changed"], false);
    let shifted: Vec<(&str, &str)> = cue_step("pad-move")["shifted"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| (s["from"].as_str().unwrap(), s["to"].as_str().unwrap()))
        .collect();
    assert_eq!(
        shifted,
        [("A", "B"), ("B", "C"), ("C", "D")],
        "{cue_report:#}"
    );
    assert_eq!(cue_step("color-hot-again")["changed"], false);
    assert_eq!(cue_step("color-hot-again")["rows"], 1);
    for (name, reason) in [
        ("pad-taken", "pad_taken"),
        ("pad-memory", "wrong_kind"),
        ("active-point", "wrong_kind"),
        ("active-hot", "wrong_kind"),
        ("active-hot-loop", "wrong_kind"),
        ("beats-3-2", "invalid_value"),
        ("loop-no-length", "invalid_value"),
        ("delete-again", "not_found"),
        ("past-p", "invalid_value"),
        ("hot-color-outside", "invalid_value"),
        ("comment-newline", "invalid_value"),
        ("past-end", "invalid_value"),
        ("unknown-cue", "not_found"),
    ] {
        assert_eq!(cue_step(name)["reason"], reason, "{name}");
    }
    assert_eq!(w.quick_check(db, pass), 50);
    let back = w.readback(db, pass, &[wav], 0);
    let kept: Vec<(&str, Option<&str>)> = back[wav]["cues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["kind"].as_str().unwrap(), c["pad"].as_str()))
        .collect();
    let mut want_kept = vec![("hot", Some("A")), ("hot", Some("D"))];
    want_kept.extend(std::iter::repeat_n(("memory", None), 9));
    want_kept.push(("hot", Some("C")));
    assert_eq!(kept, want_kept, "{:#}", back[wav]);
    let marker = fs::read_to_string(work.join(".rbx-work")).unwrap();
    assert!(
        marker.contains("state=ready") && marker.contains("cues=30"),
        "{marker}"
    );

    // 9. usb.sh, with images/ and every folder of audio/ there before
    // watched: it writes its own tracks into audio/usb/ and moves one of
    // them away and back. Then quick-check (its eight tracks more), the
    // marker (its adds, playlist changes and exports counted) and usb-verify
    // of usb/: the export of steps 1 to 9.
    let mut quiet = vec![Watch::new(&work.join("images"), &work.join("-"))];
    for entry in fs::read_dir(work.join("audio")).unwrap() {
        let sub = entry.unwrap().path();
        if sub.is_dir() {
            quiet.push(Watch::new(&sub, &work.join("-")));
        }
    }
    let out = w.script("usb.sh", &["--work", w_str, "--tool", TOOL]);
    outputs.push(text(&out));
    assert!(out.status.success(), "{}", text(&out));
    for q in &quiet {
        assert_eq!(q.events(), Vec::<String>::new(), "watched {:?}", q.folders);
    }
    let usb = json(&work.join("reports/usb-report.json"));
    assert_eq!(usb["ok"], true, "{usb:#}");
    assert_eq!(usb["stick"], Value::Null);
    let steps: Vec<&str> = usb["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        steps,
        [
            "empty-folder",
            "same-again",
            "second-playlist",
            "export-track",
            "track-taken-out",
            "cancel",
            "interrupted",
            "refusals",
            "missing-audio"
        ]
    );
    let usb_track = |name: &str| usb["tracks"][name].as_str().unwrap().to_string();
    let usb_ids: Vec<String> = (1..=8).map(|k| usb_track(&format!("t{k}"))).collect();
    assert!(!work.join("usb-link").exists() && !work.join("audio/usb-moved").exists());
    assert_eq!(w.quick_check(db, pass), 58);
    let marker = fs::read_to_string(work.join(".rbx-work")).unwrap();
    assert!(
        marker.contains("state=ready")
            && marker.contains("usb_exports=13")
            && marker.contains("adds=18")
            && marker.contains("playlists=19"),
        "{marker}"
    );
    let usb_dir = work.join("usb");
    let verify = tool_json(
        &w.sandboxed(
            TOOL,
            &[
                "usb-verify",
                "--folder",
                usb_dir.to_str().unwrap(),
                "--json",
            ],
        ),
        0,
    );
    assert_eq!(verify["ok"], true, "{verify:#}");
    assert_eq!(verify["tracks"], 6, "{verify:#}");

    // 10. delete.sh: an added track with analysis files and a base track in a
    // playlist and a history session (not one edit.sh edited); then
    // quick-check and readback.
    let gone_added = added
        .iter()
        .find(|t| {
            t["stored_path"]
                .as_str()
                .unwrap()
                .ends_with("click 128.5 bpm.wav")
        })
        .unwrap()["id"]
        .as_str()
        .unwrap();
    let gone_base = base_ids[1].as_str();
    let peer = base_ids[2].as_str();
    let peer_before = w.readback(db, pass, &[gone_base, peer], 0);
    let playlist = peer_before[gone_base]["details"]["playlists"][0].clone();
    assert_eq!(peer_before[peer]["details"]["playlists"][0], playlist);
    let out = w.script(
        "delete.sh",
        &["--work", w_str, "--tool", TOOL, gone_added, gone_base],
    );
    outputs.push(text(&out));
    assert!(out.status.success(), "{}", text(&out));
    let deletes = json(&work.join("reports/delete-report.json"));
    assert_eq!(deletes["ok"], true, "{deletes:#}");
    let removed = &deletes["steps"][1]["outcome"];
    assert_eq!(
        removed["tracks"][1]["playlists"][0], playlist,
        "{removed:#}"
    );
    assert!(!work.join("library/master.db-journal").exists());
    assert_eq!(w.quick_check(db, pass), 56);
    let back = w.readback(db, pass, &[gone_added, gone_base, peer], 2);
    for id in [gone_added, gone_base] {
        assert!(back[id].get("details").is_none(), "{:#}", back[id]);
    }
    assert_eq!(
        back[peer]["details"]["playlists"][0], playlist,
        "the peer stays"
    );
    let marker = fs::read_to_string(work.join(".rbx-work")).unwrap();
    assert!(
        marker.contains("state=ready") && marker.contains("deletes=2"),
        "{marker}"
    );
    // The removed added track's analysis files and audio stay.
    let analysis = removed["tracks"][0]["analysis_path"].as_str().unwrap();
    let dat = work
        .join("library/share")
        .join(analysis.trim_start_matches('/'));
    assert!(dat.is_file(), "{}", dat.display());
    assert!(Path::new(removed["tracks"][0]["local_path"].as_str().unwrap()).is_file());

    // 11. readback and diff against the base: the base's tracks and the added
    // ones, less the two removed; every other table as the base had it, but
    // for the rows the steps may change (cues.sh's rows of the WAV, its
    // loops among them, two of them tombstoned; usb.sh's tracks, playlists,
    // entries and key rows, and nothing an export would write); in the share's artwork tree, the
    // three folders the sets made, the reload track's cover as its add filed
    // it and as its reload filed it again, and nothing else.
    let mut live: Vec<&str> = base_ids.iter().map(String::as_str).collect();
    live.extend(&added_ids);
    live.retain(|id| *id != gone_added && *id != gone_base);
    let back = w.readback(db, pass, &live, 0);
    assert_eq!(back.len(), 46);
    let against = base.join("master.db");
    let diff = tool_json(
        &w.sandboxed(
            TOOL,
            &[
                "diff",
                "--db",
                db,
                "--against",
                against.to_str().unwrap(),
                "--passphrase-file",
                pass,
                "--json",
            ],
        ),
        1,
    );
    let made: Vec<&str> = diff["artwork"]["added"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["path"].as_str().unwrap())
        .collect();
    assert_eq!(made.len(), 15, "{:#}", diff["artwork"]);
    let mut folders: Vec<&str> = made.iter().map(|p| p.rsplit_once('/').unwrap().0).collect();
    folders.dedup();
    assert_eq!(folders.len(), 5, "{made:?}");
    assert!(
        made.iter().all(|p| p.starts_with("/PIONEER/Artwork/")),
        "{made:?}"
    );
    assert_eq!(diff["artwork"]["removed"], serde_json::json!([]));
    assert_eq!(diff["artwork"]["changed"], serde_json::json!([]));
    let tables: BTreeMap<&str, &Value> = diff["tables"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| (t["name"].as_str().unwrap(), t))
        .collect();
    assert_eq!(
        tables.keys().copied().collect::<Vec<_>>(),
        [
            "agentRegistry",
            "djmdAlbum",
            "djmdArtist",
            "djmdContent",
            "djmdCue",
            "djmdGenre",
            "djmdKey",
            "djmdLabel",
            "djmdPlaylist",
            "djmdSongMyTag",
            "djmdSongPlaylist"
        ],
        "{diff:#}"
    );
    for t in tables.values() {
        assert_eq!(t["rows_removed"], serde_json::json!([]), "{t:#}");
        assert_eq!(t["columns_added"], serde_json::json!([]), "{t:#}");
    }
    let keys = |table: &str, part: &str| -> Vec<String> {
        let mut v: Vec<String> = tables[table][part]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| {
                r.get("key")
                    .or_else(|| r.get("ID"))
                    .and_then(Value::as_str)
                    .unwrap()
                    .to_string()
            })
            .collect();
        v.sort();
        v
    };
    let mut want_added: Vec<String> = added_ids.iter().map(ToString::to_string).collect();
    want_added.extend(reload_ids.iter().cloned());
    want_added.extend(usb_ids.iter().cloned());
    want_added.sort();
    assert_eq!(keys("djmdContent", "rows_added"), want_added);
    let mut want_changed = vec![base_ids[0].clone(), gone_base.to_string()];
    want_changed.sort();
    assert_eq!(keys("djmdContent", "rows_changed"), want_changed);
    // edit.sh's names, and the reload tracks' artist, album and genre with
    // the artist and genre the reload set's edits gave.
    for (table, n) in [
        ("djmdArtist", 7),
        ("djmdAlbum", 2),
        ("djmdGenre", 3),
        ("djmdLabel", 1),
    ] {
        assert_eq!(
            tables[table]["rows_added"].as_array().unwrap().len(),
            n,
            "{table}"
        );
    }
    let mut key_rows: Vec<String> = tables["djmdKey"]["rows_added"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["ScaleName"].as_str().unwrap().to_string())
        .collect();
    let mut want_keys: Vec<String> = accept["djmd_key_rows_made"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| k.as_str().unwrap().to_string())
        .collect();
    want_keys.push(other.to_string());
    want_keys.extend(
        usb["djmd_key_rows_made"]
            .as_array()
            .unwrap()
            .iter()
            .map(|k| k.as_str().unwrap().to_string()),
    );
    key_rows.sort();
    want_keys.sort();
    assert_eq!(key_rows, want_keys, "the key track's reload made one row");
    // cues.sh's rows: the base has no cue, so each is new, all of the WAV,
    // the deleted hot cue and 4-beat loop tombstoned; three loops (the two
    // memory loops and the hot loop), each with its end.
    let cue_rows: Vec<(&str, &str)> = tables["djmdCue"]["rows_added"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            (
                r["ContentID"].as_str().unwrap(),
                r["rb_local_deleted"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(cue_rows.len(), 14, "{cue_rows:?}");
    let ends = tables["djmdCue"]["rows_added"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["OutMsec"].is_string())
        .count();
    assert_eq!(ends, 3);
    assert!(cue_rows.iter().all(|(t, _)| *t == wav), "{cue_rows:?}");
    assert_eq!(cue_rows.iter().filter(|(_, d)| *d == "1").count(), 2);
    assert_eq!(tables["djmdCue"]["rows_changed"], serde_json::json!([]));
    // The rows the steps made and took out again: playlist.sh's folder and
    // two playlists with their entries, edit.sh's My Tag rows of the added
    // track; the base track's two My Tags stay. usb.sh's folder and four
    // playlists stay, with their entries but the one its fifth step took
    // out (the last of its first playlist: no other entry renumbered). No
    // other row of these tables changed.
    let rows_made = |table: &str| -> Vec<(String, String)> {
        let mut v: Vec<(String, String)> = tables[table]["rows_added"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| {
                let owner = ["ContentID", "Name"]
                    .iter()
                    .find_map(|c| r[*c].as_str())
                    .unwrap();
                (
                    owner.to_string(),
                    r["rb_local_deleted"].as_str().unwrap().to_string(),
                )
            })
            .collect();
        v.sort();
        v
    };
    let pair = |owner: &str, deleted: &str| (owner.to_string(), deleted.to_string());
    assert_eq!(
        rows_made("djmdPlaylist"),
        [
            pair("rbx-playlist First", "1"),
            pair("rbx-playlist Folder", "1"),
            pair("rbx-playlist Renamed", "1"),
            pair("rbx-usb First", "0"),
            pair("rbx-usb Folder", "0"),
            pair("rbx-usb Fourth", "0"),
            pair("rbx-usb Second", "0"),
            pair("rbx-usb Third", "0")
        ]
    );
    let mut tagged = vec![
        pair(&base_ids[0], "0"),
        pair(&base_ids[0], "0"),
        pair(wav, "1"),
        pair(wav, "1"),
        pair(wav, "1"),
    ];
    tagged.sort();
    assert_eq!(rows_made("djmdSongMyTag"), tagged);
    let mut entered: Vec<(String, String)> = listed.iter().map(|id| pair(id, "1")).collect();
    for (k, deleted) in [
        (1, "0"),
        (2, "0"),
        (3, "1"),
        (2, "0"),
        (4, "0"),
        (6, "0"),
        (7, "0"),
        (8, "0"),
    ] {
        entered.push(pair(&usb_ids[k - 1], deleted));
    }
    entered.sort();
    assert_eq!(rows_made("djmdSongPlaylist"), entered);
    for table in ["djmdPlaylist", "djmdSongMyTag"] {
        assert_eq!(
            tables[table]["rows_changed"],
            serde_json::json!([]),
            "{table}"
        );
    }
    // Only the entries of the one playlist the base track was in: its own,
    // tombstoned, and exactly the ones after it, each one number up.
    let entries = tables["djmdSongPlaylist"]["rows_changed"]
        .as_array()
        .unwrap();
    let number = |c: &Value, side: &str| -> u64 {
        c["columns"]["TrackNo"][side]
            .as_str()
            .unwrap()
            .parse()
            .unwrap()
    };
    let removed_at: u64 = entries
        .iter()
        .find(|c| c["row"]["ContentID"] == gone_base)
        .map(|c| {
            assert_eq!(c["columns"]["rb_local_deleted"]["db"], "1", "{c:#}");
            c["row"]["TrackNo"].as_str().unwrap().parse().unwrap()
        })
        .unwrap();
    let mut moved: Vec<(&str, u64, u64)> = entries
        .iter()
        .filter(|c| c["row"]["ContentID"] != gone_base)
        .map(|c| {
            assert_eq!(c["row"]["PlaylistID"], playlist["id"], "{c:#}");
            (
                c["row"]["ContentID"].as_str().unwrap(),
                number(c, "against"),
                number(c, "db"),
            )
        })
        .collect();
    moved.sort_unstable();
    // Upstream's default shape: the playlist holds its first five tracks
    // in order, so the ones after the removed base track are the next three.
    let after: Vec<(&str, u64, u64)> = (2..5)
        .map(|i| {
            let at = u64::try_from(i).unwrap() + 1;
            (base_ids[i].as_str(), at, at - 1)
        })
        .collect();
    assert_eq!(removed_at, 2, "the removed base track was second");
    assert_eq!(moved, after, "{entries:#?}");
    eprintln!(
        "{}\n{}\n{}\n{}\n{}\n{}\n{}",
        fs::read_to_string(work.join("reports/edit-report.txt")).unwrap(),
        fs::read_to_string(work.join("reports/playlist-report.txt")).unwrap(),
        fs::read_to_string(work.join("reports/artwork-report.txt")).unwrap(),
        fs::read_to_string(work.join("reports/reload-report.txt")).unwrap(),
        fs::read_to_string(work.join("reports/cue-report.txt")).unwrap(),
        fs::read_to_string(work.join("reports/usb-report.txt")).unwrap(),
        fs::read_to_string(work.join("reports/delete-report.txt")).unwrap()
    );

    // Nothing names the live stand-in or the music folder.
    let mut written = texts(&work);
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

    // 12. discard-work; the base stays as made.
    let out = w.script("discard-work.sh", &["--work", w_str]);
    assert!(out.status.success(), "{}", text(&out));
    assert!(!work.exists());
    assert_eq!(snapshot(&base), base_made);

    // Nothing outside the root was written; every run's temp folder is gone.
    assert_eq!(
        watch.events(),
        Vec::<String>::new(),
        "watched {:?}",
        watch.folders
    );
    let after = snapshot_except(&t, Some(&w.root));
    assert_eq!(before, after);
    let left: Vec<_> = fs::read_dir(w.root.join("tmp")).unwrap().collect();
    assert!(left.is_empty(), "{left:?}");
}

/// usb.sh on the empty fixture base, then the same export as a stick's
/// folder: usb.sh on a first working copy (the nine steps); its `usb/`
/// taken with take-stick.sh (copied whole, hidden files and times kept,
/// summed and read-only; the folder taken only read); a second working copy
/// whose `usb/` starts as that copy (`usb.sh --stick`, steps 1 to 5: the
/// export reconciles what another working copy of this library wrote);
/// discard-work of both. Nothing outside the root is written.
#[test]
fn usb_sh_exports_to_a_folder_and_to_a_copy_of_a_stick() {
    let w = world();
    let t = w.tmp.path().canonicalize().unwrap();
    let before = snapshot_except(&t, Some(&w.root));
    let watch = Watch::new(&t, &w.root);
    let base = w.fixture_base("empty");

    let first = w.fixture_work(&base, "usb");
    let marker = fs::read_to_string(first.join(".rbx-work")).unwrap();
    assert!(marker.contains("usb_exports=0\n"), "{marker}");
    let out = w.script(
        "usb.sh",
        &["--work", first.to_str().unwrap(), "--tool", TOOL],
    );
    assert!(out.status.success(), "{}", text(&out));
    let report = json(&first.join("reports/usb-report.json"));
    assert_eq!(report["ok"], true, "{report:#}");
    assert_eq!(report["steps"].as_array().unwrap().len(), 9);
    // Step 7's run ended at finalizing left its journal; the next export
    // recovered it.
    let recovered = json(&first.join("reports/usb-7-export-c.json"));
    assert_eq!(recovered["outcome"]["recovered"], true, "{recovered:#}");
    assert_eq!(recovered["stages"][0], "recovering", "{recovered:#}");
    let skipped = json(&first.join("reports/usb-9-export.json"));
    assert_eq!(
        skipped["outcome"]["skipped"][0]["id"], report["tracks"]["t7"],
        "{skipped:#}"
    );

    // The first copy's usb/ stands in for a stick.
    let stick_src = first.join("usb");
    let src_before = snapshot(&stick_src);
    let out = w.script(
        "take-stick.sh",
        &["--from", stick_src.to_str().unwrap(), "--name", "flow"],
    );
    let stick = ok(&out);
    assert_eq!(stick, w.root.join("sticks/flow"));
    assert_eq!(
        snapshot(&stick_src),
        src_before,
        "the folder taken is only read"
    );
    for (path, s) in snapshot(&stick) {
        assert_eq!(s.5 & 0o222, 0, "{} is writable", path.display());
    }
    let sums = Command::new("sha256sum")
        .args(["--quiet", "-c", "SHA256SUMS"])
        .current_dir(&stick)
        .output()
        .unwrap();
    assert!(sums.status.success(), "{}", text(&sums));
    let taken = json(&stick.join("stick.json"));
    assert_eq!(taken["roots"], serde_json::json!(["PIONEER"]), "{taken:#}");
    let listed = |dir: &Path| -> Vec<(PathBuf, u64, Vec<u8>)> {
        snapshot(dir)
            .into_iter()
            .filter(|(p, _)| p.is_file())
            .map(|(p, s)| (p.strip_prefix(dir).unwrap().to_path_buf(), s.0, s.6))
            .collect()
    };
    assert_eq!(listed(&stick.join("folder")), listed(&stick_src));

    let second = w.fixture_work(&base, "stick");
    let out = w.script(
        "usb.sh",
        &[
            "--work",
            second.to_str().unwrap(),
            "--tool",
            TOOL,
            "--stick",
            "flow",
        ],
    );
    assert!(out.status.success(), "{}", text(&out));
    let report = json(&second.join("reports/usb-report.json"));
    assert_eq!(report["ok"], true, "{report:#}");
    assert_eq!(report["stick"], "flow");
    let steps: Vec<&str> = report["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        steps,
        [
            "empty-folder",
            "same-again",
            "second-playlist",
            "export-track",
            "track-taken-out"
        ]
    );
    let show = json(&second.join("reports/usb-1-show.json"));
    assert_eq!(show["state"], "export", "{show:#}");
    assert_eq!(show["this_library"], true, "{show:#}");
    let exported = json(&second.join("reports/usb-1-export.json"));
    assert_eq!(exported["outcome"]["status"], "exported", "{exported:#}");

    for work in [&first, &second] {
        let out = w.script("discard-work.sh", &["--work", work.to_str().unwrap()]);
        assert!(out.status.success(), "{}", text(&out));
    }
    assert_eq!(
        watch.events(),
        Vec::<String>::new(),
        "watched {:?}",
        watch.folders
    );
    assert_eq!(before, snapshot_except(&t, Some(&w.root)));
    let left: Vec<_> = fs::read_dir(w.root.join("tmp")).unwrap().collect();
    assert!(left.is_empty(), "{left:?}");
}
