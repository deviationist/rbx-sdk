//! End-to-end: the real binary on a corpus of generated WAVs in a temp dir.
//! No real audio, no network, no library.
//!
//! Most of the flow (corpus, baseline, compare, fingerprints, exit codes) does
//! not depend on the analysis engine: while `analyze_file` still returns the
//! contract release's stub error, every file is a failed outcome on both
//! sides and the same checks hold. The tests that need real results
//! (`engine_*`) skip with a message until the engine exists and enable
//! themselves after that; nothing needs editing.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, UNIX_EPOCH};

use rbx_sdk::testing::{click_track, tone, write_wav_16};
use rbx_sdk::{
    AnalyzeError, AnalyzeOptions, AudioInfo, FileAnalysis, FileOutcome, Preset, Provenance,
    SCHEMA_VERSION, UPSTREAM_TAG,
};
use serde_json::{json, Value};

const RATE: u32 = 44_100;
const FILES: [&str; 3] = ["a-120.wav", "sub/b-128.wav", "sub/c-tone.wav"];

struct Env {
    _tmp: tempfile::TempDir,
    audio: PathBuf,
    golden: PathBuf,
}

struct Run {
    code: i32,
    out: String,
    err: String,
}

impl Env {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let audio = tmp.path().join("audio");
        let golden = tmp.path().join("golden");
        fs::create_dir_all(audio.join("sub")).unwrap();
        for (name, samples) in [
            (FILES[0], click_track(120.0, 8.0, RATE)),
            (FILES[1], click_track(128.0, 8.0, RATE)),
            (FILES[2], tone(&[220.0, 330.0], 4.0, RATE)),
        ] {
            write_wav_16(&audio.join(name), RATE, 1, &samples).unwrap();
        }
        // Not audio: the scan must skip it.
        fs::write(audio.join("notes.txt"), b"not audio").unwrap();
        Self {
            _tmp: tmp,
            audio,
            golden,
        }
    }

    fn run(&self, args: &[&str]) -> Run {
        let out = Command::new(env!("CARGO_BIN_EXE_rbx-golden"))
            .args(args)
            .env("RBX_GOLDEN_DIR", &self.golden)
            .env("RBX_GOLDEN_AUDIO_ROOT", &self.audio)
            .env_remove("RBX_GOLDEN_MASTER_DB")
            .env_remove("RBX_GOLDEN_PATH_MAP")
            .output()
            .unwrap();
        Run {
            code: out.status.code().unwrap_or(-1),
            out: String::from_utf8_lossy(&out.stdout).into_owned(),
            err: String::from_utf8_lossy(&out.stderr).into_owned(),
        }
    }

    fn baseline_file(&self, set: &str) -> PathBuf {
        self.golden
            .join("baselines")
            .join(UPSTREAM_TAG)
            .join(format!("{set}.json"))
    }

    fn ready(&self) {
        assert_eq!(self.run(&["corpus"]).code, 0);
        assert_eq!(self.run(&["baseline"]).code, 0);
    }
}

