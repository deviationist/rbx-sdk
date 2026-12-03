//! The `rbx-tagprobe` command on generated trees: what it walks, what it
//! reports, which `--out` it refuses, and that it writes nothing but its
//! report.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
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
        set_writable(&self.0, true);
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Makes every file and folder under `root` read-only, or writable again.
fn set_writable(root: &Path, writable: bool) {
    fn go(path: &Path, writable: bool) {
        let Ok(meta) = fs::symlink_metadata(path) else {
            return;
        };
        if meta.is_dir() {
            if writable {
                let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o755));
            }
            if let Ok(entries) = fs::read_dir(path) {
                for entry in entries.flatten() {
                    go(&entry.path(), writable);
                }
            }
            if !writable {
                let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o555));
            }
        } else if meta.is_file() {
            let mode = if writable { 0o644 } else { 0o444 };
            let _ = fs::set_permissions(path, fs::Permissions::from_mode(mode));
        }
    }
    go(root, writable);
}

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rbx-tagprobe"))
        .args(args)
        .output()
        .unwrap()
}

type Snapshot = Vec<(PathBuf, Vec<u8>, std::time::SystemTime)>;

/// The root folder and every entry's path, bytes and mtime (symlinks not
/// followed).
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
    let root_mtime = fs::metadata(root).unwrap().modified().unwrap();
    let mut out = vec![(root.to_path_buf(), Vec::new(), root_mtime)];
    go(root, &mut out);
    out
}

/// A library-like tree: tagged and untagged files, a hidden file and folder,
/// a leftover temp file, symlinks, a non-audio file.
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
    std::os::unix::fs::symlink(&sub, root.join("link-to-sub")).unwrap();
    std::os::unix::fs::symlink(root.join("clean.mp3"), root.join("link.mp3")).unwrap();
}

/// The report's lines.
fn lines(path: &Path) -> Vec<Value> {
    fs::read_to_string(path)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn of_kind<'a>(lines: &'a [Value], kind: &str) -> Vec<&'a Value> {
    lines.iter().filter(|l| l["kind"] == kind).collect()
}

fn paths(entries: &[&Value]) -> Vec<String> {
    let mut out: Vec<String> = entries
        .iter()
        .map(|e| e["path"].as_str().unwrap().to_owned())
        .collect();
    out.sort();
    out
}

fn count_where(files: &[&Value], pred: impl Fn(&Value) -> bool) -> u64 {
    files.iter().filter(|f| pred(f)).count() as u64
}

fn as_str(path: &Path) -> &str {
    path.to_str().unwrap()
}

