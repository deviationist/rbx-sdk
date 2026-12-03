//! The `rbx-tagprobe` command on generated trees: what it walks, what it
//! reports, and that it writes nothing but its report.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU32, Ordering};

use rbx_sdk::testing::id3_raw::{aiff_with_tag, mp3_with_tag, Tag};
use rbx_sdk::testing::{audio_fixture, Fixture};
use serde_json::Value;

/// A scratch folder removed on drop (no `tempfile` dependency in this crate).
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!(
            "rbx-tagprobe-test-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rbx-tagprobe"))
        .args(args)
        .output()
        .unwrap()
}

type Snapshot = Vec<(PathBuf, Vec<u8>, std::time::SystemTime)>;

/// Every entry's path, bytes and mtime (symlinks not followed).
fn snapshot(root: &Path) -> Snapshot {
    fn go(dir: &Path, out: &mut Snapshot) {
        let mut entries: Vec<_> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        entries.sort();
        for path in entries {
            let meta = fs::symlink_metadata(&path).unwrap();
            let content = if meta.is_file() {
                fs::read(&path).unwrap()
            } else {
                Vec::new()
            };
            out.push((path.clone(), content, meta.modified().unwrap()));
            if meta.is_dir() {
                go(&path, out);
            }
        }
    }
    let mut out = Vec::new();
    go(root, &mut out);
    out
}

/// A library-like tree: tagged and untagged files, a hidden file and folder,
/// a leftover temp file, a symlink, a non-audio file.
fn build_tree(root: &Path) {
    mp3_with_tag(
        root,
        "clean.mp3",
        &Tag::new(4).text("TIT2", "a").padding(32),
    )
    .unwrap();
    mp3_with_tag(
        root,
        "v23.mp3",
        &Tag::new(3).text("TIT2", "a").text("TSOP", "b"),
    )
    .unwrap();
    mp3_with_tag(
        root,
        "nul.mp3",
        &Tag::new(4).frame("TIT2", 0, &[0, b'a', 0]),
    )
    .unwrap();
    aiff_with_tag(root, "a.aiff", &Tag::new(3).text("TIT2", "a")).unwrap();
    audio_fixture(root, Fixture::Wav, "a.wav").unwrap();
    fs::write(root.join("cover.jpg"), b"not audio").unwrap();
    fs::write(root.join(".hidden.mp3"), b"hidden").unwrap();
    fs::write(root.join(".rbx-tagwrite-clean.mp3-1-2.tmp"), b"stale").unwrap();
    fs::create_dir(root.join(".hidden-dir")).unwrap();
    audio_fixture(&root.join(".hidden-dir"), Fixture::Mp3, "skipped.mp3").unwrap();
    let sub = root.join("sub");
    fs::create_dir(&sub).unwrap();
    audio_fixture(&sub, Fixture::Flac, "b.flac").unwrap();
    audio_fixture(&sub, Fixture::M4aAac, "b.m4a").unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&sub, root.join("link-to-sub")).unwrap();
        std::os::unix::fs::symlink(root.join("clean.mp3"), root.join("link.mp3")).unwrap();
    }
}

