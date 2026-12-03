# Path mapping: both directions, a mapped flag, a path check, every format decoded

Status: proposed 2026-12-03, revised the same day after critic review (verdict:
go with changes) and the operator's decisions. Base branch: `main`. Slug:
`path-mapping`.
Companion plan in the CLI repo: `rb-cli/docs/plans/path-mapping.md`.
Builds on `docs/plans/phase-2-tags-library.md` (read side built and merged;
SDK `v0.2.0`). The name carries no phase number on purpose: phase 3 is
reserved for library edits (*Scope* item 4 in `README.md`, the phase 2 plan's
non-goals).

## Why

A library built on a Mac stores Mac paths (`/Volumes/<DRIVE>/...`). A copy of
it read on another machine, where the same files live under another prefix,
needs the opt-in `PathMap`. Today the map goes one way only, and a path no
pair matches passes through unchanged, so an incomplete map looks like
success. This round makes the map checkable and usable in both directions.

## Goal

SDK `v0.3.0`, with:

1. **Reverse mapping**: `PathMap::reverse(local)`, the same folder-boundary
   rules as `apply`, one lexical normaliser for every comparison, a stated
   round-trip property and a recorded many-to-one rule.
2. **A mapped flag per track**: `TrackSummary.mapped`, absent when no map is
   set (output without a map stays byte-identical to `0.2.0` for ordinary
   paths; *Decisions* says exactly what changes for odd ones).
3. **Lookup by local path**: `LibraryCopy::track_by_local_path` and
   `tracks_by_local_path` (reverse map, then the library).
4. **A path check**: `LibraryCopy::check_paths`: which library prefixes the map
   covers and which it does not, and for mapped tracks how many local files are
   there and how many are missing, with examples. **Stat only**: no file is
   opened.
5. **Decode tests on every committed format**, plus a new `.mp4`-named
   fixture (AAC in an MP4 container) with tag-read tests that follow
   upstream's own rule.
6. The golden tool's `library` set and the nightly canary keep working against
   the stored `v1.11.0` baseline: no false CHANGED, no config failure.
7. Release `v0.3.0` per *Releasing* in `README.md`.

## Non-goals

- Tag writing (parked, phase 2 S2), library edits (phase 3).
- Path maps for analysis or tags: those take local paths already.
- Stat'ing **unmapped** tracks, and a "missing files" check on the machine
  that built the library (operator: not wanted).