#[test]
fn a_run_streams_every_audio_file_and_folder_and_the_counts_match_the_entries() {
    let tree = Scratch::new();
    let out_dir = Scratch::new();
    build_tree(tree.path());
    let out = out_dir.path().join("report.jsonl");
    let before = snapshot(tree.path());

    let result = run(&[
        as_str(tree.path()),
        "--out",
        as_str(&out),
        "--label",
        "test",
    ]);
    assert_eq!(result.status.code(), Some(0), "{result:?}");
    assert_eq!(snapshot(tree.path()), before, "the tree is unchanged");

    let all = lines(&out);
    assert_eq!(all[0]["kind"], "header");
    assert_eq!(all[0]["version"], 1);
    assert_eq!(all[0]["label"], "test");
    assert_eq!(all[0]["root"], as_str(tree.path()));
    assert!(all[0]["created"].as_str().unwrap().ends_with('Z'));
    assert!(all[0]["runner"]["uid"].is_u64());
    assert!(all[0]["groups_over_auth_sys_limit"].is_boolean());
    assert_eq!(all.last().unwrap()["kind"], "end");
    assert_eq!(all.last().unwrap()["truncated"], false);

    let files = of_kind(&all, "file");
    let folders = of_kind(&all, "folder");
    let links = of_kind(&all, "symlink");
    assert_eq!(
        paths(&files),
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
    assert_eq!(paths(&folders), [".", "sub"]);
    let mut link_paths: Vec<_> = links.iter().map(|l| l["path"].as_str().unwrap()).collect();
    link_paths.sort_unstable();
    assert_eq!(link_paths, ["link-to-sub", "link.mp3"]);
    // A folder line comes before the file lines of that folder.
    let at = |kind: &str, name: &str| {
        all.iter()
            .position(|l| l["kind"] == kind && l["path"] == name)
            .unwrap()
    };
    assert!(at("folder", ".") < at("file", "clean.mp3"));
    assert!(at("folder", "sub") < at("file", "sub/b.flac"));

    // The counts equal the entries.
    let c = &all.last().unwrap()["counts"];
    assert_eq!(c["files_probed"], files.len());
    assert_eq!(c["folders_probed"], 2);
    assert_eq!(c["non_audio_files"], 1);
    assert_eq!(c["symlinks"], 2);
    assert_eq!(c["stale_tagwrite_temps"], 1);
    assert_eq!(c["errors"], 0);
    assert_eq!(c["stat_errors"], 0);
    assert_eq!(c["by_format"]["mp3"], 3);
    assert_eq!(c["by_tag"]["id3v2.4"], 2);
    assert_eq!(c["by_tag"]["id3v2.3"], 2);
    assert_eq!(c["by_tag"]["unchecked"], 2);
    assert_eq!(c["by_tag"]["vorbis_comments"], 1);
    assert_eq!(c["identical"], 2, "clean.mp3 and a.aiff");
    assert_eq!(
        c["identical"].as_u64().unwrap(),
        count_where(&files, |f| f["fidelity"]["identical"] == true)
    );
    assert_eq!(c["fidelity_checked"], 4);
    assert_eq!(c["upgrade_checked"], 2, "the two v2.3 files");
    assert_eq!(c["by_cause"]["missing_terminator"], 1);
    assert_eq!(c["by_cause"]["v23_writer_dropped"], 1);
    assert_eq!(c["by_cause_and_frame"]["v23_writer_dropped:TSOP"], 1);
    assert_eq!(
        c["owner_is_runner"].as_u64().unwrap(),
        count_where(&files, |f| f["owner_is_runner"] == true)
    );
    assert_eq!(c["foreign_owner"], 0, "the runner made every file");
    assert_eq!(
        c["links_gt_1"].as_u64().unwrap(),
        count_where(&files, |f| f["links"].as_u64().unwrap() > 1)
    );

    // The same counts are printed on stdout.
    let printed: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(&printed, c);
}

#[test]
fn an_existing_plain_report_file_is_replaced() {
    let tree = Scratch::new();
    let out_dir = Scratch::new();
    build_tree(tree.path());
    let out = out_dir.path().join("report.jsonl");
    fs::write(&out, "old\n").unwrap();
    let result = run(&[as_str(tree.path()), "--out", as_str(&out)]);
    assert_eq!(result.status.code(), Some(0));
    assert_eq!(lines(&out)[0]["kind"], "header");
}

#[test]
fn an_out_path_inside_the_walked_folder_is_refused() {
    let tree = Scratch::new();
    build_tree(tree.path());
    let before = snapshot(tree.path());
    // `..` spelling: sub/../report.jsonl is in the folder itself.
    let dotdot = tree.path().join("sub").join("..").join("report.jsonl");
    for out in [
        tree.path().join("report.jsonl"),
        tree.path().join("sub").join("report.jsonl"),
        dotdot,
    ] {
        let result = run(&[as_str(tree.path()), "--out", as_str(&out)]);
        assert_eq!(result.status.code(), Some(30), "{out:?}: {result:?}");
    }
    assert!(!tree.path().join("report.jsonl").exists());
    assert!(!tree.path().join("sub").join("report.jsonl").exists());
    assert_eq!(snapshot(tree.path()), before);
}

#[test]
fn a_relative_out_path_into_the_folder_is_refused_too() {
    let tree = Scratch::new();
    build_tree(tree.path());
    let result = Command::new(env!("CARGO_BIN_EXE_rbx-tagprobe"))
        .current_dir(tree.path())
        .args([".", "--out", "report.jsonl"])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(30), "{result:?}");
    assert!(!tree.path().join("report.jsonl").exists());
}