fn report(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn files(report: &Value) -> &Vec<Value> {
    report["files"].as_array().unwrap()
}

fn count_where(report: &Value, pred: impl Fn(&Value) -> bool) -> u64 {
    files(report).iter().filter(|f| pred(f)).count() as u64
}

#[test]
fn a_run_reports_every_audio_file_and_folder_and_the_counts_match_the_entries() {
    let tree = Scratch::new();
    let out_dir = Scratch::new();
    build_tree(tree.path());
    let out = out_dir.path().join("report.json");
    let before = snapshot(tree.path());

    let result = run(&[
        tree.path().to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
        "--label",
        "test",
    ]);
    assert_eq!(result.status.code(), Some(0), "{result:?}");
    assert_eq!(snapshot(tree.path()), before, "the tree is unchanged");

    let r = report(&out);
    assert_eq!(r["version"], 1);
    assert_eq!(r["label"], "test");
    assert_eq!(r["root"], tree.path().to_str().unwrap());
    assert!(r["created"].as_str().unwrap().ends_with('Z'));
    assert!(r["runner"]["uid"].is_u64());
    assert!(r["runner"]["groups"].is_array());

    // Paths are relative; hidden entries and symlinks are not probed.
    let mut names: Vec<_> = files(&r)
        .iter()
        .map(|f| f["path"].as_str().unwrap().to_owned())
        .collect();
    names.sort();
    assert_eq!(
        names,
        [
            "a.aiff",
            "a.wav",
            "clean.mp3",
            "nul.mp3",
            "sub/b.flac",
            "sub/b.m4a",
            "v23.mp3"
        ]
    );
    let mut folders: Vec<_> = r["folders"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["path"].as_str().unwrap().to_owned())
        .collect();
    folders.sort();
    assert_eq!(folders, [".", "sub"]);
    let mut links: Vec<_> = r["symlinks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s.as_str().unwrap().to_owned())
        .collect();
    links.sort();
    assert_eq!(links, ["link-to-sub", "link.mp3"]);

    // The counts equal the entries.
    let c = &r["counts"];
    assert_eq!(c["files_probed"], files(&r).len());
    assert_eq!(c["folders_probed"], 2);
    assert_eq!(c["non_audio_files"], 1);
    assert_eq!(c["symlinks"], 2);
    assert_eq!(c["stale_tagwrite_temps"], 1);
    assert_eq!(c["errors"], 0);
    assert_eq!(c["by_format"]["mp3"], 3);
    assert_eq!(c["by_format"]["aiff"], 1);
    assert_eq!(c["by_format"]["flac"], 1);
    assert_eq!(c["by_tag"]["id3v2.4"], 2);
    assert_eq!(c["by_tag"]["id3v2.3"], 2);
    assert_eq!(c["by_tag"]["unchecked"], 2);
    assert_eq!(c["by_tag"]["vorbis_comments"], 1);
    assert_eq!(
        c["identical"].as_u64().unwrap(),
        count_where(&r, |f| f["fidelity"]["identical"] == true)
    );
    assert_eq!(c["identical"], 2, "clean.mp3 and a.aiff");
    assert_eq!(c["fidelity_checked"], 4);
    assert_eq!(c["by_cause"]["missing_terminator"], 1);
    assert_eq!(c["by_cause"]["v23_writer_dropped"], 1);
    assert_eq!(c["by_cause_and_frame"]["missing_terminator:TIT2"], 1);
    assert_eq!(c["by_cause_and_frame"]["v23_writer_dropped:TSOP"], 1);
    assert_eq!(
        c["owner_is_runner"].as_u64().unwrap(),
        count_where(&r, |f| f["owner_is_runner"] == true)
    );
    assert_eq!(
        c["links_gt_1"].as_u64().unwrap(),
        count_where(&r, |f| f["links"].as_u64().unwrap() > 1)
    );
    assert_eq!(
        c["folders_setgid"].as_u64().unwrap(),
        r["folders"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| f["setgid"] == true)
            .count() as u64
    );

    // The same counts are printed on stdout.
    let printed: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(&printed, c);
}

#[test]
fn an_out_path_inside_the_walked_folder_is_refused() {
    let tree = Scratch::new();
    build_tree(tree.path());
    let before = snapshot(tree.path());
    for out in [
        tree.path().join("report.json"),
        tree.path().join("sub").join("report.json"),
    ] {
        let result = run(&[
            tree.path().to_str().unwrap(),
            "--out",
            out.to_str().unwrap(),
        ]);
        assert_eq!(result.status.code(), Some(30), "{result:?}");
        assert!(!out.exists());
    }
    assert_eq!(snapshot(tree.path()), before);
}

#[test]
fn a_relative_out_path_into_the_folder_is_refused_too() {
    let tree = Scratch::new();
    build_tree(tree.path());
    let result = Command::new(env!("CARGO_BIN_EXE_rbx-tagprobe"))
        .current_dir(tree.path())
        .args([".", "--out", "report.json"])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(30), "{result:?}");
    assert!(!tree.path().join("report.json").exists());
}

#[test]
fn max_files_stops_the_walk_and_says_so() {
    let tree = Scratch::new();
    let out_dir = Scratch::new();
    build_tree(tree.path());
    let out = out_dir.path().join("r.json");
    let result = run(&[
        tree.path().to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
        "--max-files",
        "2",
    ]);
    assert_eq!(result.status.code(), Some(0));
    let r = report(&out);
    assert_eq!(files(&r).len(), 2);
    assert_eq!(r["truncated"], true);
}

#[test]
fn bad_arguments_exit_30() {
    let tree = Scratch::new();
    let out_dir = Scratch::new();
    let out = out_dir.path().join("r.json");
    let folder = tree.path().to_str().unwrap();
    let out_s = out.to_str().unwrap();
    for args in [
        vec![],
        vec![folder],
        vec!["--out", out_s],
        vec![folder, "--out", out_s, "--max-files", "many"],
        vec![folder, "--out", out_s, "--nonsense"],
        vec!["/nonexistent-rbx-tagprobe", "--out", out_s],
    ] {
        let result = run(&args);
        assert_eq!(result.status.code(), Some(30), "{args:?}: {result:?}");
    }
    assert!(!out.exists());
}
