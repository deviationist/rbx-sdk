# Golden tool

`tools/rbx-golden` is a dev-only command-line tool (`publish = false`). It
answers two questions about the pinned upstream:

- **Did anything change?** `baseline` records what the SDK computes for a fixed
  list of real audio files; `compare` runs the SDK again and reports every
  field that moved beyond a tolerance. The canary runs it against newer
  upstream releases; it is also the check before a pin bump.
- **How close are we to Rekordbox?** `reference` reads BPM and key from a
  **copy** of a `master.db`; `agree` scores the SDK's output against it.
  Informational only.

Real audio and library data stay on the machine that has them. The golden
files name private files and derive from copyrighted audio, so they live under
`RBX_GOLDEN_DIR` (gitignored, never committed). Automated tests never read
real audio and never touch the network: they generate WAVs in a temp dir and
build a throwaway library with `rbl_db::fixture`. Runs on real audio are a
manual step (below).

## Environment

The full table is in the README. This tool reads:

| Variable | Used by | Meaning |
|---|---|---|
| `RBX_GOLDEN_DIR` | all | golden folder; default `golden/local` in the checkout |
| `RBX_GOLDEN_AUDIO_ROOT` | every command | folder of real audio the corpus paths are relative to; only read |
| `RBX_GOLDEN_MASTER_DB` | `reference` | a **copy** of a `master.db`, never the live library |
| `RBX_GOLDEN_PATH_MAP` | `reference` | `;`-separated `from=to` pairs: `<library prefix>=<local prefix>` |

## Commands

Run through `make` (the targets pass `ARGS` through) or `cargo run --locked -q
-p rbx-golden -- <command>`.

| Command | What it does |
|---|---|
| `corpus [--force]` | Scans `RBX_GOLDEN_AUDIO_ROOT` for audio (`mp3 m4a aac flac wav aiff aif ogg opus`), writes `corpus.json` with size and mtime per file. Refuses to overwrite without `--force`; a forced rescan keeps any `content_id` you typed in. Symlinked files (and folders) are skipped, and file names that are not valid UTF-8 are not supported. |
| `baseline [--set default\|rbxport] [--force]` | Analyses the corpus with the built SDK and writes `baselines/<upstream-tag>/<set>.json`. Without `--set`, both sets. Refuses to overwrite without `--force`. |
| `compare [--set S] [--baseline <upstream-tag>] [--baseline-file <path>] [--results-out <path>] [--label <name>]` | Compares the current SDK output with a baseline. |
| `reference` (feature `reference`) | Writes `reference.json` from a library copy. |
| `agree [--label <name>]` | Scores current output against `reference.json`. |

### Option sets

| Set | Options |
|---|---|
| `default` | `AnalyzeOptions::default()` (preset `rekordbox`) with steps `bpm,key,waveform` |
| `rbxport` | preset `rbxport`, step `bpm` only |

Both use `include_beats = true` and `waveform_detail = false`. `compare` always
analyses with the set as defined in the tool, not with the options stored in
the baseline file.

### Exit codes

| Code | Meaning |
|---|---|
| 0 | done; for `compare`, every comparable file within tolerance |
| 10 | `compare`: at least one file outside tolerance |
| 30 | configuration: a variable, the corpus, the baseline or the reference is missing, a flag is wrong, or no corpus file is comparable |
| other | crash |

With both sets and mixed results, 30 wins over 10 over 0.
`--baseline-file` and `--results-out` name one file, so they need `--set`.

### What `compare` reports

First, each corpus file's current size and mtime are checked against the
baseline's fingerprint. A file that was replaced, retagged or removed is listed
**by name** under "changed on disk since the baseline" and left out of the
verdict: it is neither a stale baseline nor CHANGED. A corpus file the baseline
does not know is listed separately ("not in the baseline"). If nothing is left
to compare the exit code is 30.

The rest is analysed and compared field by field. The output is a per-field
summary ("`bpm.bpm` outside tolerance on 3 of 40 files"), the CHANGED files
with their fields, and a report at `reports/compare-<label>-<date>.json`, or
`reports/compare-<label>-<set>-<date>.json` when `--set` is given, so one run
per set with the same label does not overwrite the other (label default
`local`). Path separators and `..` in a label are replaced with `_`, so a
report never lands outside `reports/`; the same goes for the `--baseline` tag.
`--results-out` writes this run's results in the baseline format, also when the
exit code is 10, so a later `--baseline-file` can compare against it.

`--baseline <tag>` and `--baseline-file` are alternatives. A baseline file
whose `set` differs from the set asked for is a configuration error (exit 30),
not a flood of CHANGED.

## Tolerances

Per file, baseline against candidate. "More than" is strict.

| Field | CHANGED when |
|---|---|
| any step's `status`, file `status` | differs (a step present on one side only counts) |
| `audio.sample_rate`, `source_channels`, `truncated` | differ |
| `audio.duration_ms`, `analyzed_ms` | differ by more than 1 |
| `bpm.bpm` / `bpm.bpm_x100` | more than 0.005 BPM / more than 1 |
| `bpm.confidence` | more than 0.02 |
| `bpm.constant_tempo`, segment count | differ |
| segment `from_ms`, `to_ms`, `first_beat_ms`; `bpm.first_beat_ms` | more than 2 ms |
| beats | count differs by more than 1, or fewer than 99.5 % of baseline beats have a candidate beat within 1 ms with the same number; beats present on one side only differ |
| `key.name` | differs |
| waveform overview | any value moves more than 4, or more than 1 % of values move more than 1; a different column count differs |
| waveform `gain_percent` | any value moves more than 1 |

