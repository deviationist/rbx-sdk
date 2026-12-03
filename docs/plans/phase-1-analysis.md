# Phase 1: analysis, compute only

Status: proposed, revised 2026-12-02 after critic review and operator
decisions. Base branch: `main`. Slug: `phase-1-analysis`.
Companion plan in the CLI repo: `rb-cli/docs/plans/phase-1-analyze.md`.

## Goal

A Rust library that takes audio files and returns, as stable serde types, the
analysis rbxport's `rbl-*` crates compute, in three steps: **`bpm`** (BPM and
beat grid together), **`key`**, and **`waveform`**. Each step can be asked for
alone or in any combination, and a file is decoded once however many steps
run. The first job it serves: BPM and key for audio files that have not
reached Rekordbox yet.

Around it, the machinery that keeps the upstream pin honest: a mirror sync, a
canary that builds and golden-tests newer upstream releases, and a bump
script.

## Non-goals (phase 1)

- No library reads or writes. Nothing touches `master.db`, ANLZ files or tags.
  The only exception is the dev-only golden tool's `reference` command, which
  reads a **copy** of a `master.db` (see S3). The core crate does not depend on
  `rbl-db`.
- No persistence of results: the caller gets values back and decides what to
  keep.
- No daemon, no network service, no parallelism across files (memory, see
  risks). One file's steps do run on several threads, as upstream does.
- No phrase and no vocal detection. Upstream's `phrase.rs` and `vocal.rs` are
  stubs at v1.11.0 (both always return `None`). Revisit when upstream
  implements them.
- No CI (see *The merge gate*).
- No CLI. That is `rb-cli`, which depends on this crate by tag.

## Decisions recorded

| Question | Decision |
|---|---|
| Default preset | `rekordbox` (one constant tempo), as upstream's own export of loose files uses. `rbxport` is available and has its own golden baseline. |
| Phrase, vocal | Not in phase 1 (stubs upstream). |
| CI | None in either repo. The gate is a local `make check`. |
| Corpus to library matching | `content_id` override first, then a path prefix map from `RBX_GOLDEN_PATH_MAP`, then file name plus file size. |
| Notification | A sendmail-compatible command (`RBX_SENDMAIL`) and a recipient (`RBX_MAILTO`), the same mechanism as the operator's `upstream-release-watch`. |
| Candidate tags | `v*` and `triode-v*` tags that descend from the pin (details in S4). `triode-v0.1.0` and `triode-v1.10.0` exist upstream. |
| Decoding | Always to the end of the file (S1 says why). |

## What upstream gives us at v1.11.0

Read from the upstream checkout at the pinned tag. These facts shape the
contract:

| Need | Upstream (crate `rbl-analysis` unless named) | Consequence |
|---|---|---|
| BPM + grid | `analyse_grid_with(samples, rate, AnalysisOptions) -> TempoResult` (onsets, kick band, attack map, downbeat, file-start anchor) | Call directly. Grid and BPM are one step. |
| Presets | `AnalysisPreset::{Rekordbox, Rbxport}.options()`: both 70-180 BPM; Rekordbox = one constant tempo, Rbxport follows tempo changes | Exposed as `Preset`, default `Rekordbox` (`src-tauri/src/analysis.rs`, `usb_source`, uses it for loose files). |
| Key | `key::detect_key_with(samples, rate, KeyOptions, DEFAULT_RULES, &KeyGrid)`; `DEFAULT_RULES` do not read the grid (`key::wants_grid` is false) | Key runs alone or beside the grid, on its own thread. `MusicalKey { name, tonic, minor }` + `camelot()`. No confidence value exists. |
| Phrase, vocal | `phrase.rs`, `vocal.rs`: placeholders returning `None` | Not offered; `phrase` and `vocal` are rejected with a reason naming the upstream tag. |
| Waveform | Two: `waveform::compute` (rbxport's own 3-band, mono) and `wave_creator::WaveCreator` (rekordbox's own `PWV6/PWV7/PWVC/...`, fed 16-bit stereo frames in pieces) | Use `WaveCreator` (rekordbox parity, streams, never holds the file). Expose the 3-band overview (1,200 columns), the per-band gain, and optionally the 150/s detail. |
| Decode | `rbl-audio`: `MonoStream::open` + `next_frames()` gives each packet as mono `f32` **and** stereo `i16`, on rekordbox's timeline (MP3 lead handled), damaged packets kept as silence | One `MonoStream` pass feeds both the analysis head and the `WaveCreator`. |
| Long files | Desktop analyses the first 1,800 s (`DECODE_CAP_SECS`), decodes on to the end for the waveform, then `TempoResult::extend_to(duration)` (`src-tauri/src/analysis.rs`, `analyse_file_with`) | Same shape, written fresh with a comment naming that source. |
| Stage registry | `stages::standard_registry` (grid, key, waveform via `waveform::compute`) | Not used: three fixed steps don't need typed `Any` artifacts, and its waveform is the non-rekordbox one. The canary catches churn in either API. |
| Library copy | `rbl_db::Library::open(LibraryLocation { master_db, share_root, passphrase, is_real_install }, OpenMode::ReadOnly)`; passphrase = `rbl_db::key::derive_password(rbl_db::key::REKORDBOX_DP)`; `rbl_index::load(&db)` gives `folder_path`, `file_name`, `file_size`, `bpm_x100`, `key_name(row)` | The golden `reference` command needs no `options.json`. A read-only open of a copy with a hot journal escalates to a read-write open to recover it: the tool must work on its own temp copy. |
| Tolerances | `examples/common/score.rs`: `BPM_TOLERANCE = 0.05`, `MS_TOLERANCE = 25.0`, `GRID_PASS = 0.98` | Reused (written fresh) for the agreement report. |

## Layout after phase 1

