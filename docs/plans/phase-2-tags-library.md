# Phase 2: tags and library reads

Status: proposed, revised 2026-12-03 after critic review (verdict: proceed with
changes, tag writing gated by a probe). Base branch: `main`. Slug:
`phase-2-tags-library`.
Companion plan in the CLI repo: `rb-cli/docs/plans/phase-2-tags-library.md`.
Builds on `docs/plans/phase-1-analysis.md` (built and merged; SDK `v0.1.1`).

## Goal

Two new capabilities, as stable serde types like phase 1's results:

1. **Tags.** Read every field rekordbox imports from an audio file, plus its
   artwork, using upstream's own reader. Write one or more fields with a
   verified rewrite (new file built beside the original, the audio compared
   byte for byte, every other tag item kept, then renamed over it), with a
   dry run that reports what would change. The SDK refuses rather than risk
   losing a frame, and never touches a field it was not asked to change.
   Which fields a caller may write is the caller's policy. **Writing is
   gated**: it is built only after a read-only probe of the real music
   folder (S0) has shown how real files behave, and the operator has decided
   the rules S0's numbers bear on.
2. **Library reads.** Open a **copy** of a `master.db` (always a private temp
   copy, never the file given), then list, search and sort tracks, list
   playlists, folders and histories with their tracks, and give one track's
   details (BPM, key, cue summary, analysis state), with a path prefix map
   that turns library paths into local ones.

Around them: the nightly canary tests the new code against every upstream
candidate, and the golden tool baselines library reads of a frozen
`master.db` copy.

## Non-goals (phase 2)

- Any write to a `master.db`: playlist or track edits are phase 3, applied to
  a staged copy the caller provides.
- Persisting analysis results, LINK, USB export.
- Writing artwork, writing tags into M4A/MP4 or WAV (upstream writes neither;
  see *Decisions*), writing ogg/opus.
- Smart-playlist editing, the filter bar (`TrackFilter`), Related Tracks,
  the Tag List.
- A file-locking protocol with other tag writers (OneTagger, Resilio): the
  write re-checks the original just before the rename (S2), which narrows the
  race but does not close it (risk 2).
- A golden baseline of tag reads (see *Decisions*).
- CI. The gate stays `make check`.

## Decisions recorded