fn read(path: &Path) -> Value {
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

fn write(path: &Path, v: &Value) {
    fs::write(path, serde_json::to_string_pretty(v).unwrap()).unwrap();
}

/// False while `analyze_file` is still the contract release's stub.
fn engine_ready() -> bool {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("probe.wav");
    write_wav_16(&wav, RATE, 1, &click_track(120.0, 4.0, RATE)).unwrap();
    !matches!(
        rbx_sdk::analyze_file(&wav, &AnalyzeOptions::default()),
        Err(AnalyzeError::Internal(m)) if m.contains("not implemented")
    )
}

macro_rules! need_engine {
    () => {
        if !engine_ready() {
            eprintln!("SKIPPED: the analysis engine is not implemented yet (the contract release); this test enables itself once it is");
            return;
        }
    };
}

/// A different outcome for the same file: an analysed one becomes a failure and
/// a failure becomes an analysed one, so the file status differs either way.
fn flipped(outcome: &Value) -> Value {
    if outcome["status"] == "analyzed" {
        json!({
            "status": "failed",
            "schema_version": SCHEMA_VERSION,
            "path": outcome["path"],
            "error": {"kind": "internal", "message": "tampered"}
        })
    } else {
        let analysis = FileAnalysis {
            schema_version: SCHEMA_VERSION,
            path: outcome["path"].as_str().unwrap().into(),
            audio: AudioInfo {
                sample_rate: RATE,
                source_channels: 1,
                duration_ms: 8000,
                analyzed_ms: 8000,
                truncated: false,
            },
            provenance: Provenance {
                sdk_version: "tampered".into(),
                upstream_tag: UPSTREAM_TAG.into(),
                preset: Preset::Rekordbox,
                min_bpm: 70.0,
                max_bpm: 180.0,
                high_precision: true,
                max_analysis_secs: 1800.0,
            },
            bpm: None,
            key: None,
            waveform: None,
        };
        serde_json::to_value(FileOutcome::Analyzed(analysis)).unwrap()
    }
}

#[test]
fn corpus_lists_audio_with_fingerprints_and_refuses_to_overwrite() {
    let env = Env::new();
    let first = env.run(&["corpus"]);
    assert_eq!(first.code, 0, "{}", first.err);
    let corpus = read(&env.golden.join("corpus.json"));
    let paths: Vec<_> = corpus["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["path"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(paths, FILES);
    let a = &corpus["entries"][0];
    assert_eq!(
        a["size"].as_u64().unwrap(),
        fs::metadata(env.audio.join(FILES[0])).unwrap().len()
    );
    assert!(a["mtime_ns"].is_i64());
    assert!(a["content_id"].is_null());

    let again = env.run(&["corpus"]);
    assert_eq!(again.code, 30);
    assert!(again.err.contains("--force"), "{}", again.err);
    assert_eq!(env.run(&["corpus", "--force"]).code, 0);
}

#[test]
fn forced_corpus_keeps_content_id_overrides() {
    let env = Env::new();
    env.run(&["corpus"]);
    let path = env.golden.join("corpus.json");
    let mut corpus = read(&path);
    corpus["entries"][1]["content_id"] = json!("777");
    write(&path, &corpus);
    assert_eq!(env.run(&["corpus", "--force"]).code, 0);
    assert_eq!(read(&path)["entries"][1]["content_id"], json!("777"));
}

#[test]
fn baseline_writes_each_set_and_refuses_to_overwrite() {
    let env = Env::new();
    env.run(&["corpus"]);
    let first = env.run(&["baseline"]);
    assert_eq!(first.code, 0, "{}", first.err);
    for set in ["default", "rbxport"] {
        let b = read(&env.baseline_file(set));
        assert_eq!(b["version"], json!(1));
        assert_eq!(b["set"], json!(set));
        assert_eq!(b["upstream_tag"], json!(UPSTREAM_TAG));
        let results = b["results"].as_object().unwrap();
        assert_eq!(results.len(), FILES.len());
        for f in FILES {
            assert!(results[f]["fingerprint"]["size"].as_u64().unwrap() > 0);
            // The outcome names the relative path, never an absolute one.
            assert_eq!(results[f]["outcome"]["path"], json!(f));
        }
    }
    assert_eq!(
        read(&env.baseline_file("default"))["options"]["steps"],
        json!(["bpm", "key", "waveform"])
    );
    assert_eq!(
        read(&env.baseline_file("rbxport"))["options"]["steps"],
        json!(["bpm"])
    );
    assert_eq!(env.run(&["baseline"]).code, 30);
    assert_eq!(env.run(&["baseline", "--set", "default"]).code, 30);
    assert_eq!(
        env.run(&["baseline", "--set", "default", "--force"]).code,
        0
    );
}

#[test]
fn compare_clean_changed_touched_and_missing() {
    let env = Env::new();
    env.ready();

    // Unchanged: clean, and a report is written.
    let clean = env.run(&["compare", "--label", "t"]);
    assert_eq!(clean.code, 0, "{}{}", clean.out, clean.err);
    let reports: Vec<_> = fs::read_dir(env.golden.join("reports"))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert!(
        reports
            .iter()
            .any(|n| n.starts_with("compare-t-") && n.contains(".json")),
        "{reports:?}"
    );

    // Tampered baseline: CHANGED, naming the file and the field.
    let path = env.baseline_file("default");
    let pristine = fs::read_to_string(&path).unwrap();
    let mut b = read(&path);
    let flipped_outcome = flipped(&b["results"][FILES[1]]["outcome"]);
    b["results"][FILES[1]]["outcome"] = flipped_outcome;
    write(&path, &b);
    let changed = env.run(&["compare", "--set", "default"]);
    assert_eq!(changed.code, 10, "{}{}", changed.out, changed.err);
    assert!(changed.out.contains(FILES[1]), "{}", changed.out);
    assert!(changed
        .out
        .contains("file.status outside tolerance on 1 of 3 files"));

    // A touched file is reported by name, left out, and the rest is clean.
    fs::write(&path, pristine).unwrap();
    let touched = env.audio.join(FILES[0]);
    fs::File::options()
        .write(true)
        .open(&touched)
        .unwrap()
        .set_modified(UNIX_EPOCH + Duration::from_secs(1_000_000_000))
        .unwrap();
    let after_touch = env.run(&["compare", "--set", "default"]);
    assert_eq!(
        after_touch.code, 0,
        "{}{}",
        after_touch.out, after_touch.err
    );
    assert!(after_touch
        .out
        .contains("changed on disk since the baseline"));
    assert!(after_touch.out.contains(FILES[0]));
    assert!(!after_touch.out.contains("CHANGED"), "{}", after_touch.out);
    assert!(after_touch.out.contains("compared 2 files"));

    // A removed file is also "changed on disk" (missing), not CHANGED.
    fs::remove_file(env.audio.join(FILES[2])).unwrap();
    let removed = env.run(&["compare", "--set", "default"]);
    assert_eq!(removed.code, 0, "{}{}", removed.out, removed.err);
    assert!(removed.out.contains("missing on disk"));

    // No baseline: configuration error.
    fs::remove_file(&path).unwrap();
    let none = env.run(&["compare", "--set", "default"]);
    assert_eq!(none.code, 30);
    assert!(none.out.contains("no baseline"), "{}", none.out);
    // The other set is still compared, but the overall result is 30.
    assert_eq!(env.run(&["compare"]).code, 30);
}

#[test]
fn compare_with_no_comparable_file_is_a_configuration_error() {
    let env = Env::new();
    env.ready();
    for f in FILES {
        fs::File::options()
            .write(true)
            .open(env.audio.join(f))
            .unwrap()
            .set_modified(UNIX_EPOCH + Duration::from_secs(1_100_000_000))
            .unwrap();
    }
    let r = env.run(&["compare", "--set", "default"]);
    assert_eq!(r.code, 30, "{}{}", r.out, r.err);
    assert!(r.out.contains("no corpus file is comparable"));
}

#[test]
fn compare_without_corpus_or_environment_is_a_configuration_error() {
    let env = Env::new();
    assert_eq!(env.run(&["compare"]).code, 30);
    let out = Command::new(env!("CARGO_BIN_EXE_rbx-golden"))
        .arg("compare")
        .env_remove("RBX_GOLDEN_AUDIO_ROOT")
        .env("RBX_GOLDEN_DIR", &env.golden)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(30));
    assert!(String::from_utf8_lossy(&out.stderr).contains("RBX_GOLDEN_AUDIO_ROOT"));
}

#[test]
fn results_out_and_baseline_file_round_trip() {
    let env = Env::new();
    env.ready();
    let out = env.golden.join("candidate.json");
    let first = env.run(&[
        "compare",
        "--set",
        "default",
        "--results-out",
        out.to_str().unwrap(),
    ]);
    assert_eq!(first.code, 0, "{}{}", first.out, first.err);
    let doc = read(&out);
    assert_eq!(doc["set"], json!("default"));
    assert_eq!(doc["results"].as_object().unwrap().len(), FILES.len());
    let second = env.run(&[
        "compare",
        "--set",
        "default",
        "--baseline-file",
        out.to_str().unwrap(),
    ]);
    assert_eq!(second.code, 0, "{}{}", second.out, second.err);
    // One file name, two sets: refused.
    assert_eq!(
        env.run(&["compare", "--results-out", out.to_str().unwrap()])
            .code,
        30
    );
}

#[test]
fn agree_needs_a_reference_and_scores_against_one() {
    let env = Env::new();
    env.ready();
    let missing = env.run(&["agree"]);
    assert_eq!(missing.code, 30);
    assert!(missing.err.contains("reference"), "{}", missing.err);

    let reference = json!({
        "version": 1,
        "created": "2026-01-01T00:00:00Z",
        "source": "master.db copy",
        "entries": {
            FILES[0]: {"content_id": "1", "matched_by": "name_size", "bpm_x100": 12000, "key": null},
            FILES[1]: {"content_id": "2", "matched_by": "name_size", "bpm_x100": 6400, "key": "Am"},
            FILES[2]: {"unmatched": "missing: no library row matched"}
        }
    });
    write(&env.golden.join("reference.json"), &reference);
    let r = env.run(&["agree", "--label", "t"]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert!(r.out.contains("2 files scored"), "{}", r.out);
    assert!(r.out.contains("1 corpus files have no reference match"));
    let reports: Vec<_> = fs::read_dir(env.golden.join("reports"))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert!(
        reports.iter().any(|n| n.starts_with("agree-t-")),
        "{reports:?}"
    );
}

#[cfg(not(feature = "reference"))]
#[test]
fn reference_without_its_feature_says_so() {
    let env = Env::new();
    let r = env.run(&["reference"]);
    assert_eq!(r.code, 30);
    assert!(r.err.contains("--features reference"), "{}", r.err);
}

#[test]
fn unknown_command_and_flags_are_configuration_errors() {
    let env = Env::new();
    assert_eq!(env.run(&["bogus"]).code, 30);
    assert_eq!(env.run(&["corpus", "--nope"]).code, 30);
    assert_eq!(env.run(&["baseline", "--set", "other"]).code, 30);
}

/// Flips one baseline result so `compare` exits 10.
fn tamper(env: &Env, set: &str) {
    let path = env.baseline_file(set);
    let mut b = read(&path);
    let f = flipped(&b["results"][FILES[1]]["outcome"]);
    b["results"][FILES[1]]["outcome"] = f;
    write(&path, &b);
}

#[test]
fn results_out_is_written_when_compare_exits_10_and_usable_as_a_baseline() {
    let env = Env::new();
    env.ready();
    tamper(&env, "default");
    let out = env.golden.join("res/default.json");
    let r = env.run(&[
        "compare",
        "--set",
        "default",
        "--results-out",
        out.to_str().unwrap(),
    ]);
    assert_eq!(r.code, 10, "{}{}", r.out, r.err);
    let doc = read(&out);
    assert_eq!(doc["set"], json!("default"));
    assert_eq!(doc["results"].as_object().unwrap().len(), FILES.len());
    // The results file is a baseline: the candidate is clean against itself.
    let again = env.run(&[
        "compare",
        "--set",
        "default",
        "--baseline-file",
        out.to_str().unwrap(),
    ]);
    assert_eq!(again.code, 0, "{}{}", again.out, again.err);
    // And the tampered baseline still differs from it.
    assert_eq!(env.run(&["compare", "--set", "default"]).code, 10);
}

#[test]
fn baseline_flag_selects_a_non_pin_tag() {
    let env = Env::new();
    env.ready();
    let pin = env.golden.join("baselines").join(UPSTREAM_TAG);
    let old = env.golden.join("baselines/v0.0.1-old");
    fs::create_dir_all(&old).unwrap();
    for set in ["default", "rbxport"] {
        fs::copy(
            pin.join(format!("{set}.json")),
            old.join(format!("{set}.json")),
        )
        .unwrap();
    }
    fs::remove_dir_all(&pin).unwrap();
    assert_eq!(env.run(&["compare"]).code, 30);
    let r = env.run(&["compare", "--baseline", "v0.0.1-old"]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert_eq!(env.run(&["compare", "--baseline", "v9.9.9"]).code, 30);
    // A tag cannot name a folder outside baselines/.
    assert_eq!(env.run(&["compare", "--baseline", "../x"]).code, 30);
}

#[test]
fn baseline_and_baseline_file_are_alternatives_and_the_set_must_match() {
    let env = Env::new();
    env.ready();
    let default = env.baseline_file("default");
    let both = env.run(&[
        "compare",
        "--baseline",
        "v1",
        "--baseline-file",
        default.to_str().unwrap(),
        "--set",
        "default",
    ]);
    assert_eq!(both.code, 30);
    assert!(both.err.contains("alternatives"), "{}", both.err);
    let wrong = env.run(&[
        "compare",
        "--set",
        "rbxport",
        "--baseline-file",
        default.to_str().unwrap(),
    ]);
    assert_eq!(wrong.code, 30, "{}{}", wrong.out, wrong.err);
    assert!(
        wrong.out.contains("is a baseline of set `default`"),
        "{}",
        wrong.out
    );
    assert!(!wrong.out.contains("CHANGED"));
}

#[test]
fn reports_are_per_set_and_labels_cannot_escape_the_reports_folder() {
    let env = Env::new();
    env.ready();
    for set in ["default", "rbxport"] {
        let r = env.run(&["compare", "--set", set, "--label", "canary"]);
        assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    }
    let names: Vec<_> = fs::read_dir(env.golden.join("reports"))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert!(
        names
            .iter()
            .any(|n| n.starts_with("compare-canary-default-")),
        "{names:?}"
    );
    assert!(
        names
            .iter()
            .any(|n| n.starts_with("compare-canary-rbxport-")),
        "{names:?}"
    );

    let r = env.run(&["compare", "--set", "default", "--label", "../../evil/x"]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    let line = r.out.lines().find(|l| l.starts_with("report: ")).unwrap();
    let written = Path::new(line.trim_start_matches("report: "));
    assert_eq!(written.parent().unwrap(), env.golden.join("reports"));
    assert!(written.is_file());
    assert!(!env.golden.parent().unwrap().join("evil").exists());
}

#[cfg(unix)]
#[test]
fn corpus_skips_symlinked_files() {
    let env = Env::new();
    std::os::unix::fs::symlink(env.audio.join(FILES[0]), env.audio.join("link.wav")).unwrap();
    assert_eq!(env.run(&["corpus"]).code, 0);
    let corpus = read(&env.golden.join("corpus.json"));
    assert_eq!(corpus["entries"].as_array().unwrap().len(), FILES.len());
}

// Needs the real engine: skipped with a message until it exists.

#[test]
fn engine_baseline_holds_analysed_results_and_a_change_is_caught_by_field() {
    need_engine!();
    let env = Env::new();
    env.ready();
    let path = env.baseline_file("default");
    let mut b = read(&path);
    let one = &b["results"][FILES[0]]["outcome"];
    assert_eq!(one["status"], json!("analyzed"), "{one}");
    assert!((one["bpm"]["bpm"].as_f64().unwrap() - 120.0).abs() < 1.0);

    // Move the baseline BPM: outside tolerance, reported per field.
    let moved = b["results"][FILES[0]]["outcome"]["bpm"]["bpm"]
        .as_f64()
        .unwrap()
        + 0.5;
    b["results"][FILES[0]]["outcome"]["bpm"]["bpm"] = json!(moved);
    write(&path, &b);
    let r = env.run(&["compare", "--set", "default"]);
    assert_eq!(r.code, 10, "{}{}", r.out, r.err);
    assert!(
        r.out.contains("bpm.bpm outside tolerance on 1 of 3 files"),
        "{}",
        r.out
    );
}

#[test]
fn engine_agree_scores_real_output() {
    need_engine!();
    let env = Env::new();
    env.ready();
    let reference = json!({
        "version": 1,
        "created": "2026-01-01T00:00:00Z",
        "source": "master.db copy",
        "entries": {
            FILES[0]: {"content_id": "1", "matched_by": "name_size", "bpm_x100": 12000, "key": null}
        }
    });
    write(&env.golden.join("reference.json"), &reference);
    let r = env.run(&["agree"]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert!(r.out.contains("1 agree"), "{}", r.out);
}

// ---------------------------------------------------------------- library set

use rbx_sdk::testing::{fixture_library, LibrarySpec, FIXTURE_PASSPHRASE};
use rbx_sdk::{LibraryCopy, LibraryError, LibraryOptions};

/// False while `LibraryCopy::open` is still the contract release's stub.
fn library_ready() -> bool {
    let dir = tempfile::tempdir().unwrap();
    let master = fixture_library(dir.path(), &LibrarySpec::default()).unwrap();
    let options = LibraryOptions {
        passphrase: Some(FIXTURE_PASSPHRASE.into()),
        ..LibraryOptions::default()
    };
    !matches!(
        LibraryCopy::open(&master, &options),
        Err(LibraryError::Internal(m)) if m.contains("not implemented")
    )
}

macro_rules! need_library {
    () => {
        if !library_ready() {
            eprintln!("SKIPPED: the SDK's library reads are not implemented yet (the contract release); this test enables itself once they are");
            return;
        }
    };
}

impl Env {
    /// `run` with a fixture library (and its passphrase) in the environment.
    fn run_lib(&self, master: &Path, map: Option<&str>, args: &[&str]) -> Run {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_rbx-golden"));
        cmd.args(args)
            .env("RBX_GOLDEN_DIR", &self.golden)
            .env("RBX_GOLDEN_AUDIO_ROOT", &self.audio)
            .env("RBX_GOLDEN_MASTER_DB", master)
            .env("RBX_GOLDEN_PASSPHRASE", FIXTURE_PASSPHRASE)
            .env_remove("RBX_GOLDEN_PATH_MAP");
        if let Some(m) = map {
            cmd.env("RBX_GOLDEN_PATH_MAP", m);
        }
        let out = cmd.output().unwrap();
        Run {
            code: out.status.code().unwrap_or(-1),
            out: String::from_utf8_lossy(&out.stdout).into_owned(),
            err: String::from_utf8_lossy(&out.stderr).into_owned(),
        }
    }
}

fn fixture_master(env: &Env) -> PathBuf {
    let dir = env.golden.parent().unwrap().join("lib");
    fs::create_dir_all(&dir).unwrap();
    fixture_library(&dir, &LibrarySpec::default()).unwrap()
}

#[test]
fn baseline_without_the_library_variable_skips_the_library_set() {
    let env = Env::new();
    env.run(&["corpus"]);
    let r = env.run(&["baseline"]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert!(
        r.out
            .contains("library: skipped, RBX_GOLDEN_MASTER_DB not set"),
        "{}",
        r.out
    );
    assert!(!env.baseline_file("library").exists());
    // Asking for it by name without the variable is a configuration error.
    let named = env.run(&["baseline", "--set", "library"]);
    assert_eq!(named.code, 30);
    assert!(named.err.contains("RBX_GOLDEN_MASTER_DB"), "{}", named.err);
}

#[test]
fn compare_lists_an_unbaselined_library_and_keeps_the_exit_code() {
    let env = Env::new();
    env.ready();
    let r = env.run(&["compare", "--label", "nolib"]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert!(
        r.out.contains("compare [library]: not baselined"),
        "{}",
        r.out
    );
    let reports = env.golden.join("reports");
    let name = fs::read_dir(&reports)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .find(|n| n.starts_with("compare-nolib-"))
        .unwrap();
    assert_eq!(
        read(&reports.join(name))["not_baselined"],
        json!(["library"])
    );
    // Asking for it by name is different: no baseline is a configuration error.
    let named = env.run(&["compare", "--set", "library"]);
    assert_eq!(named.code, 30);
    assert!(named.out.contains("no baseline"), "{}", named.out);
}

#[test]
fn a_bad_path_map_names_its_variable() {
    let env = Env::new();
    let dummy = env.golden.parent().unwrap().join("dummy.db");
    fs::write(&dummy, b"not a library").unwrap();
    let r = env.run_lib(&dummy, Some("nonsense"), &["baseline", "--set", "library"]);
    assert_eq!(r.code, 30);
    assert!(
        r.err.contains("RBX_GOLDEN_PATH_MAP: path map: "),
        "{}",
        r.err
    );
    assert!(!env.baseline_file("library").exists());
}

#[test]
fn library_set_needs_no_corpus_and_a_missing_copy_is_a_configuration_error() {
    let env = Env::new();
    // No corpus is needed for the library set alone.
    let missing = env.golden.parent().unwrap().join("does-not-exist.db");
    let r = env.run_lib(&missing, None, &["baseline", "--set", "library"]);
    assert_eq!(r.code, 30);
    assert!(r.err.contains("is not a file"), "{}", r.err);
    assert!(!r.err.contains("corpus"), "{}", r.err);
}

#[test]
fn library_baseline_compare_and_change_detection() {
    need_library!();
    let env = Env::new();
    let master = fixture_master(&env);
    let map = "/library-prefix=/local";

    let made = env.run_lib(&master, Some(map), &["baseline", "--set", "library"]);
    assert_eq!(made.code, 0, "{}{}", made.out, made.err);
    let file = env.baseline_file("library");
    let doc = read(&file);
    assert_eq!(doc["version"], json!(1));
    assert_eq!(doc["set"], json!("library"));
    assert_eq!(doc["upstream_tag"], json!(UPSTREAM_TAG));
    assert_eq!(doc["path_map"], json!(map));
    assert!(doc["source"]["size"].as_u64().unwrap() > 0);
    assert!(doc["source"]["wal"].is_null());
    assert_eq!(doc["tracks"].as_object().unwrap().len(), 12);
    assert!(doc["playlists"].as_array().unwrap().len() >= 6);
    assert!(doc["histories"].as_array().unwrap().len() > 1);
    // Smart playlists keep their node, with no member ids.
    let smart = doc["playlists"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["kind"] == "smart")
        .unwrap();
    assert!(smart.get("track_ids").is_none());

    // Existing file: --force needed.
    let again = env.run_lib(&master, Some(map), &["baseline", "--set", "library"]);
    assert_eq!(again.code, 30);
    assert!(again.err.contains("--force"), "{}", again.err);

    let clean = env.run_lib(&master, Some(map), &["compare", "--set", "library"]);
    assert_eq!(clean.code, 0, "{}{}", clean.out, clean.err);
    assert!(clean.out.contains("compared 12 tracks"), "{}", clean.out);

    // Tampered track title: CHANGED, naming the id and the field.
    let pristine = fs::read_to_string(&file).unwrap();
    let mut b = read(&file);
    let id = b["tracks"]
        .as_object()
        .unwrap()
        .keys()
        .next()
        .unwrap()
        .clone();
    b["tracks"][&id]["title"] = json!("Tampered");
    write(&file, &b);
    let changed = env.run_lib(&master, Some(map), &["compare", "--set", "library"]);
    assert_eq!(changed.code, 10, "{}{}", changed.out, changed.err);
    assert!(
        changed.out.contains(&format!("track {id} ")),
        "{}",
        changed.out
    );
    assert!(changed.out.contains("track.title"), "{}", changed.out);
    fs::write(&file, &pristine).unwrap();

    // A playlist's member ids moved, and a track dropped from the baseline.
    let mut b = read(&file);
    let playlist = b["playlists"]
        .as_array()
        .unwrap()
        .iter()
        .position(|n| {
            n["kind"] == "playlist" && n["track_ids"].as_array().is_some_and(|t| !t.is_empty())
        })
        .unwrap();
    b["playlists"][playlist]["track_ids"] = json!(["x"]);
    b["tracks"].as_object_mut().unwrap().remove(&id);
    write(&file, &b);
    let moved = env.run_lib(&master, Some(map), &["compare", "--set", "library"]);
    assert_eq!(moved.code, 10, "{}{}", moved.out, moved.err);
    assert!(moved.out.contains("playlist.track_ids"), "{}", moved.out);
    assert!(moved.out.contains("track.extra"), "{}", moved.out);
    fs::write(&file, &pristine).unwrap();

    // Another path map: configuration error, not CHANGED.
    let other = env.run_lib(
        &master,
        Some("/library-prefix=/elsewhere"),
        &["compare", "--set", "library"],
    );
    assert_eq!(other.code, 30, "{}{}", other.out, other.err);
    assert!(other.out.contains("RBX_GOLDEN_PATH_MAP"), "{}", other.out);
    assert!(!other.out.contains("CHANGED"));

    // The copy changed (same bytes, new mtime): re-baseline, exit 30.
    fs::File::options()
        .write(true)
        .open(&master)
        .unwrap()
        .set_modified(UNIX_EPOCH + Duration::from_secs(1_000_000_000))
        .unwrap();
    let stale = env.run_lib(&master, Some(map), &["compare", "--set", "library"]);
    assert_eq!(stale.code, 30, "{}{}", stale.out, stale.err);
    assert!(
        stale
            .out
            .contains("the master.db copy changed since the baseline: re-baseline the library set"),
        "{}",
        stale.out
    );
}

/// `mapped` is not compared: a baseline written by SDK 0.2.0 (no such key)
/// and one that has the key on every track both compare clean against the
/// same library, and a real change beside the key is still CHANGED.
#[test]
fn library_compare_ignores_mapped_and_still_sees_a_real_change() {
    need_library!();
    let env = Env::new();
    let master = fixture_master(&env);
    let map = "/library-prefix=/local";
    let compare = || env.run_lib(&master, Some(map), &["compare", "--set", "library"]);
    let made = env.run_lib(&master, Some(map), &["baseline", "--set", "library"]);
    assert_eq!(made.code, 0, "{}{}", made.out, made.err);
    let file = env.baseline_file("library");
    assert_eq!(read(&file)["tracks"].as_object().unwrap().len(), 12);

    let set_mapped = |value: Option<Value>| {
        let mut b = read(&file);
        for (_, track) in b["tracks"].as_object_mut().unwrap() {
            let track = track.as_object_mut().unwrap();
            match &value {
                Some(v) => track.insert("mapped".into(), v.clone()),
                None => track.remove("mapped"),
            };
        }
        write(&file, &b);
        b
    };

    // A 0.2.0-shaped file: no track has the key.
    let old = set_mapped(None);
    assert!(old["tracks"]
        .as_object()
        .unwrap()
        .values()
        .all(|t| t.get("mapped").is_none()));
    assert_eq!(old["version"], json!(1));
    let clean = compare();
    assert_eq!(clean.code, 0, "{}{}", clean.out, clean.err);
    assert!(clean.out.contains("compared 12 tracks"), "{}", clean.out);

    // Every track says `mapped`, true or false: still clean.
    for flag in [true, false] {
        set_mapped(Some(json!(flag)));
        let r = compare();
        assert_eq!(r.code, 0, "mapped {flag}: {}{}", r.out, r.err);
        assert!(!r.out.contains("mapped"), "{}", r.out);
    }

    // A real change beside the key: CHANGED, naming that field only.
    let mut b = set_mapped(Some(json!(true)));
    let id = b["tracks"]
        .as_object()
        .unwrap()
        .keys()
        .next()
        .unwrap()
        .clone();
    b["tracks"][&id]["bpm_x100"] = json!(1);
    write(&file, &b);
    let changed = compare();
    assert_eq!(changed.code, 10, "{}{}", changed.out, changed.err);
    assert!(
        changed.out.contains(&format!("track {id} ")),
        "{}",
        changed.out
    );
    assert!(changed.out.contains("track.bpm_x100"), "{}", changed.out);
    assert!(!changed.out.contains("track.mapped"), "{}", changed.out);
}

#[test]
fn library_joins_the_unqualified_baseline_and_compare() {
    need_library!();
    let env = Env::new();
    let master = fixture_master(&env);
    assert_eq!(env.run(&["corpus"]).code, 0);
    let made = env.run_lib(&master, None, &["baseline"]);
    assert_eq!(made.code, 0, "{}{}", made.out, made.err);
    for set in ["default", "rbxport", "library"] {
        assert!(env.baseline_file(set).is_file(), "{set}");
    }
    let r = env.run_lib(&master, None, &["compare"]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert!(r.out.contains("compare [library]"), "{}", r.out);
    // Without the variable, the unqualified compare cannot read the library.
    assert_eq!(env.run(&["compare"]).code, 30);
}

#[test]
fn library_results_out_and_baseline_file_round_trip() {
    need_library!();
    let env = Env::new();
    let master = fixture_master(&env);
    let out = env.golden.join("candidate-library.json");
    let made = env.run_lib(&master, None, &["baseline", "--set", "library"]);
    assert_eq!(made.code, 0, "{}{}", made.out, made.err);
    let file = env.baseline_file("library");
    let mut b = read(&file);
    let id = b["tracks"]
        .as_object()
        .unwrap()
        .keys()
        .next()
        .unwrap()
        .clone();
    b["tracks"][&id]["title"] = json!("Tampered");
    write(&file, &b);
    let r = env.run_lib(
        &master,
        None,
        &[
            "compare",
            "--set",
            "library",
            "--results-out",
            out.to_str().unwrap(),
        ],
    );
    assert_eq!(r.code, 10, "{}{}", r.out, r.err);
    let doc = read(&out);
    assert_eq!(doc["set"], json!("library"));
    assert_ne!(doc["tracks"][&id]["title"], json!("Tampered"));
    let again = env.run_lib(
        &master,
        None,
        &[
            "compare",
            "--set",
            "library",
            "--baseline-file",
            out.to_str().unwrap(),
        ],
    );
    assert_eq!(again.code, 0, "{}{}", again.out, again.err);
}

#[test]
fn library_baseline_leaves_the_given_copy_alone() {
    need_library!();
    let env = Env::new();
    let master = fixture_master(&env);
    let before = fs::read(&master).unwrap();
    let mtime = fs::metadata(&master).unwrap().modified().unwrap();
    assert_eq!(
        env.run_lib(&master, None, &["baseline", "--set", "library"])
            .code,
        0
    );
    assert_eq!(fs::read(&master).unwrap(), before);
    assert_eq!(fs::metadata(&master).unwrap().modified().unwrap(), mtime);
}

#[test]
fn baseline_will_not_silently_drop_an_existing_library_baseline() {
    let env = Env::new();
    env.run(&["corpus"]);
    // A library baseline for an older pin.
    let old = env.golden.join("baselines/v0.0.1-old");
    fs::create_dir_all(&old).unwrap();
    fs::write(old.join("library.json"), b"{}").unwrap();
    let r = env.run(&["baseline"]);
    assert_eq!(r.code, 30, "{}{}", r.out, r.err);
    assert!(
        r.err.contains("RBX_GOLDEN_MASTER_DB is not set"),
        "{}",
        r.err
    );
    assert!(r.err.contains("is a library baseline"), "{}", r.err);
    assert!(
        !env.baseline_file("default").exists(),
        "nothing was written"
    );
    // Naming the analysis sets leaves the library out on purpose.
    assert_eq!(env.run(&["baseline", "--set", "default"]).code, 0);
    assert_eq!(env.run(&["baseline", "--set", "rbxport"]).code, 0);
}

#[test]
fn a_wal_beside_the_copy_that_the_baseline_did_not_have_is_exit_30() {
    need_library!();
    let env = Env::new();
    let master = fixture_master(&env);
    let made = env.run_lib(&master, None, &["baseline", "--set", "library"]);
    assert_eq!(made.code, 0, "{}{}", made.out, made.err);
    let mut wal = master.clone().into_os_string();
    wal.push("-wal");
    fs::write(&wal, b"").unwrap();
    let r = env.run_lib(&master, None, &["compare", "--set", "library"]);
    assert_eq!(r.code, 30, "{}{}", r.out, r.err);
    assert!(
        r.out
            .contains("the master.db copy changed since the baseline"),
        "{}",
        r.out
    );
    assert!(r.out.contains("no wal"), "{}", r.out);
}