- A size-mismatch check (operator: not wanted).
- Accent (Unicode form) or letter-case fallbacks (operator: not this round;
  revisit after the operator's first run, *Follow-ups*).
- Windows path rules beyond backslashes read as `/` (operator: deferred).
- An ignore list for prefixes that are absent on purpose (*Follow-ups*).
- Any upstream change. Any new write site: `scripts/write-surface-allowlist.txt`
  stays byte-identical this round.
- New dependencies. CI. The gate stays `make check`.

## Decisions recorded

### Operator (2026-12-03)

| Question | Decision |
|---|---|
| Ambiguous many-to-one lookup | Refused, naming every id. Never guessed. |
| `rb library paths` exit code | 0 whenever a report was printed; completeness lives only in the output (`complete` plus the counts). Exit 1 stays for a copy that cannot be opened and the like. Hence `PathReport.complete` is a field, not something a head derives an exit code from. |
| Size mismatch in the path check | No. |
| Accent / case fallback | Not this round; revisit after the operator's run. |
| `--local-path -` (paths on stdin) | Yes, this round (rb-cli). |
| `.mp4` tags | Follow upstream's rule. |
| Unmapped-prefix grouping depth | 2 by default. |
| Windows rules (drive-letter case, UNC) | Deferred. |
| Mac-side missing-files check | No. |

### Design

| Question | Decision |
|---|---|
| One normaliser | `path_map::normalize(path) -> String`, purely lexical, used for **every** comparison this round: backslashes read as `/`; runs of `/` become one; `.` segments dropped; `..` removes the segment before it (at the root it is dropped; at the start of a relative path it is kept); a trailing `/` dropped (except the root `/` itself). No filesystem access, no symlink resolution. |
| Where it applies | `map_path` matches the **normalised** library path against the normalised `from` of each pair and returns the normalised `to` plus the rest; `reverse` works on normalised paths; the lookup normalises the query and keys `by_library_path` by the normalised library path. The pairs themselves are stored and printed as today (`Display` unchanged), so the golden `path_map` fingerprint does not move. |
| `apply` | `map_path(..)`'s path when a pair matched; otherwise the path with backslashes read as `/`, **exactly as today**. So without a map nothing changes. With a map, a mapped path is now normalised (`//`, `.`, `..`, trailing `/` cleaned); for ordinary paths that is the same string as before. |
| `apply` tie rule | Pairs are compared by the length of their **normalised** `from` (trailing `/` no longer counts); of equal lengths the later pair wins. Today the untrimmed length decided, so `/a/=/x;/a=/y` sent `/a/1` to `/x/1`; now to `/y/1`. Recorded and tested (C0). |
| Reverse, defined | `reverse(p)` is **the preimage of `apply`** over the normalised local path `P = normalize(p)`: one candidate per pair whose normalised `to` covers `P` on a folder boundary (normalised `from` + the rest of `P`), kept only if `map_path` really sends it to `P`; plus `P` itself when no pair's `from` covers `P` (an unmapped path is its own local path). Pair order, then `P`; no duplicates. Why the preimage: it is the only definition under which every `local_path` the SDK prints can be looked up again, mapped or not, and it needs no tie-break of its own. |
| Round-trip property | **Soundness**: for every `q` in `reverse(p)`, `apply(q) == normalize(p)`. **Completeness**: for every library path `q` that is not empty, `normalize(q)` is in `reverse(apply(q))`. Tested over an enumerated set of maps and paths, and end to end over every fixture row (C0, F). No property-test crate. |
| Many-to-one | Two pairs that send different library prefixes to one local prefix (or nested ones) give `reverse` several candidates. The lookup tries every candidate against the library: one track is the answer; none is `not_found`; more than one is `refused` (`AmbiguousLocalPath`) naming the ids (operator). The golden `reference` matcher refuses to guess the same way. The path check counts collisions (`shared_local_paths`). |
| Shadowed pairs | Two pairs with an equal normalised `from`: the later wins (above). `reverse` verifies each candidate through `map_path`, so the earlier pair's `to` yields nothing. The path check reports the earlier pair with `tracks: 0`. |
| Mapped flag | `TrackSummary.mapped: Option<bool>`, serialised only when `Some`: absent when the map is empty; absent for a track whose library path is empty (it has no file to map, and the path check counts it `without_path`, neither mapped nor unmapped); otherwise `Some(true)` when a pair matched, `Some(false)` when none did. The same rule in `tracks`, `track` and `check_paths`. |
| Schema version | `LIBRARY_SCHEMA_VERSION` stays **1**: an optional field and new types are additive under `docs/json-shape.md`'s rule. `mapped` becomes the second documented exception to "nullable fields are `null`, never absent" (after `track_ids`), because absence keeps no-map output unchanged. `schema-library-v1.json` is edited in C0. |
| Rust API | `TrackSummary` gains a field, which breaks struct literals in consumers (rb-cli's render tests build one): this is `0.3.0`, not `0.2.1`. New option types are `#[non_exhaustive]` with `Default`; new report types are not, so consumers' tests can build them by hand as they do today. |
| Lookup input | `track_by_local_path(&Path)` takes the path **as given** and only normalises it lexically. It never joins a working directory: a head that accepts relative paths joins its own working directory first, and only for a path that `path_map::is_cwd_relative` says is one (it contains `/`, does not start with `/`, has no `\`, is not a drive form `X:/`/`X:\`, and is not URI-like `scheme:`). A bare name (`a.mp3`), a drive path, a URI-like path is passed as is. Not UTF-8 -> `not_found`. |
| Which library paths can be looked up | POSIX-absolute paths (`/Volumes/...`, a cloud row as this machine resolves it): yes. Drive paths (`C:\Music\...`, matched as `C:/Music/...`): yes. Bare names and URI-like text: yes, as stored. A path stored relative **with** a `/` (`Music/a.mp3`): yes through the SDK; a head that joins its working directory to such an argument cannot reach it, and says so. An empty library path: never (it is not in the index). |
| Ids that are not numbers | Upstream's index reads such an id as 0 (`unparsed_ids`), so the details of that row cannot be fetched by id. A lookup whose match is such a row is **refused** (`UnaddressableTrack`), never answered with another row. After fetching details, the SDK also checks that the details' normalised `library_path` is the key that matched; a difference is `internal`. |
| Lookup touches no file | String work against the library only: a local path that does not exist is still found. |
| Path check is stat only | `std::fs::metadata` (follows symlinks: a link to a file is `present`, a dangling one `missing`). No file or folder is opened, read, listed or written. The proof is an inotify test that watches `OPEN`, `ACCESS` and every write event (PC). |
| `stat_files: false` | The check **stats no mapped file or folder**. (Opening the copy may still stat: upstream's load checks cloud-shared tracks' copies on this machine, below.) |
| Path states | `PathState`: `present`, `missing`, `wrong_kind`, `error`. A file: `wrong_kind` = exists, not a regular file. A pair's root: `wrong_kind` = exists, not a folder; every track under such a root counts `missing` (no file can exist under it). The same wording in the type's comment, PC step 3 and `docs/library.md`. |
| Mount points | Each pair's root carries `mount_point: Option<bool>`: whether the root's device (`st_dev`) differs from its parent folder's. One extra stat per pair; still stat only; `None` when not checked, the root is not present, or the platform has no `st_dev`. An empty folder where a mount should be shows `mount_point: false` beside every track `missing`, so an unmounted share is visible. |
| Path check cost | Serial, in path order: per pair, the root and its parent; then one stat per distinct parent folder of its tracks; then one per file in a folder that is present. A missing root or folder settles its tracks with no further stat. An error other than not-found or permission-denied (a timeout, `EIO`, a stale handle) stops stat'ing **that pair**: its remaining tracks count `error` with "not checked: <first error>". So a dead mount costs one timeout per pair, not per track. `stat_calls` is in the report. No threads. Each stat on NFS is a round trip to the server unless cached; the scale test's local-disk time is a floor, not the NFS cost; the operator's first run on the real mount gives that number. |
| Parent stat only for a folder root (PC) | The root's parent is stat'ed only when the root is a folder: `mount_point` is null for any other root, so the stat would buy nothing, and behind a dead mount it could cost a second timeout. A pair costs two stats when its root is a folder and one otherwise. |
| Stat errors that do not stop a pair (PC) | Besides not-found and permission-denied, a name the system refuses without looking (`InvalidInput`: a NUL in it; `InvalidFilename`: too long for the file system) is `error` for that path and the check goes on: it is an answer about one path, not about the mount. `ELOOP`, a timeout, `EIO` and a stale handle stop the pair. |
| A failed stat of the root's parent (PC) | Under the stop rule like any other stat. Not-found or permission-denied: `mount_point` null, the pair goes on. Any other error stops the pair before a file is stat'ed: every track counts `error` with "not checked: <message>", `mount_point` null. Unlike a root in error, `root` stays `present` (the root's own stat worked) and `root_error` null (it holds only the root's own message). |
| Unmapped prefixes | Unmapped library paths (normalised) are grouped by the first `prefix_depth` folders of their parent folder (default 2: `/Volumes/<DRIVE>`, `C:/Music`). A parent with fewer folders is its own prefix (`/a.mp3` -> `/`). A path with no `/` has no folder: prefix `""`, which heads show as "no folder". Most tracks first, then by prefix. |
| Completeness | `PathReport.complete`: no unmapped track, and, when files were checked, no `missing`, `wrong_kind` or `error` in any pair. Tracks without a path and shared local paths do not count against it. Information only (operator): no head turns it into an exit code. |
| Ambiguity's error kind | `refused` ("understood and declined on purpose": the lookup will not guess). `docs/json-shape.md` widens the kind's description. No new `ErrorKind`. |
| Where `library_path` comes from | `LibraryCopy::open` loads the index through upstream, which resolves every row's path **on the machine that reads the copy** (`rbl_db::Library::track_paths` -> `TrackPaths::resolve`): the library's drive substitution, this machine's Dropbox folder (`Library::dropbox_folder`, from rekordbox's setting or `~/.dropbox/info.json`), and for this library's own cloud-shared tracks a check (`Path::is_file`) for the local copy. So `library_path`, and therefore what the map must match, can differ between a Mac and a server for the same copy. `docs/library.md` says so in *Path map*. |
| `.mp4` | Upstream's import reads only the extensions in `rbl_db::import::AUDIO_EXTENSIONS` (`mp3 m4a aac flac wav aiff aif ogg opus` at `v1.11.0`, `import.rs:16`) through `rbl_db::import::is_audio` (`:211`), and `read_tags` refuses any other (`:349`). The SDK keeps that rule. AF's test takes its expectation **from that predicate** (`is_audio(path)`): false today, so `read_tags` on `.mp4` must be `unsupported`; if upstream adds `mp4`, the predicate turns true and the test expects a normal read, so the canary does not turn BROKEN over it. Analysis decodes by content, so `analyze_file` on `.mp4` works either way. |
| Golden | `mapped` is **not compared** in the `library` set: it follows from `library_path` (compared) and the path map (pinned by the fingerprint rule, exit 30 on a different map). The comparison drops the key on both sides, so a stored `0.2.0` baseline (no key) compares clean against `0.3.0` output. The baseline file stays `version: 1`. This lands in **C0**, before any code can set the flag. The normaliser can change a mapped `local_path` that holds `//`, `.`, `..` or a trailing `/`; C0's acceptance runs the compare on the frozen copy before merging (below). |
| Nightly checkout | The SDK checkout the nightly archives is pulled **only after `v0.3.0` is tagged**, never to a C0 or slice commit. |
| Release | C0 sets `0.3.0-alpha.1` (tagged on merge; rb-cli C0 pins it). After F, PC and AF, a version PR sets `0.3.0`, tagged `v0.3.0`. |

### Contract amendments

A slice that finds a bug or a gap in C0's contract (a type, a signature, the
normaliser, the reverse rule, a fixture row) **stops and asks** the
orchestrator. It does not change a C0-owned file. The fix lands as a C0
follow-up PR on `main` (branch `feat/path-mapping-contracts-<n>`, the same
gate), and the open slices rebase on it. If the fix changes a public type,
the follow-up also tags the next `0.3.0-alpha.<n>` and rb-cli moves its pin.

## What upstream gives us at v1.11.0

Read from the upstream checkout at the pinned tag.

| Need | Upstream | Consequence |
|---|---|---|
| Library path | `rbl_index::load` resolves each row through `rbl_db::Library::track_paths()` -> `TrackPaths::new(drive_mapping, dropbox_folder, own_device_id)` and `TrackPaths::resolve`, which "looks at the file system only for cloud-shared tracks" (`track_path.rs:158`) | `library_path` is this machine's reading; see *Decisions*. |
| Import extensions | `import::AUDIO_EXTENSIONS`, `import::is_audio`, `read_tags` refusing other extensions; `mp4_file_type` set only for `.m4a` | `.mp4` tags follow `is_audio`. |
| Decode | `rbl_audio::MonoStream::open`: symphonia probe by content, the extension as a hint; `rekordbox_lead` adds rekordbox's MP3 lead frames | `.mp4` decodes like `.m4a`; lossy durations move by codec frames and the lead, so AF asserts only an upper bound. |

## Layout after this round

```
crates/rbx-sdk/src/
  path_map.rs          + normalize, is_cwd_relative, MappedPath, pairs, map_path, reverse (C0)
  error.rs             + LibraryError::{UnknownLocalPath, AmbiguousLocalPath, UnaddressableTrack} (C0)
  testing.rs           + Fixture::Mp4Aac, decode_mono (C0)
  testing/library.rs   + LibrarySpec::odd_paths() (C0)
  library/
    mod.rs             + mod lookup, mod paths, re-exports (C0, then frozen)
    model.rs           + TrackSummary.mapped, path-check and lookup types (C0)
    copy.rs            + by_library_path field, three public methods delegating (C0, then frozen)
    tracks.rs          mapped flag (F)
    lookup.rs          lookup by local path (C0 stub, F)
    paths.rs           the path check (C0 stub, PC)
crates/rbx-sdk/tests/fixtures/audio/tone-aac.mp4   (C0)
tools/rbx-golden/src/library.rs                    `mapped` left out of the compare (C0)
```

## Dependencies

None new. `rustix` (`fs`, already an optional dependency under `rekordbox`)
gives the inotify tests what they need; `st_dev` comes from
`std::os::unix::fs::MetadataExt`.

## The merge gate

`make check`, unchanged. Integration tests that need tags or the library start
with `#![cfg(feature = "rekordbox")]` (as `tests/tags_read.rs` does); the
inotify ones also with `target_os = "linux"`. AF's decode tests need only
`test-support`, so they run in the default build too.

---

## C0: contracts (lands on `main` before any slice starts)

Branch `feat/path-mapping-contracts`. Agent: **`builder-deep`** (the
normaliser, the reverse rule and its proof, and the golden change that keeps
the nightly clean are the correctness core of the round). Sets the workspace
version to `0.3.0-alpha.1`; the orchestrator tags the merge commit
`v0.3.0-alpha.1`.

### Files

| Path | Content |
|---|---|
| `Cargo.toml`, `Cargo.lock` | `version = "0.3.0-alpha.1"`; nothing else. |
| `crates/rbx-sdk/src/path_map.rs` | Implemented (below), with the table and property tests. `apply` is rewritten on top of `map_path`; its existing tests pass unchanged, plus the tie-rule row. |
| `crates/rbx-sdk/src/library/model.rs` | `TrackSummary.mapped` and the types below; `PathCheckOptions::{default, validate}` implemented with unit tests. |
| `crates/rbx-sdk/src/library/mod.rs` | `mod lookup; mod paths;`, re-exports. Frozen after C0. |
| `crates/rbx-sdk/src/library/copy.rs` | Field `by_library_path: OnceLock<HashMap<String, Vec<u32>>>` (normalised non-empty library path to rows, built on first lookup); public `track_by_local_path`, `tracks_by_local_path`, `check_paths` delegating to `lookup.rs` / `paths.rs`. Frozen after C0. |
| `crates/rbx-sdk/src/library/lookup.rs`, `paths.rs` | `pub(super)` functions with the signatures F and PC need, stub bodies returning `LibraryError::Internal("not implemented in the contract release")`. |
| `crates/rbx-sdk/src/library/tracks.rs` | `summary()` sets `mapped: None`; F owns the file afterwards. |
| `crates/rbx-sdk/src/lib.rs` | Root re-exports of the new public items (behind `rekordbox` where they live in `library`). |
| `crates/rbx-sdk/src/error.rs` | Three `LibraryError` variants (below), with rows in `library_error_info_and_usage`. |
| `crates/rbx-sdk/src/testing.rs` | `Fixture::Mp4Aac`; `pub fn decode_mono(path: &Path) -> Result<DecodedMono, AnalyzeError>` and `pub struct DecodedMono { pub sample_rate: u32, pub source_channels: u16, pub samples: Vec<f32> }` (the whole file as the analysis sees it, through `run::decode::decode_with`). Reads only: no new write site. |
| `crates/rbx-sdk/src/testing/library.rs` | `LibrarySpec::odd_paths()`: the default spec plus five rows, so existing tests that count 12 tracks are untouched: a cloud-style `/contents_1/odd/cloud.mp3`, a path with no `/` (`no-slash.mp3`), an empty path, a doubled slash (`/library-prefix/music//double/x.mp3`) and a trailing slash (`/library-prefix/music/trailing/`). No new write site (the rows are data). |
| `crates/rbx-sdk/tests/fixtures/audio/tone-aac.mp4` + `README.md` | Made by **stream copy** of the committed M4A, so the AAC packets are the same bytes: `ffmpeg -hide_banner -loglevel error -y -i tone-aac.m4a -map_metadata -1 -fflags +bitexact -c copy -f mp4 tone-aac.mp4`, written beside the other commands. |
| `crates/rbx-sdk/tests/fixtures_untagged.rs` | The `.mp4` has no `ilst` items; the size test lists all seven. **Budget**: measure; if the total stays under 200 000 bytes only the list changes; if not, raise the bound to the smallest round number above the new total, with a comment naming the `.mp4` as the reason. |
| `crates/rbx-sdk/tests/schema_library.rs` + `tests/fixtures/schema-library-v1.json` | Summaries with `mapped` absent, `true`, `false`; a `PathReport` (files checked, one pair with an example of each state and `mount_point`, one unchecked pair, an unmapped prefix, the `""` prefix, a shared local path); `LocalTrackOutcome` found and failed. Round trip; every `schema_version` equals `LIBRARY_SCHEMA_VERSION`. A test that a summary with `mapped: None` serialises to exactly the `0.2.0` key set (written out). |
| `crates/rbx-sdk/tests/library.rs` | Only the literal near line 983 (`mapped: None`). |
| `tools/rbx-golden/src/library.rs` | `diff`'s `tracks` closure removes the `mapped` key from both values; the comment says why. Unit test: a baseline built from JSON without `mapped` against a capture with `Some(true)`/`Some(false)` is clean; a real change beside it is still reported. |
| `tools/rbx-golden/tests/golden.rs` | Integration: `baseline --set library` with `RBX_GOLDEN_PATH_MAP` set; remove every `mapped` key from `library.json` (a `0.2.0`-shaped file) -> `compare` exit 0; add `"mapped": true` to every track -> 0; tamper a `bpm_x100` beside it -> 10. |
| `docs/json-shape.md` | `mapped` in the summary row and the example; the exception sentence; *Path check* and *Lookup by local path* tables with an example each; `refused` also covers an ambiguous or unaddressable lookup. |
| `docs/library.md` | *Path map* rewritten: the normaliser, both directions, the preimage rule, both properties, the tie rule, many-to-one, shadowed pairs, the mapped flag (empty paths included), the lookup input rule and the table of path shapes that can be looked up, ids that are not numbers, and where `library_path` comes from (upstream's resolution on this machine). A *Path check* section with the rules, states, mount points and the cost model. Placeholders only. |
| `docs/golden.md` | One paragraph under *The `library` set*: `mapped` is not compared, and why. |

### `path_map.rs`, implemented in C0

```rust
/// Lexical only: `\` -> `/`, `//` -> `/`, `.` dropped, `..` folded, trailing `/` dropped.
pub fn normalize(path: &str) -> String;
/// Whether a head should join its working directory to `path` (see Decisions).
pub fn is_cwd_relative(path: &str) -> bool;

/// The pair a library path went through and where it lands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MappedPath { pub pair: usize, pub path: String }   // pair: index in map order; path normalised

impl PathMap {
    pub fn pairs(&self) -> impl ExactSizeIterator<Item = (&str, &str)> + '_;  // as stored, map order
    /// The longest normalised `from` covering normalize(library_path), the later of equals; or None.
    pub fn map_path(&self, library_path: &str) -> Option<MappedPath>;
    /// map_path's path, else the path with backslashes read as `/` (as today).
    pub fn apply(&self, library_path: &str) -> String;
    /// Every library path q (normalised) with apply(q) == normalize(local_path).
    pub fn reverse(&self, local_path: &str) -> Vec<String>;
}
```

Tests (in-file):
- `normalize` table: `\`, `//`, `/./`, `/a/../b`, `/..`, `../a` (kept),
  trailing `/`, `/`, `""`, `C:\Music\..\x`, a bare name.
- `is_cwd_relative` table: `a/b` and `./a` yes; `/a`, `a.mp3`, `C:/x`, `C:\x`,
  `Music\x`, `file:///x`, `""` no.
- Map table: one pair; nested `from`s (`/a=/x;/a/b=/y`: `/x/b/1` reverses to
  nothing through the first pair, because `apply("/a/b/1")` is `/y/1`);
  many-to-one (`/A=/m;/B=/m` gives `/A/1` and `/B/1`); shadowed equal `from`;
  **trailing-slash shadowing** (`/a/=/x;/a=/y`: `apply("/a/1")` is `/y/1`,
  and `reverse("/x/1")` is empty apart from `/x/1` itself when nothing covers
  it); identity pair; `from` and `to` of `/`; a backslash `from`
  (`C:\Music=/w`: `/w/x` reverses to `C:/Music/x`); a doubled slash in a
  library path maps; a path no pair covers reverses to itself; a path some
  `from` covers but no `to` does reverses to nothing; the empty map reverses
  every path to its normal form.
- **Properties**, enumerated: maps of up to three pairs from a pool of about
  ten (the shapes above), every order; paths of up to three components from a
  small alphabet, with backslashes, doubled slashes, `.`/`..` and trailing
  slashes mixed in. For each: soundness, completeness (non-empty paths), no
  duplicates in `reverse`, and `apply` unchanged from `0.2.0` for every path
  no pair covers.

### Library types (`library/model.rs`), `LIBRARY_SCHEMA_VERSION` 1

```rust
// TrackSummary, after local_path:
/// Whether a pair of the path map matched `library_path`. Absent when no map is
/// set and for a track with an empty library path.
#[serde(default, skip_serializing_if = "Option::is_none")]
pub mapped: Option<bool>,

#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathCheckOptions {
    pub stat_files: bool,      // default true; false: stats no mapped file or folder
    pub prefix_depth: usize,   // default 2; 0 is invalid_options
    pub examples: usize,       // default 3: per pair and state, per unmapped prefix, shared paths
}
impl PathCheckOptions { pub fn validate(&self) -> Result<(), LibraryError>; }

/// A file: wrong_kind = exists, not a regular file. A pair's root: wrong_kind =
/// exists, not a folder (its tracks then count `missing`).
pub enum PathState { Present, Missing, WrongKind, Error }   // snake_case

pub struct PathReport {
    pub schema_version: u32,
    pub source: String,                    // the master.db given
    pub path_map: String,                  // the map's spec (Display), "" when empty
    pub complete: bool,                    // see Decisions; information only
    pub tracks: usize,                     // = without_path + mapped + unmapped
    pub without_path: usize,               // empty library path
    pub mapped: usize,
    pub unmapped: usize,
    pub files_checked: bool,
    pub stat_calls: usize,
    pub pairs: Vec<PairReport>,            // every pair, map order, also those with 0 tracks
    pub unmapped_prefixes: Vec<UnmappedPrefix>,   // most tracks first, then by prefix
    pub shared_local_paths: usize,         // local paths that two or more mapped tracks land on
    pub shared_examples: Vec<SharedLocalPath>,    // by local path
    pub provenance: LibraryProvenance,
}
pub struct PairReport {
    pub from: String, pub to: String, pub tracks: usize,
    pub root: Option<PathState>,           // null when files were not checked
    pub root_error: Option<String>,
    pub mount_point: Option<bool>,         // root's st_dev differs from its parent's; null unless root present
    pub files: Option<FileCounts>,         // null when files were not checked
}
pub struct FileCounts {
    pub present: usize, pub missing: usize, pub wrong_kind: usize, pub error: usize,
    pub examples: Vec<FileExample>,        // up to `examples` per state, collection order
}
pub struct FileExample {
    pub id: String, pub library_path: String, pub local_path: String,
    pub state: PathState, pub error: Option<String>,
}
pub struct UnmappedPrefix { pub prefix: String, pub tracks: usize, pub examples: Vec<TrackPath> }  // "" = no folder
pub struct TrackPath { pub id: String, pub library_path: String }
pub struct SharedLocalPath { pub local_path: String, pub ids: Vec<String> }

#[serde(tag = "status", rename_all = "snake_case")]
pub enum LocalTrackOutcome { Found(TrackDetails), Failed(LocalLookupFailure) }
pub struct LocalLookupFailure {
    pub schema_version: u32,
    pub local_path: String,                // as given, lossy UTF-8
    pub error: ErrorInfo,
    pub candidates: Vec<String>,           // reverse's answer: the library paths tried
    pub ids: Vec<String>,                  // ambiguous: every id; unaddressable: the row's; else empty
}
```

Serde as the existing library types. Every field of the new types is present
in the JSON (`null` when empty).

### `LibraryCopy` additions (`copy.rs`), signatures final

```rust
/// `local_path` as given (no working directory joined), normalised lexically.
pub fn track_by_local_path(&self, local_path: &Path) -> Result<TrackDetails, LibraryError>;
/// In input order, never stopping at a failure.
pub fn tracks_by_local_path<'a>(&'a self, paths: &'a [PathBuf])
    -> impl Iterator<Item = LocalTrackOutcome> + 'a;
/// The whole collection, against this copy's path map.
pub fn check_paths(&self, options: &PathCheckOptions) -> Result<PathReport, LibraryError>;
```

### Errors (`error.rs`)

| Variant | Display | `info().kind` |
|---|---|---|
| `UnknownLocalPath { path: String, covered: bool }` | `no track at local path `p``, plus ` (no path-map pair covers it)` when a map is set and no pair's `to` covers it | `not_found` |
| `AmbiguousLocalPath { path: String, ids: Vec<String> }` | `local path `p` matches N tracks (ids a, b): not guessed` | `refused` |
| `UnaddressableTrack { path: String }` | `the track at local path `p` has an id that is not a number, so it cannot be read` | `refused` |

`PathCheckOptions::validate` returns `InvalidOptions` (usage) for
`prefix_depth: 0`.

### C0 acceptance

- `make check` passes; the `0.2.0` suite passes unchanged apart from the
  literal in `tests/library.rs`.
- The normaliser, `is_cwd_relative`, map table and properties pass; `apply`'s
  existing tests pass unchanged.
- Without a map, `tracks`/`track` JSON is byte-identical to `0.2.0`'s (the
  schema test proves the key set; C0 sets `None` everywhere).
- `scripts/check-write-surface.py` passes and
  `git diff --exit-code main -- scripts/write-surface-allowlist.txt` is clean.
- Golden unit and integration tests pass. **Before merge** the orchestrator,
  on the host with the frozen copy, runs `make golden-compare ARGS="--set
  library"` from the C0 branch with the nightly's `RBX_GOLDEN_MASTER_DB` and
  `RBX_GOLDEN_PATH_MAP`: exit 0. If a `local_path` differs only by the
  normaliser (a doubled slash, `.`, `..`, a trailing `/` in the stored path),
  that is this plan's deliberate change: record the ids in the PR and
  re-baseline the `library` set on purpose after `v0.3.0`, before the nightly
  checkout is pulled.
- `tests/fixtures_untagged.rs` passes for seven fixtures under the stated
  budget.
- No host names, homelab addresses or real paths in any doc.

---

## Slices (all branch from `main` after C0; paths disjoint)

### F: the mapped flag and lookup by local path

Branch `feat/path-mapping-lookup`. Agent: `builder`.

Owns: `crates/rbx-sdk/src/library/{tracks,lookup}.rs`,
`crates/rbx-sdk/tests/{library_mapped,library_lookup}.rs`.

Delivers:
- `tracks.rs`: `mapped` = `None` when the map is empty or the library path is
  empty, else `Some(map.map_path(&library_path).is_some())`; `local_path`
  through `apply`.
- `lookup.rs`: not UTF-8 -> `UnknownLocalPath`; `normalize`; `reverse`; each
  candidate looked up in `by_library_path`; distinct rows: none ->
  `UnknownLocalPath` (`covered` = some pair's `to` covers the path); one whose
  index id is 0 while `unparsed_ids() > 0` -> `UnaddressableTrack`; one ->
  its details, then the check that the details' normalised `library_path` is
  the matched key (`internal` otherwise); more -> `AmbiguousLocalPath`, ids in
  collection order. `tracks_by_local_path` fills `candidates` and `ids`. Every
  upstream call wrapped as the rest of `library/`.

Tests (fixture libraries from `testing::fixture_library` in temp dirs):
- **Flag**: no map -> every summary and details without `mapped`, JSON key
  set equal to `0.2.0`'s; `/library-prefix=/local` -> 11 `Some(true)`, the
  `C:\Music` row `Some(false)`; adding `C:\Music=/local/win` -> all 12 true;
  `/library-prefix/mus=/x` -> all false; on `odd_paths()` the empty-path row is
  `None` with and without a map; `track(id)` agrees with the list row; search,
  sort and paging keep the flags.
- **Round trip**, end to end, on `odd_paths()` with no map, with
  `/library-prefix=/local`, and with the Windows pair added: for every track
  with a non-empty path, `track_by_local_path(t.local_path)` returns `t`. This
  covers the `C:\Music\...` row, the cloud row (as this machine resolves it),
  the no-slash row, the doubled-slash row and the trailing-slash row. The
  empty-path row is not in the index: a lookup of `""` is `not_found`.
- **Path forms**: `/local/./music/../music/alpha/x.mp3`, a doubled slash and a
  trailing slash in the query find the clean form's track.
- **Many-to-one**: a spec with `.../alpha/same.mp3` and `.../bravo/same.mp3`,
  map `/library-prefix/music/alpha=/m;/library-prefix/music/bravo=/m` ->
  `/m/same.mp3` is `refused` with both ids and both candidates; a name only
  under `alpha` is found.
- **Not found**: under `/local` with no track -> `covered: true`; outside every
  `to` with a map set -> the uncovered message, `candidates` = the path
  itself.
- **Unaddressable**: a spec row whose id is not a number -> its path is
  `refused` (`UnaddressableTrack`), never another track.
- **No filesystem**: every lookup uses paths that do not exist on disk; a
  relative path is matched as written (the SDK joins no working directory).
- `tracks_by_local_path`: found, not found, ambiguous and unaddressable in
  input order; the failed lines match `docs/json-shape.md`.

Proof: `make check`.

### PC: the path check

Branch `feat/path-mapping-path-check`. Agent: **`builder-deep`**.

Owns: `crates/rbx-sdk/src/library/paths.rs`,
`crates/rbx-sdk/tests/{library_paths,library_paths_no_open}.rs`,
`docs/library.md` (after C0).

Delivers `check_paths` as *Decisions* describe:
1. `validate()`; one pass over the collection in row order: empty path ->
   `without_path`; `map_path` -> the pair's list, else the unmapped prefix
   (*Decisions*: first `prefix_depth` folders of the normalised parent; fewer
   -> the parent; no `/` -> `""`).
2. Shared local paths among mapped tracks.
3. With `stat_files`, per pair in map order: stat the root (normalised `to`)
   and its parent (for `mount_point`). Root `missing` -> its tracks
   `missing`; root `wrong_kind` (exists, not a folder) -> its tracks
   `missing`; root `error` -> its tracks `error` with the root's message; in
   each case no further stat for the pair. Root present: tracks sorted by
   local path, grouped by parent folder; stat each folder once; a folder
   missing or not a folder settles its files `missing`; a present one stats
   each file: a regular file -> `present`, anything else -> `wrong_kind`,
   `NotFound`/`NotADirectory` -> `missing`, `PermissionDenied` -> `error` and
   continue; any other error -> `error`, and every remaining track of the
   pair `error` with "not checked: <first error>". Counts, then examples per
   state in collection order. `complete` last.
4. The stat goes through one internal function generic over the stat call,
   so classification, `mount_point` and the stop rule are unit-tested with a
   fake.
5. `docs/library.md` *Path check*: each field, the states (one wording with
   `PathState`), mount points, the stop rule, the cost model, that unmapped
   tracks are never stat'ed, and that `stat_files: false` stats no mapped file
   while the copy's load may still stat cloud-shared tracks' copies.

Tests (`tests/library_paths.rs`; fixture library in one temp dir, a "music"
tree in another, files written with `testing::audio_fixture` and folders with
`create_dir_all` in the test itself, so no new write site ships):
- Default spec, map `/library-prefix/music=<music>`: most files present; one
  artist folder absent; one file absent in a present folder; one track's path
  a directory -> `wrong_kind`; a folder with mode 000 -> its files `error`
  (skipped with a note as root); the `C:\Music` row -> unmapped prefix
  `C:/Music`. Every count and example, `complete: false`.
- `odd_paths()`: the empty row -> `without_path`; the no-slash row -> prefix
  `""`; the doubled- and trailing-slash rows map to their normalised local
  paths.
- All files present and the Windows pair mapped to a present folder ->
  `complete: true`.
- A root that is a plain file -> root `wrong_kind`, its tracks `missing`, one
  stat for the pair's tracks. A missing root -> root `missing`, its tracks
  `missing`, `mount_point` null.
- `mount_point`: false for a folder in the temp tree; true for a root on
  another device when the machine has one the test can name (`/proc` or a
  `tmpfs` it finds in `/proc/self/mountinfo`; skipped with a note otherwise);
  the fake-stat unit test covers both answers regardless.
- `stat_calls` exact for a known layout (2 per pair + folders + files in
  present folders).
- A pair no track uses -> `tracks: 0`, root still stat'ed. Shadowing, by the
  tie rule: `/library-prefix/music/=<a>;/library-prefix/music=<b>` -> the
  **earlier** pair (`.../music/`) has `tracks: 0`, every track under the
  later.
- No map -> `pairs` empty, every track unmapped, `stat_calls` 0, not
  complete. `stat_files: false` -> `files_checked: false`, `root`, `files`,
  `mount_point` null, `stat_calls` 0, complete exactly when nothing is
  unmapped.
- `prefix_depth` 1, 2 and 3; `examples` 0 and 1; `prefix_depth` 0 ->
  `invalid_options`.
- Many-to-one map -> `shared_local_paths` and examples with both ids.
- Unit (fake stat): the classification table; a timeout on the third file
  marks the rest of that pair "not checked" and leaves the next pair alone.
- **Scale** (one test, local disk): a generated spec of 3,000 tracks in 300
  folders, all present -> `stat_calls` = 2 + 300 + 3,000, and the elapsed
  time printed (not asserted). The 3,000 local files are empty files, not
  copies of an audio fixture: the check only stats them, and empty files keep
  about 24 MB out of the temp folder. `docs/library.md` quotes the time as a
  local-disk floor only, not as the NFS cost.
- JSON round trip of each report above.

**No file is opened** (`tests/library_paths_no_open.rs`, its own test binary
for the same reason as rb-cli's `tags_read_no_write_events.rs`; linux only):
open the `LibraryCopy` first (it reads the library's folder, which is not
watched); add an inotify watch on every folder of the music tree with `OPEN`,
`ACCESS`, `CLOSE_WRITE`, `CLOSE_NOWRITE`, `MODIFY`, `ATTRIB`, `CREATE`,
`DELETE`, `MOVED_FROM`, `MOVED_TO`; drain; run `check_paths` (present,
missing and wrong-kind entries all reached); assert **no event at all**.
Controls: reading one file shows `OPEN` and `ACCESS`; a write-mode open shows
`CLOSE_WRITE`, so the watch is not blind.

Proof: `make check`.

### AF: decode tests on every committed format, and the `.mp4`

Branch `feat/path-mapping-formats`. Agent: `builder`.

Owns: `crates/rbx-sdk/tests/{formats_decode,formats_mp4}.rs`.

The fixtures are one second of a 440 Hz sine: too short for a beat or a key,
and lossy codecs move timing by whole frames. So these tests prove only that
each format decodes and that lossless formats decode to the same samples.
Timing accuracy on real audio (including MP3 and AAC delay and rekordbox's
MP3 lead) is covered by the golden sets, whose `bpm.first_beat_ms` and
segment times are compared within 2 ms on the operator's real corpus. No SNR,
cross-correlation or waveform assertions: they would add measured-value
tolerances that a harmless decoder change could break.

Tests (`formats_decode.rs`; default features plus `test-support`), for MP3,
AIFF, FLAC, WAV, M4A (AAC), M4A (ALAC) and MP4 (AAC):
- `analyze_file` with `bpm,key,waveform`: status `analyzed`, no step
  `failed`; `sample_rate` 44,100; `source_channels` 1; `duration_ms` above 0
  and at most 1,100.
- `testing::decode_mono`, exact: ALAC equals FLAC sample for sample (the same
  16-bit PCM); AIFF equals WAV (the same 8-bit values); MP4 (AAC) equals M4A
  (AAC) (the same packets: C0 made the `.mp4` by stream copy).

Tests (`formats_mp4.rs`, `#![cfg(feature = "rekordbox")]`); the expectation
is upstream's own predicate, `let imported = rbl_db::import::is_audio(path)`:
- Untagged `.mp4`: if `imported` is false (as at `v1.11.0`), `read_tags` is
  `unsupported` with "is not a format rekordbox plays" and `read_tags_files`
  gives a `failed` line; if true, `read_tags` succeeds with the file stem as
  title.
- The `.mp4` tagged with `tag_with_lofty` (title, artist, a picture): the same
  branch on `imported` for `read_tags` and `read_artwork`; the same bytes
  copied to `.m4a` always read those fields, `rekordbox_file_type` 4 and the
  picture (the content is fine; the extension is upstream's rule).
- An assertion that `imported` equals
  `rbl_db::import::AUDIO_EXTENSIONS.contains(&"mp4")`, so the test documents
  which upstream rule it follows.

Proof: `make check`.

### Version PR `0.3.0`

Branch `chore/release-0.3.0`. Orchestrator. After F, PC and AF are merged:
`version = "0.3.0"`; `README.md` status (path mapping both ways, mapped flag,
path check; tag writing still not available) and the *Docs* line for
`docs/library.md`; `make check`. Tag the merge commit `v0.3.0`. Tags are never
moved; a fix is `0.3.1`.

---

## Order and parallelism

```
C0 contracts ──> tag v0.3.0-alpha.1 ──> rb-cli C0
   ├── F  mapped flag + lookup ───┐
   ├── PC path check ─────────────┼──> version PR 0.3.0 ──> tag v0.3.0 ──> pull the nightly's checkout
   └── AF formats + .mp4 ─────────┘                                  └──> rb-cli pin step
```

- F, PC and AF are built in parallel after C0; their paths are disjoint.
  Merge in any order. A contract problem found in any of them goes through
  *Contract amendments*.
- rb-cli's slices depend on these: its `paths` command's end-to-end tests need
  PC on `main`, its lookup and flag tests need F. Until then rb-cli builds
  only render code and argument handling against C0's stubs.
- The golden change is in C0, and the nightly's checkout is pulled only after
  `v0.3.0` is tagged: two independent guards against a night on which the
  control build meets a flag the compare does not expect.
- After `v0.3.0` (orchestrator, on the host that runs the nightly): if C0's
  check found normaliser-only `local_path` changes, re-baseline the `library`
  set on purpose (`make golden-baseline ARGS="--set library --force"`) first;
  then pull the SDK checkout the nightly archives, run the nightly unit once
  by hand and read `latest.txt`: the control must be CLEAN against the stored
  `v1.11.0` baseline. A CHANGED on `track.mapped` or a 30 there is a C0 bug.
- Nothing changes in `scripts/` or `deploy/`: the canary already runs the
  `rekordbox` tests on every candidate, and the `.mp4` test follows
  upstream's predicate, so an upstream change there is no BROKEN.

## For the critic

`builder-deep`: **C0** (the normaliser, the reverse rule and its properties,
the tie rule, the golden change) and **PC** (filesystem semantics, the cost
and stop rules, mount points, the no-open proof). F and AF are `builder`.

Risks to look at:
1. **The shape change and the nightly.** `mapped` is absent without a map and
   ignored by the golden compare; an old `library.json` must deserialise (the
   field is `Option` with `default`, inside a `flatten` inside an internally
   tagged enum, which serde buffers).
2. **The normaliser changes mapped output for odd paths.** Ordinary paths are
   unchanged; a stored `//`, `.`, `..` or trailing `/` now maps to a clean
   local path. C0 checks the frozen copy before merging.
3. **The tie rule changes one edge.** A trailing-slash `from` no longer beats
   an equal one without it; the later pair wins. A user map relying on the old
   order changes meaning; the path check shows it (`tracks: 0` on the loser).
4. **Reverse semantics.** The preimage includes the path itself when no `from`
   covers it, so every printed `local_path` round-trips; it cannot match a
   track a pair also claims, because that path is covered.
5. **Refusing ambiguity and unaddressable rows.** The lookup answers only when
   exactly one addressable row matches.
6. **NFS cost and hangs.** Serial stats, folder and root memo, the stop rule
   per pair. A soft mount's timeout applies once per pair; a hard mount that
   hangs hangs the call (`docs/library.md` says so). The local scale timing
   says nothing about NFS.
7. **Name forms.** macOS file systems are case-insensitive by default and may
   store decomposed names; a server's keep bytes. A name that differs only
   that way shows as `missing` (operator: revisit after the first run).
8. **Where `library_path` comes from.** Upstream's resolution on the reading
   machine (drive substitution, Dropbox folder, cloud copies). The map is
   written for the machine that runs it.
9. **API break.** `TrackSummary` gains a field; hence `0.3.0`.
10. **Fixture budget.** The `.mp4` is a stream copy of the M4A, about the same
    size; the budget moves only if measured over it.

## Follow-ups (not this round)

- **Ignore list for the path check**: prefixes that are absent on purpose
  (a drive that never comes to this machine), so `complete` can be true
  without mapping them.
- Accent and letter-case fallback, if the operator's run shows names that
  differ only that way.
- Windows rules: drive-letter case, UNC paths.

## Open questions

None outstanding: the operator decided every question the first draft raised
(*Decisions recorded*, *Operator*).