| Question | Decision |
|---|---|
| Feature | One cargo feature, **`rekordbox`** (`rbl-db`, `rbl-index`, `lofty`, `tempfile`, `rustix`), off by default. Tags and library both build SQLCipher through `rbl-db` (upstream has no feature for it), so two features would buy nothing. An analysis-only consumer (default features) builds no SQLCipher; `make check` asserts it. `rb-cli` enables `rekordbox`. |
| lofty | A direct optional dependency at upstream's version (`0.22`, `default-features = false`), for frame-level ID3v2 work (S0's probe, S2's writer). Reading goes **through `rbl-db`** (`import::read_tags`, `import::read_artwork`), so the SDK reads exactly what rekordbox import reads. `rbl-db` does not re-export lofty and its only writer is key-only (`key_tag`), so writing cannot go through it. A `pins` test asserts one lofty in the graph. |
| Private temp copy | Moves from `tools/rbx-golden/src/reference.rs` into the SDK (`library/open.rs`): its library API must only ever open its own copy, and the golden tool then uses the SDK instead of a second implementation. `PathMap` moves too (`path_map.rs`). |
| Writable formats | MP3 and AIFF (ID3v2), FLAC (Vorbis comments). M4A and WAV are read only: rekordbox writes no tag into them (`key_tag.rs` header) and upstream has no MP4/RIFF writer to follow; a write is refused `unsupported_format`. |
| Owner rule | The replacement may end up owned by the writing user (not the original owner) **only** when the file's folder hands its group on (setgid bit, or a default POSIX ACL `system.posix_acl_default`) **and** the replacement keeps the original's group, group-write bit and whole mode. Otherwise a file owned by another user is refused `foreign_owner`. Why: on the music mount files belong to different writers (the operator's user, a service user, OneTagger, Resilio); group membership, not ownership, is what keeps them writable for all of them. |
| Extended attributes | Refuse a file carrying any `user.*` or `com.apple.*` attribute (`extended_attributes`): the replacement would lose it. `system.*` (for example `system.nfs4_acl`, present on every file of the NFS mount) never causes a refusal; the replacement gets the folder's inherited ACL. Names are read with `rustix::fs::listxattr` (no `unsafe`). |
| Write precheck | `tags/precheck.rs` (`write_precheck`) runs every cheap check: format, ID3 version byte, read-only, owner rule, hard links, xattrs. C0 stubs it so S2 compiles without touching S1's files; S1 implements it; `TagsRead.writable` comes from it. It depends on who runs and where, so it is never part of a golden baseline. |
| Padding | S2 reuses the existing padding so the audio offset does not move when the new tag fits; when it does not, the tag grows, fresh padding is added and the report says so (S2). |
| Temp files | Fixed, recognisable names: a hidden `.rbx-tagwrite-<file name>-<pid>-<nanos>.tmp` beside the file. Stale ones (older than an hour) are swept at the start of every write run, in every folder the run touches. `docs/tags.md` tells the operator to add `.rbx-tagwrite-*` to Resilio's IgnoreList (operator config, outside this repo). |
| Unchanged values | A write whose every value already equals the file's is `unchanged`: no rewrite, the file and its mtime untouched. |
| Dry run | Builds the candidate in a private temp folder (not beside the original), runs every check, reports, deletes it. The original's folder is not touched. |
| Schema versions | One per surface: analysis keeps `SCHEMA_VERSION` (1); C0 adds `TAGS_SCHEMA_VERSION` (1) and `LIBRARY_SCHEMA_VERSION` (1). Each surface's records carry their own version, and each surface's fixture asserts it. A breaking change bumps only that surface's. |
| Checksums | FNV-1a 64 written in the SDK (`fnv.rs`, about 15 lines), for artwork fingerprints. Change detection only, not security; no hash crate. |
| Passphrase | `LibraryOptions.passphrase: Option<String>`; `None` is rekordbox's (`derive_password(REKORDBOX_DP)`). Fixtures use their own. |
| Golden | No tags set: an upstream change to `read_tags` is caught by running S1's tests (values written by an independent lofty tagger) with `--features rekordbox` on every canary candidate (S5). One new set, `library` (info, per-track details, playlist and history trees) in a new baseline file; stored phase 1 baselines are read unchanged (S4). |
| Probe tool | S0's probe is a separate dev tool, `tools/rbx-tagprobe` (`publish = false`): it walks any folder, which the corpus-bound golden tool does not. Its analysis lives in the SDK (`tags/probe/`) so S2 reuses the raw frame walk instead of writing a second one. |
| Gate on writing | S2 starts only after the operator has read S0's numbers on the real mount and decided the byte-identity rule and the ID3 version rule (*Open until S0*). |
| Release | C0 sets `0.2.0-alpha.1` (tagged on merge); after S1 and S3 a version PR sets `0.2.0-alpha.2` (rb-cli's read and library commands pin it); after S2 a version PR sets `0.2.0`, tagged `v0.2.0`. |

### Open until S0 (decided by the operator before S2 starts)

1. **Byte-identity rule** for untouched ID3 frames: strict raw-byte equality
   (refuse any re-encoded frame), or per-frame parsed equality for the causes
   S0 shows to be harmless (for example a missing terminator).
2. **ID3 version rule**: keep v2.3 as v2.3 (lofty's v2.3 writer drops or
   rewrites frames such as TSOP, TSOA, TDRL, TCON, TDRC, TIPL), upgrade to
   v2.4 as rekordbox does, or refuse v2.3 files.
3. **NFSv4 inheritance**: if S0 shows the mount's folders carry neither the
   setgid bit nor a POSIX default ACL (only `system.nfs4_acl`), whether an
   inheritable NFSv4 ACE should count for the owner rule (that would mean
   parsing `system.nfs4_acl`).

## What upstream gives us at v1.11.0

Read from the upstream checkout at the pinned tag.

| Need | Upstream | Consequence |
|---|---|---|
| Tag read | `rbl_db::import::read_tags(path) -> Result<TrackTags, ImportError>` (`import.rs:345`): every field rekordbox imports, taken from the tag rekordbox reads it from (`field_sources`, `tag_key`, `tag_label`); title falls back to the file stem; strict then relaxed parse; no artwork; `AUDIO_EXTENSIONS` mp3 m4a aac flac wav aiff aif ogg opus | Called as is; `TrackTags` is converted to SDK types (C0). |
| Artwork | `import::read_artwork(path) -> Result<Option<Vec<u8>>, ImportError>` (`:331`): front cover first, else the first picture | Called as is; the SDK sniffs the MIME type and fingerprints the bytes. |
| Key write | `rbl_db::key_tag::{read_key, write_key, swap_key}`: TKEY in MP3/AIFF ID3v2, INITIALKEY in FLAC, nothing in M4A/WAV; verified rewrite (copy beside, strict parse, raw frame walk vs lofty's reading, repeated-frame refusal, hard links, owner, audio and other frames compared, rename, parent fsync, stale temp sweep, one writer per process) | The method is generalised to many fields in S2, written fresh, each function's comment naming the `key_tag.rs` function it follows. Nothing is copied wholesale. S0's raw walk follows `raw_id3`/`raw_frame_ids`. |
| lofty | `TagExt::dump_to(writer, WriteOptions)`, `WriteOptions::{use_id3v23, preferred_padding}` (0.22.4) | S0 dumps a tag at its own version to measure fidelity; S2 builds the tag bytes itself and splices them, so it controls padding. |
| Library open | `rbl_db::{Library::open, LibraryLocation, OpenMode}`, `rbl_db::key::{REKORDBOX_DP, derive_password}`, `rbl_db::detect()` (honours `RBXPORT_OPTIONS`), `rbl_db::fixture::{build, Shape, FIXTURE_PASSPHRASE, write_options_json}` | As the golden `reference` command does today; moved into the SDK. |
| Library index | `rbl_index::load(&db) -> rusqlite::Result<(Library, LoadStats)>`; `Library::open_view(&ViewSpec { source: TrackSource, sort: SortColumn, descending, query, filter })`, `open_view_scoped(spec, SearchField)`, `View::track_no_at`, `playlists()`, `histories()`, `cues_of(row)`, `hot_letters_of`, `playlists_containing(row)`, `analysed`, `analysis_path`, a column per field; `SortColumn::ALL` (35 columns; `FileCreated` reads the files and is outside `ALL`) | Wrapped behind SDK enums (`SortKey`, `SearchField`, `TrackSource`); no upstream type in a public signature. |
| Track details | `rbl_db::Library::track_details(id) -> Result<Option<details::TrackDetails>>`: every Info-panel field, 0/empty for NULL | Used for `track` details; the copy stays open while a `LibraryCopy` lives. |
| Paths | `rbl_index::load` resolves each row's file path through `rbl_db::TrackPaths` (drive mapping, Dropbox, cloud copies) on this machine | The SDK reports that path as `library_path` and applies `PathMap` to it for `local_path`. |
| Smart playlists | evaluated at open time against today's date (`smart::Date::today()`) | Members are date-dependent: the golden baseline records their names and kinds only. |

## Layout after phase 2

```
crates/rbx-sdk/src/
  lib.rs, analyze.rs, options.rs, model.rs, run/   phase 1 (lib.rs gains module lines in C0)
  error.rs           + ErrorKind::Refused, TagError, LibraryError (C0)
  version.rs         + TAGS_SCHEMA_VERSION, LIBRARY_SCHEMA_VERSION (C0)
  path_map.rs        PathMap, moved from the golden tool (C0)
  fnv.rs             FNV-1a 64 (C0)
  testing.rs         + audio fixtures, tagged fixtures, raw ID3 builder, fixture libraries (C0)
  tags/              feature `rekordbox`
    mod.rs           module tree, re-exports (C0, then frozen)
    model.rs         serde types (C0)
    fields.rs        TagField, TagChanges, validation (C0)
    convert.rs       TrackTags -> TagFields (C0)
    precheck.rs      write_precheck (C0 stub, S1)
    read.rs          read API (C0 stub, S1)
    artwork.rs       MIME sniff, fingerprint (C0 stub, S1)
    probe/           raw ID3 walk, fidelity diff, file facts (C0 stub, S0)
    write/           write API: mod.rs, plan.rs, id3.rs, flac.rs, replace.rs, verify.rs (C0 stub, S2)
  library/           feature `rekordbox`
    mod.rs           module tree, re-exports (C0, then frozen)
    model.rs         serde types (C0)
    query.rs         TrackQuery, SortKey, SearchField, TrackSource (C0)
    copy.rs, open.rs, tracks.rs, playlists.rs, details.rs   (C0 stub of copy.rs; S3)
crates/rbx-sdk/tests/fixtures/audio/   generated untagged audio, one per format (C0)
tools/rbx-tagprobe/                    read-only probe CLI (C0 stub, S0)
docs/tags.md, docs/library.md, docs/tag-probe.md   new (C0; then S2 / S3 / S0)
```

## Dependencies

Vet each with `~/.claude/shared/dev/dependency-vetting/dep-vet.py` before C0
merges: `cargo:lofty` (new direct), `cargo:rustix` (new direct),
`cargo:tempfile` (moves from dev-only to an optional normal dependency). Each
is already in `Cargo.lock` through `rbl-db` or `tempfile`; nothing new enters
the graph.

| Crate | Where | Why |
|---|---|---|
| `rbl-db`, `rbl-index` | sdk, optional | tag reading, library open, index; same mirror and tag as phase 1 (the pin is still written once, in `[workspace.dependencies]`) |
| `lofty` `0.22`, `default-features = false` | sdk, optional; rbx-tagprobe; also a dev-dependency | ID3v2 frames, strict parsing, `dump_to`, `ItemKey::map_key`, `WriteOptions::use_id3v23`. Same version and features as `rbl-db`'s, so one copy (`lofty 0.22.4` in the lock) |
| `tempfile` `3` | sdk, optional | private temp folders (mode 0700) for library copies and dry runs |
| `rustix` `1`, features `fs`, `process` | sdk, optional (unix only) | `listxattr` (xattr rule, probe), `getuid`/`getegid`/`getgroups` (owner rule, probe), `access` (precheck) without `unsafe` (the workspace denies it); `rustix 1.1.6` is already in the lock through `tempfile` |

Features in `crates/rbx-sdk/Cargo.toml`:

```toml
[features]
default = []
rekordbox = ["dep:rbl-db", "dep:rbl-index", "dep:lofty", "dep:tempfile", "dep:rustix"]
test-support = []   # testing; its tag and library helpers also need `rekordbox`
```

Slices add no dependencies; a slice that needs one stops and asks for a
contract change.

## The merge gate

`make check` becomes (C0 writes it):

```
cargo fmt --check
cargo clippy --locked -p rbx-sdk --no-default-features -- -D warnings
cargo clippy --locked --all-targets -p rbx-sdk -p rbx-golden -p rbx-tagprobe \
    --features rbx-sdk/rekordbox,rbx-sdk/test-support -- -D warnings
scripts/check-default-tree.sh
cargo test --locked -p rbx-sdk --no-default-features
RBXPORT_TEST=1 cargo test --locked -p rbx-sdk -p rbx-golden -p rbx-tagprobe --features rbx-sdk/rekordbox
$(MAKE) test-scripts
```

- The default build (no SQLCipher) and the `rekordbox` build are both built
  and tested. `scripts/check-default-tree.sh` fails when `cargo tree --locked
  -p rbx-sdk --no-default-features -e normal --prefix none` names `rbl-db`,
  `rbl-index`, `rusqlite` or `lofty`.
- The `rekordbox` build compiles SQLCipher (vendored OpenSSL); the first
  build is slow, the target dir caches it.
- `RBXPORT_TEST=1` makes `rbl-db` refuse a read-write open of a detected real
  library: a second guard on top of "only open our own copy".

---

## C0: contracts (lands on `main` before any slice starts)

Branch `feat/phase-2-tags-library-contracts`. Agent: `builder` (every shape is
given here). Sets the workspace version to `0.2.0-alpha.1`; the orchestrator
tags the merge commit `v0.2.0-alpha.1`, which `rb-cli` C0 pins.

### Files

| Path | Content |
|---|---|
| `Cargo.toml` | `version = "0.2.0-alpha.1"`; members add `tools/rbx-tagprobe` (`default-members` unchanged); `[workspace.dependencies]` adds `lofty = { version = "0.22", default-features = false }` and `rustix = { version = "1", features = ["fs", "process"] }`. The `rbl-*` pin lines are unchanged. |
| `Cargo.lock` | Updated, committed. One `lofty`, one `rustix`. |
| `crates/rbx-sdk/Cargo.toml` | Optional deps and the `rekordbox` feature above; dev-deps add `lofty`. Description names tags and library reads. |
| `Makefile` | `check` as above; a `tag-probe` target (`cargo run --locked -q -p rbx-tagprobe -- $(ARGS)`). |
| `scripts/check-default-tree.sh` | The tree check above (bash, `set -euo pipefail`, shellcheck clean); `FEATURES` in the environment is passed to `cargo tree --features`, for the negative case. |
| `crates/rbx-sdk/src/lib.rs` | `#[cfg(feature = "rekordbox")] pub mod tags;` and `pub mod library;` likewise, `pub use path_map::PathMap;`, the common tag and library types re-exported at the root behind the feature. |
| `src/version.rs` | `TAGS_SCHEMA_VERSION = 1`, `LIBRARY_SCHEMA_VERSION = 1` beside phase 1's `SCHEMA_VERSION`; all three re-exported. |
| `src/error.rs` | `ErrorKind::Refused` (JSON `refused`; the enum is already `#[non_exhaustive]`); `TagError`, `LibraryError` (below), each with `info()` and `is_usage()` following phase 1's rule. |
| `src/path_map.rs` | `PathMap` moved from `tools/rbx-golden/src/matching.rs`, behaviour unchanged (`parse`, `apply`: `;`-separated `from=to`, folder-boundary prefix, longest wins, backslashes read as `/`, unmatched path unchanged), plus `is_empty()` and `Display` (the spec back). Its tests move with it. Always compiled (no feature). The golden copy is deleted in S4, not here (S4 owns the tool). |
| `src/fnv.rs` | `pub fn fnv1a64(bytes: &[u8]) -> u64` and `fnv1a64_hex`; test vectors from the FNV reference (`""`, `"a"`, `"foobar"`). |
| `src/tags/{mod,model,fields,convert}.rs` | Types and parsing below, implemented. `convert.rs`: `TrackTags` to `TagFields` and `TagAudio` (empty string to `None`, 0 to `None` for year/track/disc, `bpm_x100` to `bpm`), with tests on hand-built `TrackTags`. |
| `src/tags/precheck.rs` | `pub(crate) fn write_precheck(path: &Path) -> Writable` (contract below), stub returning `Writable::No { reason: UnsupportedFormat }`. S1 owns it afterwards. |
| `src/tags/read.rs`, `src/tags/artwork.rs` | Public read signatures and `pub(crate) fn info(bytes) -> ArtworkInfo`, stub bodies (`Internal("not implemented in the contract release")`). S1 owns them afterwards. |
| `src/tags/probe/mod.rs` | The `#[doc(hidden)] pub` probe API (below), stub bodies. S0 owns `src/tags/probe/**` afterwards. |
| `src/tags/write/mod.rs` | Public write signatures, stub bodies. S2 owns `src/tags/write/**` afterwards. |
| `src/library/{mod,model,query}.rs` | Types below; `query.rs` fully implemented (`FromStr`/`Display` for `SortKey`, `SearchField`; defaults). |
| `src/library/copy.rs` | `LibraryCopy` with the signatures below, stub bodies. S3 owns `src/library/**` except `mod.rs`, `model.rs`, `query.rs`. |
| `src/testing.rs` | Additions below, implemented. |
| `tools/rbx-tagprobe/` | `Cargo.toml` (`publish = false`; deps `rbx-sdk` with `rekordbox`, `serde`, `serde_json`; lints as `rbx-golden`'s), `src/main.rs` exiting 30 "not implemented". S0 owns it afterwards. |
| `crates/rbx-sdk/tests/fixtures/audio/` | `tone.mp3`, `tone.aiff`, `tone.flac`, `tone.wav`, `tone-aac.m4a`, `tone-alac.m4a`: 1 s of a 440 Hz sine, mono, 44.1 kHz, **no tags**, generated by the builder with ffmpeg (from the distribution's packages; a one-off tool, not a dependency). Every command uses `-map_metadata -1 -fflags +bitexact -flags:a +bitexact` (no encoder tag); MP3 adds `-id3v2_version 0 -write_id3v1 0`, AIFF `-write_id3v2 0`, WAV `-write_bext 0`. The exact commands in `README.md` beside them. No recorded or copyrighted audio. Together under 200 KB. |
| `crates/rbx-sdk/tests/fixtures_untagged.rs` | Asserts the fixtures really are untagged, from the raw bytes: the MP3 does not start with `ID3`, has no `TAG` in its last 128 bytes and no `APETAGEX`; the AIFF has no `ID3 ` chunk; the WAV has no `LIST`/`INFO`, `id3 ` or `bext` chunk; the FLAC's Vorbis comment block holds zero fields; both M4A have no `ilst` items (lofty reads an empty MP4 tag). |
| `crates/rbx-sdk/tests/schema_tags.rs` + `tests/fixtures/schema-tags-v1.json` | Shape lock: hand-built `TagsOutcome` (each variant), `WriteOutcome` (each variant) serialise to exactly the fixture and round-trip; every `schema_version` in the fixture equals `TAGS_SCHEMA_VERSION`. |
| `crates/rbx-sdk/tests/schema_library.rs` + `tests/fixtures/schema-library-v1.json` | The same for `LibraryInfo`, `TrackSummary`, `TrackDetails`, `PlaylistNode`, `TrackOutcome`, asserting `LIBRARY_SCHEMA_VERSION`. |
| `crates/rbx-sdk/tests/pins.rs` | New test: `cargo metadata --offline --filter-platform <host>` lists exactly one `lofty` package (ours and `rbl-db`'s unify). A candidate upstream that moves lofty fails here, in the canary's `cargo test`, as BROKEN: the writer must be re-checked against the new reader before the pin moves. |
| `docs/json-shape.md` | New sections *Tags* and *Library*, field by field, with an example each; the versioning rule now says each surface has its own version constant and fixture, and a breaking change bumps only that surface's. |
| `docs/tags.md` | Reading (which tag each field comes from: point at upstream's `field_sources`, do not restate it), the write table below, the owner and xattr rules, the refusal list, temp-file naming and the Resilio IgnoreList note, dry run. Verification and padding are filled in by S2. |
| `docs/library.md` | The copy rule, refusal of the installed library, queries, sort keys, search fields, path map, passphrase. No real paths: placeholders only. |
| `docs/tag-probe.md` | Placeholder; S0 fills it. |
| `README.md` | Status (phase 2); *Scope* items 2 and 3 marked as this phase; a *Features* section (`rekordbox`: what it builds; `default` builds no SQLCipher); merge gate text updated. The environment table is unchanged: the SDK reads no new variables (it honours upstream's `RBXPORT_OPTIONS` through `rbl_db::detect`; `docs/library.md` says so). |

### Tags types (`tags/model.rs`, `tags/fields.rs`), `TAGS_SCHEMA_VERSION` 1

All `#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]`,
`rename_all = "snake_case"`, like phase 1. No upstream or lofty type in a
public signature. Every `schema_version` below is `TAGS_SCHEMA_VERSION`,
including a `FileFailure` inside `TagsOutcome` or `WriteOutcome`.

```rust
pub enum AudioFormat { Mp3, Aac, M4a, Flac, Wav, Aiff, Ogg, Opus }   // by content where lofty can tell
#[serde(tag = "status")]
pub enum TagsOutcome { Read(TagsRead), Failed(FileFailure) }          // FileFailure is phase 1's type

pub struct TagsRead {
    pub schema_version: u32,
    pub path: String,                    // as given, lossy UTF-8
    pub format: AudioFormat,
    pub audio: TagAudio,
    pub fields: TagFields,
    pub artwork: Option<ArtworkInfo>,    // None: no picture
    pub writable: Writable,              // write_precheck's answer for this user, here
    pub provenance: TagProvenance,       // { sdk_version, upstream_tag }
}
pub struct TagAudio {                    // properties, as upstream reads them; never written
    pub duration_sec: u32, pub bitrate_kbps: u32, pub sample_rate: u32,
    pub bit_depth: u8, pub file_size: u64,
    pub rekordbox_file_type: Option<u8>, // djmdContent.FileType: 1 mp3, 4 m4a(aac), 6 alac, 5 flac, 11 wav, 12 aiff
}
pub struct TagFields {                   // what rekordbox import reads; None = nothing there
    pub title: String,                   // never empty: upstream falls back to the file name
    pub artist: Option<String>, pub album: Option<String>, pub album_artist: Option<String>,
    pub original_artist: Option<String>, pub composer: Option<String>, pub remixer: Option<String>,
    pub lyricist: Option<String>, pub subtitle: Option<String>, pub isrc: Option<String>,
    pub genre: Option<String>, pub label: Option<String>, pub comment: Option<String>,
    pub year: Option<u16>, pub release_date: Option<String>,      // YYYY-MM-DD
    pub track_number: Option<u16>, pub disc_number: Option<u16>,
    pub bpm: Option<f64>, pub bpm_x100: Option<u32>,
    pub key: Option<String>,             // as written in the tag ("Am", "8A")
}
pub struct ArtworkInfo { pub mime: String, pub bytes: u64, pub fnv1a64: String }  // mime "image/jpeg" | "image/png" | "image/gif" | "image/bmp" | "image/webp" | "application/octet-stream"
pub struct Artwork { pub mime: String, pub data: Vec<u8> }   // Rust only (read_artwork); not in any JSON line
#[serde(tag = "status")]
pub enum Writable { Yes { tag: TagKind }, No { reason: RefusalReason } }
pub enum TagKind { Id3v23, Id3v24, Vorbis }                  // JSON "id3v2.3" | "id3v2.4" | "vorbis"

pub enum TagField {                      // the writable fields; FromStr from the snake_case name
    Title, Artist, Album, AlbumArtist, OriginalArtist, Composer, Remixer, Lyricist,
    Subtitle, Isrc, Genre, Label, Comment, Year, ReleaseDate, TrackNumber, DiscNumber, Bpm, Key,
}
pub enum TagValue { Set(String), Clear }
pub struct TagChanges(BTreeMap<TagField, TagValue>);
impl TagChanges {
    pub fn set(&mut self, field: TagField, value: &str) -> Result<(), TagError>;  // validates
    pub fn clear(&mut self, field: TagField) -> Result<(), TagError>;
    pub fn parse_set(&mut self, spec: &str) -> Result<(), TagError>;             // "field=value"
    pub fn is_empty(&self) -> bool;
    pub fn len(&self) -> usize;
}
pub struct WriteOptions {
    pub dry_run: bool,
    /// Compare and swap: write only while each named field still reads as given
    /// (`None` = absent). Checked under the write lock and again before the rename.
    pub expect: BTreeMap<TagField, Option<String>>,
}

#[serde(tag = "status")]
pub enum WriteOutcome {
    Written(WriteReport), Unchanged(WriteReport), DryRun(WriteReport),
    Refused(WriteRefusal), Failed(FileFailure),
}
pub struct WriteReport {
    pub schema_version: u32, pub path: String, pub format: AudioFormat, pub tag: TagKind,
    pub changes: Vec<FieldChange>,       // empty for Unchanged
    pub tag_grew: bool,                  // the new tag did not fit the old one's space: the audio moved
    pub read_back: TagFields,            // what rekordbox import reads from the new file (or the candidate, in a dry run)
    pub provenance: TagProvenance,
}
pub struct FieldChange { pub field: TagField, pub native: String,  // "TIT2", "COMM", "TXXX:RELEASEDATE", "TITLE"
                         pub before: Option<String>, pub after: Option<String> }
pub struct WriteRefusal { pub schema_version: u32, pub path: String,
                          pub reason: RefusalReason, pub message: String,
                          pub planned: Vec<FieldChange> }  // empty when refused before planning
#[non_exhaustive]
pub enum RefusalReason {
    UnsupportedFormat, ReadOnly, UnreadableTag, RepeatedFrame, HardLinks, ForeignOwner,
    ExtendedAttributes, ExpectMismatch, ChangedDuringWrite, VerifyFailed, Shadowed,
}
```

Value rules (`fields.rs`, implemented and unit-tested in C0; a bad value is
`TagError::InvalidValue`, a usage error):

| Field | Accepted | Written as |
|---|---|---|
| text fields | any non-empty string without NUL; an empty value is an error, `clear` removes | as given |
| `year` | 1 to 9999 | the year; an existing full date keeps its `-MM-DD` |
| `release_date` | `YYYY-MM-DD`, a valid date | as given |
| `track_number`, `disc_number` | 1 to 65535 | the number; an existing `/total` in the same frame or field is kept |
| `bpm` | 20 to 400 (upstream's read range), at most 2 decimals | trailing zeros trimmed: `128`, `127.5` |
| `key` | any non-empty string (rekordbox keeps it as written) | as given |
| any | `set` and `clear` of one field in one call | error |

Where each field is written (`docs/tags.md`, the table S2 implements; the
native key is lofty's `ItemKey::map_key` for that tag type unless named here,
and the S2 read-back test proves each row against upstream's reader). The
ID3v2.3 column applies only if the version rule (*Open until S0*, 2) keeps
v2.3:

| Field | ID3v2.4 | ID3v2.3 | FLAC (Vorbis) |
|---|---|---|---|
| title, artist, album | TIT2, TPE1, TALB | same | TITLE, ARTIST, ALBUM |
| album_artist, original_artist, composer, remixer, lyricist, subtitle | TPE2, TOPE, TCOM, TPE4, TEXT, TIT3 | same | lofty's mapping |
| isrc, genre, label | TSRC, TCON, TPUB | same | ISRC, GENRE, LABEL |
| comment | COMM, language and description of the existing frame lofty maps to `Comment`; a new one `eng`, description empty | same | COMMENT |
| year | TDRC (date part kept) | TYER | DATE (rest kept) |
| release_date | TDRL | TXXX `RELEASEDATE` (upstream reads it) | RELEASEDATE |
| track_number, disc_number | TRCK, TPOS | same | TRACKNUMBER, DISCNUMBER |
| bpm | TBPM | same | BPM |
| key | TKEY (as `key_tag`) | same | INITIALKEY (as `key_tag`) |

A text frame keeps the encoding of the frame it replaces; a new frame is UTF-8
in v2.4 and UTF-16 in v2.3, as lofty writes them. In FLAC, a field written
replaces its first value; a field that holds more than one value is refused
`repeated_frame`.

### `write_precheck` (`tags/precheck.rs`), contract

`pub(crate) fn write_precheck(path: &Path) -> Writable`. In order, the first
failing check decides: not an MP3, AIFF or FLAC by content, or ID3v2.2 ->
`unsupported_format`; the file cannot be opened for writing, or the folder is
not writable for this user (`rustix::fs::access(folder, W_OK)`, nothing
created) -> `read_only`; more than one link -> `hard_links`; the **owner
rule** fails -> `foreign_owner`; a `user.*` or `com.apple.*` attribute ->
`extended_attributes`. Otherwise `Yes` with the tag kind (no tag counts as
`id3v2.4` for MP3/AIFF). Cheap only: no full tag parse (repeated and
unreadable frames are S2's, at write time).

Owner rule, as a pure function implemented and tested in S1:
`owner_ok(file_uid, file_gid, file_mode, runner_uid, runner_groups,
folder_setgid, folder_default_acl) -> bool`: true when `file_uid ==
runner_uid`; otherwise true only when the folder is setgid or has a POSIX
default ACL **and** `file_gid` is one of the runner's groups **and** the
group-write bit is set (so the replacement can carry the same group and
mode). S2 checks again after making the replacement: gid and mode equal the
original's, or refuse.

### Tags functions, signatures final

```rust
// tags/read.rs (S1)
pub fn read_tags(path: &Path) -> Result<TagsRead, TagError>;
/// Sequential, input order, never stops at a failed file.
pub fn read_tags_files<'a>(paths: &'a [PathBuf]) -> impl Iterator<Item = TagsOutcome> + 'a;
pub fn read_artwork(path: &Path) -> Result<Option<Artwork>, TagError>;
// tags/write/mod.rs (S2)
pub fn write_tags(path: &Path, changes: &TagChanges, options: &WriteOptions) -> WriteOutcome;
/// Sweeps stale temps in every folder of `paths` first, then writes sequentially.
pub fn write_tags_files<'a>(paths: &'a [PathBuf], changes: &'a TagChanges, options: &'a WriteOptions)
    -> impl Iterator<Item = WriteOutcome> + 'a;
// tags/probe/mod.rs (S0), #[doc(hidden)]: a diagnostic, outside the schema promise
pub struct Runner { pub uid: u32, pub groups: Vec<u32> }   // Runner::current() via rustix (uid, supplementary groups and the effective gid)
pub fn probe_file(path: &Path, runner: &Runner) -> ProbeFile;
pub fn probe_folder(path: &Path) -> ProbeFolder;
```

`write_tags` returns an outcome, not a `Result`: a refusal is a normal answer
with its own shape. An empty `changes` gives `Failed` with `invalid_options`.

`TagError` (thiserror, `#[non_exhaustive]`): `NotFound(String)`,
`Unsupported(String)`, `Unreadable(String)`, `UnknownField(String)`,
`InvalidValue { field, message }`, `Refused { reason, message }`,
`Io(std::io::Error)`, `Internal(String)`. `info()`: `not_found`,
`unsupported`, `unreadable`, `invalid_options` (UnknownField, InvalidValue),
`refused`, IO by kind as phase 1, `internal`. `is_usage()` = `invalid_options`.

### Library types (`library/model.rs`, `library/query.rs`), `LIBRARY_SCHEMA_VERSION` 1

Every `schema_version` below is `LIBRARY_SCHEMA_VERSION`.

```rust
pub struct LibraryOptions { pub path_map: PathMap, pub passphrase: Option<String> }
pub struct LibraryInfo {
    pub schema_version: u32, pub source: String,            // the path given
    pub tracks: usize, pub playlists: usize, pub folders: usize,
    pub smart_playlists: usize, pub histories: usize, pub provenance: LibraryProvenance,
}
pub enum TrackSource { Collection, Playlist(String), History(String) }  // rekordbox ids; a folder id lists every
                                                                         // descendant playlist's tracks once; a smart id evaluates its rule
pub enum SortKey {   // snake_case names; every upstream SortColumn in ALL, plus nothing else
    Position, Title, Artist, Album, Genre, Label, Comment, Key, KeyCamelot, Bpm, Duration, Rating,
    PlayCount, DateAdded, ReleaseDate, Size, Year, SampleRate, Bitrate, Color, FileName, Location,
    Composer, AlbumArtist, Remixer, OriginalArtist, MixName, DiscNumber, TrackNumber, FileType,
    BitDepth, Lyricist, DateCreated, PublishTrackInfo, Message,
}   // Position = upstream TrackNo: the list's own order. Default Position. FileCreated is left out: it reads the files.
pub enum SearchField { All, Title, Artist, Album, Genre, Year, Bpm, Composer, AlbumArtist,
                       Remixer, Label, Comment, OriginalArtist, MixName }   // default All
pub struct TrackQuery {
    pub source: TrackSource, pub search: Option<String>, pub search_field: SearchField,
    pub sort: SortKey, pub descending: bool, pub offset: usize, pub limit: Option<usize>,
}
pub struct TrackPage { pub total: usize, pub tracks: Vec<TrackSummary> }   // total before offset/limit
pub struct TrackSummary {
    pub schema_version: u32, pub id: String, pub position: u32,   // the list's # column
    pub title: String, pub artist: Option<String>, pub album: Option<String>, pub genre: Option<String>,
    pub label: Option<String>, pub key: Option<String>, pub bpm: Option<f64>, pub bpm_x100: Option<u32>,
    pub duration_sec: u32, pub rating: u8, pub color: Option<String>, pub date_added: Option<String>,
    pub file_type: Option<AudioFormat>, pub file_size: u64,
    pub file_name: String,      // djmdContent.FileNameL as stored
    pub library_path: String,   // as the library resolves it on this machine
    pub local_path: String,     // library_path through the PathMap (unchanged when no pair matches)
    pub analysis: AnalysisState,
}
pub struct AnalysisState { pub analyzed: bool, pub locked: bool, pub has_analysis_file: bool }
pub struct TrackDetails {   // TrackSummary's fields flattened in, then:
    #[serde(flatten)] pub summary: TrackSummary,
    pub album_artist: Option<String>, pub original_artist: Option<String>, pub composer: Option<String>,
    pub remixer: Option<String>, pub lyricist: Option<String>, pub mix_name: Option<String>,
    pub comment: Option<String>, pub message: Option<String>, pub year: Option<u16>,
    pub release_date: Option<String>, pub track_number: Option<u32>, pub disc_number: Option<u32>,
    pub bitrate_kbps: u32, pub sample_rate: u32, pub bit_depth: u32, pub play_count: u32,
    pub date_created: Option<String>, pub cues: CueSummary, pub playlists: Vec<PlaylistRef>,
}
pub struct CueSummary { pub hot_cues: u8, pub hot_letters: String, pub memory_cues: u16,
                        pub loops: u16, pub active_loop: bool }
pub struct PlaylistRef { pub id: String, pub name: String, pub path: Vec<String> }
pub enum PlaylistKind { Folder, Playlist, Smart }
pub struct PlaylistNode {
    pub schema_version: u32, pub id: String, pub parent_id: Option<String>, pub name: String,
    pub kind: PlaylistKind, pub path: Vec<String>,   // names from the root, this one last
    pub position: u32,                               // Seq among its siblings
    pub track_count: usize,                          // folder: descendants, once each; smart: what the rule admits now
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track_ids: Option<Vec<String>>,              // with_tracks only, in list order
}
#[serde(tag = "status")]
pub enum TrackOutcome { Found(TrackDetails), Failed(LookupFailure) }
pub struct LookupFailure { pub schema_version: u32, pub id: String, pub error: ErrorInfo }
```

`AnalysisState` follows `rbl_index::Library::unanalysed_rows`' reading of
`djmdContent.Analysed` (0 = not analysed, bit `0x80` = the analysis lock);
`has_analysis_file` = a non-empty `AnalysisDataPath`. S3 confirms the bit
meanings from upstream's comments and records them in `docs/library.md`.

### Library functions, signatures final

```rust
// library/copy.rs (S3)
pub struct LibraryCopy { /* temp dir, open rbl_db::Library, rbl_index::Library, options */ }
impl LibraryCopy {
    /// Copies `source` (and any -wal, -shm, -journal beside it) into a private
    /// temp folder and opens that copy read-only. Refuses the installed library.
    pub fn open(source: &Path, options: &LibraryOptions) -> Result<Self, LibraryError>;
    pub fn info(&self) -> LibraryInfo;
    pub fn tracks(&self, query: &TrackQuery) -> Result<TrackPage, LibraryError>;
    pub fn track(&self, id: &str) -> Result<TrackDetails, LibraryError>;
    pub fn tracks_by_id<'a>(&'a self, ids: &'a [String]) -> impl Iterator<Item = TrackOutcome> + 'a;
    pub fn playlists(&self, with_tracks: bool) -> Vec<PlaylistNode>;   // depth first, siblings by position
    pub fn histories(&self, with_tracks: bool) -> Vec<PlaylistNode>;
}   // Drop removes the temp folder.
```

`LibraryError` (`#[non_exhaustive]`): `NotFound(String)`, `Unreadable(String)`
(not a library, wrong passphrase, a load error; the upstream error as text),
`InstalledLibrary(String)`, `UnknownTrack(String)`, `UnknownPlaylist(String)`,
`InvalidOptions(String)`, `Io(std::io::Error)`, `Internal(String)`. `info()`:
`not_found` (NotFound, UnknownTrack, UnknownPlaylist), `unreadable`,
`refused` (InstalledLibrary), `invalid_options`, IO by kind, `internal`.

### `testing` additions (feature `test-support`)

- Always: `pub enum Fixture { Mp3, Aiff, Flac, Wav, M4aAac, M4aAlac }`,
  `pub fn audio_fixture(dir: &Path, which: Fixture, name: &str) -> io::Result<PathBuf>`
  (writes the committed bytes, embedded with `include_bytes!`, so a crate
  that depends on the SDK by git can use them; `rb-cli` does).
- With `rekordbox`:
  - `pub fn tag_with_lofty(path: &Path, fields: &[(TagField, &str)], picture: Option<&[u8]>) -> lofty::error::Result<()>`,
    writing through lofty's generic `Tag` API **independently of the SDK's
    writer**, so a test never trusts the writer to build its input;
    `pub fn tiny_png() -> Vec<u8>` and `tiny_jpeg()` (hand-made, a few dozen
    bytes, valid headers).
  - `pub mod id3_raw`: build a raw ID3v2 tag from explicit frames (version,
    header flags, frame ids, frame flags and payload bytes as given) and put
    it in front of a fixture's audio (or into an AIFF `ID3 ` chunk), so S0
    and S2 can make the exact byte patterns real files have.
  - `pub const FIXTURE_PASSPHRASE`; `pub struct LibrarySpec` with `Default`
    and `pub fn fixture_library(dir: &Path, spec: &LibrarySpec) -> io::Result<PathBuf>`
    (the `master.db` path). Built with `rbl_db::fixture::build`, then filled
    by SQL through a read-write open of the fixture (`is_real_install:
    false`), as the golden `reference` test does today. The default spec: 12
    tracks with distinct titles, artists (two share one), albums, genres,
    labels, keys (`Am`, `8A`-style and empty), BPMs (two equal), durations,
    ratings, colours, dates added, track numbers, file sizes and types (mp3,
    flac, aiff, wav, m4a), paths under `/library-prefix/music/...` (and one
    `C:\Music\...` backslash path); analysis states: analysed, not analysed,
    locked; cues on three tracks (hot A, B, D, a memory cue, a loop, an active
    loop); a playlist tree `Sets` (folder) > `Warm-up` (3 tracks, one
    repeated) and `Peak` (4 tracks), an empty folder `Empty`, a top-level
    playlist `Loose`, a smart playlist `Fast` (rule: BPM above 125); one
    history folder with two sessions.
  - `pub fn installed_options_json(dir, master_db) -> io::Result<PathBuf>`
    wraps `rbl_db::fixture::write_options_json`, for tests that make a
    fixture look like the installed library through `RBXPORT_OPTIONS`.

### C0 acceptance

- `make check` passes; `cargo test --locked -p rbx-sdk --no-default-features`
  runs the phase 1 suite unchanged; `scripts/check-default-tree.sh` passes,
  and its negative case is shown in the PR: with `FEATURES=rekordbox` it
  exits non-zero naming `rbl-db`.
- `tests/fixtures_untagged.rs` passes for all six fixtures.
- Unit tests: `fields.rs` (every row of the value table, `parse_set` with
  unknown field, missing `=`, empty value, set+clear conflict); `query.rs`
  (every `SortKey` and `SearchField` name round-trips through `FromStr` and
  `Display`, defaults); `convert.rs`; `fnv.rs`; `path_map.rs` (the moved
  tests); `ErrorKind::Refused` serialises `refused`; each `TagError` and
  `LibraryError` variant's `info()` and `is_usage()`; the schema fixtures
  assert `TAGS_SCHEMA_VERSION` and `LIBRARY_SCHEMA_VERSION`.
- `testing` helpers: each audio fixture is read by
  `rbl_db::import::read_tags` with the expected `rekordbox_file_type`, title =
  file stem and no other field; `fixture_library` opens through `rbl_db` and
  `rbl_index::load` gives 12 tracks, the playlist tree above and the
  histories; `id3_raw` output parses with lofty for a clean tag.
- No host names, homelab addresses or real library paths in any doc (grep from
  `dev/portable-docs.md`).

---

## Slices (all branch from `main` after C0; paths disjoint)

### S0: in-place read-only tag probe

Branch `feat/phase-2-tags-library-tag-probe`. Agent: `builder`. Runs right
after C0; its numbers gate S2.

Owns: `crates/rbx-sdk/src/tags/probe/**`, `tools/rbx-tagprobe/**`,
`crates/rbx-sdk/tests/tag_probe.rs`, `docs/tag-probe.md`.

Delivers:
- `rbx-tagprobe <folder> --out <report.json> [--max-files N] [--label L]`.
  Walks the folder **read-only**: files opened read-only, symlinks reported
  and not followed, never a write, rename, chmod or temp file anywhere. The
  report is the only file it writes; `--out` inside the walked folder is
  refused (exit 30). Hidden files are skipped, except existing
  `.rbx-tagwrite-*.tmp` files, which are counted.
- Per file (`probe_file`): owner uid and whether it is the running uid; gid
  and whether the runner is in that group; mode; link count; xattr names
  (`rustix::fs::listxattr`); format; tag type and ID3 version (2.2 / 2.3 /
  2.4, from the header byte) or Vorbis/none; ID3 header flags
  (unsynchronisation, extended header); repeated frames (raw walk, after
  `key_tag::raw_frame_ids`); strict lofty parse ok or its error; and
  **fidelity at the same version**: parse strictly, `dump_to` a `Vec` at the
  same version (`use_id3v23` for 2.3) with no padding, walk both raw tags,
  and diff frame by frame (padding ignored). Each differing frame gets one
  cause:
  - `missing_terminator`: text differs only by a trailing NUL;
  - `utf16_bom_endianness`: same text, other UTF-16 byte order or BOM;
  - `unsynchronisation`: the original is unsynchronised (whole tag or per
    frame) and the dump is not;
  - `v23_writer_dropped` / `v23_writer_rewritten`, with the frame id: a frame
    the v2.3 writer leaves out or changes (expected among TSOP, TSOA, TDRL,
    TCON, TDRC, TIPL; any id is recorded);
  - `frame_flags`: same content, other frame flags;
  - `other`, with the first differing byte offset.
  FLAC: the comment block parses with no trailing bytes, and repeated field
  names are listed. M4A and WAV: file facts only.
- Per folder (`probe_folder`, once per folder walked): setgid bit, a POSIX
  default ACL (`system.posix_acl_default`), an NFSv4 ACL (`system.nfs4_acl`).
- Report: `{ version: 1, created, root: "<as given>", runner: { uid,
  groups }, files: [...], folders: [...], counts: { by_format, by_tag,
  identical, by_cause, by_cause_and_frame, repeated_frames,
  strict_parse_failed, owner_is_runner, group_member, by_xattr_name,
  links_gt_1, folders_setgid, folders_default_acl, folders_nfs4_acl_only,
  stale_tagwrite_temps } }`, the counts also printed on stdout. Paths are
  relative to the root. The report names private files: it stays on the
  machine that ran it, like golden files.
- `docs/tag-probe.md`: each field and cause, how to run it on the real mount
  (as every user that will write), and that it writes nothing but its report.

Tests (`crates/rbx-sdk/tests/tag_probe.rs` for `probe_file`/`probe_folder`;
`tools/rbx-tagprobe/tests/` for the command); every input generated in temp
dirs with `testing::audio_fixture` and `testing::id3_raw`:
- One file per cause: a text frame in the terminator form lofty does not
  write (the test builds whichever form lofty normalises away); a UTF-16
  frame in the byte order lofty does not write; an unsynchronised v2.3 tag;
  v2.3 tags holding TSOP, TSOA, TDRL, TCON (numeric genre form), TDRC and
  TIPL; a frame with flags lofty drops. Each is classified as expected, and a
  clean v2.4 tag is `identical`.
- Repeated TKEY and two `COMM eng ""` -> listed; a frame running past the
  tag end -> strict parse failed; an ID3v2.2 header -> version 2.2; a FLAC
  with two GENRE values; a FLAC with a trailing byte in its comment block.
- File facts: mode 0640, a hard link (links 2), a `user.rbx-test` attribute
  set by the test (skipped with a note where the temp file system refuses
  user attributes), owner = runner; a setgid folder.
- **Read-only**: after a run over all of the above, every file's bytes, size
  and mtime, and every folder's listing and mtime, equal a snapshot; `--out`
  inside the walked folder exits 30 and writes nothing; the report parses and
  its counts equal the per-file entries.

Proof: `make check`. Then the operator's step (*Order*).

### S1: tag reading and the write precheck

Branch `feat/phase-2-tags-library-tags-read`. Agent: `builder`.

Owns: `crates/rbx-sdk/src/tags/{read,artwork,precheck}.rs`,
`crates/rbx-sdk/tests/tags_read.rs`.

Delivers:
- `read_tags`: missing path -> `NotFound`; not a file or not an upstream audio
  extension -> `Unsupported`; `rbl_db::import::read_tags` and
  `import::read_artwork` (artwork read separately, as upstream does), each
  wrapped in `catch_unwind` (a lofty panic is `Internal`, not a crash);
  `ImportError::Unreadable` -> `Unreadable`. `format` by content
  (`lofty::probe::Probe::open(path)?.guess_file_type()`, as
  `key_tag::format_of` does), else the extension; M4A split into AAC and ALAC
  through `TrackTags::mp4_file_type`.
- `write_precheck` as contracted in C0, with `owner_ok` as a pure function;
  `TagsRead.writable` comes from it.
- `artwork.rs`: MIME by magic bytes, `bytes`, `fnv1a64`.
- `read_tags_files`: sequential, input order.

Tests (`tests/tags_read.rs`, public API, plus in-file tests of `owner_ok` and
the xattr filter; fixtures via `testing`, tags added with `tag_with_lofty`,
all in temp dirs):
- Per format (MP3, AIFF, FLAC, WAV, M4A AAC, M4A ALAC): untagged -> title is
  the file stem, every other field `None`, `rekordbox_file_type` 1 / 12 / 5 /
  11 / 4 / 6.
- Per format, every field set with `tag_with_lofty` (an independent writer)
  -> each `TagFields` value equals the value written (for WAV: the RIFF INFO
  fields upstream reads, and an `id3 ` chunk's extended fields, as
  `field_sources` says). Run by the canary against each upstream candidate
  (S5), these are the tests that catch a change in upstream's reader.
- Artwork: a front cover and another picture -> the front cover's MIME, size
  and fingerprint; only a back cover -> that one; none -> `None`;
  `read_artwork` returns the exact bytes.
- Failures: missing -> `not_found`; a `.txt` -> `unsupported`; a directory ->
  `unsupported`; an `.mp3` of random bytes -> `unreadable`; in
  `read_tags_files` three outcomes in input order.
- An MP3 whose ID3v2 has a malformed frame: read succeeds (upstream's relaxed
  retry) with the bad field empty.
- `writable`: MP3/AIFF/FLAC owned by the runner -> `Yes` with the right tag
  kind; WAV, M4A and an ID3v2.2 MP3 -> `unsupported_format`; a 0444 file ->
  `read_only` (skipped with a note as root); a hard link -> `hard_links`; a
  `user.*` attribute -> `extended_attributes` (skipped where unsupported).
- Xattr filter unit test: `user.x` and `com.apple.FinderInfo` refuse;
  `system.nfs4_acl` and `system.posix_acl_access` do not (tests cannot set
  `system.*` on a file, so the filter is tested on name lists).
- `owner_ok` table: same uid -> ok; other uid + setgid folder + runner in
  group + group-write -> ok; a default ACL in place of setgid -> ok; each of
  folder rule, group membership and group-write missing alone -> refused.
- Reading changes nothing: file bytes, size and mtime equal before and after
  every read above.

Proof: `make check`.

### S2: tag writing (verified rewrite), gated

> **Parked (operator, 2026-12-03)** [when: a concrete job needs tag writing].
> Not built in phase 2. The S0 probe ran read-only on the operator's library
> (2026-12-03; no file changed, checked by a size/mtime/ctime/inode manifest
> before and after) and its report stays with the operator, outside the repo.
> Aggregate result: 41% of checked files rewrite byte-identically at the same
> ID3 version; most of the rest differ only in encoding (text terminators,
> rating play-counter width, URL terminators, picture MIME spelling); a few
> ID3v2.3 files would lose or rewrite frames. The decisions below stay open
> until writing is needed: fidelity rule (strict bytes vs parsed equality),
> ID3v2.3 policy (refuse / upgrade / keep), `user.*` xattrs such as Samba's
> `user.DOSATTRIB` (copy / refuse / drop), and a ZFS snapshot before each real
> batch (automatic / manual / none). `write_tags` stays a stub that reports
> tag writing as not available. Safety rules already decided for when it is
> built: dry run by default with an explicit apply flag, a batch-size guard,
> an undo journal of original tag bytes, post-write verification that the
> audio is byte-identical, and rollout copies -> one file -> small batches.


Branch `feat/phase-2-tags-library-tags-write`. Agent: **`builder-deep`**.

**Gate.** S2 starts only after S0 is merged, the operator has run
`rbx-tagprobe` on the real music mount, read the counts, and decided *Open
until S0* 1 to 3. The decisions are written into this plan's *Decisions
recorded* (and `docs/tags.md`) before the S2 brief is sent; the tests below
marked *per the rule* follow them.

Owns: `crates/rbx-sdk/src/tags/write/**`, `crates/rbx-sdk/tests/tags_write.rs`,
`docs/tags.md`.

Depends on: S0 (reuses `tags/probe`'s raw walk; asks rather than edits if it
needs a change there), S1 (`read_tags`, `write_precheck`).

Delivers, written fresh after `rbl_db::key_tag` (each function's doc comment
names the upstream function it generalises: `swap_key`, `can_write`, `links`,
`temp_beside`, `remove_stale_temps`, `replace_via`, `keep_created`,
`keep_owner`, `sync_parent`, `lofty_read_everything`, `read_flac`, `Comments`,
`write_flac`, `verify`, `same_tail`, `aiff_chunks`):
- **Plan** (`plan.rs`): canonicalise the path (a symlink is followed and stays
  a link); `write_precheck`; then the full strict parse and raw walk:
  unreadable -> `unreadable_tag`; repeated frame (ID3) or repeated written
  field (FLAC) -> `repeated_frame`; the version rule; `expect` not met ->
  `expect_mismatch`. Then `before`/`after` per field; all equal ->
  `Unchanged` (nothing written).
- **Build** (`id3.rs`, `flac.rs`): only the named frames or fields change,
  per the C0 table. **Padding**: the SDK builds the ID3 tag bytes itself
  (`dump_to` with padding 0, then padded). When the new tag fits in the old
  tag's total size (header, frames and padding; for AIFF the `ID3 ` chunk's
  size), it is padded to exactly that size: the audio offset and the file
  size do not change, and the candidate is the new tag spliced onto the
  original's bytes after the old tag. When it does not fit, the tag grows by
  what it needs plus 1 KB of fresh padding, the audio moves later in the file
  (still byte-identical, a whole-file rewrite), and the report says
  `tag_grew: true`. FLAC as `write_flac`: a size change comes out of the
  padding block when it is big enough; otherwise the comment grows, the
  padding block (or a new one right after the comment) becomes 1 KB, the
  audio moves, `tag_grew: true`.
- **Temp files**: `.rbx-tagwrite-<file name>-<pid>-<nanos>.tmp` beside the
  original (same file system, so the rename is a rename); in a private temp
  folder for a dry run. `write_tags_files` sweeps stale ones (exactly that
  shape, older than an hour) in every folder of the batch before the first
  write; `write_tags` sweeps its own folder.
- **Verify** (`verify.rs`), on the candidate; all must hold, or the candidate
  is deleted and the outcome is `Refused { verify_failed }`:
  1. Audio identical byte for byte: MP3 everything after the ID3v2 tag
     (ID3v1/APE tails included); AIFF every chunk but `ID3 `; FLAC everything
     after the metadata blocks, every block but the comment and padding, and
     the bytes before `fLaC`.
  2. Every untouched frame or comment unchanged, *per the byte-identity
     rule*: raw bytes equal, or parsed equal for the causes the operator
     accepted.
  3. Each written field reads back as asked through the raw tag.
  4. **Read-back through upstream's reader**: `rbl_db::import::read_tags` on
     the candidate gives, for each written field, the value asked for (or
     `None` for a clear); otherwise `Refused { shadowed }` naming the field
     and the value rekordbox would read. `read_back` is this reading.
- **Replace** (`replace.rs`, not in a dry run): under a process-wide lock;
  `expect` re-checked; just before the rename the original's size, mtime and
  inode are compared with the planning snapshot -> `changed_during_write` if
  any moved; group and mode set to the original's and checked (the owner may
  differ only as the owner rule allows; otherwise `foreign_owner`); creation
  date kept where the platform has one; `sync_all`, rename, parent `fsync`.
- `write_tags_files`: sequential, input order, never stops at a refusal.
- `docs/tags.md`: verification, padding, temp naming, the Resilio IgnoreList
  note, the refusal list as built.

Tests (`tests/tags_write.rs`, public API; plus in-file tests for the pure
pieces). Every file is a copy of a C0 fixture in a temp dir; initial tags are
written with `tag_with_lofty` or `id3_raw`, never with the SDK's writer:
- **Round trip, per writable format** (MP3 v2.4, AIFF, FLAC, and MP3 v2.3 if
  the version rule keeps it): set every `TagField` in one call -> `Written`;
  `read_tags` returns each value; clear each -> `None`; set one field -> only
  that field differs from the previous read.
- **Untouched frames**, *per the rule*: an MP3 and an AIFF carrying TIT2,
  TPE1, COMM (two languages), TXXX (two descriptions), APIC, POPM, PRIV and a
  GEOB of 4 KB fixed pseudo-random bytes; set `genre` -> every other frame
  unchanged (raw bytes, or parsed for the accepted causes). For each S0 cause
  the rule refuses, a fixture with it -> `Refused` and the file unchanged.
  FLAC with 20 comments, a PICTURE and an APPLICATION block and padding: set
  `key` -> every other comment and block byte-identical, order kept.
- **Audio bytes identical** for every write; an MP3 with ID3v1 and APE tails
  keeps both.
- **Padding**: a tag with 2 KB padding and a small change -> file size and
  audio offset unchanged, `tag_grew: false`; a tag with no padding and a
  long comment -> `tag_grew: true`, audio identical at its new offset, 1 KB
  padding after the tag; FLAC both ways.
- **Version**, *per the rule*: v2.4 stays v2.4; no tag -> v2.4; v2.3 kept,
  upgraded or refused as decided; v2.2 refused.
- **Partial values kept**: TDRC `2005-03-01` + `year=2006` -> `2006-03-01`;
  TRCK `3/12` + `track_number=4` -> `4/12`; FLAC `DATE` likewise.
- **Refusals, file unchanged** (bytes and mtime equal, no temp file left)
  for each reason the tests can produce: `unsupported_format` (M4A, WAV,
  v2.2), `read_only` (0444 file; file in a 0555 folder; skipped as root),
  `hard_links`, `extended_attributes` (skipped where unsupported),
  `unreadable_tag`, `repeated_frame` (two TKEY; FLAC two GENRE values),
  `expect_mismatch`, `shadowed` (MP3 with an ID3v1 year, `clear year`);
  `foreign_owner` and `changed_during_write` through in-file tests of the
  decision functions and a `#[cfg(test)]` hook that modifies the original
  between build and rename.
- **Owner and mode**: mode 0660 and the group kept (the group case uses a
  supplementary group of the test user, skipped with a note when there is
  none); a symlink stays a symlink and its target is rewritten.
- **Dry run changes nothing**: each round-trip case with `dry_run` ->
  `DryRun` with the `changes` and `read_back` the real write then gives; the
  file's bytes and mtime, and the folder's listing and mtime, unchanged.
- **Unchanged**: the value already there -> `Unchanged`, bytes and mtime
  equal.
- **Temps**: names match `.rbx-tagwrite-*.tmp`; `write_tags_files` over two
  folders removes an old matching temp in each before writing, and leaves a
  fresh one and a similarly named file of another shape; no temp left after
  any outcome.
- **Concurrency**: two threads write `title` and `artist` to one file; both
  `Written`, the file has both.
- **Invalid input**: empty changes -> `Failed { invalid_options }`.

Proof: `make check`. Local only (operator): a dry run of `rb tags write` over
a sample of the real mount before the first real write.

### S3: library reads

Branch `feat/phase-2-tags-library-library`. Agent: `builder`.

Owns: `crates/rbx-sdk/src/library/{copy,open,tracks,playlists,details}.rs`,
`crates/rbx-sdk/tests/{library,library_installed}.rs`, `docs/library.md`.

S3 reads `tools/rbx-golden/src/reference.rs` and ports the temp-copy and
refuse-installed code and its tests into `library/open.rs` and
`tests/library.rs`; it never edits `reference.rs`. S4 deletes the golden copy
and the golden `PathMap`.

Delivers:
- `open.rs`: the copy, moved from the golden `reference` command and kept
  equivalent: a `tempfile` folder (0700); `master.db` and any `-wal`, `-shm`,
  `-journal` copied under fixed names, each made 0600 (a read-only source
  still gives a writable copy, which a recovery open needs); refuse when the
  source is the installed library (`rbl_db::detect()` when it succeeds,
  canonical paths compared; a `pub(crate)` function takes the installed path
  as an argument so it is testable); open the copy with `is_real_install:
  false` and `OpenMode::ReadOnly`; passphrase from options or rekordbox's.
  The file given is only ever read as bytes.
- `copy.rs`: `LibraryCopy` holds the temp folder, the open copy and the loaded
  index; Drop removes the folder.
- `tracks.rs`: `TrackQuery` -> `ViewSpec` (`TrackSource` by id lookup:
  playlist, folder or smart by its attribute; history), `open_view_scoped`
  with the search field, window by offset/limit, `TrackSummary` per row with
  `position` from `View::track_no_at`, `local_path` through the `PathMap`.
  Unknown id -> `UnknownPlaylist`.
- `details.rs`: `TrackDetails` from `rbl_db::Library::track_details` plus the
  index (cues via `cues_of`, `hot_letters_of`; playlists via
  `playlists_containing`).
- `playlists.rs`: the trees, depth first, siblings by `Seq`, with paths and
  counts.
- Every upstream call that can panic is wrapped (`catch_unwind`) and becomes
  `Internal`.

Tests (`tests/library.rs`; fixture libraries from `testing::fixture_library`
in temp dirs, `FIXTURE_PASSPHRASE`):
- **Source untouched**: the fixture folder's listing, every file's bytes and
  mtimes are equal before `open`, after every query below and after drop; a
  `-wal` beside the source is copied (the copy sees a row only the WAL holds)
  and left as it was; a 0400 source opens.
- **Temp copy removed** on drop (the folder `LibraryCopy` used, exposed to
  tests through a `#[doc(hidden)]` accessor, no longer exists), also after a
  failed open.
- **Open failures**: missing -> `not_found`; random bytes -> `unreadable`;
  wrong passphrase -> `unreadable`; the installed library -> `refused`
  (`tests/library_installed.rs`, its own test binary so its environment
  cannot leak: `RBXPORT_OPTIONS` pointing at `testing::installed_options_json`
  for that fixture, set before any open in that binary); a different copy of
  the same file is not refused.
- **Every query**: collection count 12; each `SortKey`, ascending and
  descending, gives the same id order as calling `rbl_index` directly with the
  mapped column, and for `title`, `artist`, `bpm`, `key`, `duration`,
  `date_added`, `track_number`, `location` the order also equals a
  hand-written expectation, ties in library order; a test asserts `SortKey`
  covers every `rbl_index::SortColumn::ALL` entry (an upstream column added
  later fails it).
- **Search**: all fields; scoped to artist (matches the artist, not a title
  holding the same word); case-folded; BPM; no match -> empty page with
  `total` 0.
- **Sources**: playlist `Warm-up` keeps its stored order and the repeated
  track twice, `position` = its `TrackNo`; folder `Sets` lists the union once
  each; empty folder -> empty; smart `Fast` -> exactly the tracks above 125
  BPM; a history session's tracks in play order; an unknown id ->
  `not_found`.
- **Paging**: offset and limit window the sorted list; offset past the end ->
  empty page, `total` unchanged.
- **Playlists and histories**: ids, parent ids, kinds, names, paths,
  positions, counts; `with_tracks` gives the member ids; an empty folder is a
  `folder`.
- **Track details**: every field equals what the fixture inserted; cue summary
  for the three cued tracks (letters `ABD`, memory count, loops, active loop);
  analysis states for analysed, not analysed and locked; `playlists` lists
  `Warm-up` and `Fast` for a fast warm-up track; unknown id -> `not_found` in
  `tracks_by_id`, beside found ones, in input order.
- **Path mapping**: `/library-prefix=/local` rewrites `local_path`; a longer
  pair wins; a non-matching path is unchanged; the backslash row maps with
  `C:\Music=/local/win`.

Proof: `make check`.

### S4: golden tool: the library set

Branch `feat/phase-2-tags-library-golden`. Agent: `builder`.

Owns: `tools/rbx-golden/**`, `docs/golden.md`.

S3 ports the temp-copy and refuse-installed code out of `reference.rs` and
never edits it; S4 deletes the golden copy and the golden `PathMap`.

Depends on: S3 for its integration tests (merges after it). Can be built in
parallel against the stubs.

Delivers:
- `Cargo.toml`: `rbx-sdk` with `features = ["rekordbox"]`; the direct
  `rbl-db`/`rbl-index` deps go; `reference = []` stays as an empty feature so
  `make golden-reference` and `bump-upstream.sh` (`--features reference`)
  keep working.
- `reference` uses `rbx_sdk::library::LibraryCopy` (open, refusal, temp copy
  now live in the SDK) and `rbx_sdk::PathMap`; the tool's own temp-copy code
  and `PathMap` copy are deleted; `matching.rs` keeps the matching rules and
  takes rows from `LibraryCopy::tracks` (collection, `limit: None`; id,
  `library_path`, `file_name`, `file_size`, `bpm_x100`, `key`).
  `reference.json` keeps its shape.
- **Sets**: `--set default|rbxport|library`. The analysis sets and their
  files are unchanged. There is no tags set (*Decisions*).

**How the library set fits the baseline format.** Stored phase 1 baselines
(`baselines/<tag>/default.json`, `rbxport.json`, the `Baseline` type, version
1) are read exactly as now; nothing in them changes and nothing is
re-baselined. The library set gets its own file in the same folder, with its
own type and `version: 1`:

- `baselines/<tag>/library.json`: `{ version, sdk_version, upstream_tag, set:
  "library", created, source: { size, mtime_ns, wal: { size, mtime_ns } |
  null }, path_map: "<spec>", info: LibraryInfo, tracks: { "<id>":
  TrackDetails }, playlists: [PlaylistNode], histories: [PlaylistNode] }`,
  with `track_ids` on every non-smart list. Smart playlists keep their node
  but no `track_ids`, and their `track_count` is not compared (it depends on
  today's date).
- `baseline` without `--set`: `default`, `rbxport`, and `library` when
  `RBX_GOLDEN_MASTER_DB` is set (otherwise it prints "library: skipped,
  RBX_GOLDEN_MASTER_DB not set"). A new set can be added to an existing tag
  folder without `--force` (only an existing file needs it).
- `compare` without `--set`: the analysis sets as now (missing -> 30), plus
  `library` **only when its file exists** for that tag; a missing one is
  listed "not baselined" and does not change the exit code. An old pin's
  folder with only phase 1 files compares exactly as before.
- `library` compare: the source fingerprint must match the baseline's
  (otherwise exit 30 "the master.db copy changed since the baseline:
  re-baseline the library set"), and `RBX_GOLDEN_PATH_MAP` must equal the
  stored `path_map` (otherwise 30); then exact equality of `info`, every
  track's details (missing or extra ids are changes), and the playlist and
  history trees with their member ids. The report names the field and the
  id. Exact, because this is a database read with no numeric noise.
- `--results-out` and `--baseline-file` work for the library set too, in its
  file format (the canary's cause detection uses them).
- `docs/golden.md`: the three sets, the library file format, the fingerprint
  rule, the tolerance (exact) and why, and the manual step: after merge, with
  a **frozen** `master.db` copy kept for the golden only, `make
  golden-baseline ARGS="--set library"`.

Tests:
- Unit: the library file type round-trips; a **committed synthetic phase 1
  baseline** (`tests/fixtures/phase1-default.json`, the exact shape v0.1.1
  writes, synthetic paths and values) loads and compares clean against
  itself; library diffs on hand-built pairs (identical -> clean; one field
  changed -> named diff; smart `track_count` ignored; a missing track id and
  a changed member list are changes).
- Integration (`tests/golden.rs`, extended): a temp corpus of generated WAVs
  and a fixture library as `RBX_GOLDEN_MASTER_DB`: `baseline` (all three) ->
  `compare` exit 0; tamper one track's `bpm_x100` in `library.json` -> 10
  naming the id; tamper one playlist's member list -> 10; touch the
  `master.db` -> 30 with the re-baseline message; a different
  `RBX_GOLDEN_PATH_MAP` -> 30; delete `library.json` -> compare exit 0
  listing it "not baselined"; `--set library --results-out` then
  `--baseline-file` -> 0; `reference` on the fixture library gives the same
  entries as before the move (the existing reference tests, now through the
  SDK); the fixture library's folder is unchanged after every command.

Proof: `make check`. Local only: `make golden-baseline ARGS="--set library"`
and `make golden-compare` with a frozen library copy.

### S5: upstream tracking for the new surfaces

Branch `feat/phase-2-tags-library-upstream-tracking`. Agent: `builder`.

Owns: `scripts/**` (except `scripts/check-default-tree.sh`, C0's),
`deploy/**`, `docs/upstream-tracking.md`.

Depends on: S4 (merges after it; the script tests use stubs and can be built
in parallel).

Delivers:
- `canary.sh`: the candidate test step runs `cargo test --locked -p rbx-sdk`
  **and** `cargo test --locked -p rbx-sdk --features rekordbox,test-support`.
  The second runs S1's read tests (and S2's once merged), S3's library tests
  and the lofty `pins` test against each candidate: an upstream change to
  `read_tags` that alters what is read fails S1's tests (values written by
  the independent lofty tagger), and an API rename fails the build; both are
  BROKEN, with the failing test names in the mail. `compare_sets` iterates
  over the sets that have a baseline file in
  `$RBX_GOLDEN_DIR/baselines/<pin>/` among `default rbxport library`
  (`default` and `rbxport` still required), for the control, the candidate
  and the cause detection alike. The baseline hash already covers every
  `*.json` there, so adding `library.json` invalidates cached verdicts once.
- `bump-upstream.sh`: unchanged behaviour; its compare and `baseline --force`
  cover the library set through the tool's defaults.
  `docs/upstream-tracking.md` says `baseline --force` writes `library.json`
  only with `RBX_GOLDEN_MASTER_DB` set.
- `deploy/rbx-sdk.env.example`: no new variables; a comment that the
  nightly's `RBX_GOLDEN_MASTER_DB` must be the frozen copy the library
  baseline was made from.
- `docs/upstream-tracking.md`: the tests and sets the canary runs, the
  frozen-copy rule, and the positive control below.

Tests (`scripts/tests/run.sh`, stubs as in phase 1, no network):
- `cargo test` is called twice per candidate, the second with `--features
  rekordbox,test-support`; a stubbed failure of only the second -> BROKEN,
  cause "cargo test (rekordbox) failed".
- Sets discovered from the baseline folder: only `default`+`rbxport` -> two
  compares per build; with `library.json` -> three; `default.json` missing
  -> exit 30 as before.
- A stubbed CHANGED on the `library` set alone gives CHANGED, with cause
  detection run over all present sets.
- Adding `library.json` changes the baseline hash (cache miss); a second run
  hits the cache.

**Positive control** (acceptance, local, after S1, S3 and S4): in the upstream
clone find an older tag pair where `crates/rbl-db/src/import.rs` or
`crates/rbl-index/src` changed (`git log vA..vB -- crates/rbl-db/src/import.rs
crates/rbl-index/src`) and the older tag still builds. `canary.sh --only
<older tag>` must report BROKEN naming an S1 test (an `import.rs` change) or
CHANGED on the library set (an index change). If no such pair builds, use a
`file://` clone of the mirror with one local commit that changes `read_tags`'
title fallback (never pushed), as phase 1's control did. Record which was
used, and the date, in `docs/upstream-tracking.md`.

Proof: `make check` (includes `make test-scripts`), plus the positive control
and one real `make canary`, both local.

---

## Order and parallelism

```
C0 contracts ──> tag v0.2.0-alpha.1 ──> rb-cli C0
   ├── S0 tag probe ──> operator runs it on the real mount, decides Open-until-S0 1-3 ──┐
   ├── S1 tags read + precheck ──┐                                                     │
   ├── S3 library ───────────────┴──> version PR 0.2.0-alpha.2 ──> rb-cli tags-read, library
   ├── S4 golden library set ──(merges after S3)                                       │
   └── S5 upstream tracking ──(merges after S4)                                        │
                        S2 tags write (after the S0 decision; needs S0, S1) <──────────┘
                           └──> version PR 0.2.0 ──> tag v0.2.0 ──> rb-cli tags-write
```

- S0, S1, S3, S4 and S5 are built in parallel after C0; their paths are
  disjoint.
- Merge order: S0, S1, S3, S4, S5; S2 last, when its gate opens.
- Releases (README *Releasing*: version bumped in a PR, the merge commit
  tagged): `v0.2.0-alpha.1` (C0); `v0.2.0-alpha.2` once S1 and S3 are in
  (rb-cli's read and library commands pin it); `v0.2.0` once S2 is in
  (rb-cli's write command pins it).
- After S0 (operator, on the machine with the music mount, once as each user
  that will write: the operator's own and media-bridge's service user):
  `make tag-probe ARGS="<music folder> --out <report outside it>"`; read the
  counts; decide *Open until S0* 1 to 3; the orchestrator records the
  decisions here before briefing S2.
- After S2 (operator): add `.rbx-tagwrite-*` to Resilio's IgnoreList on every
  peer syncing the music folder, before the first real write.
- After S4 (operator): keep a frozen `master.db` copy for the golden only,
  point `RBX_GOLDEN_MASTER_DB` at it, `make golden-baseline ARGS="--set
  library"`, then `make golden-compare` (expect 0).
- After S5 (orchestrator): add `RBX_GOLDEN_MASTER_DB` (the frozen copy) and
  `RBX_GOLDEN_PATH_MAP` to `~/.config/rbx-sdk/env` on the host running the
  nightly, run the service once by hand, read `latest.txt`.

## For the critic

`builder-deep`: **S2** (tag writing), the only slice that changes users'
files; its correctness rests on byte-level ID3/FLAC handling and lofty's
behaviour. All others (C0, S0, S1, S3, S4, S5) are `builder`.

Risks to look at:
1. **ID3 rewrite fidelity.** lofty re-serialises the whole tag; S0 measures
   how real files fare before the rule is chosen. A strict rule may refuse
   many files; a relaxed one must list exactly which causes it accepts.
2. **Races with other writers.** OneTagger, Resilio or rekordbox may write
   the same file. The lock is per process; the size/mtime/inode re-check
   before the rename narrows the window but cannot close it. `expect` lets a
   caller assert what it saw. A write that loses a race discards the other
   tool's change.
3. **Resilio and temp files.** Without the IgnoreList entry, Resilio may sync
   a `.rbx-tagwrite-*.tmp` before it is renamed. The fixed name pattern makes
   the entry possible; adding it is the operator's step.
4. **Shadowed values.** rekordbox reads an MP3's year and track number from a
   union of ID3v2, APE and ID3v1, and some fields from alternate Vorbis names.
   The read-back through upstream's reader catches a write rekordbox would
   not see.
5. **Writer and reader drift.** The SDK reads with upstream's code and writes
   with its own. The read-back test ties them at the pin; the canary runs the
   `rekordbox` tests against each candidate, and the lofty `pins` test makes
   a lofty bump BROKEN rather than silently mixing versions. A reader change
   shows as BROKEN (failing tests), not CHANGED: there is no tags baseline.
6. **Ownership on a shared mount.** Files have different owners; the owner
   rule depends on folders handing their group on. If the mount relies on
   NFSv4 inheritance only, the rule as written refuses foreign-owned files
   until *Open until S0* 3 is decided.
7. **Library copy cost.** Every `LibraryCopy::open` copies the whole
   `master.db`, decrypts it and loads the full index. Fine for a CLI call; a
   caller doing many queries keeps one `LibraryCopy`.
8. **Copy safety.** The source is only read as bytes; any recovery of a hot
   journal happens on the temp copy. A live library on another machine is not
   detected as installed: the copy may fail to open, but the source is never
   written.
9. **SQLCipher in the gate.** `make check` builds vendored OpenSSL and
   SQLCipher for the `rekordbox` build; the default-features check keeps
   analysis-only consumers free of it.
10. **Golden library baseline.** Per-track details make `library.json` large
    and private (gitignored like every golden file) and tie it to one frozen
    copy and one machine's path resolution.
11. **Serde shape.** `TrackDetails` flattens `TrackSummary` inside an
    internally tagged enum; serde buffers such values. The library fixture
    test round-trips it.

## Open questions

1. *Open until S0* 1 to 3 (byte-identity rule, ID3 version rule, NFSv4
   inheritance for the owner rule): decided by the operator from S0's report,
   before S2 starts.
2. M4A and WAV writes refused in phase 2: acceptable, or is one of them
   needed now (upstream has no writer to follow for either)?
