# Phase 3, first edit: add a track from a local path (prove it first)

Status: proposed 2026-12-04, revised the same day after critic review
(verdict: go with changes) and the operator's decisions (*Decisions
recorded*). Base branch: `main`. Slug: `add-track`. This is the first library
edit, so it opens phase 3 (README *Scope* item 4). Builds on `read-only.md`
(the `write` feature and `AccessMode`) and `path-mapping.md` (both map
directions). rb-cli has no part in this round; its `TODO.md` item points
here.

## Why

A file added on the machine where the SDK runs (for example over a network
mount of the music folders) is not in the rekordbox library. Today it gets
there only by importing it by hand on the machine where rekordbox runs, and
analysing it there. The SDK should add it to the library with its analysis
(beat grid, waveforms, BPM, key), so the track is ready the next time
rekordbox opens the library.

Before any of that is built for real use, one question needs an answer that
only rekordbox can give: **does rekordbox accept a track row and analysis
files written on another machine, stored at a library path that differs from
the path the file was read at?** This round is the smallest thing that lets
the operator answer it on the rekordbox machine, with a test library.

## Goal

1. **The stored path from an optional map**: with no map, the local path is
   the library path (the same-machine case); with one, the map's reverse,
   longest prefix wins; a path no pair covers is stored as it is. Mapping
   correctly is the caller's job (*Decisions recorded*: the operator relaxed
   the TODO's "strict reverse for writes").