#[test]
fn an_out_that_is_a_symlink_into_the_folder_is_refused_and_the_target_is_untouched() {
    let tree = Scratch::new();
    let elsewhere = Scratch::new();
    build_tree(tree.path());
    let victim = tree.path().join("victim.txt");
    fs::write(&victim, "keep me").unwrap();
    let before = snapshot(tree.path());
    let link = elsewhere.path().join("r.jsonl");
    std::os::unix::fs::symlink(&victim, &link).unwrap();
    let result = run(&[as_str(tree.path()), "--out", as_str(&link)]);
    assert_eq!(result.status.code(), Some(30), "{result:?}");
    assert_eq!(fs::read_to_string(&victim).unwrap(), "keep me");
    assert_eq!(snapshot(tree.path()), before);
    // A dangling symlink is refused as well: nothing is created through it.
    let dangling = elsewhere.path().join("d.jsonl");
    std::os::unix::fs::symlink(tree.path().join("created-through-link"), &dangling).unwrap();
    let result = run(&[as_str(tree.path()), "--out", as_str(&dangling)]);
    assert_eq!(result.status.code(), Some(30));
    assert!(!tree.path().join("created-through-link").exists());
}

#[test]
fn an_out_that_is_a_hard_link_to_a_file_in_the_folder_is_refused() {
    let tree = Scratch::new();
    let elsewhere = Scratch::new();
    build_tree(tree.path());
    let victim = tree.path().join("victim.txt");
    fs::write(&victim, "keep me").unwrap();
    let link = elsewhere.path().join("r.jsonl");
    // Skip where hard links across the two scratch folders are impossible.
    if fs::hard_link(&victim, &link).is_err() {
        eprintln!("skipped: no hard links across these folders");
        return;
    }
    let before = snapshot(tree.path());
    let result = run(&[as_str(tree.path()), "--out", as_str(&link)]);
    assert_eq!(result.status.code(), Some(30), "{result:?}");
    assert_eq!(fs::read_to_string(&victim).unwrap(), "keep me");
    assert_eq!(snapshot(tree.path()), before);
}

#[test]
fn an_out_in_a_symlinked_directory_that_leads_into_the_folder_is_refused() {
    let tree = Scratch::new();
    let elsewhere = Scratch::new();
    build_tree(tree.path());
    let linked = elsewhere.path().join("dir-link");
    std::os::unix::fs::symlink(tree.path().join("sub"), &linked).unwrap();
    let before = snapshot(tree.path());
    let result = run(&[
        as_str(tree.path()),
        "--out",
        as_str(&linked.join("report.jsonl")),
    ]);
    assert_eq!(result.status.code(), Some(30), "{result:?}");
    assert_eq!(snapshot(tree.path()), before);
    // The folder itself reached through a symlink is the same folder.
    let alias = elsewhere.path().join("alias");
    std::os::unix::fs::symlink(tree.path(), &alias).unwrap();
    let result = run(&[
        as_str(tree.path()),
        "--out",
        as_str(&alias.join("report.jsonl")),
    ]);
    assert_eq!(result.status.code(), Some(30), "{result:?}");
    assert_eq!(snapshot(tree.path()), before);
}

#[test]
fn max_files_stops_the_walk_and_says_so() {
    let tree = Scratch::new();
    let out_dir = Scratch::new();
    build_tree(tree.path());
    let out = out_dir.path().join("r.jsonl");
    let result = run(&[
        as_str(tree.path()),
        "--out",
        as_str(&out),
        "--max-files",
        "2",
    ]);
    assert_eq!(result.status.code(), Some(0));
    let all = lines(&out);
    assert_eq!(of_kind(&all, "file").len(), 2);
    assert_eq!(all.last().unwrap()["truncated"], true);
}

