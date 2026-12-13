# rbx-sdk

A headless Rust library built on the Rekordbox library crates (`rbl-*`) of
[rbxport](https://github.com/chrisle/rbxport). It uses those crates as they
are, pinned to one upstream release, and changes no upstream code.

Status: `0.14.0`. Phase 1 (analysis, compute only), the read side of phase 2
(tag reads and library reads, feature `rekordbox`), path mapping and read-only
mode are built. **Read-only is the default**: a normal build has no write API
at all (the `write` feature is off), and with it every write entry point
refuses unless the caller passes `AccessMode::ReadWrite`. Since `0.4.1` it builds
from public sources only: the upstream crates over HTTPS, no key needed. Since
`0.4.2` the `rbx-analyze` helper is built for Apple Silicon, Intel Mac and
Windows x64, and since 2026-12-06 for Linux x64 too (`docs/helper.md`). Since
`0.4.3` a release is tagged with `make release-tag` and carried to every consumer as a PR with
`make bump-consumers` (`docs/releasing.md`). In `0.4.4` a relative path whose
first folder name contains a colon (`Artist: Live/x.mp3`) counts as relative.
Since `0.5.0`, with the `write` feature, `add_track` adds a track and its
analysis files to a library copy (`docs/library-edits.md`), proved on test
copies with the dev tool `rbx-addtrack` and the sandboxed scripts in
`scripts/testcopy/`, with an empty fixture base for local tests
(`make-fixture-base.sh`). Since `0.6.0` tag writing mirrors upstream: the key
only (`write_key`, `swap_key`, `read_key`, as rekordbox's "Write the value to
the ID3 tag"); the general tag writer and `TagsRead.writable` are retired, and
the tags JSON is schema version 2 (`docs/tags.md`).
Path mapping works both ways: a library path to a local one (`local_path`, with
a per-track `mapped` flag), a local path back to its library track (lookup by
local path), and a stat-only path check that reports which library prefixes a
map covers and which mapped files exist. Since `0.7.0` an add's
`added` outcome carries `analysed_key`, the analysed key in upstream's own
names (classic `Dbm` and Camelot `12A`, what upstream writes into the file's
key tag), beside `key`, the name of the library row the track went to. In
JSON an optional field, so the edit schema stays version 1; in Rust a new
field of `Added`, which a struct literal must name, hence the minor version
(`docs/library-edits.md`, *Keys*).
Since `0.8.0` a library copy can also be edited, one field of one track at a
time (`edit_track`), and tracks removed from its collection (`delete_tracks`,
rekordbox's Remove from Collection), both through upstream's own writer
(`docs/library-edits.md`).
Since `0.9.0` a public, read-only library check says whether a library is in
use and whether it is intact (`check_library`, `library_in_use`,
`LibraryCopy::quick_check`), and the testing module runs SQL on a fixture for
consumers' tests (`testing::fixture_sql`).
Since `0.10.0` every write runs the write checks: the database's own SQLite
sidecar files, and rekordbox (app or agent) or rbxport running, each refused
unless the caller overrides them (`override_write_checks`), with the programs
holding the file named where the system lets the SDK see them; the reads give
lists for an edit form (`key_names`, `colors`, `is_importable`) and each
track's `color_id` (`docs/library-edits.md`, `docs/library.md`).
Since `0.11.0` the writes cover more edits, each in the same pattern (the
write checks, a reopen and `quick_check`, refusals told apart by upstream's
own messages): the analysis lock as an `edit_track` field (`analysis_lock`),
a track's My Tags (`edit_my_tags`: replace, add or remove, by id), and the
playlist tree and its members (`edit_playlist`: create, rename and delete a
playlist or folder; add, remove and reorder its tracks), each refusing first
what upstream's crate would write but its app never sends. The reads give the
My Tag catalog (`my_tags`), a track's My Tags in its details and its live My
Tag ids (`track_my_tag_ids`), and every write's read-back also checks that no
other table moved (`docs/library-edits.md`, `docs/library.md`).
Since `0.12.0` an edit can set or clear a track's artwork (`artwork`: the
image is checked first, then filed by upstream as a private copy of exactly
the bytes checked, with the share folder guarded and every file read back),
and `reload_tags` reloads a track's tags from its own file, which is only
ever read; one share guard (`share_check`) now covers every write into the
share folder, the add's included (`docs/library-edits.md`, `docs/library.md`).
Since `0.13.0` the reads give a track's cues (`LibraryCopy::cues`, one cue
by its id with `LibraryCopy::cue`, the hot cue picker with
`hot_cue_colors`), and `edit_cue` adds a memory or hot cue or loop, moves a
hot cue to another pad, sets a cue's colour or comment, turns the Active
Loop on or off and deletes a cue, each under the rules rbxport's app keeps
(the 20 ms match and the ten memory entries, the picker's sixteen colours)
and checked first by `LibraryCopy::check_cue_change`, so a dry run gives the
edit's own answer (`docs/library-edits.md`, *Cues*).
Since `0.14.0` the SDK exports to a USB stick or a folder, as rbxport's
Export Playlist, Folder and Track do (`export_to_folder`, feature `write`):
the selection built as the app builds it, a dry run (`preview_export`) that
writes nothing, progress and a cancel, missing audio skipped and reported,
and every export read back with upstream's own readers; the source library
is only read. A folder can be read and verified without writing
(`read_folder`, `verify_folder`) (`docs/usb-export.md`).

## Scope, in order

1. **Analysis, compute only**: BPM and beat grid, key, waveform, each
   a separate step, run on any audio file with one decode per file. No
   library is read or written. (Phrase and vocal detection are stubs
   upstream and wait for it.)
2. **Tags** (phase 2): read every field and the artwork. Write one tag, the
   musical key, as upstream and rekordbox do, through upstream's own writer
   (feature `write`): a new file built beside the original, read back and
   compared, then renamed over it. No other field is written. See
   `docs/tags.md`.
3. **Library reads** (phase 2): queries against a copy of a `master.db`,
   read-only, with path mapping between library and local paths, lookup by
   local path and the path check. And the library check: whether a library
   is in use (`library_in_use`, one listing of its folder for the
   database's own SQLite sidecar files, the same code as the edits'
   `not_at_rest` refusal), whether its file is intact
   (`LibraryCopy::quick_check`, SQLite's `quick_check` on the private
   copy), and both in one outcome with one verdict (`check_library`,
   `at_rest_and_intact`), with the programs running beside it. And the
   write checks, what an edit would find before it writes (`write_checks`:
   the database's sidecar files, and rekordbox, its agent or rbxport
   running, `apps_running`; when either finds something, the programs of
   this user on this machine that have the file open, with their pids,
   `holders`, from `/proc` on Linux and `lsof` on macOS), and the share
   check, what a write into a copy's share folder finds there
   (`share_check`: the share folder, and every folder upstream writes
   through a plain folder). And the lists
   an edit form and a file picker offer, each the edits' own rule: the
   library's key names (`LibraryCopy::key_names`) and colours
   (`LibraryCopy::colors`), its My Tag catalog (`LibraryCopy::my_tags`)
   and a track's live My Tag ids, the ones the catalog does not list
   included (`LibraryCopy::track_my_tag_ids`), whether `add_track`
   imports a file's format (`is_importable`), a track's artwork path
   (`artwork_path` in its details), and the checks an image for artwork
   must pass (`check_artwork_image`: a regular JPEG or PNG of at most
   32 MiB whose bytes match its name and decode). See `docs/library.md`.
4. **Library edits**, only when a concrete job needs them: applied to a staged
   copy of `master.db` that the caller provides. This SDK never installs a
   database over a live one; the caller's own safe-write path does that.
   The first is adding a track from a local path, with its analysis and a
   library path from an optional map (`add_track`, feature `write`), proved
   on test copies first. The second edits one field of one track (title,
   artist, album, genre, label, original artist, composer, remixer,
   lyricist, year, track and disc number, DJ play count, key, rating,
   colour, comment, the analysis lock, the artwork) through upstream's own
   calls (`edit_track`, feature `write`). An artwork set files a copy of
   the image in the copy's share folder, so, as an add, it needs that
   folder and runs the share guard; a clear needs none and leaves the old
   files. The third removes tracks from the
   collection, rekordbox's Remove from Collection, through upstream's own
   removal (`delete_tracks`, feature `write`): out of every playlist, the
   files left where they are, no Undo. The fourth replaces, adds to or
   takes from a track's My Tags, by tag id, through upstream's own call
   (`edit_my_tags`, feature `write`). The fifth edits the playlist tree
   and a playlist's tracks, one change per call through upstream's own
   calls (`edit_playlist`, feature `write`): a playlist or folder made (in
   a folder, at an index or last), one renamed, one deleted with everything
   under it, the tracks left in the collection; tracks added to a playlist,
   removed from it, or put in a new order; what upstream's crate would
   write and its app never sends (a child under a playlist, tracks under a
   folder), and what the crate writes wrongly (a track named twice, a
   reorder of a playlist holding a track twice), is refused. The sixth is
   rekordbox's Reload Tag on one track, through upstream's own call
   (`reload_tags`, feature `write`): the track's row read again from its
   own file, the stored path as the library resolves it on this machine
   (never the path map's: a track whose file is not here is refused
   `file_unreachable`, naming the map's local path). The audio file is only
   read, its size, modification time and SHA-256 read back; every column
   the tags fill is written again, also when its value stays; a name the
   library lacks gets a lookup row, a key spelled as the library does not
   spell it included (as upstream's app); for a track with no artwork the
   file's picture is filed in the share, so that needs the share folder
   and the share guard. The seventh changes one track's cues, one change
   per call through the call upstream's app makes (`edit_cue`, feature
   `write`): a hot cue or a memory cue added, a cue point or a loop, a hot
   cue moved to another pad (the cues between shifting, as the app's list
   drag), a cue's colour or comment, a memory loop made the Active Loop or
   no longer, a cue deleted. The app's rules, which live in its command
   layer, are restated and checked first, as the dry-run read
   `check_cue_change` checks them: a hot cue on a pad that holds one is
   refused, a memory cue within 20 ms of one already there is that one
   (nothing written), a loop's beat length is one the app makes, and a
   track holds ten memory entries. A loop add is upstream's two
   transactions, its start and then its end: should the second fail, the
   failure names the cue left with no end (`partial_cue`). All of them
   run the
   write checks first: they refuse while the database's own SQLite sidecar files are
   beside the copy (`not_at_rest`) or rekordbox, its agent or rbxport runs
   on the machine (`app_running`), naming the programs that have the file
   open, unless the caller overrides them (`override_write_checks`,
   recorded in the outcome's `overridden_checks`); the override lifts
   nothing else, and the SDK never asks. Nothing else in the folder refuses a write, so pass a
   copy, never a live library folder. After every write the copy is
   reopened, passes `quick_check` and reads back. The edit and the
   removal are proved on test copies too: the dev tool's `edit` and
   `delete`, `edit.sh` and `delete.sh`, and an end-to-end flow on a
   populated fixture base (add, analyse, edit, delete). See
   `docs/library-edits.md`.
5. **USB export to a folder**: what rbxport's app writes to a stick (the
   audio under `Contents/`, the analysis files and artwork, `export.pdb`,
   `exportExt.pdb` and `exportLibrary.db`), through upstream's own export
   pipeline, from playlist, folder and track ids. The selection is the
   app's, restated from its code (Export Playlist, Export Folder, Export
   Track: the playlists the folder holds from this library exported again,
   and what is asked added). `LibraryCopy::preview_export` is the dry run, a
   read: the selection, what would be copied, kept, removed and missing,
   the space, and whether it would refuse. `export_to_folder` (feature
   `write`) is the export: read-only mode, rekordbox not running (nothing
   lifts it), the folder's checks (not a link and holding none, not `/` or
   a folder directly under it, not the home folder or above it, not beside
   the library), the folder's lock
   not held, an interrupted export recovered first, then upstream's preview
   (its refusals before anything is made), upstream's export with the app's
   options, with progress and a cancel, and a read-back of the databases,
   the selection, the folder's other files and playlists, and the source
   library and audio, which are only read. Missing audio is skipped and
   reported, as the app does. `read_folder` and `verify_folder` are the
   folder reads: what a folder holds (its state, root, libraries, writer,
   whose library, its playlists) and upstream's read-back of its databases;
   a folder being written (`busy`) or with an interrupted export
   (`recovery_pending`) is reported and not read further, never waited on
   or recovered. See `docs/usb-export.md`.

This repo is the library only. Anything that uses it (a CLI, a service, an
integration in another app) lives in its own repo and depends on this one as
a git dependency pinned to a tag.

## Features

| Feature | Builds | For |
|---|---|---|
| `default` | analysis only: no SQLCipher, no library crates | a consumer that only analyses audio |
| `rekordbox` | tags and library reads: `rbl-db` (SQLCipher with vendored OpenSSL, slow on a first build), `rbl-index`, `lofty`, and `sysinfo` for the write checks' process list (the version and features `rbl-db` itself uses, so no second copy) | a consumer that reads tags or reads a library |
| `write` | the write API (implies `rekordbox`) | off by default; nothing writes without it, and with it every call still needs `AccessMode::ReadWrite` (`docs/access.md`) |
| `test-support` | the `testing` module (generated and committed audio, fixtures); its tag and library helpers also need `rekordbox` | tests, here and in a crate that depends on this one |

The default build is kept free of SQLCipher by `scripts/check-default-tree.sh`,
part of the merge gate.

## Tracking upstream

Upstream moves fast and promises no API stability. The pinned release is
checked ahead of every upgrade: a scheduled job builds this workspace against
newer upstream releases and runs golden tests on real audio and a real
library copy. A failure means the upgrade waits.

## Merge gate

There is no CI. Before a PR merges, its author runs

```
make check
```

(`cargo fmt --check`; `cargo clippy -D warnings` on the default build and,
over all targets, on the library and the golden tool with
`rekordbox`; clippy again with `write`; `scripts/check-write-api.sh` (the write API is absent
without `write`, and only the add-track dev tool turns it on); `scripts/check-default-tree.sh`;
`scripts/check-write-surface.py`; `cargo test` on the default build and with
`rekordbox` (under `RBXPORT_TEST=1`), and the access, key-tag and edit tests
with `write`; clippy and the tests of the add-track dev tool (`tools/rbx-addtrack`),
whose end-to-end test runs the test-copy scripts on fixture libraries and needs
Landlock (`setpriv` from util-linux 2.40 or later); and
the script tests; and `make public-check`, last) and puts the result in the PR. The
reviewer reruns it before approving.

`make public-check` (also runnable alone) is offline and uses only Python's
standard library. It reads the files the next commit would contain and fails
on anything that ties the repo to a private setup: a non-HTTPS or local
dependency source, a home-directory path, a private network address, a
secret, key, database or audio file, or a licence that is not
GPL-2.0-or-later. Reviewed exceptions go in `scripts/publish/allowlist.txt`
(`path glob | rule | reason`); an entry that matches nothing fails too. The
rules are in the header of `scripts/publish/public-check.py`.

**The write-surface rule: no code writes audio files or a master.db, except
the reviewed `[write]` sites that exist only behind the `write` feature; any
new write site needs a reviewed allowlist entry.** `scripts/check-write-surface.py`
fails when non-test Rust source contains a pattern that can write, create,
rename, truncate, remove or change the permissions of a file: `OpenOptions` and
`File::options`, write flags, `File::create`, `fs::write`, `fs::copy`,
`rename`, `remove_*`, `set_permissions`, `set_len`, extended-attribute
writes, rustix and libc write calls, handle writes (`write_all`, `save_to`),
temp files and `persist`, `ReadWrite` and `Writer`, SQLite writes, upstream's
fixture builder (`fixture::build`) and key-tag writer (`key_tag::write_key`,
`key_tag::swap_key`), any call of a `write_key` or `swap_key` (a `fn` of
that name is not a call), `include!`, and any `use ... as ...` or
`fs::*` import of such items. Each permitted site is a line in
`scripts/write-surface-allowlist.txt`: `path | rule | count | reason`. The
count must match exactly, so a new write site in a listed file fails until
the list is changed in a reviewed PR; an entry that matches
nothing fails too. An entry whose reason starts with `[write]` (the library
edit's sites) also fails unless its file compiles only with `write`: its
`mod` line, or an ancestor's, carries `#[cfg(feature = "write")]`.

**The guard is a tripwire, not a proof.** It is best-effort pattern matching on
the source text (comments and string contents are ignored); it does not
resolve names, macros or generated code. A write it does not recognise
passes, so reviewers still check every write in a diff by reading it.

What it exempts, and why:

- `#[cfg(test)]` items, including inline test modules and files pulled in by
  `#[cfg(test)] mod name;`: they are not in the shipped library or tools.
- each crate's own top-level `tests/` folder (a folder with a `Cargo.toml`
  beside it): integration tests, built only by `cargo test`.
- the workspace-root `target/` and `.git/`: build output, not source.

Nothing else is exempt by path. `crates/rbx-sdk/src/testing*` ships in the
library under the `test-support` feature, so its write sites are on the
allowlist like any other.

## Environment

Every variable, once. The same list with placeholder values is in
`deploy/rbx-sdk.env.example`.

| Variable | Used by | Meaning |
|---|---|---|
| `RBX_GOLDEN_DIR` | rbx-golden, canary, bump | golden folder; default `golden/local` in the checkout |
| `RBX_GOLDEN_AUDIO_ROOT` | rbx-golden | folder of real audio the corpus paths are relative to; read-only |
| `RBX_GOLDEN_MASTER_DB` | rbx-golden `reference` | a **copy** of a `master.db`; never the live library |
| `RBX_GOLDEN_PATH_MAP` | rbx-golden `reference` | `;`-separated `from=to` pairs: a library path prefix and the local prefix it maps to (`<library prefix>=<local prefix>`) |
| `RBX_UPSTREAM_URL` | scripts | upstream repo; default its public GitHub URL |
| `RBX_MIRROR_URL` | scripts | the maintainers' mirror, used by `mirror-sync`; default `ssh://git@github.com/deviationist/rbxport-mirror.git` |
| `RBX_SDK_URL` | release, bump-consumers | the SDK's own repo; default `ssh://git@github.com/deviationist/rbx-sdk.git` |
| `RBX_GH` | release, bump-consumers | the `gh` command; default `gh` |
| `RBX_CONSUMERS_FILE` | bump-consumers | the registry; default `consumers.txt` in the checkout |
| `RBX_GATE_TIMEOUT` | bump-consumers | longest a consumer's lock or gate command may run (`timeout` syntax); default `3h` |
| `RBX_MIN_FREE_GB` | bump-consumers | free space under `RBX_CACHE_DIR` required before a consumer's gate; default 20 |
| `RBX_CACHE_DIR` | scripts | default `${XDG_CACHE_HOME:-$HOME/.cache}/rbx-sdk` (bare upstream clone, canary target dirs, temp trees; `sdk.git`, the bare SDK clone, and `consumers/<name>`, one clone per consumer, for release and bump-consumers) |
| `RBX_STATE_DIR` | canary, bump-consumers | default `${XDG_STATE_HOME:-$HOME/.local/state}/rbx-sdk` (verdict cache, reports; `consumers/` holds the bump's table and gate logs) |
| `RBX_SENDMAIL` | canary | a sendmail-compatible command, called as `<cmd> -t -i` with `To:` and `Subject:` headers; default `/usr/sbin/sendmail` |
| `RBX_MAILTO` | canary | recipient; unset = print the report, send nothing |
| `RBX_CANARY_KEEP_TARGETS` | canary | target dirs kept, one per toolchain; default 2 |
| `RBX_CANARY_MAX_TARGET_GB` | canary | a target dir larger than this many GB is removed whole, at the start and the end of a run (not when a signal ends it); default 15. Set it above one full build of a candidate, or every run starts cold |
| `RBX_TESTCOPY_DIR` | `scripts/testcopy/` | the test-copy root, the only place those scripts write (a Landlock allow-list); default `$RBX_STATE_DIR/testcopy`. Make it once; a missing root fails closed (`docs/library-edits.md`, *Test copies*) |
| `RBX_TESTCOPY_PROTECTED` | `scripts/testcopy/` | required: `:`-separated folders never to write (the live library's folder, its share folder, the music folders); each absolute and existing. Unset, empty or a bad entry fails closed |
| `RBX_TESTCOPY_PARTIAL_SUFFIXES` | `take-base.sh` | required: `:`-separated suffixes of a sync tool's partial files, or `none`; a file with one beside the source refuses it. Empty fails closed |

## Building

Upstream crates come from the public upstream repository over HTTPS; no key
is needed. `git-fetch-with-cli = true` (set in `.cargo/config.toml`) stays:
it is harmless here and consumers of a private fork need it. Every build uses
`--locked`. Releases before `v0.4.1` need access to a private mirror.

A project that depends on `rbx-sdk` by git needs the same
`[net] git-fetch-with-cli = true` in **its own** cargo config: cargo does not
read a dependency's `.cargo/config.toml`.

## Docs

- `docs/json-shape.md`: the JSON schema (analysis, tags, library), field by
  field, and its versioning rule
- `docs/access.md`: the `write` feature, the access mode and the rule for
  every write entry point
- `docs/tags.md`: tag reads; the key tag (where it goes, the key text, how a
  file is written, the outcomes); why the general writer, the `writable`
  precheck and the tag probe were retired
- `docs/library.md`: library reads, the copy rule, queries, the path map
  (both directions, the `mapped` flag), lookup by local path, the path
  check, the library check (in use, intact, programs running), the write
  checks, the lists for an edit form (key names, colours, importable files)
- `docs/library-edits.md`: adding a track to a library copy (`add_track`),
  editing one field of a track (`edit_track`), a track's My Tags
  (`edit_my_tags`), Reload Tag (`reload_tags`), removing tracks from the
  collection (`delete_tracks`),
  editing the playlist tree and a playlist's tracks (`edit_playlist`)
  and a track's cues (`edit_cue`): the target and the write checks (the
  override, its risks, what the checks cannot see), the stored path, the
  steps,
  keys, duplicates and spelling, the field edits, the removal and what it
  leaves, the read-back; the test copies (the dev tool `rbx-addtrack`, the scripts in
  `scripts/testcopy/` and their sandbox, the fixture bases, the edit,
  playlist, artwork, Reload Tag, cue and delete acceptance, the end-to-end fixture flow) and the
  operator's check on the rekordbox machine
- `docs/helper.md`: the `rbx-analyze` helper executable (JSON Lines contract,
  `scripts/build-helper.sh`, the targets (Apple Silicon, Intel Mac, Windows
  x64, Linux x64), the CI job, verifying an artifact)
- `docs/plans/`: the plans
- `docs/golden.md`: the golden tool (corpus, baseline, compare, reference, agree)
- `docs/upstream-tracking.md`: mirror sync, the canary, bumping the pin, the
  nightly unit and its post-merge setup
- `docs/releasing.md`: the release rule, the version PR, tagging, carrying a
  new tag to the consumers (`consumers.txt`, `rbx-sdk.consumer`), and the
  whole chain from an upstream tag to consumer PRs

## Releasing

A release is an annotated tag `v<version>` on `main` that equals
`[workspace.package] version` at that commit. Tags are never moved.
The whole procedure, and how the consumers are carried to a new tag, is in
`docs/releasing.md`.

## Licence

GPL-2.0-or-later, as required by the upstream crates. `LICENSE` holds the
GPL version 2 text and `COPYRIGHT` the notice, including why a binary is
distributed under GPL-3.0-or-later.