```
Cargo.toml                 workspace; [workspace.dependencies] holds the one upstream pin
Cargo.lock                 committed; every build uses --locked
rust-toolchain.toml        = upstream's at the pinned tag (1.99.0 now)
.cargo/config.toml         [net] git-fetch-with-cli = true
Makefile                   the commands below; `make check` is the merge gate
crates/rbx-sdk/            the library (default workspace member)
tools/rbx-golden/          dev-only golden tool (publish = false)
scripts/                   mirror-sync, canary, bump, the shared library, their tests
deploy/systemd/            templates for the one nightly user timer and its service
deploy/rbx-sdk.env.example every environment variable, with placeholders
docs/                      json-shape.md, golden.md, upstream-tracking.md, plans/
```

`default-members = ["crates/rbx-sdk"]`, so a plain `cargo test` never builds
the golden tool, and the golden tool builds `rbl-db` (SQLCipher with vendored
OpenSSL) only with its `reference` feature.

## Dependencies

Each one added directly, with its reason. Vet them all with the shared
`dep-vet.py` before C0 merges (`cargo:serde cargo:serde_json cargo:thiserror
cargo:tempfile`; the mirror as `github:deviationist/rbxport-mirror`).

| Crate | Where | Why |
|---|---|---|
| `rbl-analysis`, `rbl-audio` | sdk | the analysis and the decoder; git mirror, tag pinned |
| `rbl-db`, `rbl-index` | rbx-golden, optional (`reference` feature) | read Rekordbox's BPM/key from a library copy |
| `serde` (derive), `serde_json` | sdk, rbx-golden | the result types and the golden files; upstream uses both (`1`) |
| `thiserror` | sdk | the error enum; upstream uses `2` |
| `tempfile` | dev only | temp dirs for generated WAVs; upstream uses `3` |

Versions follow upstream's workspace (`serde 1`, `serde_json 1`, `thiserror 2`,
`tempfile 3`). The golden tool parses its arguments by hand (`std::env::args`):
no `clap` here. Corpus fingerprints use size and modification time, so no hash
crate is needed. Slices add no dependencies; a slice that needs one stops and
asks for a contract change.

## The merge gate

There is no CI. Before a PR merges, its builder runs `make check` (`cargo fmt
--check`, `cargo clippy --locked --all-targets -p rbx-sdk -p rbx-golden --features rbx-sdk/test-support -- -D warnings` (tests are linted; the `reference` feature is not enabled, it builds SQLCipher),
`cargo test --locked -p rbx-sdk -p rbx-golden`, `make test-scripts`) and puts
the result in the PR. The reviewer reruns it before approving. `README.md`
states this rule. Heavier, local-only runs (`--features reference`, golden
against real audio, the canary) are named in each slice.

---

## C0: contracts (lands on `main` before any slice starts)

Branch `feat/phase-1-analysis-contracts`. Agent: `builder` (every shape is
given here; the work is typing it up). After merge the orchestrator tags
`v0.1.0-alpha.1`, which `rb-cli` pins while its rendering is built.

### Files

