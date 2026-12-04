//! `source-check` on temp folders: what a base's source may have beside it,
//! the settle time, the installed library; and that it writes nothing.
#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::path::Path;
use std::process::Command;

use rbx_sdk::testing::{fixture_library, installed_options_json, LibrarySpec};
use serde_json::Value;

const TOOL: &str = env!("CARGO_BIN_EXE_rbx-addtrack");

fn check(db: &Path, settle: &str, suffixes: &str, env: &[(&str, &Path)]) -> (i32, Value) {
    let mut cmd = Command::new(TOOL);
    cmd.args(["source-check", "--db"]).arg(db).args([
        "--settle-secs",
        settle,
        "--partial-suffixes",
        suffixes,
        "--json",
    ]);
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().unwrap();
    let json = serde_json::from_slice(&out.stdout).unwrap_or(Value::Null);
    (out.status.code().unwrap(), json)
}

fn codes(v: &Value) -> Vec<String> {
    v["problems"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["code"].as_str().unwrap().to_string())
        .collect()
}

/// A folder with a `master.db` (any bytes: the file is never opened as a
/// database) and the given files beside it.
fn folder(beside: &[(&str, &[u8])]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("master.db"), b"SQLite format 3\0 bytes").unwrap();
    for (name, bytes) in beside {
        fs::write(dir.path().join(name), bytes).unwrap();
    }
    dir
}

#[test]
fn an_empty_wal_and_a_shm_are_reported_and_accepted() {
    let dir = folder(&[("master.db-wal", b""), ("master.db-shm", &[0; 64])]);
    let db = dir.path().join("master.db");
    let (code, v) = check(&db, "0", "none", &[]);
    assert_eq!(code, 0, "{v:#}");
    assert_eq!(v["ok"], true);
    assert_eq!(v["notes"].as_array().unwrap().len(), 2);
    let companions = v["companions"].as_object().unwrap();
    assert_eq!(companions["-wal"]["size"], 0);
    assert_eq!(companions["-shm"]["size"], 64);
    assert_eq!(v["file"]["links"], 1);
    assert_eq!(v["sha256"].as_str().unwrap().len(), 64);
}

#[test]
fn a_library_in_use_or_a_changing_file_is_refused() {
    for (beside, suffixes, code) in [
        (
            &[("master.db-wal", &b"wal frames"[..])][..],
            "none",
            "wal_not_empty",
        ),
        (&[("master.db-journal", &b""[..])][..], "none", "journal"),
        (
            &[("masterPlaylists6.xml", &b"<x/>"[..])][..],
            "none",
            "rekordbox_files",
        ),
        (
            &[("master.db.tmp-sync", &b""[..])][..],
            ".tmp-sync",
            "partial_file",
        ),
    ] {
        let dir = folder(beside);
        let (exit, v) = check(&dir.path().join("master.db"), "0", suffixes, &[]);
        assert_eq!(exit, 1, "{beside:?}: {v:#}");
        assert_eq!(codes(&v), [code], "{beside:?}");
    }
    let dir = folder(&[]);
    fs::create_dir(dir.path().join("share")).unwrap();
    let (exit, v) = check(&dir.path().join("master.db"), "0", "none", &[]);
    assert_eq!((exit, codes(&v)), (1, vec!["share_folder".to_string()]));
    // Just written: not settled by ctime.
    let dir = folder(&[]);
    let (exit, v) = check(&dir.path().join("master.db"), "3600", "none", &[]);
    assert_eq!((exit, codes(&v)), (1, vec!["not_settled".to_string()]));
}

#[test]
fn the_installed_library_is_never_a_source() {
    let dir = tempfile::tempdir().unwrap();
    let db = fixture_library(dir.path(), &LibrarySpec::default()).unwrap();
    if dir.path().join("share").exists() {
        fs::remove_dir_all(dir.path().join("share")).unwrap();
    }
    let options = tempfile::tempdir().unwrap();
    let json = installed_options_json(options.path(), &db).unwrap();
    // Upstream's detection reads RBXPORT_OPTIONS (the tool itself reads no
    // variable): here it names the fixture as the installed library.
    let (exit, v) = check(&db, "0", "none", &[("RBXPORT_OPTIONS", &json)]);
    assert_eq!(exit, 1, "{v:#}");
    assert!(
        codes(&v).contains(&"installed_library".to_string()),
        "{v:#}"
    );
}

#[test]
fn bad_flags_fail_and_nothing_is_written() {
    let dir = folder(&[]);
    let db = dir.path().join("master.db");
    let before: Vec<_> = fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    for args in [
        &[
            "source-check",
            "--settle-secs",
            "0",
            "--partial-suffixes",
            "none",
        ][..],
        &["source-check", "--db", "x", "--partial-suffixes", ""][..],
        &[
            "source-check",
            "--db",
            "x",
            "--settle-secs",
            "0",
            "--partial-suffixes",
            "a::b",
        ][..],
        &["add", "--db", "x", "--settle-secs", "0"][..],
    ] {
        let out = Command::new(TOOL).args(args).output().unwrap();
        assert_ne!(out.status.code(), Some(0), "{args:?}");
    }
    let (code, _) = check(&db, "0", "none", &[]);
    assert_eq!(code, 0);
    let after: Vec<_> = fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(before, after);
}