2. **Add a track to a library copy** (`add_track`, behind `write`): the row
   (through upstream's own import), the one reviewed statement that stores the
   mapped path when the map changes it, the analysis files (`.DAT`, `.EXT`,
   `.2EX`) and the analysis columns; or the row alone (the control track).
   Read back through the SDK's own readers.
3. **A dev tool** (`tools/rbx-addtrack`, never published) that the scripts
   drive.
4. **Scripts**, all inside a kernel-enforced write allow-list: a frozen base
   from the golden tests' library copy, a fresh working copy per run, the
   add, a package for the rekordbox machine, a comparison of the library that
   comes back, and discarding working copies.
5. **The operator's check on the rekordbox machine**, mandatory, as numbered
   steps.

What follows a "yes" from the rekordbox machine is a later round
(*After the rekordbox machine says yes*).

## The hard rule of this round: test copies only

**Nothing in this round reads or writes the live library or its share
folder.** The only library read is the golden tests' frozen copy, and only to
make the base. Every add writes a working copy. Installing anything into a
live library is out of scope.

| Layer | Guard |
|---|---|
| Kernel | Every script, every acceptance run and every step of the end-to-end test (which runs the scripts; only its setup, building the stand-ins in its own temp folder, runs outside) run inside a Landlock write allow-list: `setpriv --landlock-access fs:<write rights> --landlock-rule path-beneath:<write rights>:<test-copy root>` plus `path-beneath:write-file:/dev/null`, with a private `TMPDIR` inside the root. Writes anywhere else fail in the kernel, whatever the code does. Metadata is not mediated: `chmod`, `chown`, utimes and extended attributes are guarded by the path checks below and the end-to-end test's mode and ctime snapshots, not by the kernel. A script refuses to run when `setpriv` or Landlock is not available, and checks after it starts that a write outside the root is denied. |
| Allow-list in the scripts | Every target must be under the canonical test-copy root: `realpath`, then a walk up the parent folders comparing (device, inode) with the root's. |
| Protected list | A second check: `RBX_TESTCOPY_PROTECTED` names the folders never to write (the live library's folder, its share folder, the music folders). Each entry must be absolute and must exist; it is canonicalised. An unset or empty list, or an entry that fails, stops the script. |
| Clean environment | Scripts re-run themselves with `env -i`, an empty `XDG_CONFIG_HOME` and only the values they need, and pass every path as a flag (`--db` everywhere). No `RB_*` or `RBX_*` variable reaches the tool. |
| SDK | One write entry point, `add_track`. It refuses the installed library, a `master.db` with any `-wal`, `-shm` or `-journal` beside it, a `master.db` with more than one hard link, and a folder that holds rekordbox's other library files (a library in use, not a copy). Nothing renames over a `master.db` in this round. |
| Tests | Fixture libraries in temp folders only. The end-to-end test treats a fixture library as the live stand-in and the golden copy's stand-in as protected, and proves that no step writes either: stat snapshots of every entry (size, mtimes, `ctime_ns`, inode, link count) and checksums before and after, and an inotify watch. |

## Non-goals

- A stage, a manifest or a queue; rb-cli commands; installing into a live
  library (all later, *After the rekordbox machine says yes*).
- Reading the live library, or a share-folder subset in the test library
  (an add needs none).
- Playlist membership, cues (no first-beat memory cue), My Tags, colour,
  rating.
- Libraries whose drive substitution is in use (`BaseDBDrive` and
  `CurrentDBDrive` both set and different): refused.
- Libraries that use rekordbox's cloud library sync: not tested.
- Creating a `djmdKey` row for an analysed key in a library that has any (a
  key tag's row is created, *Decisions recorded*).
- Checking that the stored path is reachable on the rekordbox machine: the
  file is assumed to exist there; mapping is the caller's job.
- Re-analysing or relocating a track already in the library.
- A release, alpha tags, any upstream change, any new package.

## Feasibility

### What upstream gives at `v1.11.0`

Read from the upstream checkout at the pinned tag.

| Need | Upstream | Use |
|---|---|---|
| The row | `rbl_db::write::Writer::import_file(path)`: the `djmdContent` row rekordbox 7 writes on its own imports (column shapes read off 645 rows rekordbox imported, `[OBS]`), with artist, album, genre, label and credit rows interned, the USN counter moved, and embedded artwork imported into the share folder | Used as is. |
| Where the analysis files go | `Writer::analysis_data_path_for(id)`: `/PIONEER/USBANLZ/<first 3 of UUID>/<rest>/ANLZ0000.DAT`, share-relative (38,674 of 38,681 reference rows, `[OBS]`) | Used as is. |
| The analysis columns | `Writer::set_analysis(id, AnalysisWrite { bpm_x100, key, analysis_path, length_sec })`: `BPM`, `KeyID` (looked up by name, never created), `AnalysisDataPath`, `Length`, `Analysed = 105`, `ContentLink`, `AnalysisUpdated`; the files are the caller's to write first | Used as is, after the files are written. |
| The analysis files | `rbl_anlz::author_with_rekordbox_waves(ppth, beats, waves, Existing)` returns the bytes of `.DAT`, `.EXT`, `.2EX` in rekordbox 7.2.19's share-tree layout and writes nothing; `rbl_anlz::share_tree_ppth` gives `PPTH` as `?/<file name>`; `rbl_anlz::Anlz::read` parses them back | Used as is; the SDK writes the bytes itself. |
| The waveform payloads | `rbl_analysis::wave_creator::WaveCreator::finish()` gives every payload (`PWAV`, `PWV2` to `PWV7`, `PWVC`). The SDK's `WaveformSink` already feeds it every frame of the file but keeps only `PWV6`, `PWV7`, `PWVC` | An internal change keeps them all for the writer. |
| Writes to a copy | `Library::open(ReadWrite)` refuses the installed library while rekordbox runs and under `RBXPORT_TEST`; a copy (`is_real_install: false`) opens read-write | The working copy is such a copy. |
| The sequence | Upstream's desktop app analyses and saves a track in this order (`src-tauri/src/analysis.rs`, `analyse_and_save_notated` and `save_analysis_files`): analyse, `analysis_data_path_for`, author, write the three files, the key, `set_analysis` | The SDK follows it. |

Upstream recorded what rekordbox does with a row and files written this way
(`crates/rbl-analysis/docs/validation/multitempo.md`, *What rekordbox does
with a registered copy*; the module docs of `rbl-db/src/write.rs`):
rekordbox 7.2.11, loading such a track on a deck for the first time, kept the
`.DAT` (the authored grid), `BPM`, `KeyID` and `Analysed`; rewrote the
`.EXT`'s waveform bytes in place; added a `.2EX` and a `.3EX`; set
`AnalysisUpdated` and `TrackInfoUpdated`. It also accepted `Analysed = 105`
without a phrase section (`PSSI`). A row without the import columns shows the
missing-file mark and does not load. All of that was on the machine that
wrote the library, with the file at the stored path.

### What a real library's files show

Analysis folders sampled read-only (copies read, nothing opened in place)
have the layout upstream authors:

| File | Sections, in order |
|---|---|
| `.DAT` | `PPTH` (`?/<file name>`), `PVBR`, `PQTZ`, `PWAV`, `PWV2`, `PCOB`, `PCOB` |
| `.EXT` | `PPTH`, `PWV3`, `PCOB` x2, `PCO2` x2, sometimes `PQT2`, `PWV5`, `PWV4` |
| `.2EX` | `PPTH`, `PWV7`, `PWV6`, `PWVC` |
| `.3EX` | another format, not a `PMAI` file |

Upstream writes no `PQT2` and no `.3EX`; rekordbox makes both itself (above).
The library stores analysis and artwork locations share-relative
(`/PIONEER/...`) and `PPTH` names only the file, so the share folder needs no
map pair: its location is `<library folder>/share`, rekordbox's layout and
upstream's default.

### What must be built

1. **The stored path from the optional map** (`PathMap::library_path_for`).
2. **The stored path in the row.** `import_file` reads the file at the path
   it is given and stores that path in `FolderPath` (and the file's id in
   `rb_file_id`). Upstream has no import that reads one path and stores
   another, and `relocate` needs the new path to be a file on this machine.
   So when the map changes the path, right after the import the SDK sets
   `FolderPath` to the mapped path with one reviewed statement (*The stored
   path*). If a later upstream release adds an import that takes the stored
   path, it replaces that statement.
3. **Key names and duplicates** in the library's own notation and spelling
   (*Adding a track*, steps 4 to 6, and *Keys from tags*).
4. **All waveform payloads** from the SDK's decode pass (internal).
5. **Read-back** and a **whole-library diff**, read-only.
6. **The dev tool, the scripts and the sandbox.**

### What only the rekordbox machine can tell

Whether rekordbox, on the operator's version, opens a library whose new row
was written elsewhere with a rewritten `FolderPath`, finds the file at the
library path, and uses the authored files: no repair prompt, no missing-file
mark, no duplicate, no re-analysis, the grid kept. The row-only control track
separates a problem with the row and path from a problem with the analysis
files.

**Verdict: feasible.** Upstream already writes the row, the analysis columns
and the analysis bytes, its own app runs this sequence, and rekordbox was
observed accepting the result. The cross-machine part (the mapped, stored
path) is new, and only the operator's check can confirm it.

## Design

### The stored path from the map

`PathMap::library_path_for(&self, local_path: &str) -> LibraryPathFor { path, pair_index }`,
in `path_map.rs` (no feature). The map is optional, and the caller is
responsible for it: the SDK assumes the file exists at the path it stores.

- The local path is taken in normal form (`normalize`).
- No map: the local path itself (`pair_index: None`), the same-machine case.
- With a map, the same rule as lookups: of `reverse(local)`'s candidates that
  came from a pair, the one whose pair's normalised `to` is longest (the
  later pair on a tie). No pair yields one: the local path itself.
- Pairs map prefixes on folder boundaries, so the file name is never changed
  by a pair.

Properties, over the enumerated maps and paths `reverse` is tested with: the
result is always in `reverse(local)`, so `apply(result) == normalize(local)`;
with no map it is `normalize(local)`.

### Adding a track

`add_track(master_db: &Path, local_path: &Path, options: &AddTrackOptions) -> AddOutcome`
(feature `write`), with
`AddTrackOptions { access, path_map: Option<PathMap>, passphrase, analyze, analysis_files }`.
`analyze` is the usual `AnalyzeOptions` (preset, tempo range) with every step
and `include_beats` forced on. `analysis_files: false` adds the row alone (the
control track). The library's share folder is `<folder of master_db>/share`;
the caller creates it.

The target is a copy the caller owns. In this round the only caller is the
dev tool, on a working copy. The library does not change before step 8, and
every refusal is made before that.

1. `access` is `ReadOnly`: refused `read_only_mode`. First statement; nothing
   is looked at.
2. **The target.** `master_db` is a regular file with one hard link, not the
   installed library. A listing of its folder (taken before any stat: a
   network file system can answer `stat` from a stale cache) holds no
   `-wal`, `-shm` or `-journal` of any size, and none of rekordbox's other
   library files (a library in use, not a copy): `target_unsafe`,
   `not_at_rest`. `share` exists as a folder: `share_missing`.
3. **The stored path.** The local path must be absolute (`not_absolute`; a
   head joins its working directory first). `library_path_for` with the
   optional map gives the path to store.
4. **The local file.** A regular file with an extension upstream imports
   (`rbl_db::import::is_audio`), tags readable (`read_tags`):
   `unsupported_format`, `unreadable`. A key tag that does not parse as a key
   (*Keys from tags*): `unreadable_tag_key`.
5. **The library**, through `LibraryCopy::open` (a private temp copy):
   - drive substitution as stored (`BaseDBDrive`, `CurrentDBDrive` both set
     and different): `drive_substitution`;
   - **duplicates**: a live row whose `FolderPath`, compared in normal form,
     NFC and case-folded, equals the stored path's: `already_in_library`,
     with the ids. macOS and Windows file systems usually treat such
     spellings as one file;
   - **spelling**: when live rows spell a folder of the stored path
     differently (letter case, Unicode form), the outcome reports it
     (`spelling_note`). The path is stored as it comes from the map: the file
     is assumed to exist there.
6. **Analyse** (unless row only): the BPM grid with every beat (extended to
   the file's end), the key, every waveform payload. The key is written in
   the library's own notation: the `djmdKey` row with the same tonic and mode,
   whichever notation its name uses (the one most tracks use when there are
   several). No such row: no key is written, and the outcome says why
   (`key_note`). A library with an empty `djmdKey` table gets the analysed
   name, and `ensure_detected_key` makes the row. A decode failure is
   `failed`, nothing written.
7. Open upstream's `Writer` on `master_db`, with `share` as its share folder
   and automatic backups off (the working copy is the backup). **Assert
   `writer.library().drive_mapping()` is `None`** (upstream computes it from
   where the copy sits on this machine): otherwise `drive_substitution`,
   nothing written. `Writer::track_id_at(stored path)` must be `None`.
   Snapshot the `djmdKey` ids.
8. `import_file(local_path)`: the new content id. **From here on, a failure
   is `failed` with `library_changed: true`.**
9. In one transaction: the stored path (*The stored path*) and the tag
   key's row (*Keys from tags*).
10. With analysis files: `analysis_data_path_for(id)`; its folder must not
    exist. Author the three files with `share_tree_ppth(stored path)`;
    parse each back with `Anlz::read`; write `.DAT`, `.EXT`, `.2EX` with
    `create_new` (never over a file), mode 0600, synced, through the SDK's
    own allowlisted write sites (not upstream's `durable` helpers, which the
    write-surface guard would not see). Then `set_analysis(id, ...)`.
11. Drop the writer. No `-wal`, `-shm` or `-journal` may remain. Read back
    through a fresh `LibraryCopy` (*Read-back*) and `quick_check`.
12. `added`: the local path, the stored path and the pair that mapped it (if
    any), the id, UUID, analysis path, every file written (share-relative
    path, size, SHA-256), BPM, key, `key_note` and `spelling_note`, length,
    beat count, artwork path.

`AddOutcome`: `added`, `refused` (`reason`, `message`, and the `ids` behind
it), `failed` (`error`, `library_changed`). Refusal reasons:
`read_only_mode`, `target_unsafe`, `not_at_rest`, `share_missing`,
`not_absolute`, `unsupported_format`, `unreadable`, `unreadable_tag_key`,
`drive_substitution`, `already_in_library`.

### The stored path

After the import (step 9), the imported `FolderPath` is **read back by id**
(`Library::stored_path`), never recomputed. When the stored path from the map
differs from it, one statement runs:

```sql
UPDATE djmdContent SET FolderPath = ?stored_path
 WHERE ID = ?id AND FolderPath = ?read_back AND rb_local_deleted = 0
```

It must change exactly one row; anything else is `failed`. With no map, or
when the map leaves the path as it is, nothing runs.

- `FolderPath`: the stored path. No drive substitution applies (steps 5
  and 7).
- `rb_file_id` stays as `import_file` computed it from the file it read. The
  file is assumed to exist at the stored path; mapping correctly is the
  caller's job (*Decisions recorded*).
- Nothing else depends on the path: `FileNameL` is the same name (asserted),
  `FileType` comes from the extension, `OrgFolderPath` is empty, and the
  artwork was imported from the local file.
- `rb_local_usn` and `updated_at` stay as the import set them: the row is
  new, unsynced, and this is the same local change.

This statement and the key statements below are the SDK's only SQL writes,
each with its own allowlist entry. A test compares every other column with a
plain `import_file` of the same file (except what upstream makes fresh per
import: ids, UUID, times, USN, artwork path), and an upstream pin test holds
what this relies on.

### Keys from tags

A key tag whose key the library has in no notation gets a `djmdKey` row,
as rekordbox's own import does, written in the library's existing notation
(*Decisions recorded*). A key the library has, in any notation, gets no new
row (review of S1: create the row only when the key is missing).

- **The library's notation**: classic or Camelot, as its existing `djmdKey`
  names show (the notation of the names most tracks use); in classic, the
  library's own spelling of each pitch (`Bbm` or `A#m`) where it has one. An
  empty table: classic, the analysis's own form.
- **The tag**: parsed as classic (sharps or flats), Camelot or Open Key;
  `N` is that key in the library's notation. A tag that does not parse is
  refused before any write (step 4).
- **The rows.** Upstream's import uses the row named exactly as the tag
  writes it, or makes one. After the import, with `K` the track's `KeyID`
  read back by id, the snapshot of step 7, and `R` the live row that held
  the tag's key before the import, in any notation (the one named in the
  library's notation first, then the one most tracks use):
  - `R` is `K`: nothing to do;
  - `R` is another row: the track is pointed at it (`UPDATE djmdContent
    SET KeyID ... WHERE ID = ?id AND KeyID = ?K`), and `K`, if the import
    made it, is deleted (`DELETE FROM djmdKey WHERE ID = ?K`; nothing else
    refers to it);
  - there is no `R` (the library has the key in no notation): `K`, made by
    the import, is the new row; it is renamed when its name is not `N`
    (`UPDATE djmdKey SET ScaleName = ?N WHERE ID = ?K`). This is the only
    case in which a row is made.

  Each statement names rows by id and must change exactly one row. No other
  `djmdKey` row is touched.
- An analysed key follows step 6; `set_analysis` then points the track at
  the analysed key's row when it has one.

### Read-back and the whole-library diff

Read-only, always through private copies:

- `LibraryCopy::row_snapshot(id) -> RowSnapshot`: the raw columns the
  details do not show (`FolderPath`, `FileNameL`, `rb_file_id`, `Analysed`,
  `AnalysisDataPath`, `ContentLink`, `AnalysisUpdated`, `TrackInfoUpdated`,
  `KeyID` and its name).
- `summarize_analysis(share, analysis_data_path) -> AnalysisFilesSummary`:
  sections per file, `PPTH`, beat count, first beat, grid tempo, waveform
  lengths; notes a `.3EX`.
- With `track(id)` (the existing details), these are the read-back.
- `LibraryCopy::tables()` (doc-hidden, for the acceptance tooling): every
  table's name, columns and rows as text, in key order. The dev tool diffs
  two libraries with it: every table, `contentFile`, `djmdMixerParam`,
  `djmdKey`, `agentRegistry` and `djmdProperty` included.

## Access

Following `docs/access.md`:

- `add_track` exists only with `write`; its options carry `access`; its first
  statement refuses `ReadOnly`. Library code compares against `ReadOnly` and
  never names `ReadWrite`.
- `library_path_for`, `row_snapshot`, `summarize_analysis` and `tables` are
  read-only and need no `write`.
- `tools/write-api-probe` names `add_track`; `scripts/check-write-api.sh`
  expects its errors, and allows `write` in exactly one workspace tool,
  `rbx-addtrack` (still never in `rbx-golden` or `rbx-tagprobe`).
- The write-surface allowlist gains the **`[write]` marker** the read-only
  round left open: an entry whose reason starts with `[write]` is a site that
  may exist only behind the feature, and the guard checks that its file
  compiles only with `feature = "write"` (its `mod` line, or an ancestor's,
  carries `#[cfg(feature = "write")]`). New entries: upstream's `Writer`, the
  stored-path statement and the key statements (`add.rs`), the analysis
  folders and files
  (`anlz_write.rs`), both `[write]`; the dev tool's sites, if any.

The dev tool is the only thing that enables `write` in this round. rb-cli
keeps its guarantee that it links no SDK write function.

## JSON

`EDIT_SCHEMA_VERSION` 1, a surface of its own with
`tests/fixtures/schema-edit-v1.json` and `tests/schema_edit.rs`:
`AddOutcome` and its reasons, `LibraryPathFor`, `RowSnapshot`,
`AnalysisFilesSummary`. `docs/json-shape.md` gains *Edits*.

## The dev tool: `tools/rbx-addtrack`

`publish = false`; `rbx-sdk` with `rekordbox` and `write`. It reads no
environment variable: every input is a flag. JSON on stdout. Subcommands:

| Subcommand | Does | Writes |
|---|---|---|
| `source-check --db <file> --settle-secs N --partial-suffixes <list or none> --json` | the source rule for a base (*Taking the base*): sidecars by listing, partial files, ctime settle on the file and its folder, a stat snapshot, the SHA-256, the installed-library and in-use checks | nothing |
| `quick-check --db <file> --json` | `LibraryCopy::open` (private temp), `quick_check`, track count | its temp copy only |
| `add --db <file> [--path-map <pairs>] [--row-only] [--preset ...] --json <local path>...` | `add_track` per path, in order; stops at the first `failed` with `library_changed` | the target |
| `keys --db <file> --json` | the library's `djmdKey` names, the tracks on each, and its notation | its temp copy only |
| `readback --db <file> --json <id>...` | details, `row_snapshot`, `summarize_analysis` | its temp copy only |
| `diff --db <a> --against <b> --json` | every table, and the analysis files of the added tracks | its temp copies only |

## Scripts: `scripts/testcopy/`

All in bash, plus Python's standard library for the generated audio. Each
script starts outside the sandbox only to validate its inputs, then re-runs
itself inside it (`lib/sandbox.sh`).

### The sandbox (`lib/sandbox.sh`)

1. Fail closed (exit 30) when `setpriv` lacks `--landlock-access`, when the
   test-copy root does not exist (the operator makes it once), when the
   protected list is unset, empty, or has an entry that is not absolute or
   does not exist, or when the root is inside a protected folder.
2. Canonicalise the root and every protected entry (`realpath -e`).
3. Re-run under `env -i` with only `PATH`, `LANG`, `TMPDIR` (a new folder
   under `<root>/tmp/`), `XDG_CONFIG_HOME` (an empty folder there), the root,
   the protected list and a sandbox flag, through
   `setpriv --landlock-access fs:W --landlock-rule path-beneath:W:<root> --landlock-rule path-beneath:write-file:/dev/null`,
   where `W` is every write right: `write-file`, `remove-file`, `remove-dir`,
   `make-reg`, `make-dir`, `make-sym`, `make-char`, `make-block`,
   `make-sock`, `make-fifo`, `refer`, `truncate`.
4. Inside: try to create a file in the root's parent folder. It must be
   denied; if it is not, remove it and exit 30.
5. Every target path goes through `inside_root`: `realpath`, then a walk up
   the parents comparing (device, inode) with the root's. A symlink out of
   the root fails. Then `not_protected`.
6. A folder the script makes is made by the script (`mkdir` of a path that
   does not exist), and on failure the script removes only what it made,
   newest first, with `rm` of files and `rmdir` of folders it listed. Never
   `rm -rf` of a path it did not create, except `discard-work.sh` (below).

### Layout and variables

```
<root>/                          RBX_TESTCOPY_DIR
  bases/<name>/                  read-only (chmod a-w), never written after it is taken
    master.db                    no -wal, -shm or -journal, ever
    base.json                    the source as given, its stat snapshot and SHA-256, time (UTC), commit, track count
    SHA256SUMS
  work/<base>-<UTC stamp>[-<label>]/
    .rbx-work                    the marker: base, base digest, state (ready | adding), master.db SHA-256, adds
    library/master.db            a copy of the base
    library/share/               new analysis and artwork files only
    audio/  outbox/  returned/  reports
  tmp/<run>/                     each run's private TMPDIR and empty config folder
```

| Variable | Meaning |
|---|---|
| `RBX_TESTCOPY_DIR` | the root; default `$RBX_STATE_DIR/testcopy`, with `RBX_STATE_DIR`'s own default (`${XDG_STATE_HOME:-$HOME/.local/state}/rbx-sdk`) when unset. Everything outside it is refused. |
| `RBX_TESTCOPY_PROTECTED` | required: `:`-separated folders never to write (the live library's folder, its share folder, the music folders) |
| `RBX_TESTCOPY_PARTIAL_SUFFIXES` | required for `take-base.sh`: `:`-separated suffixes of a sync tool's partial files, or `none`; empty fails closed |

The tool's path, the source library, the library prefix and the audio are
flags. Names and labels must match `[A-Za-z0-9._-]+` and not be `.` or `..`.
README *Environment* and `deploy/rbx-sdk.env.example` list the variables.

### Taking the base: `take-base.sh --db <copy> --name <name> --tool <path> [--settle-secs N]`

Run by the operator, on purpose, from the golden tests' frozen library copy
(the file `RBX_GOLDEN_MASTER_DB` names). The live library is never a source.

1. The source must look like a copy: not the installed library; not inside
   a protected folder; no rekordbox library files beside it other than its
   own `master.db` leftovers (no `share/`, no other rekordbox databases or
   playlist XML); no partial file of a listed suffix beside it.
2. The SQLite companions: a `-journal` or a non-empty `-wal` refuses (the file
   alone is not the whole database). An empty `-wal` and a `-shm` beside a
   frozen copy are leftovers of how the copy was taken; they are reported and
   **never copied** (*Decisions recorded*).
3. At rest: the file's and the folder's ctime (not the mtime, which a sync
   tool carries over from the other machine) older than `--settle-secs`
   (default 60).
4. `source-check` before; `cp --reflink=auto` of `master.db` alone (plain
   `cp` where GNU cp lacks it) into the new base folder; `source-check` after.
   The stat snapshots (size, mtime, ctime, inode, device, link count) and the
   SHA-256 must be equal, and the copy's SHA-256 must equal the source's.
5. `quick-check` of the copy, alone, in a private temp folder.
6. Every file in the base has one hard link (checked before `chmod`, so a
   link could never carry the mode change to another file); then `base.json`,
   `SHA256SUMS`, `chmod -R a-w`. Prints the base's path.

### `new-work.sh --base <name> [--label <label>]`

Verifies the base (`sha256sum -c`, read-only, one link per file), makes the
working-copy folder, copies `master.db` (`cp --reflink=auto`, else `cp`),
makes `library/share/PIONEER/USBANLZ`, writes `.rbx-work` (state `ready`, the
copy's SHA-256), and prints only the working copy's path.

### `add.sh --work <dir> --tool <path> --library-prefix <prefix> [--audio <file>]...`

1. `.rbx-work` must say `ready`, and `master.db`'s SHA-256 must equal the
   recorded one (no step outside these scripts changed it).
2. Generate the audio into `audio/`: click tracks at known tempos (for
   example 120 and 128.5 BPM, 90 s, 44.1 kHz WAV); an accented folder in both
   Unicode forms; a folder in two letter cases; a file name that differs only
   in case from one already added; a row-only control track; and a click
   track whose ID3 key tag (`TKEY`, written with the standard library) names
   a key the base library has no row for, picked with the tool's `keys`. When
   the library already has a row for every key (a large library usually
   does), the tag spells one in the other notation or the other enharmonic
   spelling instead, and the expected result is that existing row. Copy any
   `--audio` file in (read only), to see real tags and artwork.
3. Map: `<library prefix>=<work>/audio`, so each stored path is under a test
   folder on the rekordbox machine, not the music folders.
4. Set `.rbx-work` to `adding` before the first add; run the tool's `add` for
   each file (the control with `--row-only`). The expected refusals, each
   checked: the case-only duplicate and a second add of the same file
   (`already_in_library`). The expected `spelling_note`s (accent form, letter
   case) and the key track's row (new in the library's notation, or the
   existing one) are checked in the outcome.
5. After the tool: on success, record the new SHA-256 and `ready`; after a
   refusal with the SHA-256 unchanged, `ready`; anything else leaves
   `adding`, and the next run refuses: discard and make a new working copy.
6. `readback` of every added id; write `accept-report.json` and a text
   summary; exit non-zero on any mismatch.

### `pack.sh --work <dir>`

Builds `outbox/` from the working copy: `library/master.db`,
`library/share/` (the new analysis and artwork files), `audio/` laid out by
each added track's stored path (the path the map produces, or the local path
when there is no map; refused files left out), `CHECKLIST.txt` (the
operator's steps below, where each audio file goes, the base's track count,
and for each added track: title, stored path, BPM, key, beat count, first
beat, or "row only"), and `SHA256SUMS`. Never from a base. Nothing
renames over a `master.db`.

### `compare-returned.sh --work <dir> --tool <path>`

Reads `returned/` (the library folder the operator copies back): the tool's
`diff` against the working copy's library, every table, and the added
tracks' analysis files. Reports what rekordbox kept (the grid `PQTZ`, `BPM`,
`KeyID`, `Analysed`), what it changed or added (expected: `.EXT` rewritten,
`.2EX` and `.3EX`, `AnalysisUpdated`, `TrackInfoUpdated`; to learn: the
control track), the `djmdKey` diff (the key row the add made, and no row
rekordbox added), and everything else, table by table.

### `discard-work.sh --work <dir> | --older-than <days>`

Removes working copies: only folders under `<root>/work/` that hold
`.rbx-work`. To start again from the base: discard, then `new-work.sh`.

## The operator's check on the rekordbox machine (mandatory)

On the writing machine: `new-work.sh`, `add.sh`, `pack.sh`; copy `outbox/`
to the rekordbox machine. Then:

1. **Use a separate user account** on the rekordbox machine, never the
   everyday one.
2. **In that account, launch rekordbox once online with an empty library**;
   confirm that cloud library sync is off and that the account is not set up
   to sync a library. Quit rekordbox and its agent.
3. **Go offline, and unmount the music volume** (the drive the library's
   paths point at), so nothing in the test can reach the real music files.
4. **Copy the outbox in**: `library/master.db` and `library/share/` into that
   account's rekordbox library folder, each `audio/` file at its stored path
   as the checklist names it. Launch rekordbox and check: it opens without a
   repair or restore prompt; the collection has the base's count plus the
   added tracks; each added track is there with the listed title. Note the
   rekordbox version.
5. **Relaunch rekordbox twice**: nothing changes, and no duplicate track
   appears.
6. **Before loading any added track, note its analysis state** in the
   browser (BPM, key, waveform preview; the control track is expected
   unanalysed).
7. **Open the missing-files list**: the base's tracks are expected there (the
   music volume is unmounted); the new tracks must not be.
8. Load each added track on a deck: its waveform and beat grid show without
   analysing, and on the click tracks the grid lines fall on the clicks. Note
   what happens with the control track.
9. **The key track**: rekordbox shows the key the checklist lists for it, and
   its key list shows no duplicate of that key (`compare-returned.sh` also
   checks that rekordbox added no `djmdKey` row).
10. Quit rekordbox and its agent; copy that account's rekordbox library
    folder (`master.db` and `share/`) back to `<work>/returned/`.
11. **Clean up**: delete the test library, the test audio and the outbox
    from the rekordbox machine (the test library is personal data), and,
    once compared, the working copy (`discard-work.sh`).

Back on the writing machine: `compare-returned.sh`. Steps 4 to 9 and the
report together are the answer. No later round starts without it.

## Tests

| What | How |
|---|---|
| Fixtures | `testing::fixture_library` (on `rbl_db::fixture::build`, real schema, encrypted), with `share/PIONEER/USBANLZ` made by the test; generated audio (`testing::click_track`, `write_wav_16`) at known tempos; the committed audio fixtures for each importable format; a tagged fixture with artwork and a key tag |
| The map | the enumerated maps and paths; the property; no map (stored as it is), a covering pair, two pairs (the longest `to` wins, the later on a tie), a path no pair covers (stored as it is), a relative local path (`not_absolute`) |
| The row | `FolderPath` is the stored path; the statement runs only when the map changes the path (none without a map); `rb_file_id` as `import_file` computed it; every other column equal to a plain `import_file` of the same file into a second fixture; `Analysed` 105 (NULL for the control), `ContentLink`, `BPM`, `KeyID`, `Length` |
| The files | sections in rekordbox's order, `PPTH` `?/<name>`, beat count and first beat against the click track's tempo; none for the control |
| Keys | analysed keys: names in another notation (sharps, flats, Camelot) map to the existing row; a key with no row: none written, `key_note`; an empty `djmdKey` table: one row made. Key tags, against fixtures in classic and in Camelot: a tag naming an existing row; a key new to the library (one row made, named in the library's notation); the same key in the other notation or enharmonic spelling when the library has it (no new row, the track on the existing row); a tag that does not parse (`unreadable_tag_key`); every case leaves no extra `djmdKey` row |
| Spelling and duplicates | an accented folder in NFC and NFD, a folder in two cases, a case-only duplicate name: the `spelling_note`s, the path stored as mapped, and the refusal |
| Drive substitution | stored values set: refused before the import; the step-7 assertion as a unit test of its guard, and on a copy that sits on a separate mount when the test machine has one (upstream then computes a mapping): refused at the write step, library unchanged |
| Guards | every refusal of step 2 (a sidecar of each kind, two hard links, the installed library, rekordbox's other files beside it, no share folder) |
| Failure | an injected failure after the import: `failed`, `library_changed: true` |
| Read-back | through `track`, `row_snapshot` and `summarize_analysis`, never a raw read of the target |
| No writes outside | inotify: `add_track` read-only raises no event anywhere; with write access, no write event on the local audio file or anywhere outside the target's folder |
| Upstream pins | fails loudly when upstream changes `import_file`'s columns, `analysis_data_path_for`'s shape, `set_analysis`'s columns, `author_with_rekordbox_waves`'s layout or `share_tree_ppth`; the nightly canary runs it with `write` |
| JSON | `tests/schema_edit.rs` |
| Script guards | `scripts/tests/` cases with a stub tool: no `setpriv` or no Landlock (exit 30), the self-test, protected-list errors (unset, empty, relative, missing), a target outside the root and a symlink out of it, bad names, a hard-linked base file before `chmod`, removing only what was made, the marker's states |
| End to end | `tools/rbx-addtrack/tests/acceptance.rs`: a fixture library as the live stand-in (with rekordbox-like files and a share folder) and a frozen-copy stand-in (with an empty `-wal` and a `-shm`), both protected; `RB_MASTER_DB`, `RB_CONFIG`, `RB_PATH_MAP` and `RB_SHARE` set to the live stand-in in the test's environment; take-base (`--settle-secs 0`), new-work, add, pack, a simulated return (the outbox library copied to `returned/`), compare-returned (no difference), discard-work. Before and after: a stat snapshot of every entry of both stand-ins (size, mtime, `ctime_ns`, inode, link count) and checksums, all equal; an inotify watch with no write event; the outputs name only the explicit paths, so the `RB_*` values were ignored |

Every test runs under `RBXPORT_TEST=1` and reaches nothing outside its temp
folders. The script and end-to-end tests need Landlock and fail (they do not
skip) without it.

## Layout after this round

```
crates/rbx-sdk/src/
  path_map.rs                    + library_path_for, LibraryPathFor
  version.rs, error.rs, lib.rs   + EDIT_SCHEMA_VERSION, edit errors, re-exports
  library/mod.rs                 + mod edit; LibraryCopy::row_snapshot, tables
  library/edit/mod.rs, model.rs  module tree (add, anlz_write behind write), types
  library/edit/add.rs            add_track [write]
  library/edit/anlz_write.rs     authoring and writing the files [write]
  library/edit/names.rs          key notation, spelling, duplicate keys
  library/edit/summary.rs        summarize_analysis
  run/waveform.rs, analyze.rs    every waveform payload, internally
tools/rbx-addtrack/              the dev tool and its end-to-end test
tools/write-api-probe/           + add_track
scripts/check-write-api.sh, scripts/check-write-surface.py, scripts/write-surface-allowlist.txt
scripts/testcopy/                take-base, new-work, add, pack, compare-returned, discard-work, lib/
docs/library-edits.md            the contract
```

## Dependencies

No new package. `rbl-anlz` (already in `Cargo.lock` through `rbl-db`) and
`unicode-normalization` (already there through `rbl-core`) become direct,
optional dependencies under `rekordbox`. Case folding uses `char::to_lowercase`
after NFC; the few characters whose full folding differs (`ß` and `ss`) are
not equated, which the doc says. The scripts need bash, GNU coreutils,
`setpriv` with Landlock (util-linux 2.41) and Python's standard library.

## The merge gate

`make check`, plus: the new test files in the `write` test line; clippy and
tests for `tools/rbx-addtrack`; the `[write]` marker inside
`check-write-surface.py`; the probe's new expected errors; the testcopy
script cases in `scripts/tests/run.sh`.

---

## S1: the stored path and add (the SDK slice)

Branch `feat/add-track`. The hard slice: byte-level files, the order of
writes, the SQL statements, names and keys.

**Goal**: everything under *Design*, *Access* and *JSON*:
`library_path_for`, `add_track` (with the row-only option), the key and
spelling rules, every
waveform payload internally, `row_snapshot`, `tables`,
`summarize_analysis`, the guards, the `[write]` marker, the probe.

**Files**: `crates/rbx-sdk/Cargo.toml`, `Cargo.lock`; `src/path_map.rs`,
`src/version.rs`, `src/error.rs`, `src/lib.rs`, `src/library/mod.rs`,
`src/library/copy.rs`, `src/library/edit/*`, `src/run/waveform.rs`,
`src/analyze.rs`; tests `edit_add.rs`, `edit_add_no_events.rs`,
`edit_names.rs`, `edit_upstream_pins.rs`, `schema_edit.rs` and its fixture,
`write_access.rs`, `write_access_no_events.rs`; `tools/write-api-probe`,
`scripts/check-write-api.sh`, `scripts/check-write-surface.py` and its
cases, `scripts/write-surface-allowlist.txt`; `Makefile`;
`docs/library-edits.md`, `docs/access.md`, `docs/json-shape.md`,
`docs/library.md` (a pointer), `README.md` (scope item 4, docs list).

**Checks**: `make check`; `PROBE_FEATURES=probe,write
scripts/check-write-api.sh` fails as designed; a marked site in an ungated
file fails the guard; `make golden-compare` shows no change in analysis
output (the waveform change is internal).

**Done when**: every SDK row of *Tests* passes on fixtures.

## S2: the dev tool and the scripts

Branch `feat/add-track-tooling`. Its scripts and their stub-tool cases can be
written while S1 is in review; it merges after S1.

**Goal**: `tools/rbx-addtrack`, `scripts/testcopy/` with the sandbox, the
end-to-end test, and the nightly canary running the edit tests with `write`.

**Files**: `tools/rbx-addtrack/**` (`publish = false`), the workspace
`Cargo.toml`; `scripts/testcopy/**`; `scripts/tests/cases-testcopy.sh` and
its hook in `scripts/tests/run.sh`; `scripts/canary.sh` and its cases;
`Makefile`; README *Environment*, `deploy/rbx-sdk.env.example`;
`docs/library-edits.md` (*Test copies*, *The operator's check*).

**Checks**: `make check` (it runs the script cases and the end-to-end test).

**Done when**: the end-to-end test passes, every script guard has a case,
and the canary's candidate run includes the edit tests.

## Order

```
S1 stored path + add ──> S2 tool + scripts (merges after S1)
                              │
operator: take-base from the frozen copy ──> new-work ──> add ──> pack
          ──> the check on the rekordbox machine ──> compare-returned ──> discard-work
                              │
             yes: plan the later round (below)   no: the report says where it failed
```

No alpha tags and no release. Nothing outside this repository uses this
round's API; the acceptance report records the commit it ran from, and a
consumer that needs it before a release pins a commit.

## After the rekordbox machine says yes (a later round)

Not designed here; these are the constraints that round starts from.

- **The live write happens only in the consumer that writes the live
  library**, inside its existing lock: it takes a fresh copy of the library,
  runs the add on that copy, verifies it (read-back, and a whole-library diff
  against the fresh copy: only the expected rows and tables changed), copies
  the new analysis and artwork files into the live share folder (new files
  only, with the share's group and mode), and replaces `master.db` through its
  existing at-rest checks and backup. No long-lived stage; a queue, if
  wanted, is that consumer's.
- **The SDK never installs.** `add_track` keeps its contract: a copy in a
  folder of its own, with `share/` beside it.
- **rb-cli** gets the commands that consumer calls: a read-only
  `plan-add` (the library path, or why not) and `add` (`--write`,
  `WriteGrant`, the read-only locks), behind an rb-cli `write` cargo feature
  that is off by default, `--yes` until the interactive round's confirm, JSON
  output.
- The at-rest rule for the live library is that consumer's existing one,
  plus ctime rather than mtime and a hash before and after the copy.
- The operator confirms every live round, with rekordbox and its agent
  closed on the rekordbox machine.

## Risks

1. **The SQL statements** change `FolderPath` of a row upstream just made,
   and fix the key row its import made. The column comparison, the key tests
   and the pin test hold them; the rekordbox machine decides.
2. **The caller's map**: the SDK stores what the map gives and assumes the
   file is there. A wrong map gives a track rekordbox shows as missing;
   `rb_file_id` is the id of the file read on the writing machine, which
   rekordbox's auto relocate on another machine cannot use.
3. **Drive substitution**: refused as stored and as upstream computes it at
   the write, so the stored path never goes through it.
4. **Spelling**: a folder spelled differently from the library's existing
   rows is reported, not changed; the files must be at the stored path as
   spelled, which `pack.sh` lays out.
5. **Keys**: a key tag new to the library adds a row in the library's
   notation; a detected key with no matching row is left out and reported.
6. **rekordbox versions**: upstream's observations span 7.2.11 to 7.2.19; the
   check records the version.
7. **The analysis**: rekordbox keeps the authored grid. The click tracks make
   a wrong grid visible; a real `--audio` file shows real music.
8. **Landlock availability**: without it nothing in the round runs; that is
   the intent.
9. **Personal data**: bases and working copies hold the whole library;
   folders 0700, files 0600 (bases read-only), under the state folder,
   discarded when done; the test library on the rekordbox machine is deleted
   in step 11.

## Decisions recorded

### Operator (2026-12-04)

| Question | Decision |
|---|---|
| The critic's fixes | All applied: the Landlock allow-list, nothing renamed over a `master.db`, a clean environment, the mandatory check as numbered steps, drive substitution asserted at the write, key notation from the library, NFC and case folding, the `adding` mark, any sidecar means not at rest, ctime and hashes, the minor fixes, stat snapshots and the whole-library diff, no consumer named. |
| Scope | Prove first: one SDK slice and the tooling; the rest after the rekordbox machine says yes. |
| The base | From the golden tests' frozen copy; the live library is not read; no share subset. |
| Pins | By commit, no alpha tags. |
| Confirm in rb-cli | `--yes` only until the interactive round (later round). |
| Default root | Under the state folder; anything outside it refused. |
| Drive substitution, playlists, a first-beat cue | Refused, not this round, no. |
| Where the check runs | A separate user account on the rekordbox machine. |
| The frozen copy's leftovers | The golden tests' frozen copy has an empty `-wal` and a `-shm` beside it, and must not be changed. `take-base.sh` accepts exactly these two, only for a source that is a copy, only when the `-wal` is empty, the stat snapshots and hashes match before and after, and the copied `master.db` passes `quick_check` alone. It never copies them; the rule stays strict everywhere else (working copies, `add_track`). |
| A key tag that names no `djmdKey` row | The row is created, as rekordbox's own import does (this overrides "never create a `djmdKey` row in a non-empty library" for key tags), named in the library's existing notation, classic or Camelot, as its names show. The acceptance adds a track with such a key, the check on the rekordbox machine confirms the key shows with no duplicate row, and `compare-returned.sh` diffs `djmdKey` (*Keys from tags*). |
| The path map | Optional, and the caller's responsibility: "We should assume the file exists, and it is up to the user of the SDK or CLI to properly map the paths, if needed at all." No map: the local path is stored. A map: the lookup rule, longest prefix wins; a path no pair covers is stored as it is. This relaxes the TODO's "strict reverse for writes" (no unmapped or ambiguous refusal, no reachability check). |
| `rb_file_id` | As `import_file` computes it from the file it reads; the stored-path statement sets only `FolderPath`, and only when the map changes the path. |

## Open questions

None outstanding.

## Follow-ups

- The later round, if the rekordbox machine says yes.
- Libraries with drive substitution; playlists, cues and My Tags for an
  added track.
- Queuing an add when the consumer that writes the live library promotes a
  file into the music folders.
