//! Runs the built helper on generated files (the SDK's `testing` module).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::Path;
use std::process::{Command, Output};

use rbx_sdk::testing::{click_track, write_wav_16};

fn helper(args: &[&std::ffi::OsStr]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rbx-analyze"))
        .args(args)
        .output()
        .unwrap()
}

fn wav(dir: &Path, name: &str, bpm: f64) -> std::path::PathBuf {
    let p = dir.join(name);
    write_wav_16(&p, 22_050, 1, &click_track(bpm, 24.0, 22_050)).unwrap();
    p
}

fn lines(out: &Output) -> Vec<serde_json::Value> {
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

#[test]
fn one_json_line_per_file_with_bpm_only() {
    let dir = tempfile::tempdir().unwrap();
    let a = wav(dir.path(), "a.wav", 124.0);
    let b = wav(dir.path(), "b.wav", 100.0);
    let out = helper(&[a.as_os_str(), b.as_os_str()]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v = lines(&out);
    assert_eq!(v.len(), 2);
    for (line, want) in v.iter().zip([124.0, 100.0]) {
        assert_eq!(line["status"], "analyzed");
        assert_eq!(line["bpm"]["status"], "ok");
        assert!(line.get("key").is_none() && line.get("waveform").is_none());
        assert_eq!(line["provenance"]["preset"], "rekordbox");
        let got = line["bpm"]["bpm"].as_f64().unwrap();
        assert!((got - want).abs() < 1.0, "want {want}, got {got}");
    }
    assert_eq!(v[0]["path"], a.to_string_lossy().as_ref());
}

#[test]
fn steps_flag_passes_through() {
    let dir = tempfile::tempdir().unwrap();
    let a = wav(dir.path(), "a.wav", 120.0);
    let out = helper(&["--steps".as_ref(), "bpm,key".as_ref(), a.as_os_str()]);
    assert!(out.status.success());
    let v = lines(&out);
    assert!(v[0].get("key").is_some());
}

#[test]
fn undecodable_file_exits_1_with_one_stderr_line_and_others_still_run() {
    let dir = tempfile::tempdir().unwrap();
    let bad = dir.path().join("bad.wav");
    std::fs::write(&bad, b"not audio at all").unwrap();
    let good = wav(dir.path(), "good.wav", 120.0);
    let out = helper(&[bad.as_os_str(), good.as_os_str()]);
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(err.lines().count(), 1, "{err}");
    assert!(err.contains("bad.wav"));
    let v = lines(&out);
    assert_eq!(v[0]["status"], "failed");
    assert_eq!(v[1]["status"], "analyzed");
}

#[test]
fn missing_file_fails_like_a_bad_one() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("nope.wav");
    let out = helper(&[missing.as_os_str()]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(lines(&out)[0]["status"], "failed");
}

#[test]
fn usage_errors_exit_2_and_print_no_json() {
    for args in [
        vec![],
        vec!["--steps"],
        vec!["--steps", "nonsense", "x.wav"],
        vec!["--bogus", "x.wav"],
        vec!["--preset", "nope", "x.wav"],
    ] {
        let os: Vec<&std::ffi::OsStr> = args.iter().map(std::ffi::OsStr::new).collect();
        let out = helper(&os);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(out.stdout.is_empty(), "{args:?}");
        assert!(!out.stderr.is_empty(), "{args:?}");
    }
}

#[test]
fn version_names_helper_sdk_and_upstream() {
    let out = helper(&["--version".as_ref()]);
    assert!(out.status.success());
    let s = String::from_utf8_lossy(&out.stdout);
    assert_eq!(s.lines().count(), 1);
    assert!(s.starts_with("rbx-analyze "), "{s}");
    assert!(
        s.contains(&format!("rbx-sdk {}", rbx_sdk::SDK_VERSION)),
        "{s}"
    );
    assert!(
        s.contains(&format!("upstream {}", rbx_sdk::UPSTREAM_TAG)),
        "{s}"
    );
}