#[test]
fn a_tag_over_the_ceiling_is_counted_and_not_read() {
    let tree = Scratch::new();
    let out_dir = Scratch::new();
    mp3_with_tag(
        tree.path(),
        "big.mp3",
        &Tag::new(4).text("TIT2", "a").padding(4000),
    )
    .unwrap();
    mp3_with_tag(tree.path(), "small.mp3", &Tag::new(4).text("TIT2", "a")).unwrap();
    let out = out_dir.path().join("r.jsonl");
    let result = run(&[
        as_str(tree.path()),
        "--out",
        as_str(&out),
        "--max-tag-bytes",
        "1000",
    ]);
    assert_eq!(result.status.code(), Some(0));
    let all = lines(&out);
    let counts = &all.last().unwrap()["counts"];
    assert_eq!(counts["too_large"], 1);
    assert_eq!(counts["fidelity_checked"], 1);
}

#[test]
fn an_unreadable_folder_and_file_are_recorded_and_the_walk_continues() {
    let tree = Scratch::new();
    let out_dir = Scratch::new();
    build_tree(tree.path());
    let locked = tree.path().join("locked");
    fs::create_dir(&locked).unwrap();
    audio_fixture(&locked, Fixture::Mp3, "inside.mp3").unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    let secret = audio_fixture(tree.path(), Fixture::Mp3, "zz-secret.mp3").unwrap();
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o000)).unwrap();
    let skip = fs::read_dir(&locked).is_ok(); // running as root: modes do not apply
    let out = out_dir.path().join("r.jsonl");
    let result = run(&[as_str(tree.path()), "--out", as_str(&out)]);
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o644)).unwrap();
    if skip {
        eprintln!("skipped: this user can read mode 000");
        return;
    }
    assert_eq!(result.status.code(), Some(0), "{result:?}");
    let all = lines(&out);
    let files = of_kind(&all, "file");
    // The walk went on past both: `sub` comes after `locked` in name order.
    assert!(paths(&files).contains(&"sub/b.flac".to_string()));
    let secret_entry = files
        .iter()
        .find(|f| f["path"] == "zz-secret.mp3")
        .expect("listed with its error");
    assert!(secret_entry["error"]
        .as_str()
        .unwrap()
        .contains("cannot open"));
    let unreadable = of_kind(&all, "unreadable");
    assert!(
        unreadable
            .iter()
            .any(|u| u["message"].as_str().unwrap().starts_with("locked")),
        "{unreadable:?}"
    );
    let counts = &all.last().unwrap()["counts"];
    assert_eq!(counts["errors"], 1);
    assert!(counts["unreadable_entries"].as_u64().unwrap() >= 1);
}

#[test]
fn a_read_only_tree_is_probed_and_left_exactly_as_it_was() {
    let tree = Scratch::new();
    let out_dir = Scratch::new();
    build_tree(tree.path());
    let before = snapshot(tree.path());
    set_writable(tree.path(), false);
    let out = out_dir.path().join("r.jsonl");
    let result = run(&[as_str(tree.path()), "--out", as_str(&out)]);
    set_writable(tree.path(), true);
    assert_eq!(result.status.code(), Some(0), "{result:?}");
    let all = lines(&out);
    assert_eq!(of_kind(&all, "file").len(), 7);
    assert_eq!(all.last().unwrap()["counts"]["errors"], 0);
    assert_eq!(
        snapshot(tree.path()),
        before,
        "bytes and mtimes, root folder included"
    );
}

#[test]
fn bad_arguments_exit_30() {
    let tree = Scratch::new();
    let out_dir = Scratch::new();
    let out = out_dir.path().join("r.jsonl");
    let folder = as_str(tree.path());
    let out_s = as_str(&out);
    for args in [
        vec![],
        vec![folder],
        vec!["--out", out_s],
        vec![folder, "--out", out_s, "--max-files", "many"],
        vec![folder, "--out", out_s, "--max-tag-bytes", "-1"],
        vec![folder, "--out", out_s, "--nonsense"],
        vec!["/nonexistent-rbx-tagprobe", "--out", out_s],
    ] {
        let result = run(&args);
        assert_eq!(result.status.code(), Some(30), "{args:?}: {result:?}");
    }
    assert!(!out.exists());
}
