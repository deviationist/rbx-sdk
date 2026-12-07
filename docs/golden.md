# Golden tool

`tools/rbx-golden` is a dev-only command-line tool (`publish = false`). It
answers two questions about the pinned upstream:

- **Did anything change?** `baseline` records what the SDK computes for a fixed
  list of real audio files; `compare` runs the SDK again and reports every
  field that moved beyond a tolerance. A third set, `library`, does the same
  for the library reads (a copy of a `master.db`). The canary runs it against
  newer upstream releases; it is also the check before a pin bump.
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
| `RBX_GOLDEN_MASTER_DB` | `reference`, set `library` | a **copy** of a `master.db`, never the live library |
| `RBX_GOLDEN_PATH_MAP` | `reference`, set `library` | `;`-separated `from=to` pairs: `<library prefix>=<local prefix>` |
| `RBX_GOLDEN_PASSPHRASE` | `reference`, set `library` | only for a library not encrypted with rekordbox's own passphrase (the SDK's fixture libraries); unset: rekordbox's |

## Commands

Run through `make` (the targets pass `ARGS` through) or `cargo run --locked -q
-p rbx-golden -- <command>`.

| Command | What it does |
|---|---|
| `corpus [--force]` | Scans `RBX_GOLDEN_AUDIO_ROOT` for audio (`mp3 m4a aac flac wav aiff aif ogg opus`), writes `corpus.json` with size and mtime per file. Refuses to overwrite without `--force`; a forced rescan keeps any `content_id` you typed in. Symlinked files (and folders) are skipped, and file names that are not valid UTF-8 are not supported. |
| `baseline [--set default\|rbxport\|library] [--force]` | Analyses the corpus with the built SDK and writes `baselines/<upstream-tag>/<set>.json`; the `library` set reads `RBX_GOLDEN_MASTER_DB` instead (below). Without `--set`: `default` and `rbxport`, and `library` when `RBX_GOLDEN_MASTER_DB` is set (otherwise it prints `library: skipped, RBX_GOLDEN_MASTER_DB not set`). Refuses to overwrite an existing file without `--force`; a new set can be added to an existing tag folder without it. |
| `compare [--set S] [--baseline <upstream-tag>] [--baseline-file <path>] [--results-out <path>] [--label <name>]` | Compares the current SDK output with a baseline. Without `--set`: `default` and `rbxport` (a missing baseline is exit 30), plus `library` **only when its file exists** for that tag; otherwise it is listed `not baselined` and the exit code is unchanged. |
| `reference` (feature `reference`) | Writes `reference.json` from a library copy. The feature is empty now (the library code lives in the SDK); it stays so `make golden-reference` and `scripts/bump-upstream.sh` keep working. |
| `agree [--label <name>]` | Scores current output against `reference.json`. |

### Sets

| Set | Options |
|---|---|
| `default` | `AnalyzeOptions::default()` (preset `rekordbox`) with steps `bpm,key,waveform` |
| `rbxport` | preset `rbxport`, step `bpm` only |

| `library` | not an option set: a read of a `master.db` copy through the SDK's `LibraryCopy` (below) |

`default` and `rbxport` use `include_beats = true` and `waveform_detail =
false`. `compare` always analyses with the set as defined in the tool, not with
the options stored in the baseline file. There is no tags set: an upstream
change to tag reading is caught by the SDK's own tag tests, run with the
`rekordbox` feature on every canary candidate.

### Exit codes

| Code | Meaning |
|---|---|
| 0 | done; for `compare`, every comparable file within tolerance |
| 10 | `compare`: at least one file outside tolerance |
| 30 | configuration: a variable, the corpus, the baseline or the reference is missing, a flag is wrong, or no corpus file is comparable; for the `library` set also: the `master.db` copy or the path map differs from the baseline's |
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
- `baselines/<upstream-tag>/library.json`: the `library` set, own type, `version: 1`
  (below). Sits beside the analysis files; those are read exactly as before.
- `reference.json`: `{ version, created, source, entries }`; an entry is
  `{ content_id, matched_by, bpm_x100, key }` or `{ unmatched: "<why>" }`.
- `reports/<command>-<label>-<date>.json`.

## The `library` set

What a copy of a `master.db` says, read through `rbx_sdk::LibraryCopy` (which
opens its own private copy and refuses the installed library) and
`rbx_sdk::PathMap`; the tool has no copy of either. The set holds the library
info, every track's details, and the playlist and history trees. It leaves out
the order and search digests and the word picker (those are queries, not
stored facts).

`baselines/<upstream-tag>/library.json`:

```json
{ "version": 1, "sdk_version": "...", "upstream_tag": "...", "set": "library",
  "created": "...",
  "source": { "size": 0, "mtime_ns": 0, "wal": { "size": 0, "mtime_ns": 0 } },
  "path_map": "<from=to;from=to>",
  "info": { "...": "LibraryInfo" },
  "tracks": { "<id>": { "...": "TrackDetails" } },
  "playlists": [ { "...": "PlaylistNode" } ],
  "histories": [ { "...": "PlaylistNode" } ] }
```