| Path | Content |
|---|---|
| `Cargo.toml` | Workspace: members `crates/rbx-sdk`, `tools/rbx-golden`; `default-members = ["crates/rbx-sdk"]`; `resolver = "2"`; `[workspace.package] edition = "2021"`, `license = "GPL-2.0-or-later"`, `version = "0.1.0-alpha.1"`. `[workspace.dependencies]`: the four `rbl-*` crates, each `{ git = "ssh://git@github.com/deviationist/rbxport-mirror.git", tag = "v1.11.0" }` (the **only** place the pin is written in a manifest), plus serde/serde_json/thiserror/tempfile. `[workspace.lints]`: `unsafe_code = "deny"`; clippy `pedantic` warn, `unwrap_used`, `expect_used`, `panic`, `dbg_macro`, `print_stdout` deny (the golden tool allows `print_stdout`; tests allow unwrap/expect). `[profile.dev.package."*"] opt-level = 2` (upstream's own reason: DSP is unusable in debug). |
| `Cargo.lock` | Committed. |
| `rust-toolchain.toml` | Upstream's file at `v1.11.0`, verbatim (channel `1.99.0`, minimal profile, clippy + rustfmt). |
| `.cargo/config.toml` | `[net] git-fetch-with-cli = true`. |
| `.gitignore` | Keep `/golden/local/` and `/target/`. |
| `Makefile` | Targets (bodies may call binaries and scripts later slices fill in): `check` (the merge gate above), `test`, `test-scripts`, `golden-corpus`, `golden-baseline`, `golden-compare`, `golden-reference`, `golden-agree`, `mirror-sync`, `canary`, `bump TAG=<tag>`. |
| `deploy/rbx-sdk.env.example` | Every variable in the table below, placeholder values. |
| `README.md` | Fix the first line ("SDK and CLI" -> library only, matching *Scope*); add *Environment* (the table below, once), *Merge gate* (`make check`, no CI), and links to `docs/`. |
| `docs/json-shape.md` | Schema v1 described field by field, with one example per step, the `NotFound` rules, and the versioning rule below. |
| `crates/rbx-sdk/Cargo.toml` | Package `rbx-sdk`, lib name `rbx_sdk`; deps rbl-analysis, rbl-audio, serde, serde_json, thiserror; feature `test-support` (exposes `testing`); dev-dep tempfile. |
| `crates/rbx-sdk/src/lib.rs` | Module tree, re-exports. |
| `crates/rbx-sdk/src/model.rs` | Result types (below). |
| `crates/rbx-sdk/src/options.rs` | `AnalyzeOptions`, `Preset`, `Step`, `StepSet`, parsing, `validate()`. Fully implemented. |
| `crates/rbx-sdk/src/error.rs` | `AnalyzeError`, `ErrorKind`, `ErrorInfo`. |
| `crates/rbx-sdk/src/version.rs` | `SDK_VERSION = env!("CARGO_PKG_VERSION")`, `UPSTREAM_TAG = "v1.11.0"` (a tag, or a commit sha for canary `rev` builds), `SCHEMA_VERSION = 1`. |
| `crates/rbx-sdk/src/analyze.rs` | Public functions, signatures final; bodies return `Err(AnalyzeError::Internal("not implemented in the contract release"))`. S1 owns this file from then on. |
| `crates/rbx-sdk/src/run/mod.rs` | Declares `decode`, `bpm`, `key`, `waveform`; the `Decoded` struct. S1 owns it afterwards. |
| `crates/rbx-sdk/src/run/{decode,bpm,key}.rs` | Stubs with the internal signatures below, so C0 compiles. S1 owns them afterwards. |
| `crates/rbx-sdk/src/run/waveform.rs` | Stub with the internal signature below. S2 owns it afterwards. |
| `crates/rbx-sdk/src/testing.rs` | `test-support` feature: `click_track(bpm, secs, rate) -> Vec<f32>`, `tone(freqs: &[f32], secs, rate) -> Vec<f32>`, `write_wav_16(path, rate, channels, interleaved: &[f32]) -> io::Result<()>`. The WAV writer is written fresh; comment: "after `rbl-audio` `src/lib.rs` tests, `write_wav`". |
| `crates/rbx-sdk/tests/schema.rs` + `tests/fixtures/schema-v1.json` | Shape lock: a hand-built `FileOutcome` per variant serialises to exactly the fixture (compared as `serde_json::Value`) and round-trips. |
| `crates/rbx-sdk/tests/pins.rs` | (a) `UPSTREAM_TAG` equals the `tag` **or** `rev` value of the pin in the workspace `Cargo.toml` (so a canary `rev` build passes once the shared pin rewrite has set it; see S4); (b) our `rust-toolchain.toml` channel equals upstream's at the pinned revision, found via `cargo metadata --offline --format-version 1` (rbl-analysis `manifest_path` -> `../../rust-toolchain.toml`). |
| `tools/rbx-golden/Cargo.toml` | Package `rbx-golden`, `publish = false`; deps rbx-sdk (path), serde, serde_json; optional rbl-db, rbl-index; feature `reference = ["dep:rbl-db", "dep:rbl-index"]`. |
| `tools/rbx-golden/src/{main.rs,files.rs,exit.rs}` | `main.rs`: subcommand and flag dispatch, every command returning exit 30 "not implemented". `files.rs`: the golden file types (below). `exit.rs`: the exit codes (below). S3 owns the crate afterwards. |

### Result types (`model.rs`), schema v1

All structs `#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]`,
`#[serde(rename_all = "snake_case")]`. No upstream type appears in any public
signature. US spelling in identifiers (`analyze`), matching the CLI.

```rust
#[serde(tag = "status")]
pub enum FileOutcome { Analyzed(FileAnalysis), Failed(FileFailure) }

pub struct FileAnalysis {
    pub schema_version: u32,          // SCHEMA_VERSION
    pub path: String,                 // as given, lossy UTF-8; "" for analyze_samples
    pub audio: AudioInfo,
    pub provenance: Provenance,
    // A step not asked for is absent from the JSON (skip_serializing_if = "Option::is_none", default).
    pub bpm: Option<StepOutcome<BpmGrid>>,
    pub key: Option<StepOutcome<KeyResult>>,
    pub waveform: Option<StepOutcome<WaveformResult>>,
}
pub struct FileFailure { pub schema_version: u32, pub path: String, pub error: ErrorInfo }
pub struct ErrorInfo { pub kind: ErrorKind, pub message: String }
pub enum ErrorKind { NotFound, Unreadable, Unsupported, InvalidOptions, Internal }

pub struct AudioInfo {
    pub sample_rate: u32,
    pub source_channels: u16,
    pub duration_ms: u64,   // the whole file, counted while decoding
    pub analyzed_ms: u64,   // the head BPM and key were computed on
    pub truncated: bool,    // analyzed_ms < duration_ms
}
pub struct Provenance {     // everything that changes a result, nothing that doesn't (no timings)
    pub sdk_version: String,
    pub upstream_tag: String,
    pub preset: Preset,
    pub min_bpm: f64,
    pub max_bpm: f64,
    pub high_precision: bool,
    pub max_analysis_secs: f64,
}

#[serde(tag = "status")]
pub enum StepOutcome<T> { Ok(T), NotFound { reason: String }, Failed { message: String } }

pub struct BpmGrid {
    pub bpm: f64,                     // tempo at the start, what a library shows
    pub bpm_x100: u32,                // rounded, as rekordbox stores it
    pub confidence: f64,              // 0..=1, upstream's
    pub constant_tempo: bool,         // one segment
    pub first_beat_ms: f64,
    pub segments: Vec<TempoSegment>,
    pub beats: Option<Vec<GridBeat>>, // None when include_beats is false
}
pub struct TempoSegment { pub from_ms: f64, pub to_ms: f64, pub bpm: f64, pub first_beat_ms: f64 }
pub struct GridBeat { pub time_ms: u32, pub number: u8, pub bpm_x100: u16 } // number 1..=4, 1 = downbeat

pub struct KeyResult {
    pub name: String,      // rekordbox's djmdKey.ScaleName form: "Ebm", "F#"
    pub tonic: u8,         // 0 = C
    pub mode: Mode,        // major | minor
    pub camelot: String,   // "2A"
}
pub enum Mode { Major, Minor }

pub struct WaveformResult {
    pub overview: Vec<[u8; 3]>,        // 1,200 columns of [low, mid, high] (PWV6)
    pub gain_percent: [u16; 3],        // per-band gain (PWVC)
    pub detail: Option<Vec<[u8; 3]>>,  // PWV7, only with waveform_detail
}
```

**When a step is `Ok`, `NotFound` or `Failed`** (also in `docs/json-shape.md`):

| Step | `NotFound` | `Failed` |
|---|---|---|
| `bpm` | upstream's `TempoResult` has no segments or its `bpm` is not above 0 (reason: "no beat found") | the upstream call panicked (caught) |
| `key` | `detect_key_with` returns `None` (reason: "too short or no pitch content") | the upstream call panicked (caught) |
| `waveform` | never: silence is an `Ok` of zeros | the upstream call panicked (caught) |

Otherwise `Ok`. A file that cannot be decoded is a `FileOutcome::Failed`, not
a step outcome.

**Versioning rule** (in `docs/json-shape.md`): adding an optional field or a
new step key is additive and keeps `schema_version`; renaming, removing or
retyping a field, or changing a unit, bumps it. Consumers ignore unknown
fields. The fixture test fails on any change, so every shape change is a
deliberate fixture edit in the same PR.

### Options and steps (`options.rs`), implemented in C0

```rust
pub enum Step { Bpm, Key, Waveform }                  // Ord; serde snake_case
pub struct StepSet(BTreeSet<Step>);                   // FromStr + Display
//  "bpm,key", "grid" (= bpm), "all"; whitespace tolerated; empty = error;
//  "phrase" or "vocal" -> AnalyzeError::UnavailableStep { step, reason: "upstream has only a stub at v1.11.0" }
pub enum Preset { Rekordbox, Rbxport }                // FromStr, serde snake_case
pub struct AnalyzeOptions {
    pub steps: StepSet,            // default: bpm,key
    pub preset: Preset,            // default: Rekordbox
    pub min_bpm: f64,              // default 70; valid 40..=300 and min < max (upstream's range check)
    pub max_bpm: f64,              // default 180
    pub high_precision: bool,      // default true: attack placement; false = envelope
    pub max_analysis_secs: f64,    // default 1800; finite, > 0
    pub include_beats: bool,       // default true
    pub waveform_detail: bool,     // default false
}
impl AnalyzeOptions { pub fn validate(&self) -> Result<(), AnalyzeError>; }
```

The preset-to-`rbl_analysis::AnalysisOptions` mapping lives in S1 (internal).

### Public functions (`analyze.rs`), signatures final

```rust
pub fn analyze_file(path: &Path, options: &AnalyzeOptions) -> Result<FileAnalysis, AnalyzeError>;
/// Sequential, input order, never stops at a failed file.
pub fn analyze_files<'a>(paths: &'a [PathBuf], options: &'a AnalyzeOptions)
    -> impl Iterator<Item = FileOutcome> + 'a;
/// Mono samples already in memory; the waveform sees them as a mono file (both channels equal).
pub fn analyze_samples(samples: &[f32], sample_rate: u32, options: &AnalyzeOptions)
    -> Result<FileAnalysis, AnalyzeError>;
```

`AnalyzeError` (thiserror): `InvalidOptions(String)`, `UnknownStep(String)`,
`UnavailableStep { step, reason }`, `Decode { kind: ErrorKind, message }`,
`Io(std::io::Error)`, `Internal(String)`; `fn info(&self) -> ErrorInfo`.

### Internal step interfaces (`run/`), stubbed in C0 so it compiles

```rust
// run/mod.rs (S1)
pub(crate) struct Decoded { pub head: Vec<f32>, pub sample_rate: u32, pub source_channels: u16,
                            pub duration_ms: u64, pub truncated: bool }
// run/decode.rs (S1). Stub: Err(Internal)
pub(crate) fn decode(path: &Path, max_analysis_secs: f64, sink: Option<&mut WaveformSink>)
    -> Result<Decoded, AnalyzeError>;
// run/bpm.rs (S1): detection on the head, extend_to(duration), conversion. Stub: Failed
pub(crate) fn bpm(head: &[f32], sample_rate: u32, duration_ms: u64, options: &AnalyzeOptions)
    -> StepOutcome<BpmGrid>;
// run/key.rs (S1). Stub: Failed
pub(crate) fn key(head: &[f32], sample_rate: u32) -> StepOutcome<KeyResult>;
// run/waveform.rs (S2). Stub: empty result
pub(crate) struct WaveformSink { /* WaveCreator */ }
impl WaveformSink {
    pub(crate) fn new(sample_rate: u32, expected_frames: Option<u64>) -> Self;
    pub(crate) fn push(&mut self, frames: &[[i16; 2]]);
    pub(crate) fn finish(self, detail: bool) -> WaveformResult;
}
```

### Golden tool contract (`tools/rbx-golden`)

Commands and flags:

- `corpus [--force]`
- `baseline [--set default|rbxport] [--force]`
- `compare [--set default|rbxport] [--baseline <upstream-tag>] [--baseline-file <path>] [--results-out <path>] [--label <name>]`.
  `--baseline-file` compares against any results file (the canary's
  toolchain check uses it); `--results-out` writes this run's results in the
  baseline format.
- `reference` (feature `reference`)
- `agree [--label <name>]`

**Option sets**, both baselined: `default` = `AnalyzeOptions::default()`
(preset `rekordbox`) with steps `bpm,key,waveform`; `rbxport` = preset
`rbxport` (upstream's follow-changes path) with step `bpm` only (the preset
changes only the tempo options). Both use `include_beats = true` and
`waveform_detail = false` (overview only, to keep baselines small). Without
`--set`, `baseline` and `compare` run both.

Exit codes (`exit.rs`), which the canary relies on:

| Code | Meaning |
|---|---|
| 0 | done; for `compare`: every comparable file within tolerance (CLEAN) |
| 10 | `compare`: at least one file outside tolerance (CHANGED) |
| 30 | configuration: a variable, the corpus, the baseline or the reference is missing, or no corpus file is comparable |
| anything else | crash (the canary reads it as BROKEN) |

Files under `$RBX_GOLDEN_DIR` (gitignored, never committed: they name private
files and derive from copyrighted audio), types in `files.rs`:

- `corpus.json`: `{ "version": 1, "entries": [{ "path": "<relative to RBX_GOLDEN_AUDIO_ROOT>", "size": <bytes>, "mtime_ns": <int>, "content_id": null }] }`. A frozen list with a fingerprint per file.
- `baselines/<upstream-tag>/<set>.json`: `{ version, sdk_version, upstream_tag, set, options, created, results: { "<path>": { "fingerprint": { size, mtime_ns }, "outcome": FileOutcome } } }`. Old baselines are kept.
- `reference.json`: `{ version, created, source: "master.db copy", entries: { "<path>": { content_id, matched_by, bpm_x100, key } | { unmatched: "<why>" } } }`.
- `reports/<command>-<label>-<date>.json`.

### Environment (written once, in README and the env example)

| Variable | Used by | Meaning |
|---|---|---|
| `RBX_GOLDEN_DIR` | rbx-golden, canary, bump | golden folder; default `golden/local` in the checkout |
| `RBX_GOLDEN_AUDIO_ROOT` | rbx-golden | folder of real audio the corpus paths are relative to; read-only |
| `RBX_GOLDEN_MASTER_DB` | rbx-golden `reference` | a **copy** of a `master.db`; never the live library |
| `RBX_GOLDEN_PATH_MAP` | rbx-golden `reference` | `;`-separated `from=to` pairs: a library path prefix and the local prefix it maps to. Docs show placeholders only (`<library prefix>=<local prefix>`), never a real path or host |
| `RBX_UPSTREAM_URL` | scripts | upstream repo; default its public GitHub URL |
| `RBX_MIRROR_URL` | scripts | the mirror; default `ssh://git@github.com/deviationist/rbxport-mirror.git` |
| `RBX_CACHE_DIR` | scripts | default `${XDG_CACHE_HOME:-$HOME/.cache}/rbx-sdk` (bare upstream clone, canary target dirs, temp trees) |
| `RBX_STATE_DIR` | canary | default `${XDG_STATE_HOME:-$HOME/.local/state}/rbx-sdk` (verdict cache, reports) |
| `RBX_SENDMAIL` | canary | a sendmail-compatible command, called as `<cmd> -t -i` with `To:` and `Subject:` headers; default `/usr/sbin/sendmail` |
| `RBX_MAILTO` | canary | recipient; unset = print the report, send nothing |
| `RBX_CANARY_KEEP_TARGETS` | canary | target dirs kept, one per toolchain; default 2 |

### C0 acceptance

- `make check` passes (the scripts target may be empty); `cargo test --locked
  -p rbx-sdk` runs `schema` and `pins` and passes; `cargo build --locked -p
  rbx-golden` builds without SQLCipher.
- `options.rs` unit tests: parsing (`grid`, `all`, unknown, `phrase`, `vocal`,
  empty), `validate()` bounds, defaults.
- No host names or homelab addresses in any doc (grep from
  `dev/portable-docs.md`).

---

## Slices (all branch from `main` after C0)

### S1: decode and engine, BPM/grid and key

Branch `feat/phase-1-analysis-engine`. Agent: `builder`; escalate to
`builder-deep` if the decode loop's head/tail behaviour fails its tests twice.

Owns: `crates/rbx-sdk/src/analyze.rs`, `src/run/mod.rs`, `src/run/decode.rs`,
`src/run/bpm.rs`, `src/run/key.rs`, `crates/rbx-sdk/tests/{engine,bpm_key}.rs`. Tests of internals (the decode loop)
live in `#[cfg(test)] mod tests` inside the `run/*.rs` file; `tests/*.rs` use
only the public API.

Delivers:
- One decode pass (`MonoStream::open`, `next_frames`), **always to the end of
  the file**: keep mono up to `max_analysis_secs` as the head, feed every
  stereo chunk to a `WaveformSink` when waveform is asked for, count frames for
  `duration_ms`. Written fresh after `src-tauri/src/analysis.rs`
  `analyse_file_with`; the comment says so.
  Why always to the end: `expected_frames()` is a container estimate that a
  damaged or truncated file breaks, and `extend_to` needs the real length;
  upstream decodes to the end too. The cost is decode time on files longer
  than the head, with no extra memory (the tail is not kept). No strong reason
  for an early stop was found.
- Grid and key on the head, concurrently in `std::thread::scope` when both are
  asked for; `TempoResult::extend_to(duration)` when truncated.
- Preset mapping: `Preset::options()` then min/max BPM and placement
  (`Attack` when `high_precision`), as upstream's `AnalysisSettings::options`.
- Conversion of upstream `TempoResult`/`MusicalKey` to the model, rounding only
  where the model says so (`bpm_x100`); the `NotFound`/`Failed` rules above,
  with upstream calls wrapped in `catch_unwind`.
- `analyze_samples` (mono duplicated into stereo `i16` with upstream's
  conversion, `clamp(-1, 1) * 32768`).
- Error mapping: missing file -> `not_found`, `AudioError::Unsupported`/`NoTrack`
  -> `unsupported`, other IO -> `unreadable`.

Tests (generated audio only, `testing` helpers):
- 120 and 128 BPM click tracks, 30 s at 44.1 kHz: `bpm` within 0.05,
  `constant_tempo`, beat numbers cycle 1..=4, spacing within 2 ms of the period.
- The same signal through `write_wav_16` + `analyze_file` equals
  `analyze_samples` on it (WAV has no MP3 lead).
- SDK `bpm` equals calling `rbl_analysis::analyse_grid_with` directly with the
  mapped options (conversion adds no drift).
- A-minor and C-major sustained chords (with harmonics, 20 s): key `Am`/`8A`
  and `C`/`8B`. If upstream's detector at the pin misreads a clean synthetic
  chord, the builder reports it instead of loosening the assertion.
- Silence: `bpm` is `NotFound`, `key` is `NotFound`.
- `max_analysis_secs = 5` on a 12 s file, bpm only: `truncated`,
  `analyzed_ms` about 5,000, `duration_ms` about 12,000, last beat near 12 s.
- Only asked-for steps appear in the JSON; `key` alone produces no `bpm` key.
- `analyze_files` with a missing file and a non-audio file in the middle:
  three outcomes, in order, the two failures with `not_found` / `unsupported`.
- `preset = rekordbox` on a click track whose tempo changes halfway gives one
  segment; `rbxport` gives two.

Proof: `make check`.

### S2: waveform step

Branch `feat/phase-1-analysis-waveform`. Agent: `builder`.

Owns: `crates/rbx-sdk/src/run/waveform.rs` (its tests are a `#[cfg(test)] mod
tests` in that file, since the sink is `pub(crate)`).

Delivers: `WaveformSink` over `wave_creator::WaveCreator` (`reserve` from
expected frames); `finish` regroups `pwv6` into 1,200 `[low, mid, high]`,
`pwvc` into `gain_percent`, and `pwv7` into detail only when asked.

Tests (in-file, call the sink directly; no engine needed):
- Silence: 1,200 overview columns, all zero.
- A 1 s burst at 10 s of a 20 s signal: 1,200 columns over 20 s is 60 columns
  a second, so the burst covers columns about 600 to 660. Non-zero columns
  only within 595 to 665, and most of 600 to 660 non-zero.
- Detail absent unless asked; when present its length is ceil(duration x 150).
- `finish` output equals the bytes of a `WaveCreator` fed the same frames
  (regrouping only).

Proof: `make check`.

### S3: golden tool

Branch `feat/phase-1-analysis-golden`. Agent: `builder`.

Owns: `tools/rbx-golden/**`, `docs/golden.md`.

Delivers:
- `corpus`: scans `RBX_GOLDEN_AUDIO_ROOT` (audio extensions upstream decodes),
  writes `corpus.json` with size and mtime per file; refuses to overwrite
  without `--force`.
- `baseline`: analyses the corpus at the built pin, for each option set,
  writes `baselines/<UPSTREAM_TAG>/<set>.json` with each file's fingerprint;
  refuses to overwrite without `--force`.
- `compare`: first checks each corpus file's current size and mtime against
  the baseline's fingerprint. A file that was replaced or retagged is reported
  **by name** as "changed on disk since the baseline", left out of the
  verdict and listed separately; it does not read as a stale baseline or as
  CHANGED. Then analyses the rest and compares field by field using the
  tolerances below; prints a per-field summary ("bpm outside tolerance on 3 of
  40 files"), writes a report, honours `--baseline-file` and `--results-out`,
  exits 0 / 10 / 30 (30 when no file is comparable).
- `reference` (feature `reference`): copies `RBX_GOLDEN_MASTER_DB` and any
  `-wal`/`-shm` beside it into a temp dir, opens the copy with
  `is_real_install: false` and `OpenMode::ReadOnly`, loads `rbl_index`, and
  matches each corpus entry in this order: `content_id` if set; else the
  library row whose `folder_path`, rewritten through `RBX_GOLDEN_PATH_MAP`,
  equals the file's local path; else (file name, file size). Ambiguous or
  missing matches are listed, not guessed, and `matched_by` records which
  rule matched. Refuses when the path is the installed library (compare with
  `rbl_db::detect()` when it succeeds). Writes `reference.json`; the temp copy
  is removed.
- `agree`: scores current output (set `default`) against `reference.json` (no
  `rbl-db`): BPM agrees within 0.05, else classified half / double / other;
  key exact, relative (same Camelot number), adjacent (Camelot +/- 1, same
  letter), parallel (same tonic), other. Informational: exit 0 unless
  configuration is missing.

Regression tolerances (baseline vs candidate, per file):

| Field | CHANGED when |
|---|---|
| any step's `status`, file `status` | differs |
| `audio.sample_rate`, `source_channels`, `truncated` | differ |
| `audio.duration_ms`, `analyzed_ms` | differ by more than 1 |
| `bpm.bpm` / `bpm_x100` | more than 0.005 BPM / more than 1 |
| `bpm.confidence` | more than 0.02 |
| `bpm.constant_tempo`, segment count | differ |
| segment `from_ms`, `to_ms`, `first_beat_ms`; `first_beat_ms` | more than 2 ms |
| beats | count differs by more than 1, or fewer than 99.5 % of baseline beats have a candidate beat within 1 ms with the same number |
| `key.name` | differs |
| waveform overview, `gain_percent` | any value moves more than 4, or more than 1 % of values move more than 1; gain more than 1 |

Tests: tolerance unit tests on hand-built `FileOutcome` pairs (identical ->
clean; each row's threshold just inside and just outside); fingerprint
mismatch -> reported by name, excluded, not CHANGED; `agree` scoring table;
reference matching on hand-built rows (`content_id`, path map with several
pairs and a non-matching prefix, name+size, ambiguous, missing). An
integration test makes a corpus of generated WAVs in a temp dir, runs `corpus`
+ `baseline` + `compare` (exit 0), tampers the baseline (exit 10), touches one
file (reported by name, exit 0 on the rest), removes the baseline (exit 30).
That test needs S1's engine, so S3 merges after S1.

Proof: `make check`. Local only, heavy: `cargo test --locked -p rbx-golden
--features reference`, then `make golden-reference golden-agree` against a
real copy.

### S4: upstream tracking (mirror sync, canary, bump, nightly unit)

Branch `feat/phase-1-analysis-upstream-tracking`. Agent: `builder`.

Owns: `scripts/**` (incl. `scripts/lib/common.sh`, `scripts/tests/**`),
`deploy/systemd/**`, `docs/upstream-tracking.md`.

Delivers, in bash (`set -euo pipefail`), no new tools beyond git, cargo,
rustup, flock, coreutils and the sendmail command:
- `scripts/lib/common.sh`:
  - variable defaults, logging, a `flock` on `$RBX_CACHE_DIR/lock` shared by
    all three scripts;
  - `notify <subject>`: body on stdin, sent with `To: $RBX_MAILTO` and
    `Subject:` headers through `$RBX_SENDMAIL -t -i`; prints instead when
    `RBX_MAILTO` is unset;
  - **`pin_rewrite <tree> <upstream-git-dir> tag|rev <value>`**, the one place
    the pin is rewritten, used by both canary and bump: sets the
    `[workspace.dependencies]` pin in `<tree>/Cargo.toml` (`tag = "<value>"`
    or `rev = "<sha>"`), sets `UPSTREAM_TAG` in
    `crates/rbx-sdk/src/version.rs` to the same value (the sha for a `rev`
    build, which keeps the `pins` test true), and writes `rust-toolchain.toml`
    from `git show <value>:rust-toolchain.toml` in the upstream clone;
  - the **test guard**: with `RBX_TEST=1` the scripts refuse any repo URL that
    is not `file://` and any `RBX_SENDMAIL` outside the test's temp root.
- `mirror-sync.sh`: keeps a bare clone in `$RBX_CACHE_DIR/upstream.git`;
  fetches upstream `main`, `dev` (forced: upstream's branches) and all tags
  (never forced); pushes exactly those refs to the mirror, tags never forced.
  An upstream tag that moved, or a mirror tag that differs from upstream's,
  stops the sync with exit 30 and always sends mail (not subject to the
  new-verdict rule: upstream promises immutable tags, so this is an anomaly);
  the mirror keeps its tag. Never creates
  commits, never pushes or deletes other refs.
- `canary.sh [--no-sync] [--only <ref>]`: runs the sync, then:
  1. **Candidates**: tags matching `v*` or `triode-v*` whose commit has the
     pin's commit as an ancestor (`git merge-base --is-ancestor`) and is not
     the pin's commit, deduplicated by commit. Tags that do not descend from
     the pin: `triode-*` ones are reported as advisory only (upstream has
     `triode-v0.1.0` and `triode-v1.10.0`); `v*` ones are older lines and are
     ignored. `dev` HEAD is advisory. `--only <ref>` bypasses selection (the
     positive control uses it).
  2. **Verdict cache**: each verdict is stored in
     `$RBX_STATE_DIR/canary/verdicts.tsv`, keyed by (candidate sha, SDK
     checkout sha, hash of the baseline files). A cached key is reported from
     the cache and not rebuilt.
  3. **Control**: the pinned build vs its own baselines must be CLEAN (cached
     under the same key scheme); otherwise exit 30 "baseline stale or golden
     setup broken", no candidate verdicts.
  4. **Per candidate**, in a temp tree from `git archive HEAD` (no worktree in
     the checkout): `pin_rewrite`, `rustup toolchain install` the candidate's
     channel if missing, `cargo update -p rbl-analysis`, `cargo test --locked
     -p rbx-sdk`, then, once per option set, `rbx-golden compare --set <set>
     --baseline <pin> --label <cand> --results-out <tmp>/<cand>-<set>.json`
     (`--results-out` and `--baseline-file` require `--set`).
     `CARGO_TARGET_DIR` = `$RBX_CACHE_DIR/canary/target-<toolchain>`, the
     oldest pruned past `RBX_CANARY_KEEP_TARGETS`.
  5. **Verdict**: resolve, build or test failure -> BROKEN; compare 0 ->
     CLEAN, 10 -> CHANGED, 30 -> configuration, other -> BROKEN.
  6. **Cause, on CHANGED**: when the candidate's toolchain differs from the
     pin's, build the **pin** with the candidate's toolchain (a second temp
     tree: `pin_rewrite` to the pin, then the toolchain file swapped to the
     candidate's) and compare it with the baseline. CLEAN -> cause `code`.
     CHANGED -> compare the candidate's results with the pin-on-candidate-
     toolchain results (`--baseline-file`): CLEAN -> cause `toolchain`,
     CHANGED -> `code and toolchain`. Same toolchain -> `code`. The cause goes
     in the report and the mail.
  7. **Exit** with the worst verdict among non-advisory candidates: 0 CLEAN
     (or no candidates), 10 CHANGED, 20 BROKEN, 30 configuration or
     infrastructure.
  8. **Report** to `$RBX_STATE_DIR/canary/`. **Notify only on a new CHANGED
     or BROKEN verdict**: one computed in this run (a cache miss), not one read
     from the cache. CLEAN, configuration errors and cached verdicts send
     nothing. A new CHANGED or BROKEN on an advisory candidate is mailed and
     labelled advisory. Temp trees removed on every exit path (`trap`).
- `bump-upstream.sh <tag> [--accept-changes]`: refuses a dirty tree; checks the
  tag exists in the mirror at the same object as upstream; branches
  `chore/upstream-<tag>`; `pin_rewrite` on the checkout; `cargo update -p
  rbl-analysis`; `make check`; builds `rbx-golden --features reference`; runs
  `compare` when a corpus is set. CHANGED without `--accept-changes` exits 10
  and leaves the branch for inspection; with it, writes the new baselines
  (both sets). Commits on the branch, never pushes.
- `deploy/systemd/rbx-sdk-nightly.service.in` and `.timer.in`: **one** user
  timer. The service runs `canary.sh` (which runs the mirror sync first),
  reads `%h/.config/rbx-sdk/env`, `SuccessExitStatus=10`; the timer fires
  nightly with an explicit `Europe/Oslo` zone in `OnCalendar` and a random
  delay. Templates only, with a placeholder for the checkout path; the builder
  does not install them (post-merge step below).

Tests (`scripts/tests/run.sh`, no network): bare repos in a temp dir stand in
for upstream and mirror (pin `v1.11.0`; a descendant `v1.12.0`; a second tag
on the same commit as `v1.12.0`; a descendant `triode-v1.12.0`; a
non-descendant `triode-v0.1.0`; an older `v1.10.0`; branch `dev`); `cargo`,
`rustup` and the sendmail command are stubs on `PATH` whose behaviour each case
sets. Cases:
- sync pushes exactly main, dev and tags and is idempotent; a moved upstream
  tag exits 30 and leaves the mirror's tag;
- candidate selection: descendants only, duplicates by commit collapsed,
  `triode-v0.1.0` advisory, `v1.10.0` ignored;
- `pin_rewrite` for `tag` and for `rev`: Cargo.toml, `UPSTREAM_TAG` and
  `rust-toolchain.toml` all match afterwards (and, run locally, the real
  `pins` test passes after a `rev` rewrite of a real checkout);
- each verdict mapping; control failure exits 30; advisory never sets the
  exit code;
- cause detection: code / toolchain / both, from stubbed compare results;
- a second run with nothing changed hits the cache: no rebuild, no mail; a
  new CHANGED mails once;
- temp trees are gone after success, failure and SIGTERM; a second concurrent
  run waits on the lock;
- bump refuses a dirty tree, uses `pin_rewrite`, exits 10 on CHANGED;
- the test guard rejects a non-`file://` URL and a sendmail outside the temp
  root; `shellcheck` clean.

**Positive control** (acceptance, run locally after S1 and S3 are merged and
a baseline exists): find an older upstream tag pair whose analysis code
changed (`git log vA..vB -- crates/rbl-analysis crates/rbl-audio` in the
upstream clone) and whose older tag still builds against the SDK; `canary.sh
--only <older tag>` against the v1.11.0 baseline must report CHANGED. Use the
real corpus when one is configured, else a generated one in a temp
`RBX_GOLDEN_DIR`. If no older tag both builds and differs, the builder reports
that and uses instead a local `file://` clone of the mirror with one commit
that changes a tempo default (never pushed), and records which was used in
`docs/upstream-tracking.md`.

Proof: `make check` (includes `make test-scripts`), plus the positive control
above and one real `make canary`, both local.

---

## Order and parallelism

```
C0 contracts ──> tag v0.1.0-alpha.1
   ├── S1 engine ─────┐
   ├── S2 waveform ───┴─> tag v0.1.0 ──> rb-cli C1 can merge
   ├── S3 golden ──(merges after S1)
   └── S4 upstream tracking ──(merges after S1 and S3; positive control needs both)
```

- S1, S2, S3 and S4 are built in parallel; their paths are disjoint.
- Merge order: S1, S2, S3, S4. Tag `v0.1.0` (and set the workspace version)
  once S1 and S2 are in.
- After S3 (operator, on the machine holding the audio): `make golden-corpus
  golden-baseline`, then with a library copy `make golden-reference
  golden-agree` (first agreement report).
- After S4 (orchestrator): render the two unit templates with the checkout
  path into the user's systemd folder on the host that runs the nightly job,
  write `~/.config/rbx-sdk/env`, `systemctl --user daemon-reload`, enable the
  timer, and run the service once by hand.

## For the critic

`builder-deep`: none planned. S1 escalates to it if its decode loop fails twice.

Risks to look at:
1. **Waveform source.** `WaveCreator` (rekordbox parity) rather than
   `waveform::compute`. The JSON exposes PWV6/PWV7 semantics; if a consumer
   later wants rbxport's own waveform it is a new field.
2. **Memory.** The head is mono `f32` at the source rate: 1,800 s at 44.1 kHz
   is about 320 MB, at 96 kHz about 690 MB. No resampling upstream. The CLI
   runs files one at a time; a smaller default head would change results
   versus upstream on long files.
3. **Baseline stability.** The analysis is deterministic, but each candidate
   builds with its own toolchain. The control run catches a stale baseline;
   the cause check separates toolchain from code; the tolerances must absorb
   codegen noise without hiding real change.
4. **Pin integrity.** `Cargo.lock` pins the git commit, every build is
   `--locked`, tags are never force-pushed to the mirror, a moved upstream tag
   stops the sync, and the canary's `cargo update` runs only in temp trees
   from `git archive`.
5. **Library copy safety.** `reference` opens only its own temp copy, because
   a read-only open with a hot journal escalates to a recovering read-write
   open. Refusing the installed library is a second guard.
6. **Upstream API churn.** The SDK calls `analyse_grid_with`,
   `key::detect_key_with`, `wave_creator::WaveCreator`,
   `rbl_audio::MonoStream`. Any rename is BROKEN in the canary, which is the
   intended signal, not a reason for a heavier abstraction.
7. **No CI.** The gate is a local `make check` that the builder runs and the
   reviewer repeats; nothing enforces it.
8. **Serde shape.** Internally tagged enums (`status`) with a generic
   `StepOutcome<T>` need `T` to serialise as a map; all `T` are structs.
9. **Sync failure.** A moved upstream tag makes the nightly run exit 30 and
   the unit fail. Resolved (operator's orchestrator, 2026-12-02): a sync
   failure always sends mail, outside the new-verdict rule.