Not compared: `bpm.segments[].bpm`, `key.tonic`/`mode`/`camelot` (all follow
from the compared fields), `waveform.detail` (baselines leave it off),
`provenance`, `schema_version` and the failure message text of two failed
outcomes.

## The options JSON form

A baseline embeds the `AnalyzeOptions` it was made with (`options`). Its JSON
form is part of the file format:

```json
{
  "steps": ["bpm", "key", "waveform"],
  "preset": "rekordbox",
  "min_bpm": 70.0,
  "max_bpm": 180.0,
  "high_precision": true,
  "max_analysis_secs": 1800.0,
  "include_beats": true,
  "waveform_detail": false
}
```

`steps` (a `StepSet`) serialises as a JSON **array** of step names in
alphabetical order. The text form that `FromStr` and `Display` use on a command
line is a **comma list** (`bpm,key`); the two are the same value and are not
interchangeable (a JSON string `"bpm,key"` is rejected). `preset` is
`rekordbox` or `rbxport`. Missing fields take their defaults. A unit test in
the tool (`sets::tests`) locks this form; changing it breaks every stored
baseline.

## The files

All under `RBX_GOLDEN_DIR`; types are in `tools/rbx-golden/src/files.rs`.

- `corpus.json`: `{ version, entries: [{ path, size, mtime_ns, content_id }] }`.
  `path` is relative to the audio root and uses `/`. Set `content_id` by hand
  to force a library match in `reference`.
- `baselines/<upstream-tag>/<set>.json`: `{ version, sdk_version, upstream_tag,
  set, options, created, results: { <path>: { fingerprint, outcome } } }`. An
  outcome's `path` is the relative corpus path. Old baselines are kept.
- `reference.json`: `{ version, created, source, entries }`; an entry is
  `{ content_id, matched_by, bpm_x100, key }` or `{ unmatched: "<why>" }`.
- `reports/<command>-<label>-<date>.json`.

## `reference`: a library copy

Build with `--features reference` (`make golden-reference`). This builds
SQLCipher with vendored OpenSSL, so it is slower and is not part of
`make check`.

1. Copy the `master.db` you want to read (and nothing else) to a scratch place,
   and point `RBX_GOLDEN_MASTER_DB` at the copy. The command refuses the path
   `rbl_db::detect()` reports as the installed library.
2. The command copies that file, and any `-wal`, `-shm` and `-journal` beside
   it, into its own temp folder (mode 0700), opens **that** copy with
   `is_real_install: false` and `OpenMode::ReadOnly`, and loads `rbl_index`.
   A read-only open of a database with a hot journal escalates to a read-write
   recovery open; that only ever happens on the temp copy, which is removed
   when the command ends. The file you gave is not opened.
3. Each corpus entry is matched, in this order, and the first rule that finds
   rows decides:
   1. `content_id`, if the corpus entry has one. If it names no row the entry
      is listed as missing (there is no fallback);
   2. the library row whose `folder_path`, rewritten through
      `RBX_GOLDEN_PATH_MAP`, equals the file's local path
      (`RBX_GOLDEN_AUDIO_ROOT` joined with the corpus path);
   3. file name plus file size.

   More than one row for a rule is **ambiguous** and more than zero rows for
   no rule is **missing**; both are listed in `reference.json` and on screen,
   never guessed. `matched_by` records the rule (`content_id`, `path_map`,
   `name_size`).

`RBX_GOLDEN_PATH_MAP` is `<library prefix>=<local prefix>` pairs separated by
`;`. A pair applies when its left side is a prefix on a folder boundary
(`<prefix>/x` matches, `<prefix>x` does not); with several matches the longest
wins; a path no pair matches is kept as it is. Backslashes are read as `/`.

## `agree`

Scores the SDK's current output (set `default`, steps `bpm,key`) against
`reference.json`, for the corpus files the reference matched:

- **BPM** agrees when it is within 0.05 BPM of the library's. Otherwise `half`
  (the SDK's value is half the library's, within 0.1), `double`, or `other`.
- **Key** compares the SDK's tonic and mode with the library's key name:
  `exact` (same tonic and mode, so `F#` and `Gb` agree), `relative` (same
  Camelot number, other letter), `adjacent` (Camelot number plus or minus one,
  same letter), `parallel` (same tonic, other mode), `other`.

It prints counts and writes `reports/agree-<label>-<date>.json`. It exits 0
unless the configuration is missing (30).

## Manual run on real audio

1. Set `RBX_GOLDEN_AUDIO_ROOT` (and optionally `RBX_GOLDEN_DIR`).
2. `make golden-corpus`, then `make golden-baseline`. Do this once per pin, on
   the built pin; the corpus is frozen until you `--force` it.
3. After a change or a bump: `make golden-compare`. Exit 0 is clean, 10 means a
   field moved, 30 means something is missing.
4. For the library comparison: set `RBX_GOLDEN_MASTER_DB` (a copy) and
   `RBX_GOLDEN_PATH_MAP`, then `make golden-reference` and `make golden-agree`.