`wal` is `null` when no `-wal` file sits beside the copy. Every non-smart node
carries `track_ids`. A smart playlist's rule is evaluated against today's
date, so **nothing derived from a smart playlist is compared**:

- a smart playlist keeps its node (id, name, kind, place in the tree) but has
  no `track_ids`; its `track_count` is stored as read and ignored at compare;
- a folder's `track_ids` and `track_count` are rebuilt from its plain-playlist
  descendants only (each track once, in tree order), so a smart member the SDK
  lists in the folder is left out of the baseline and of the comparison;
- a track's `playlists` (in `tracks`) leave out the smart playlists.

A frozen library with a "added in the last N days" rule therefore does not
report CHANGED when a date boundary passes.

**The fingerprint rule.** `compare` first checks that the copy is the one the
baseline was read from: the size and mtime of the `master.db` (and of its
`-wal`) must equal `source`, and `RBX_GOLDEN_PATH_MAP` must equal `path_map`
(in the normal form the SDK prints). Either mismatch is exit 30, not CHANGED:
for the copy, "the master.db copy changed since the baseline: re-baseline the
library set". Keep a **frozen** copy for the golden only.

**Tolerance: exact.** This is a database read with no numeric noise, so every
value must be equal. `info` is compared whole (every field, so a field added to
`LibraryInfo` is covered) except `source` and `provenance`, which say what
produced the read, not what it read. Every track's details are compared field by field; ids missing or
extra on either side are changes; the playlist and history trees are compared
node by node (members, parent, position, name, kind, path) and for order. The
report names the field and the id: `track 10003 (Title): track.title: "A" ->
"B"`.

**`mapped` is not compared.** A track's `mapped` (whether a pair of the path
map matched its path, SDK `0.3.0`) is dropped on both sides before the
comparison. It says nothing the comparison does not already hold: it follows
from `library_path`, which is compared, and from the path map, which the
fingerprint rule pins. Leaving it out is also what lets a baseline written
by SDK `0.2.0`, which has no such key, compare clean against a newer SDK's
read of the same copy; the baseline file stays `version: 1`. A mapped
`local_path` is compared as always.

**`color_id` is compared, except against a baseline that predates it.**
Unlike `mapped`, it holds what `color` lacks: two of the library's colours
can share a name. But a baseline written before the SDK gave a track's
colour id reads it as 0, so every coloured track of an unchanged library
would be CHANGED. Such a baseline is told by a track whose `color_id` is 0
while its `color` is set, which a fresh read never gives (`color_id` is 0
exactly when `color` is `null`). Against it `color_id` is dropped on both
sides, and a track's colour is still compared, as `color`, the name the
same stored id gives. A baseline from before the field with no coloured
track is compared on it: every id there is 0, as a fresh read of the same
library gives.

**`my_tags` and `artwork_path` are compared, except against a baseline
that predates them.** A baseline written before the SDK gave a track's My
Tags or its artwork path reads every track's as empty, so every tagged
track, or every track with artwork, of an unchanged library would be
CHANGED. Such a baseline is told by its file: a track in it without the
key (read from the file's JSON, before the tracks are read). Against it
that field is dropped on both sides. A baseline whose tracks hold the key
is compared on it, also when no track has a tag or artwork: a tag or
artwork gained, lost or changed is a change.

`--results-out` and `--baseline-file` work for this set in this file format
(the canary's cause detection uses them). `--results-out` is written when the
exit code is 0 or 10, not when it is 30 (nothing was read).

## `reference`: a library copy

Build with `--features reference` (`make golden-reference`); the feature is
empty and the library code is the SDK's `rekordbox` feature, which builds
SQLCipher with vendored OpenSSL, so it is slower and is not part of the
default tree.

1. Copy the `master.db` you want to read (and nothing else) to a scratch place,
   and point `RBX_GOLDEN_MASTER_DB` at the copy. The command refuses the path
   `rbl_db::detect()` reports as the installed library.
2. `LibraryCopy::open` copies that file, and any `-wal`, `-shm` and `-journal`
   beside it, into its own private temp folder, opens **that** copy read-only,
   and the command lists the collection (all tracks, one page). A read-only
   open of a database with a hot journal escalates to a read-write recovery
   open; that only ever happens on the temp copy, which is removed when the
   copy is dropped. The file you gave is not opened. The SDK's copy rule is in
   `docs/library.md`.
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
5. Once a library baseline exists, the pin bump (`scripts/bump-upstream.sh`,
   which re-baselines) and the nightly canary need `RBX_GOLDEN_MASTER_DB` and
   `RBX_GOLDEN_PATH_MAP` in their environment. `baseline` without `--set`
   **refuses** (exit 30) when `RBX_GOLDEN_MASTER_DB` is unset and any
   `baselines/*/library.json` exists, so a bump cannot drop the library
   baseline by accident; `--set default` and `--set rbxport` (run separately)
   leave the library out on purpose.
6. For the `library` set, once per pin and after each deliberate change of
   the copy or the map: with a **frozen** `master.db` copy kept for the golden
   only (never the one rekordbox or a sync touches), `make golden-baseline
   ARGS="--set library"`. It needs no corpus and no audio folder. `make
   golden-compare` then includes it automatically, because its file exists.
