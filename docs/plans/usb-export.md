# USB export: a survey, and cycle 4

Status: **cycle 4 planned 2026-12-09 (*Cycle 4: export to a folder (E1)*);
decisions 1 to 10 taken** (*Decisions recorded*): 1 on 2026-12-09, 2 to
10 on 2026-12-09 and 2026-12-10, each as the plan recommended. Sections 1
to 5 are the survey, written 2026-12-09 to weigh USB export against the
cues cycle, and kept as its reference; where the deeper reading for cycle
4 found them short or wrong, *Cycle 4*, *What the deeper reading changed*,
says so. Cycle 4 is export to a folder (E1), for SDK `0.14.0` and rb-cli
`0.16.0`. Base branch: `main`. Slug: `usb-export`. The plan is written as
decided; each place a decision settles is marked with its number.
Decision 6 was corrected on 2026-12-12 (*Decisions recorded*): missing
audio is skipped and reported, as the app's Export Playlist and Track do,
with no refusal and no `skip_missing` option. Decisions 11 to 13 of
cycle 4 were taken on 2026-12-13, each a marked departure: `/`, the
folders directly under it and the home folder and those above it refused
(11, stricter); a folder holding a symlink refused (12, stricter); a
failure after publication starts never reported as a cancel (13, more
honest than the app).

Upstream is read at the pinned tag, `v1.11.0`; every upstream `file:line`
below is there. `lib.rs` alone means `crates/rbl-export/src/lib.rs`, and
`commands.rs` means `src-tauri/src/commands.rs`. SDK `file:line`s are `main`
at `18f1d15` (`0.12.0`) in sections 1 to 6, and `main` at `56571a7`
(`0.13.0`) in *Cycle 4*; rb-cli's are `main` at `274c185` (`0.15.0`).

## The short answer

USB export in rbxport writes a player library to a folder: the audio under
`Contents/`, analysis files, artwork, and three databases under
`PIONEER/rekordbox/` (`export.pdb`, `exportExt.pdb`, `exportLibrary.db`).
Every export after the first is a sync against a manifest the previous run
left on the stick, and every run stages its files on the stick, verifies
them, and publishes them through a journal that the next run completes or
rolls back. The whole pipeline is one crate call,
`rbl_export::export_cancellable` (`lib.rs:1209`), that takes a destination
folder, a list of tracks, a list of playlists and options. It never writes
the library and never writes a source audio file. What the crate does not
do is build that list: turning library playlists into `SourceTrack`s is
about 300 lines of app code (`ExportSelection`, `commands.rs:1816` to
`:2160`) over two crate reads (`rbl_index::Library::source_rows` and
`rbl_db::export_info`). So the SDK can wrap the write itself as it is, but
would have to mirror the app's selection building, and that mirror is the
part of export the SDK would own. Device detection, mounting, the space
bars, the progress UI, Import and eject are the app's.

## Why a survey

The edits so far all write one file the caller hands over: a copy of
`master.db` (and, for artwork and Reload Tag, its share folder). An export
writes a new kind of target, a folder that is, or becomes, a USB stick a
player reads, possibly holding another library's export. The operator's
rule, "Ensure that we don't break anything. This goes for our audio files
and Rekordbox DB file", has to cover that target too. This survey says
what upstream does, what the SDK could wrap, how the pattern of
`more-edits.md` (*The pattern every new write follows*) would map onto a
folder, how it could be tested without a device, and what it would cost
next to the cues cycle.

## Upstream sources read

At the tag: `docs/user/usb-export.md`; `docs/reference/usb-export-db.md`,
`usb-export-pipeline.md`, `missing-export-context.md`,
`device-grid-edits.md`, `xdj-r1.md`, `backups.md`, `library-undo.md` (its
*Devices, exports and other external effects*), `link-testing.md` (the USB
gate only); the crates `rbl-export`, `rbl-pdb`, `rbl-onelibrary`,
`rbl-anlz`, `rbl-devices`, `rbl-core` (`durable.rs`, `paths.rs`),
`rbl-db` (`export_info.rs`, the running checks), `rbl-fakecdj` and
`rbl-difftool`; the app's `commands.rs`, `usb_import.rs`,
`device_library.rs` and `device_settings.rs`.

---

## 1. What an export does

### Inputs

- **A selection** (`usb-export-pipeline.md`, *1. The mental model*):
  playlists, intelligent playlists and folders, plus loose tracks (Export
  Track). A folder brings every playlist under it at any depth, its empty
  subfolders, and the folders above it (`docs/user/usb-export.md`, *What a
  selection exports*). An intelligent playlist exports what its rule admits
  when the export starts.
- **Per track** (`SourceTrack`, `lib.rs:139`): the source audio path; the
  index's fields (title, artist, album, genre, label, key, comment, dates,
  BPM, length, rating, colour, year, bitrate, sample rate, file size); the
  analysis DAT's path in the library's share folder (read only when that
  track's analysis must be written); the artwork path; the My Tag ids; the
  library's cues from `djmdCue` (`rbl_db::export_info::track_extras`,
  `crates/rbl-db/src/export_info.rs:232`), which always replace the cue lists
  in the exported analysis files.
- **The library's identity**: `DBID` (`export_info.rs:64`), the cloud id,
  the whole playlist tree, and when each playlist's entries last changed
  (`:125`), in a `SyncSource` (`sync_record.rs`), and the My Tag catalog
  (`:38`).
- **Options** (`ExportOptions`, `lib.rs:1158`): stick defaults for a stick
  with no settings, the sync source, Maximum CDJ compatibility (convert to
  WAV, AIFF or MP3), the root spelling for a blank volume, extra settings
  files, a conversion cache, the expected volume, Verify all files,
  `keep_unlisted` (add rather than make exact), XDJ-R1 support.

### Outputs on the device

`usb-export-db.md`, *2. Directory tree*:

```text
<volume>/
├── Contents/<Artist>/<Album>/<file>.<ext>     audio, one tree for all playlists
└── PIONEER/                                   or .PIONEER/ (blank HFS+ volumes)
    ├── rekordbox/
    │   ├── export.pdb                         DeviceSQL library (players)
    │   ├── exportExt.pdb                      My Tags (players)
    │   ├── exportLibrary.db                   SQLCipher OneLibrary (rekordbox 7, newer players)
    │   └── playlists3.sync, playlists3Plus.sync   rekordbox's sync record
    ├── USBANLZ/P###/########/ANLZ0000.{DAT,EXT,2EX}   per-track analysis
    ├── Artwork/#####/…jpg                     four files per image
    ├── DEVSETTING.DAT                         player display settings (app only)
    ├── MYSETTING*.DAT, DJMMYSETTING.DAT, djprofile.nxs   the DJ's settings
    ├── rbxport/manifest.json                  rbxport's own record (not read by players)
    └── DBH/Cbm*.DBH                           XDJ-R1 library, only with that option
```

- **Audio** is copied byte for byte, or converted when Maximum CDJ
  compatibility is on and the file needs it (`docs/user/usb-export.md`,
  *Maximum CDJ compatibility*). A library file that already lives on the
  stick is pointed at, never copied, moved or deleted (*Music already on
  the device*). Names are made FAT-safe and cut (directories at 48
  characters, file names at 120 bytes; `fat_safe`, `lib.rs:345`; `layout`,
  `:516`).
- **Analysis**: each source DAT/EXT/2EX is read from the library's share
  folder and transformed for the stick: `PPTH` rewritten to the stick path,
  the cue lists replaced by the library's cues
  (`rbl_anlz::cues::sections`, `crates/rbl-anlz/src/cues.rs:69`), an empty
  `PVBR` for converted audio, a FLAC seek index added to the EXT where it
  has none (`usb-export-pipeline.md`, *Per track*, 8). The directory is the
  firmware's hash of the final audio path (`analysis_directory`,
  `lib.rs:508`).
- **Databases**: `export.pdb` through `rbl-pdb`'s builders
  (`crates/rbl-pdb/src/build.rs:358`), `exportExt.pdb` through
  `rbl_export::ext_pdb`, `exportLibrary.db` through `rbl-onelibrary`
  (`crates/rbl-onelibrary/src/build.rs:208`). Both libraries are always
  written; there is no option for one alone.
- **Private files on the stick**: `PIONEER/rbxport/manifest.json`, the lock
  `.rbxport-write.lock` at the volume root, and while a run is live
  `.rbxport-staging-*` or the journal `.rbxport-publication/`
  (`usb-export-db.md`, *Private on-disk artifacts*).

### Fresh write or sync

Both, and the same code (`usb-export-pipeline.md`, *1. The mental model*).
The first export to a folder writes everything. Every later export reads
the manifest and does only what changed: an identical request is a no-op
("Already up to date"); a playlist-only change rebuilds and republishes the
databases and touches no audio; a changed source is hashed and copied again
only if its bytes changed; files this app wrote that are no longer selected
are removed inside the same journaled publication. Export ids stay the same
between syncs, because a player caches against them.

Two modes sit on top (`usb-export-pipeline.md`, *Commands*):

- **SYNC** (Sync Manager): the stick holds exactly the ticked playlists;
  a playlist no longer ticked, or deleted from the library, is taken off,
  and the audio this app wrote only for it with it.
- **Export Playlist, Export Folder, Export Track** (`keep_unlisted`): add to
  what the stick holds; playlists an earlier export put there stay.

In both, what this app did not write stays: playlists made on a player or
by rekordbox, play history and the tracks it names, My Tags only on the
stick, settings (`usb-export-pipeline.md`, *Reconcile*). A stick another
writer exported (rekordbox) is reconciled on the first sync from here: a
track it already holds for this library, proven byte-equal, is adopted
rather than copied again.

### What it reads and changes in the source library

It reads the index and, once per selection, `master.db` through
`rbl_db::export_info` (`commands.rs:1972` to `:1981`), and the analysis and
artwork files in the share folder. **It writes nothing to the library**:
no export history, no device rows ("The export never writes to the
library", `usb-export-pipeline.md`, *Inputs*). It never writes a source
audio file; conversion writes into the stick's stage or a cache
(`lib.rs:1193`). `library-undo.md` lists Sync, Export to device and Export
Track as *External*: no Undo, nothing recorded in the library.

What does write the library is **Import** (`import_usb`,
`src-tauri/src/usb_import.rs:149`): cues, grids, play history and ratings
from a stick back into `master.db`. It is app code and a separate action;
rbxport's SYNC imports nothing (`usb-export-pipeline.md`, *What the Sync
Manager does on SYNC*, 5). This survey leaves Import out.

One hidden input: the crate copies the DJ's My Settings files from this
machine's rekordbox settings folder (`rbl_core::paths::rekordbox_settings_dir`,
`crates/rbl-core/src/paths.rs:11`) to a stick that has none
(`lib.rs:2119`). On a machine with no rekordbox install that folder is
absent and nothing is copied; a test must keep it absent.

### Formats and players

- **Filesystems**: FAT32, exFAT, HFS+ (`.PIONEER` on a blank HFS+ volume).
  No code path branches on FAT32 versus exFAT (`usb-export-pipeline.md`,
  *Filesystems*). Formatting a drive exists (`rbl_devices::format`,
  `crates/rbl-devices/src/format.rs:29`) and is out of scope.
- **Libraries**: DeviceSQL (`export.pdb`, what CDJ-3000-era and NXS-era
  players read; the row layout NXS-era players need is covered by
  `tests/legacy_rows.rs`)
  and OneLibrary (`exportLibrary.db`, rekordbox 7's device panel and
  players that read it, such as the CDJ-3000X). The XDJ-R1's own library is
  experimental and off by default (`xdj-r1.md`).
- **What has been shown** (`usb-export-pipeline.md`, *10. Validation
  status*): real FAT32 and HFS+ sticks through the test suites; the
  CDJ-3000 firmware 3.20 in an emulator browsing and playing a three-track
  export from each filesystem; the XDJ-AZ emulator's one-track gate, passing
  in `link-testing.md` (the pipeline reference still records an earlier
  failed run). **No physical player has loaded a stick written by
  this pipeline**, and XDJ-R1 playback is unverified.

---

## 2. What the SDK could wrap, and what is app code

### Library crates

| Crate | What export uses | Entry points (file:line) | Wrappable |
|---|---|---|---|
| `rbl-export` | The whole pipeline: plan, reconcile, stage, verify, publish, recover | `export_cancellable` `lib.rs:1209` (and its wrappers `export` `:1001`, `export_with_options` `:1195`); `ExportOptions` `:1158`; `SourceTrack` `:139`, `SourcePlaylist` `:224`, `SourceMyTag` `:214`; `ExportReport` `:269`; `ExportError` `:49` | Yes, as it is |
| `rbl-export` | A read-only preview: what a sync would copy, keep and remove, and the space it needs | `plan::preview` `crates/rbl-export/src/plan.rs:24` (`SyncPlan` `:6`) | Yes: the dry run |
| `rbl-export` | Reading a stick back | `verify_databases` `lib.rs:2997`; `verify` `:2992` (recovers first, so it can write); `snapshot::Snapshot::read` `snapshot.rs:174`; `Manifest::load` `manifest.rs:157`; `sync_record::read` `sync_record.rs:166`; `device_library::read_without_recovery` `device_library.rs:211`; `recovery_pending` `lib.rs:3032` | Yes |
| `rbl-export` | Recovery of an interrupted run | `recover` `lib.rs:3034` | Yes (it writes) |
| `rbl-export` | Out of this survey: a stick's own playlists edited, grid edits on a stick, Import's file copies | `device_library::apply` `:634`, `write_grid` `:878`; `device_import` | Not surveyed further |
| `rbl-pdb` | Writes and reads `export.pdb` | `Pdb::parse` `crates/rbl-pdb/src/lib.rs:161`, `track_rows` `:511`, `playlist_nodes` `:567`; `build::FileBuilder` `build.rs:358` | Readers for the read-back |
| `rbl-onelibrary` | Writes and reads `exportLibrary.db` | `ExportLibrary::open_read_only` `crates/rbl-onelibrary/src/lib.rs:83`; `build::Builder` `build.rs:208` | Reader for the read-back |
| `rbl-anlz` | Parses and rewrites the analysis files | `cues::sections` `cues.rs:69`; the parser in `lib.rs` | Already a dependency |
| `rbl-core` | Staging, the publication journal, volume identity, the stick lock | `durable::Publication` `crates/rbl-core/src/durable.rs:412`, `commit_retained` `:572`; `VolumeIdentity` `:356`; `read_lease` `:1297` | Used through `rbl-export`; `VolumeIdentity` by the caller |
| `rbl-db` | The selection's extras; the running check | `export_info::track_extras` `export_info.rs:232`, `db_id` `:64`, `cloud_db_id` `:88`, `my_tags` `:38`, `playlist_entries_changed` `:125`; `is_rekordbox_app_running` `crates/rbl-db/src/lib.rs:229` | Yes, already a dependency |
| `rbl-index` | Playlist rows, intelligent playlists evaluated | `Library::source_rows`, `playlists()` | Yes, already a dependency |
| `rbl-devices` | Listing volumes, inspecting one, ejecting | `list` `crates/rbl-devices/src/lib.rs:72`, `inspect` `:233`, `eject::eject` `eject.rs:12`; `FAKE_VOLUMES` `:32` | Possible; see decision 5 |

**Is there a crate-level "export these playlists to this folder" call?**
Half of one. `export_cancellable` takes a folder and the already-built
tracks and playlists; it does everything from there. There is no crate call
that takes playlist ids and a library and builds those lists.

### App code around the call

| What | Where | What the SDK would do |
|---|---|---|
| Building the selection: playlist ids to `SourceTrack`s and `SourcePlaylist`s, folders expanded, ancestors added, tree order, loose tracks, the source audio path (`FolderPath`, else the first existing alternate) | `ExportSelection::from_playlists_and_tracks` `commands.rs:1912`; `folder_contents` `:1833`; `source_track` `:2107`; `source_audio` `:2711` | **Mirror it** (decision 2): the one part the SDK would own |
| Re-selecting what the stick holds for an additive export; adding the loose tracks a stick's manifest records | `held_on_stick` `:1339`; `for_stick` `:2064`; `export_playlist` `:1300`; `export_tracks_to_device` `:1671` | Mirror with the selection, if the additive mode is taken (decision 3) |
| Refusals before the call: not a directory, rekordbox (the app, not the agent) running, the same volume twice, an export already running on it | `reserve_export` `:2210` (`:2211`, `:2215`); `write_export` `:2555` (`:2572`); `sync_devices` `:1394` | Mirror the refusals; the "already running" one is the crate's lock too |
| Root spelling from the device's filesystem | `write_export` `:2575` to `:2578` | A folder has no device: `PIONEER` |
| `DEVSETTING.DAT` from the DJ System preferences; My Settings from Import's stash | `write_export` `:2582` to `:2590`; `device_settings.rs` | Not available to the SDK (decision 7) |
| A missing-files preflight | `validate_export_files` `:1465`; `missing-export-context.md` | A dry-run listing |
| Space preview | `estimate_sync` `:1602` over `plan::preview` | The dry run |
| Progress events, Stop, the 100 ms throttle, keep-awake | `write_export_registered` `:2358`; `rbl_devices::awake` | rb: a progress line; Ctrl-C as the cancel flag |
| Error wording (a pulled stick, a drive error) | `disconnected_during_export` `:2344`; `sync_error` `:2455` | Mirror the two checks, upstream's words |
| Eject after a clean sync | `sync_one_device` `:1526`; `eject_device` `:2292` | Out of a first cut |
| Device listing, the mount watcher, Sync Manager, the sync state of a stick | `list_devices` `:2659`; `device_sync_state` `:1731`; `rbl_devices::MountWatcher` | A read of a folder at most |
| Import | `usb_import.rs:149` | Out of scope |

---

## 3. Safety

### What could go wrong, and what upstream does

| Hazard | Upstream's answer | Where |
|---|---|---|
| **The source library changed** | Nothing writes it: the selection is a read (under the app's edit locks, `commands.rs:1920`). The SDK reads through its private copy, so the caller's copy is not even opened | `usb-export-pipeline.md`, *Inputs* |
| **Source audio changed** | Only read. Conversion writes to the stage or a cache, never the source. A test covers source preservation | `lib.rs:1193`; `docs/user/usb-export.md`, *Code and tests* |
| **A source missing or unreadable** | A usable copy already on the stick is kept, with a `source-unavailable` warning; without one the track is skipped and left out of its playlists; the app asks first | *Reconcile*; `missing-export-context.md` |
| **A source changes during the run** | Rechecked before publication: "The device changed during sync. Close other writers and retry." | Step 33, `incremental::recheck` |
| **Another rekordbox export on the stick** | Read first and carried: its playlists stay (`device_only`), its tracks stay as they are, play history and My Tags stay; a selected track it holds, proven byte-equal, is adopted. Its two databases disagreeing stops the first sync | *Reconcile*; `snapshot.rs:278` |
| **Another library's export (a manifest with another `DBID`)** | Refused: "This USB belongs to a different or older unverified master library." | `snapshot.rs:301` |
| **Edits made on a player** | A rating or My Tag edit stops the sync until Import; a cue added on a track the sync would take off stops it; cues and grids on tracks it keeps are replaced by the library's | *Conflicts that leave the stick unchanged*; `docs/user/usb-export.md` |
| **Libraries under both `PIONEER` and `.PIONEER`** | Refused | `lib.rs:546` |
| **rekordbox running** | Refused: rekordbox rewrote a stick's databases within a minute of seeing it | `commands.rs:2211`; *rekordbox-running checks* |
| **Two writers at once** | An exclusive lock file at the volume root for the whole run; the app also refuses a second job on the same volume | Step 5; `reserve_export` |
| **A different stick mounted at the same path** | The volume's identity (device and inode of the root) is captured and checked at every step and every track | `durable.rs:356`; *Per track*, 1 |
| **A partial write** | Everything new goes into `.rbxport-staging-*` on the stick; the staged databases are read back and verified before anything is published; a failure or cancel drops the stage and the stick keeps its previous generation | Steps 5, 28, 29; *On cancel* |
| **Publication interrupted (crash, power, pull)** | Each file is replaced by a rename on the same filesystem; the set is journaled (`publication.json`, the old files kept in `.previous/`); the next write rolls it forward and verifies, or rolls back. A stick pulled during publication can hold a mixed generation until then | *6. Failure modes*, *Publication* |
| **A pending journal another writer touched since** | Set aside: the other writer's files kept as it wrote them, the stick's earlier versions kept under `rbxport/recovered-<ms>/` | `lib.rs:3034`; *Recovery* |
| **The published result is wrong** | Read back after publication while the old generation is still kept; a failure rolls back ("the previous library was restored") | Steps 35, 36 |
| **A full stick** | Refused before staging when free space is below the peak (new files plus the old generation kept until verified); a stick that fills during staging fails the run and the stage is dropped; publication only renames | *Space accounting*; *On disk full* |
| **A stick removed mid-write** | During staging: the run fails, the stick is untouched, the stage is deleted next time. During publication: the journal recovers next time. The app words it "The USB was disconnected during the sync" | *On unplug*; `commands.rs:2344` |
| **Files the export did not write** | An obsolete file is removed only if this app's manifest owns it and it still has the recorded stamp; analysis folders are never removed recursively; library files on the stick are never deleted | Step 32; *What is written, reused, and deleted* |
| **A player writes to the stick** | Expected: a CDJ-3000 adds `RBFLTR.DAT`. Not a conflict | `usb-export-db.md`, *1. The volume* |

What upstream does **not** claim: the set of files is not published
atomically as a whole; a pulled stick can hold a mixed generation until the
next write recovers it. FAT's two-second timestamps and preserved-mtime
tools can hide a same-size change from the receipts; **Verify all files**
reads everything instead (`usb-export-db.md`, *Incremental sync*).

### Recovery is a write

Recovery runs only from an explicit write: an export, an import, a settings
write, or `rbl_export::verify` (`lib.rs:2992`, which recovers before it
reads). The preview refuses a stick with a pending journal ("This USB
requires recovery before its space can be estimated. Sync it to recover.",
`plan.rs:28`). For the SDK this means a dry run and read-only mode can say a
folder needs recovery but cannot do it; the read-back after a write should
use `verify_databases` and the readers, not `verify`.

### A test copy of a stick

A plain folder. Every upstream `rbl-export` test uses a temporary directory
as the stick and builds `SourceTrack`s directly, with no library
(`usb-export-pipeline.md`, *7. Testing*); the app's own tests replace real
volumes with folders through `RB_LITE_FAKE_VOLUMES`
(`crates/rbl-devices/src/lib.rs:32`). Upstream's rule: "Never point a test,
example, or manual check at a real rekordbox library or a mounted volume you
have not set aside for testing."

A copy of a real stick, to try a sync against what a stick holds today, is
a folder copied from it (with its hidden files: `PIONEER` may be
`.PIONEER`). Copying loses nothing the export reads except the volume's
identity and the filesystem's own rules (FAT names, two-second timestamps),
which a folder on another filesystem does not reproduce.

### How the SDK's pattern maps onto a folder

| Step of the pattern (`more-edits.md`) | For an export |
|---|---|
| 1. Read-only access refuses first | The same: `refused`, `read_only_mode`, before the folder or the library is looked at |
| 2. The target and the write checks | The source library is only read, through the SDK's private copy: no tier 1 on it. The target is the folder: a directory, not a symlink; a pending journal reported; tier 2 as today (`apps_running`: rekordbox, its agent, rbxport), stricter than the app's check, which leaves the agent out (`crates/rbl-db/src/lib.rs:229`): decision 9. The override as today. The crate adds its own lock and volume identity |
| 3. Arguments with no library | Playlist and track ids in their decimal spelling; the folder exists |
| 4. Upstream's writer | `export_cancellable` with the options the app passes (`commands.rs:2593` to `:2611`): `sync` always given, no cache, no settings files, no Verify all files (decisions 4, 7) |
| 5. What must exist | The playlists in the copy; each track's source file (decision 6); the share folder for analysis |
| 6. Before | The folder's file list with sizes and times; the manifest; `Snapshot::read` of both libraries; the copy's `master.db` hash |
| 7. The call, guarded | `ExportError::Conflict` messages pinned against upstream's source and returned as `refused` with upstream's message (*Conflicts that leave the stick unchanged* lists them); `Cancelled` as its own outcome; anything else `failed` |
| 8. After | `ExportReport` (verified, up to date, tracks copied, reused, removed, skipped, failed, warnings) |
| 9. No leftovers | No `.rbxport-staging-*` and no `.rbxport-publication/` left after a success |
| 10. The read-back | `verify_databases`; `Pdb::parse` and `ExportLibrary::open_read_only` give the selection's tracks and playlists in both libraries; every audio path named exists with the source's size; every file outside what the publication names keeps its size and time; the source audio files keep size and time; the copy's `master.db` hash unchanged |
| `--dry-run` | `plan::preview` (`plan.rs:24`): writes nothing, refuses a pending journal; shows tracks new, changed, kept, removed and missing, and the space needed |
| Refusing what the app never sends | `sync: None` (the stick would not name the library), `cues: None` (the app always sends the library's cues), `db_id_override` and `my_tag_master_db_id_override` (the app passes `None`, `commands.rs:2603`), the hidden root on a folder, a `SourceTrack` with `device` or `fallback` filled (reconciliation's fields): each refused before the call, each pinned by a test that shows the crate would take it |

---

## 4. Testing

- **All of it against a folder, with no device.** The crate's own suites
  run on temporary directories: a full export read back as a player would
  (`tests/export.rs`), a second export (`sync.rs`), the selective sync
  (`redesign.rs`), cancel and conflicts (`safety.rs`), interrupted
  publication and rollback (`recovery.rs`), a stick as rekordbox leaves it
  (`rekordbox_stick.rs`), playlists in one library only
  (`stick_only_playlists.rs`), library files on the stick (`on_stick.rs`),
  each under `crates/rbl-export/tests/`. The SDK's tests would do the same
  through its own call: a fixture library copy with analysed tracks, a
  temporary folder as the stick, a second folder holding a stick from the
  reference fixtures.
- **What a folder does not test**: FAT and exFAT naming and timestamps,
  HFS+ roots, a stick pulled for real. Upstream covers these with disk
  images attached through macOS's `hdiutil` (`tests/removable_media.rs`,
  skipped elsewhere) and real sticks named in the environment. The SDK's
  Linux gate would run the folder tests only; filesystem images stay
  upstream's.
- **Interrupted runs** can be made in a folder: upstream's recovery tests
  leave a journal on purpose and run the next export. The SDK could reuse
  that shape to show its own call recovers and reads back.
- **Reading it back with upstream's own readers**: yes. `rbl-pdb`
  (`Pdb::parse`, `track_rows`, `playlist_nodes`), `rbl-onelibrary`
  (`open_read_only`), `rbl-anlz` (the analysis files) and
  `rbl_export::verify_databases` read every file the export writes. They
  are the same family as the writer, so they prove the files parse and
  agree with the selection, not that a player accepts them.
- **`rbl-fakecdj`** is a client for PRO DJ LINK's RemoteDB and NFS servers:
  it tests LINK, not USB export (`crates/rbl-fakecdj/src/lib.rs:1`).
  **`rbl-difftool`** records what rekordbox changes in `master.db` around
  one action; it reads library databases, not stick files
  (`crates/rbl-difftool/src/lib.rs:1`). Neither helps here; a hash of the
  copy's `master.db` before and after is enough to show export leaves it.
- **A player** is the one acceptance a folder cannot give. Upstream itself
  has not loaded its output on a physical player (*Formats and players*).
  The operator's check would be a stick written from a test folder, loaded
  on a player the operator owns, as with the edited copies checked in
  rekordbox (`more-edits.md`, *Follow-ups*).

---

## 5. Size

### A possible cut

The survey's cut, kept for reference; *Cycle 4*, *Slices (cycle 4)*
replaces it.

If taken, two cycles, one SDK and one rb release each.

**Cycle E1: export to a folder.** SDK and rb slices:

| Slice | Repo | What | Review |
|---|---|---|---|
| E1-S1 | SDK | **Folder reads** (feature `rekordbox`, no write): what a folder holds (`read_export`): the root, which libraries, whose manifest (`DBID`, this library's or not), a pending journal, playlists in each library, track count. Through `Manifest::load`, `sync_record::read`, `device_library::read_without_recovery`, `recovery_pending`. New upstream crates in the tree: `rbl-export`, `rbl-pdb`, `rbl-onelibrary`, `blake3` (with `constant_time_eq` and a second `cpufeatures`) | Short |
| E1-S2 | SDK | **The selection** (read): playlist and track ids to upstream's `SourceTrack`s and `SourcePlaylist`s, mirroring `ExportSelection` (`commands.rs:1912`), sources resolved as decision 6 says, analysis and artwork from the copy's share folder; the missing sources listed. Plus the preview, `plan::preview`, which is the dry run | Full: the mirror is SDK code |
| E1-S3 | SDK | **The write** (`write`): `export_to_folder`, the pattern of §3, the refusals of what the app never sends, the pinned conflict messages, the read-back | Full |
| E1-S4 | SDK | **Tooling**: a dev tool and a sandboxed flow on test folders; a populated fixture base with analysed tracks; an interrupted-run case | Short |
| E1-R1 | rb-cli | `rb usb show <DIR>` (a read) | Short |
| E1-R2 | rb-cli | `rb usb export <DIR> --playlist <ID>… [--track <ID>…]` with `--dry-run`, `--force`, `--no-interaction`, read-only mode, a progress line, Ctrl-C as cancel | Full |

**Cycle E2 (later, if wanted)**: the other mode (decision 3), a stick
another writer exported (decision 5), Maximum CDJ compatibility, writing
straight to a mounted stick with the volume checks and eject (decision 4),
XDJ-R1.

### The riskiest parts

1. **The selection mirror** (E1-S2). It is the one place the SDK writes
   logic of its own; a wrong field (a key, a cue list, a path) lands on a
   stick and on a player without any check failing. Mitigation: build it
   from the same crate reads the app uses, and pin it with tests on
   upstream's fixture library (`rbl_db::fixture::build`) that take the cases
   of `src-tauri/tests/commands.rs` (folders, intelligent playlists, Export
   Track).
2. **A stick another writer exported.** Adoption, carried playlists, two
   libraries that disagree and the rekordbox sync record are where upstream
   has had the most fixes (`usb-export-pipeline.md`, *Safeguards from
   earlier fixes*, and the issues it cites). Decision 5.
3. **No player acceptance upstream.** The format's acceptance rests on
   upstream's emulator runs; the SDK adds none.
4. **Recovery is a write.** A folder left mid-publication can be settled
   only by the next write, so read-only mode shows it and stops.
5. **The hidden input** of the rekordbox settings folder (§1): fine on a
   machine without rekordbox, surprising on one with it.
6. **Cost.** A cold export copies every byte: upstream recorded 16 minutes
   for a first export of 10,000 tracks to a FAT32 stick (*10. Validation
   status*). A run is long, so cancel and progress matter in rb.

### Next to the cues cycle

| | Cues (cycle 3) | USB export (E1) |
|---|---|---|
| Target | The copy's `master.db`, as every edit so far | A folder: a new kind of target |
| Upstream calls | Eight `Writer` cue calls, one guard, one read-back framework already built | One pipeline call, plus a read, plus the app's selection mirrored |
| New dependencies | None | `rbl-export`, `rbl-pdb`, `rbl-onelibrary`, `blake3` and two small packages under it |
| New SDK logic | The taken-pad refusal | The selection (about 300 lines of app code mirrored), the folder guard, a new read-back |
| Safety story | Known: the pattern as it is | New: a target that is not the caller's copy, recovery as a write, a target that may hold someone else's data |
| Player check | Cues show in rekordbox after a copy is installed | A stick on a player |
| Slices | About five (a read, the write, tooling, two rb) | About six (above) |
| Releases | One SDK, one rb | One SDK and one rb for E1; E2 again |

Cues fit the existing pattern and finish the edits `more-edits.md` planned;
export is roughly one and a half to two times that cycle for E1 alone, and
opens a second track of work.

---

## 6. Decisions

Decision 1 is taken (*Decisions recorded*). Decisions 2 to 9, as the
survey first put them, were refreshed when cycle 4 was planned, a tenth
added, and all of them taken: *Decisions recorded*, with the options each
was chosen from. The survey's own text of them is left out here so the
two cannot disagree (it is in this file's history at `56571a7`).

### 1. Take export, and when (taken: (a), 2026-12-09)

- **(a) After cues**: cycle 3 as planned, then E1 as cycle 4.
- (b) Before cues: E1 as cycle 3, cues after.
- (c) Not now: a *Further items* entry in `more-edits.md`, this survey kept
  as its reference.

Recommendation: **(a)**. Cues fit the pattern already built and close the
plan's last cycle; export is larger and opens a new target.

---

## Cycle 4: export to a folder (E1)

Planned 2026-12-09, after cycle 3's release (SDK `0.13.0`, rb-cli
`0.15.0`). The cut: upstream's export pipeline, called once per export
through `rbl_export::export_cancellable` (`lib.rs:1209`), on a selection the
SDK builds as rbxport's app builds it, to a folder given by path; a read of
what a folder holds; upstream's preview as the dry run. One SDK release
(`0.14.0`) and one rb-cli release (`0.16.0`). The operator's rule for this
cycle: **follow rbxport's app as closely as possible; any departure is the
operator's explicit choice, marked.** Decisions 2 to 10 were put with
each option that departs from the app marked, each recommending the
mirror; the operator took every one as recommended (*Decisions recorded*,
*Operator, cycle 4*). Five marked departures stand: decision 11 of
`more-edits.md` carried into decision 6, the per-call preparation
cache of decision 8, and decisions 11, 12 and 13 of cycle 4
(2026-12-13: the root, its direct children, the home folder and those
above it refused; a folder holding a symlink refused; no failure after
publication starts hidden as a cancel).

What is new: the first SDK write whose target is not a copy of a
`master.db` but a folder that may be, or become, a stick a player reads,
possibly holding another writer's export; the first SDK call that runs for
minutes, with progress and a cancel; the first time the SDK mirrors a whole
block of the app's code (the export selection, about 300 lines), not a
handful of rules (cycle 3's *The app's rules*); the first upstream crates
the SDK depends on that it did not have (`rbl-export`, `rbl-pdb`,
`rbl-onelibrary`, `rbl-devices`). The source library is only read, through
the SDK's private copy, as every SDK read is.

### What the deeper reading changed

The survey (sections 1 to 5) is kept as it was written. Reading the app's
export commands and the crate's entry and exit whole for this plan changed
six things it says or assumes:

1. **The additive mode re-exports what the folder already holds.** The
   app's Export Playlist (`export_playlist`, `commands.rs:1300`) asks for
   the playlists the stick holds from this library (`held_on_stick`,
   `:1339`, from the manifest when it is this library's) and the chosen one
   after them (`playlist_export_selection`, `:1360`), each built from the
   library as it is now, with `keep_unlisted`. So a track taken out of a
   held playlist in the library leaves the stick on the next Export
   Playlist, and its audio with it when no playlist on the stick still
   holds it and it is not a loose track. What `keep_unlisted` keeps as the
   stick has them are the playlists not from this library: another
   writer's, a player's, ones since deleted from the library. Section 1's
   "add to what the stick holds" is right about playlists, not about
   tracks.
2. **The app always gives the crate a preparation cache and the DJ System
   defaults.** `write_export` (`commands.rs:2555`) passes `cache:
   Some(&EXPORT_CACHE)` (`:2169`, the app's own folder, pruned to 8 GiB)
   whether or not anything is converted, and the DJ System preferences as
   `defaults` (`src/app/App.tsx:585`; sent with every export, `:2237`, `:3109`): the
   `exportLibrary.db` menu rows (the reference rows by default, the same as
   none) and, for a stick with no `DEVSETTING.DAT`, one built from them
   (`device_settings::dev_defaults`, `src-tauri/src/device_settings.rs:274`;
   the defaults are 3Band, Center, Half, Classic, `src/lib/preferences.ts:421`,
   where `rbl_devices::settings::DevSetting::default()` is Blue). Section
   3's step 4 ("no cache, no settings files") was a departure it did not
   mark. Decisions 7 and 8.
3. **The crate makes folders and a lock file before its first refusal.**
   `export_cancellable` creates `Contents/`, `<root>/USBANLZ/` and
   `<root>/rekordbox/` (`lib.rs:1247-1249`) and then, through
   `Publication::new` (`:1255`), the lock `.rbxport-write.lock`, before it
   reads the manifest or checks anything; its conflicts come after. A
   refusal from inside the call can leave those in a folder that was
   empty. The SDK therefore runs upstream's preview (`plan::preview`), a
   read that applies the same baseline checks, before the call (*The
   write*, step 6).
4. **The lock waits.** The publication takes the folder's lock with
   `lock_exclusive` (`crates/rbl-core/src/durable.rs:1325`), which blocks
   while another writer holds it; the app refuses a second export to a
   device only within itself (`reserve_export`, `commands.rs:2210`: "An
   export to this device is already running."). The SDK asks upstream's
   non-waiting lease first (`try_read_lease`, `durable.rs:1310`) and refuses
   a folder being written (`folder_busy`).
5. **A cancel can hide a failed publication.** `export_cancellable` turns
   every error into `Cancelled` once the cancel flag is set
   (`lib.rs:1219`), a failed publication's included; publication itself is
   not cancellable (`:2288`). So after any outcome but `exported` the SDK
   asks `recovery_pending` itself and says what it found.
6. **The app recovers before it builds.** For a sync and Export Playlist,
   `for_stick` (`commands.rs:2064`) calls `rbl_export::recover` on the stick
   before it reads the stick's manifest for the loose tracks
   (`for_stick_inspected`, `:2076`, `recover_device: true`); its estimate
   does not (`false`). The app has no other way to recover a stick: "This
   USB needs recovery. Sync it before browsing or ejecting it."
   (`device_sync_state`, `:1737`). Decision 10.

### Where the SDK and rb stand (after cycle 3)

- **SDK** (`0.13.0`): the library writes (`add_track`, `edit_track`,
  `edit_my_tags`, `reload_tags`, `delete_tracks`, `edit_playlist`,
  `edit_cue`), each on a copy of a `master.db`, through the target guard
  (`library/edit/target.rs`) with the two tiers of write checks
  (`not_at_rest`; `app_running` from `apps_running`,
  `library/apps.rs:40`: rekordbox, its agent, rbxport) and
  `override_write_checks`. Reads through `LibraryCopy` (a private copy;
  the installed library refused). `PathMap` (`path_map.rs`). No upstream
  export crate in the tree: `rbl-core`, `fs2`, `same-file` and `sysinfo`
  are there already (through `rbl-db`); `rbl-export`, `rbl-pdb`,
  `rbl-onelibrary`, `rbl-devices` and `blake3` are not.
- **rb** (`0.15.0`): `rb library ...` only; no `usb` command. The read-only
  gate (exit 2, before anything is opened), `--dry-run` on every write,
  `--force` with its question and `--no-interaction`, the terminal guard
  (`src/term/guard.rs`: SIGTERM, SIGHUP, SIGINT and SIGQUIT set a flag while
  a guard holds the terminal; outside one, their default action).

### The app's export, as the SDK mirrors it

The crate takes built tracks and playlists; the app builds them. The SDK
mirrors the app's building whole (decision 2), from the same crate reads,
each piece named with its source in the code, and re-read at every
upstream bump (`upstream-tracking.md`, *App rules the SDK restates*, gains
these files):

| The app (`commands.rs`) | What it does | The SDK |
|---|---|---|
| `ExportSelection::from_playlists_and_tracks` `:1912`, `folder_contents` `:1833`, `tree_rank` `:1866` | playlist and folder ids to `SourcePlaylist`s and `SourceTrack`s: a folder expanded to every playlist under it at any depth and its folders (empty ones kept); an intelligent playlist as its rule admits now (`rbl_index::TrackSource::SmartPlaylist`); each track built once however many playlists hold it; the ancestors added as folder rows; the whole tree in the tree's order (`Seq`, then row); the library's My Tags, `DBID`, cloud id, the tree and each plain playlist's `entries_changed_ms` in the `SyncSource`, from one `rbl_db::export_info` read | mirrored on `LibraryCopy`: the index (`source_rows`, `playlists`, `row_of_id`) and `rbl_db::export_info` (`my_tags`, `track_extras`, `db_id`, `cloud_db_id`, `playlist_entries_changed`) on the private copy |
| `source_track` `:2107`, `source_audio` `:2711` | one `SourceTrack`: the index's fields, what analysis last wrote (`TrackExtras.analysis`: key, BPM, length, analysis and artwork paths), the library's cues (`cues: Some`, always), My Tags, metadata; analysis and artwork as share-relative paths under the library's share folder; the audio the stored `FolderPath`, else the first alternate that is a file (`rb_LocalFolderPath`, `OrgFolderPath`) | mirrored; the share folder is the one beside the `master.db` given (`share_check`'s rule); the audio per decision 6 |
| `held_on_stick` `:1339`, `playlist_export_selection` `:1360` | Export Playlist and Export Folder: the playlists the stick's manifest holds from this library (a manifest with this `DBID`, or an older one with none whose rekordbox record names this library) and still in it, then the chosen one; `keep_unlisted`; the record's `automatic` carried | mirrored, with several playlists in one call (*Chosen for cycle 4*) |
| `track_export_selection` `:1698` | Export Track: the held playlists, the manifest's loose tracks and the new ones, in no playlist; `keep_unlisted` | mirrored |
| `for_stick` `:2064` | adds the manifest's loose tracks to a playlist export unless "Delete music not in any playlist" is on (off by default, `src/lib/preferences.ts:434`); recovers first (decision 10) | mirrored, with that preference at its default (*Chosen for cycle 4*) |
| `missing_export_files` `:1482` | the Sync Manager's preflight only (`validate_export_files` `:1465`, on the ticked playlists): each selected track whose audio is not a file, with the selected playlists that hold it (folder breadcrumbs). Export Playlist and Export Track run no check: the crate skips missing audio and reports it as skipped | mirrored as the preview's `missing`, over the whole built selection: information the dry run shows beforehand, never a refusal (decision 6, corrected 2026-12-12). The write skips and reports, as the app's Export Playlist and Track do |
| `reserve_export` `:2210`, `write_export` `:2555` | rekordbox (the app) running refuses, twice; not a directory refuses; the volume's identity captured and passed as `expected_volume`; the root spelling from the volume's file system (`rbl_devices::list`, `ExportRoot::for_file_system`); the settings files; the options (`sync: Some`, `keep_unlisted`, the cache, no overrides); `report.verified` false is an error | mirrored (decisions 4, 7, 8, 9) |
| `sync_error` `:2455`, `disconnected_during_export` `:2344`, `MEDIA_FAILED` `:2496` | a full stick, a drive error and a pulled stick in the app's words | the same words in the SDK's `failed` messages |

Not mirrored: the progress events, the 100 ms throttle and keep-awake
(`write_export_registered`, `:2358`; rb draws its own progress), eject
(`sync_one_device`, `:1526`), the device list and watcher, Import, the
Sync Manager's several sticks at once, the XDJ-R1 option and Maximum CDJ
compatibility (decision 8).

### SDK API

Three reads with `rekordbox`, one write with `write`. Upstream's types
(`SourceTrack`, `ExportOptions`, ...) stay private: a caller gives ids and
gets the SDK's own serde types, so nothing the app never sends can reach
the crate through the SDK (*What the SDK refuses first*).

```rust
// Reads, with `rekordbox`. None of them writes to the folder or the library.

/// What a folder holds: the export root, which libraries, whose export,
/// its playlists. Never waits on a writer and never recovers.
pub fn read_folder(folder: &Path, library: Option<&LibraryCopy>) -> Result<FolderInfo, LibraryError>;

/// Upstream's own read-back of a folder (`rbl_export::verify_databases`),
/// without recovery: both libraries parse and agree, every audio file they
/// name is there.
pub fn verify_folder(folder: &Path) -> Result<FolderVerify, LibraryError>;

impl LibraryCopy {
    /// The app's selection for `request` on `folder`, and upstream's
    /// preview of it (`rbl_export::plan::preview`): what would be copied,
    /// kept, removed and missing, the space, and whether the export would
    /// refuse. rb's dry run asks it, so the dry run and the write run the
    /// same code.
    pub fn preview_export(&self, folder: &Path, request: &ExportRequest) -> Result<ExportPreview, LibraryError>;
}

// The write, with `write`.

pub fn export_to_folder(
    master_db: &Path,
    folder: &Path,
    request: &ExportRequest,
    options: &ExportToFolderOptions,
    progress: &mut dyn FnMut(&ExportProgress),
    cancelled: &dyn Fn() -> bool,
) -> ExportOutcome;

#[non_exhaustive]
pub struct ExportRequest {
    pub playlists: Vec<String>,   // playlist or folder ids (djmdPlaylist.ID), decimal
    pub tracks: Vec<String>,      // tracks in no playlist (the app's Export Track), decimal
    pub mode: ExportMode,
}
#[non_exhaustive]
pub enum ExportMode {
    Add,                          // Export Playlist, Folder, Track: keep_unlisted (decision 3)
}
pub struct ExportToFolderOptions {
    pub access: AccessMode,       // default ReadOnly
    pub passphrase: Option<String>,
    pub path_map: Option<PathMap>, // names each missing track's local path; never read from (decision 6)
}
```

- **The selection mirror** (decision 2): built inside each call from the
  ids, never handed in. `ExportRequest` is `#[non_exhaustive]` so SYNC
  (decision 3 (b)) can come later as `ExportMode::Sync` without a break.
- **The preview** runs the selection with `for_stick_inspected(...,
  recover_device: false)`'s rule (the manifest read as it is, nothing
  recovered) and `plan::preview` with the same options the write passes.
  A folder with a pending journal gets no estimate: upstream refuses it
  ("This USB requires recovery before its space can be estimated. Sync it
  to recover.", `plan.rs:28`), so the preview's verdict is
  `would_recover_first`, with the selection and the missing tracks but no
  counts (decision 10).
- **The write** is the pattern of `more-edits.md` (*The pattern every new
  write follows*) for a folder, step by step below (*The write*).
- **The folder reads** take upstream's non-waiting lease
  (`try_read_lease`): a folder being written answers `busy` and is not
  read further; a folder with a pending journal answers
  `recovery_pending`, as the app's device read does (`device_sync_state`,
  `commands.rs:1737`), and is not read further either: its files may be
  half of two generations.

**`FolderInfo`** (`read_folder`): `schema_version`, `folder`, `state`
(`busy`, `recovery_pending`, `empty`, `export`), `root` (`PIONEER`,
`.PIONEER` or `null`), `both_roots` (libraries under both: the crate
refuses such a folder, `lib.rs:546`), `libraries` (`device_library`
for `export.pdb`, `my_tags` for `exportExt.pdb`, `one_library` for
`exportLibrary.db`, `xdj_r1`), `writer` (`rbxport`: a manifest;
`rekordbox`: rekordbox's sync record and no manifest; `unknown`: databases
with neither), `db_id` (the manifest's, else the record's), `this_library`
(with a library given: whether that `DBID` is the copy's, by the app's
`held_on_stick` rule; else `null`), `written` (the manifest's time),
`tracks`, `loose`, `playlists` (from `export.pdb` in tree order, as the
app lists a stick's, `playlists_on_device`, `:1791`: name, path, folder or
not, entries, and the library id the manifest records for it),
`selected` (the manifest's selection when it is this library's, as the
app ticks it again), `automatic`, `libraries_agree` (`Snapshot::read`'s
two libraries compared: a disagreement stops a first sync from here).
Through `Manifest::load`, `sync_record::read`, `Pdb::parse` and
`playlist_nodes`, `snapshot::Snapshot::read`.

**`FolderVerify`** (`verify_folder`): upstream's `VerifyReport` as it is
(`verification.rs:4`: `parsed`, `tracks`, `playlists`,
`playlist_entries`, `audio_present`, `analysis_present`, `hot_cues`,
`memory_cues`, `missing_audio`, `errors`) and `ok`
(`VerifyReport::is_ok`). Not `rbl_export::verify` (`lib.rs:2992`), which
recovers first and so writes.

**`ExportPreview`**: `schema_version`, `folder` (its `FolderInfo` state,
writer and `this_library`), `selection` (each playlist and folder with its
path and entries, marked `asked`, `held` (re-exported from the library) or
`kept` (on the folder, not from this library, left as it is); the loose
tracks), `verdict` (`would_export`, `up_to_date`, `would_recover_first`,
`would_refuse` with `reason` and `message`), the counts of upstream's
`Estimate` (`tracks_new`, `tracks_changed`, `tracks_kept`,
`tracks_removed`, `tracks_missing`, and `tracks_adopted`: a track another
writer put there, proven byte-equal, kept rather than copied), the space
(`copy_bytes`, `reuse_bytes`, `freed_bytes`, `peak_bytes`,
`net_additional_bytes`, `available_bytes`, `enough_space`, `approximate`,
`unknown_size`, as the app's `estimate_sync` gives them, `:1602`), and
`missing` (each track: `id`, `title`, `path` as the export would read it,
`local_path` through the path map when it covers the path, the selected
playlists that hold it).

**`ExportOutcome`** (`status`):

| `status` | Fields |
|---|---|
| `exported` | `schema_version`, `folder`, `mode`, `recovered` (a pending journal was finished or rolled back first), `up_to_date` (nothing written: the crate's own check), `tracks`, `playlists`, `tracks_added`, `tracks_updated`, `reused`, `in_place` (library files already on the folder, pointed at), `removed`, `playlists_added`, `playlists_removed`, `bytes_copied`, `analysis_files`, `artwork_files`, `skipped` (missing audio, skipped and reported as the app's Export Playlist and Track do: decision 6, corrected 2026-12-12), `failed_tracks` (audio that could not be read or copied: the crate's `failed`), `warnings` (upstream's `ExportWarning`s: `source-unavailable` and the rest), `read_back` (what the read-back checked), `elapsed_ms` |
| `refused` | `schema_version`, `folder`, `reason`, `message`, `recovered` |
| `cancelled` | `schema_version`, `folder`, `recovered`, `recovery_pending` (false unless the crate's mapping hid a failed publication, *What the deeper reading changed*, 5), `folder_changed` (what is new on the folder: the crate's empty folders and its lock file on a folder that had none) |
| `failed` | `schema_version`, `folder`, `error` (`kind`, `message` in the app's words where it has some), `folder_changed`, `recovery_pending`, `previous_restored` (upstream's `PreviousLibraryRestored`: the new generation failed its check and the old one is back), `read_back` (when the failure is the SDK's read-back) |

`reason`: `read_only_mode`, `app_running`, `not_found` (the folder, a
playlist, a track), `target_unsafe` (*What the SDK refuses first*),
`folder_busy`, `nothing_to_export`, `no_space`
(upstream's "Not enough temporary space to sync safely", `lib.rs:1333`),
`conflict` (every other `ExportError::Conflict` the crate gives before it
writes, with upstream's message: another library's export, `snapshot.rs:301`;
two libraries that disagree, `:282`; a player's edits, `:391`, `:995`,
`:1011`; both roots, `lib.rs:546`; ...). `ExportRefusalReason` is
`#[non_exhaustive]`.

```json
{ "status": "exported", "schema_version": 1, "folder": "/work/usb", "mode": "add",
  "recovered": false, "up_to_date": false, "tracks": 37, "playlists": 3,
  "tracks_added": 12, "tracks_updated": 0, "reused": 25, "in_place": 0, "removed": 2,
  "playlists_added": 1, "playlists_removed": 0, "bytes_copied": 1203391744,
  "analysis_files": 36, "artwork_files": 8, "skipped": [], "failed_tracks": [], "warnings": [],
  "read_back": { "databases": "ok", "selection": "ok", "kept_playlists": 1, "other_files": "unchanged",
                 "leftovers": "none", "source": "unchanged" },
  "elapsed_ms": 161250 }
```

**JSON**: a new surface with its own version, `USB_SCHEMA_VERSION` 1
(`version.rs`), and a section in `json-shape.md`; the other surfaces'
versions stay.

**Progress**: `ExportProgress` is the SDK's copy of upstream's
(`lib.rs:247`), every event passed on, unthrottled, on the calling
thread: `stage` (upstream's: `recovering`, `checking`, `planning`,
`copying`, `database`, `verifying`, `publishing`, `finalizing`; the SDK
adds `selecting` and `previewing` before the crate is called, and
`reading_back` after), `can_cancel` (the app's rule, `commands.rs:2409`:
true up to and through `database`, false from `verifying` on), `done`,
`total`, `unit` (`tracks` or `bytes`), `bytes_done`, `bytes_total`,
`tracks_done`, `tracks_total`, `copied`, `reused`, `title`.

**Cancel**: `cancelled` is asked by the crate between files, inside each
file's copy and before publication (`lib.rs:1206`: "Cancellation is
checked during streaming work and before publication"), and by the SDK
between its own steps; it must be cheap (an `AtomicBool` load). A caller
cancels by making it return true, from another thread or a signal
handler's flag. Before publication a cancel leaves the folder's previous
generation and drops the stage; once publication starts it runs to its end,
and the outcome is `exported` (a cancel that came too late is said in rb).

**Long runs**: a call runs from seconds (up to date) to many minutes
(upstream recorded 16 minutes for a first export of 10,000 tracks to a
FAT32 stick; *10. Validation status*). It blocks its thread; a caller with
a UI runs it on a worker. Memory is the selection (a few kilobytes per
track) and the private copy; the audio is streamed. The private copy
lives for the whole call, so a long export holds one copy of the library
in the temp folder.

### The write: `export_to_folder`

The steps, numbered as in `more-edits.md`, *The pattern every new write
follows*, for a folder:

1. **Read-only**: `refused`, `read_only_mode`; nothing is looked at, the
   folder and the library included.
2. **The source and the target.** The source: the `master.db` given is
   read as bytes into the SDK's private copy (its SHA-256 kept for step
   10); the installed library refused, as every SDK read does. No tier 1
   on it: nothing writes it. The target: the folder checks of *What the
   SDK refuses first* (`not_found`, `target_unsafe`). The program check of
   decision 9: rekordbox (the app) running refuses, `app_running`, "Quit
   rekordbox before syncing this USB.", and nothing lifts it.
3. **Arguments that need no library**: each id in its own decimal
   spelling (`not_found` otherwise); at least one playlist or track
   (`nothing_to_export`).
4. **The folder's lock, without waiting**: `try_read_lease`; another
   writer holds it: `folder_busy`. The volume's identity captured
   (`VolumeIdentity::capture`, as `reserve_export` does), checked again at
   step 7 and passed to the crate as `expected_volume`.
5. **Recovery, then the selection**: a pending journal is finished or
   rolled back first (`rbl_export::recover`, as `for_stick` does; decision
   10), then the selection is built (*The app's export*), with the
   folder's manifest for the held playlists and loose tracks. What must
   exist: each playlist and track id in the library (`not_found`, as the
   app's "That playlist is not in the library."). Missing audio refuses
   nothing (decision 6, corrected 2026-12-12): the crate skips each such
   track and the outcome lists it, as the app's Export Playlist and Track
   do. **Firm requirement:** a track whose stored path is not absolute here
   (decision 11 carried over) never reaches `export_cancellable` with that
   path, which upstream would read from the working directory; how the
   write keeps it from upstream (left out and reported skipped, or handed
   over unreadable) is S17's to choose and to pin with a test. **S17
   chose: handed over unreadable**, as
   `/.rbx-sdk-path-not-absolute-here/<SHA-256 of the stored path>` (a
   folder checked not to exist before each call; the call's private temp
   folder otherwise), so upstream treats the track as any missing source,
   as the app treats a missing file: skipped and reported, or the folder's
   copy kept with `source-unavailable`. Left out, the track's copy on the
   folder would have been removed as no longer selected, which the app
   does not do. The path is the same every call, so the selection stays up
   to date (`usb-export.md`, *The write*).
6. **The preview**: `plan::preview` with the write's own options. Its
   conflicts are `refused` with upstream's message, before the crate has
   made a folder or a lock file; its space against the folder's free space
   (`fs2::available_space`): short of `peak_bytes`, `no_space`.
7. **Before**: the folder's whole listing (each entry's path, type, size,
   modification time; nothing followed), the manifest, `Snapshot::read` of
   both libraries, the stat of every selected track's audio and of the
   share folder's analysis and artwork files it names. The rekordbox check
   again, as `write_export` does it twice (`commands.rs:2572`).
8. **The call**, guarded (a panic, the caller's progress callback's
   included, is `failed`, `internal`): `export_cancellable` with the app's
   options (decisions 4, 7, 8): `sync: Some` (the library's `SyncSource`),
   `keep_unlisted: true`, `root` from the volume's file system as the app
   picks it, `defaults` and `settings_files` as the app's defaults make
   them, a preparation cache in the call's private temp folder,
   `expected_volume`, no overrides, no conversion, no XDJ-R1, no Verify all
   files. `Ok` with `verified: false` is `failed` (the app's "The exported
   generation was not verified."). `Cancelled` is `cancelled`. A
   `Conflict` the preview did not show (the folder changed in between) is
   `failed`, `folder_changed` from a fresh listing. Anything else is
   `failed`, in the app's words for a full folder, a drive error and a
   folder gone (`sync_error`, `disconnected_during_export`).
9. **No leftovers**: after `exported`, no `.rbxport-staging-*` and no
   `.rbxport-publication/` in the folder; after any other outcome,
   `recovery_pending` asked and reported (*What the deeper reading
   changed*, 5).
10. **The read-back** (after `exported`; *The safety story*, *The
    read-back*). A mismatch is `failed`, `read_back` naming it,
    `folder_changed: true`: the new generation is published and the old
    one gone, so the message says the folder holds an export that did not
    read back as expected and is not to be taken to a player.
11. The outcome.

**Access and write sites**: `export_to_folder` exists only with `write`;
the reads, the request, preview and outcome types need `rekordbox`. A new
`[write]` file, `usb/export.rs`: the only file that calls the crate's
writes (`export_cancellable`, `recover`) and makes the call's private
cache folder. `scripts/check-write-surface.py` gains a rule for upstream's
export writes (`rbl_export::` `export*`, `recover`, `verify`,
`add_in_place_to_playlist*`, `create_library`, `device_library::apply`,
`write_grid`; `rbl_devices::` `eject`, `format`, `settings::` writes), so a
read file that calls one fails the check. `tools/write-api-probe` names the
call, `scripts/check-write-api.sh` counts it, `tests/write_access.rs` and
`write_access_no_events.rs` cover it (read-only refuses before the folder
or the library is looked at; no inotify event in either).

### The safety story

The operator's rule, "Ensure that we don't break anything. This goes for
our audio files and Rekordbox DB file", applied to an export's three
inputs and its one output.

**The source library: read only, through the private copy.** The
`master.db` given is copied into the SDK's private temp folder and only
the copy is opened, as for every read (`docs/library.md`); the export
writes no library file, as upstream's never does ("The export never writes
to the library", `usb-export-pipeline.md`, *Inputs*). The share folder
beside it is read in place, for the analysis and artwork files the
selection names, and never written. The read-back proves both: the given
file's SHA-256 is the same after the call, and the share files the
selection named keep their size and modification time. Import, the one
upstream path from a stick into a library, is not in this cycle.

**The target folder.**

- *Guards*: an existing directory, not a link, outside the library's own
  folder and the installed library's, not holding either (*What the SDK
  refuses first*). The volume's identity, captured at the start and
  checked at every step and every track by the crate (`expected_volume`,
  `durable.rs:356`), so a different stick mounted at the same path stops
  the run.
- *A removable volume* (decision 4): written like any folder, as the app
  writes a stick, with the root spelling the app picks for the volume's
  file system. No eject.
- *Another writer's export* (decision 5): as the crate does. Another
  library's rbxport export is refused (upstream's own conflict); a
  rekordbox export, or this library's from another machine, is reconciled:
  its playlists not from this library kept as they are, play history and
  My Tags kept, a selected track it holds proven byte-equal and adopted,
  its two libraries disagreeing refused. The preview says which kind of
  folder it is and what it would keep before anything is written, and the
  read-back checks every playlist the folder held that the selection does
  not name is still there with the same entries.
- *The lock*: the crate holds the folder's write lock for the whole run;
  the SDK refuses a folder whose lock another writer holds rather than wait
  on it (`folder_busy`).
- *Free space*: the preview's peak (the new files, the stage, and the old
  generation kept until the new one verifies) against the folder's free
  space, before anything is written; the crate checks it again
  (`lib.rs:1332`). A folder that fills during staging fails the run and
  the stage is dropped; publication only renames.
- *Partial runs*: everything new is staged in `.rbxport-staging-*` on the
  folder, read back by the crate before anything is published, and
  dropped on a failure or a cancel; publication replaces files by renames,
  journaled in `.rbxport-publication/`, and rolls back when the published
  generation does not verify. A run killed during publication (SIGKILL,
  power) leaves the journal; the folder then holds a mixed generation until
  the next export finishes or rolls it back, which the reads report
  (`recovery_pending`) and refuse to read past. The stage of a killed run
  is removed by the next export (`remove_leftovers`, `durable.rs:1179`).
- *Recovery* (decision 10): only an export recovers, as in the app; the
  reads and the dry run never do.
- *What upstream does not claim* stays unclaimed: the set of files is not
  published atomically; FAT's two-second times can hide a same-size change
  from the crate's receipts (*3. Safety*).

**The audio files: only read.** The crate copies each source byte for byte
into the stage and never opens one for writing; conversion, the one path
that writes new audio, is not taken (decision 8). Which path is read is
decision 6: the stored path, else the first alternate that is a file, as
the app; a path that is not absolute here is never read from the working
directory (decision 11 of `more-edits.md`, applied here too). A library
file that already lives on the folder is pointed at, never copied, moved
or removed (*Music already on the device*). The read-back proves the
sources: every selected track's audio keeps its size and modification
time.

**The read-back** (step 10), each a read, in this order:

1. `verify_databases` (upstream's readers): both libraries parse and
   agree, `ok`, and its track count is the report's.
2. The selection in both libraries, read with upstream's readers
   (`Pdb::parse`, `track_rows`, `playlist_nodes`;
   `ExportLibrary::open_read_only`): every selected playlist and folder,
   by name and place in the tree, with its entries in order; every
   selected track not skipped or failed, with its title, artist, key, BPM
   and length as the selection built them; each one's audio a file of the
   source's size; its analysis files parse (`rbl-anlz`) and hold the
   library's cues (`track_extras`).
3. Every playlist the folder held before that the selection does not name
   (another writer's, a player's, `keep_unlisted`'s) still there with the
   same entries.
4. Every entry the folder held before that an export does not write keeps
   its type, size and modification time. What an export may write:
   `Contents/` audio new to the folder or owned by the previous
   manifest, `<root>/USBANLZ/`, `<root>/Artwork/`,
   `<root>/rekordbox/` (`export.pdb`, `exportExt.pdb`, `exportLibrary.db`,
   `playlists3.sync`, `playlists3Plus.sync`), `<root>/rbxport/`,
   `<root>/DEVSETTING.DAT` and the My Settings files only where there were
   none, `.rbxport-write.lock`. An entry removed must be one the previous
   manifest owned (*What is written, reused, and deleted*).
5. No `.rbxport-staging-*`, no `.rbxport-publication/`.
6. The source: the given `master.db`'s SHA-256, the selected audio files'
   and the named share files' size and modification time, as before.

The readers are the writer's family: they prove the files parse and agree
with the selection, not that a player takes them (*Risks (cycle 4)*, 1).

**What the SDK refuses first that the app never sends.**

| The input | The app | The SDK | The crate would |
|---|---|---|---|
| A folder that does not exist | refuses ("That device is no longer connected.") | `not_found` | make it (`create_dir_all`) |
| A folder that is a link (a link higher up the path is resolved for the library checks) | sends mount points only | `target_unsafe` | follow it |
| A folder inside the library's folder or the installed library's, or holding either | sends mount points only | `target_unsafe` | write beside the library |
| `/`; a folder directly under it (one component after `canonicalize`, or where one of `/`'s symlink entries resolves to); `/System/Volumes/Data`; the user's home folder or a folder above it, resolved. A device mounted directly under `/` too; a folder below any of them is fine | sends mount points only | `target_unsafe` (decision 11 of cycle 4, a marked departure: stricter) | write `Contents/` and `PIONEER/` there |
| A folder holding a symlink anywhere under it | sends mount points only | `target_unsafe`, the link named (decision 12 of cycle 4, a marked departure: stricter) | follow it: make its folders, publish, and later remove manifest-owned audio through it, outside the folder |
| A track id that is not a live track | sends tracks it shows | `not_found` | — (the app's selection leaves it off without a word) |
| A history playlist's id | not in the tree it exports from | `not_found` | — |
| `sync: None`, `cues: None`, `db_id_override`, `my_tag_master_db_id_override`, a `SourceTrack` with `device` or `fallback` filled, `root: Hidden` on a volume that is not HFS+ | never | unreachable: upstream's types are private and the mirror sets each as the app does, pinned by tests | take each |

The last row is pinned twice: a test shows the crate takes each value (an
export with `cues: None` keeps a stick's cue lists; one with `sync: None`
writes no record of the library), and a test shows the mirror never builds
one.

### rb (R9, R10)

A new command group, `usb`:

```
rb usb show   [OPTIONS] <FOLDER>                                 what the folder holds (a read)
rb usb export [OPTIONS] <FOLDER> (--playlist <ID>... | --track <ID>...)
      --playlist <ID>    a playlist or folder (rb library playlists lists the ids); repeat for more
      --track <ID>       a track in no playlist (the app's Export Track); repeat for more
      --db <PATH>, --path-map <FROM=TO>, --json
      --dry-run, --read-only
rb usb show options: --db <PATH> (to say whether the export is this library's), --verify, --json
```

- **`rb usb show`**: text, the folder's state, root, writer, whose
  library, when written, then its playlists as a tree with their entries:
  `/work/usb: rbxport export of this library, written 2026-12-10 21:04
  (PIONEER; export.pdb, exportExt.pdb, exportLibrary.db)`; `busy: another
  program is writing to it` and `needs recovery: an export was interrupted;
  the next rb usb export finishes or rolls it back` stop there (exit 1).
  `--verify` adds `verify_folder`'s answer. JSON: one line, `FolderInfo`
  (with `verify`). A read: runs in read-only mode.
- **`rb usb export`**: one SDK call. Both `--playlist` and `--track` may be
  given; at least one is (exit 2 otherwise). Ids only in this cycle.
- **`--dry-run`**: through a private copy and `preview_export`; runs in
  read-only mode and writes nothing anywhere.

  ```
  would export to /work/usb (an rbxport export of this library, written 2026-12-10 21:04):
    playlists: Warm-up (asked), Peak (held: re-exported from the library), Player set (kept: not from this library)
    tracks: 14 new, 2 changed, 30 kept, 3 removed, 2 missing
    space: 1.4 GB to copy, 210 MB freed; needs up to 1.7 GB free, 58 GB free
    missing (skipped and listed after the export, as the app's Export Playlist does):
      10023  Night Drive  /Music/Sets/night.flac  (here: /srv/music/Sets/night.flac)  in Sets / Warm-up
  ```

  `up to date: nothing would be written`; `would refuse (conflict: This
  USB belongs to a different or older unverified master library. ...)`;
  `needs recovery first: the export would finish or roll back the
  interrupted one, then export; no estimate until then`. JSON: rb's
  dry-run shape, the SDK's `ExportPreview`.
- **Progress**, on stderr: on a terminal, one line redrawn at most every
  100 ms (the app's throttle): `copying 12/37  Night Drive  45 MB/s`;
  otherwise one line per stage. Never on stdout, so `--json` output is the
  outcome alone.
- **Ctrl-C**: while the export runs, rb sets the terminal guard's signal
  handlers without raw mode (SIGINT, SIGTERM, SIGHUP, SIGQUIT each only
  set a flag; Ctrl-C reaches rb as SIGINT), and the SDK's `cancelled` reads
  that flag. The first one: `rb: stopping; the folder keeps its previous
  export` while `can_cancel`, else `rb: publishing cannot be stopped; it
  finishes in a moment`. More signals change nothing. Once the call
  returns, the handlers go and the default action is back. SIGKILL leaves
  the stage or the journal; the next export clears or recovers it, and
  `rb usb show` says so meanwhile.
- **Text after**: `/work/usb: exported 3 playlists, 37 tracks (12 copied,
  25 already there, 2 removed), 1.2 GB in 2:41; read back`; `/work/usb: up
  to date, nothing written`; then each skipped (missing audio), failed or
  warned track on stderr, the skipped ones as a list with each track's id,
  title and path (decision 6, corrected 2026-12-12). `cancelled: nothing
  published; the folder keeps its previous export`. JSON: one line, the
  SDK's `ExportOutcome`.
- **No `--force`, no question** (decision 9): the one program check is
  rekordbox, which nothing lifts, as in the app. Missing audio asks
  nothing either: it is skipped and listed, as the app's Export Playlist
  and Track do (decision 6, corrected 2026-12-12), so rb asks nothing
  without `-i` or `--force` (README, *Interactive use*).
- **Read-only mode**: `rb usb export` without `--dry-run` is exit 2 before
  anything is opened, naming every lock, as every write. rb's write-surface
  allowlist gains `export_to_folder`, run only with a `WriteGrant`.

| Exit | `usb show` | `usb export` | `usb export --dry-run` |
|---|---|---|---|
| 0 | read, with an export or empty | exported, or up to date; every selected track on the folder but the skipped ones (missing audio, listed) | would export, or up to date |
| 1 | busy, needs recovery, unreadable; `--verify` not `ok` | refused (any reason), cancelled, failed; exported with a track failed (the rest exported, listed) | would refuse; needs recovery first |
| 2 | usage | usage: no `--playlist` and no `--track`, a path-like id, a malformed `--path-map`, no library given; a config error; read-only mode | usage |

### What each call may change (cycle 4)

| Call | May change | Must not change |
|---|---|---|
| `read_folder`, `verify_folder`, `preview_export` | nothing (the lease is a `flock` on an existing lock file, never made) | the folder, the library, the share folder, every audio file |
| `export_to_folder` | in the folder: what *The read-back*, 4 lists; `.rbxport-write.lock`; while it runs, `.rbxport-staging-*` and `.rbxport-publication/`; with a pending journal, what recovery restores and `<root>/rbxport/recovered-<ms>/` | the library given and its share folder; every source audio file; in the folder, every other entry, and every playlist not from this library |

### Tests (cycle 4)

Every test runs under `RBXPORT_TEST=1`, reaches nothing outside its temp
folders, and uses a temporary folder as the stick, as every upstream
export test does. The crate copies My Settings from this machine's
rekordbox settings folder (`lib.rs:2119`): the Makefile's line for the
`usb` tests sets `HOME` and `XDG_CONFIG_HOME` to an empty temp folder, and
each test asserts `rbl_core::paths::rekordbox_settings_dir()` is `None`
before it exports.

| What | How |
|---|---|
| Fixtures | a fixture library from upstream's builder (`testing`), with tracks added by `add_track` from generated audio (real analysis files), a playlist tree with a folder, a nested empty folder and an intelligent playlist, My Tags, hot and memory cues (`edit_cue`), and a track whose `FolderPath` is gone but whose `OrgFolderPath` is a file; a second library with another `DBID` |
| The selection | the app's cases (`src-tauri/tests/commands.rs` and `commands.rs`'s own tests): a folder brings every playlist under it, its empty folders and its ancestors; the tree's order; an intelligent playlist as its rule admits; a track in two playlists built once; Export Track's loose tracks; `held_on_stick`'s older-record case (`:5821`); each `SourceTrack` field against the index and `track_extras` |
| The preview | an empty folder, the same request again after an export (`up_to_date`), a held playlist with a track taken out (`tracks_removed`), a missing source, a pending journal (`would_recover_first`), another library's export (`would_refuse`, upstream's message); no inotify event in the folder or the library |
| The write | a first export read back; the same again (`up_to_date`, nothing written); a second playlist (the first re-exported); Export Track; a track taken out of a held playlist (its audio removed); missing audio skipped and reported, and a track whose stored path is not absolute here never handed to upstream with it; a folder holding a library file (pointed at, not copied) |
| Refusals | each row of *What the SDK refuses first*, each with the folder's listing and the library's SHA-256 unchanged and no folder or lock file made; `folder_busy` with a lease held by the test; `app_running` through the process stand-in; `no_space` with a stand-in for free space; every `conflict` reached through the preview, with nothing made |
| Another writer | a "rekordbox stick" made as upstream makes one (`rekordbox_stick.rs`: an export, its manifest removed): adopted tracks, its playlists kept, the read-back's kept-playlist check; another library's rbxport export refused; two libraries that disagree refused |
| Cancel | `cancelled` returning true after the first `copying` event: `cancelled`, no stage left, the folder as before (on a fresh folder, the crate's empty folders and lock file only) |
| Interrupted | a child process (the test binary run again on one ignored test) aborts in its progress callback at `publishing`: the reads answer `recovery_pending`, the preview `would_recover_first`, the next export `recovered: true` and reads back. **As built (S17)**: upstream's journal does not exist yet at the `publishing` event (publication starts after it; `tests/usb_upstream_pins.rs` pins this), so an abort there leaves only the stage, which the next export removes; the journal case aborts at `finalizing`, the first event after the publication is committed. Both are tested; the folder reads come with S18 |
| Read-back | each check made to fail on purpose (a file changed beside the export between the call and the read-back, through a test hook): `failed`, `read_back` naming it |
| Upstream pins | the crate takes `cues: None`, `sync: None`, the overrides; it makes folders before its first refusal; it maps a failure to `Cancelled` once the flag is set; `plan::preview` refuses a pending journal with its message; each pinned `Conflict` message. The nightly canary runs them with `write` |
| JSON | `tests/schema_usb.rs`: `FolderInfo`, `FolderVerify`, `ExportPreview`, every `ExportOutcome` status |
| macOS | on the on-demand macOS run only (skipped elsewhere): a FAT32 disk image the test makes and attaches (`hdiutil`, as upstream's `removable_media.rs`), exported to and read back, and the root spelling on an HFS+ image (`.PIONEER`) |
| rb | `usb_show_cli.rs` and `usb_export_cli.rs` (every exit code, the dry runs, the skipped list, `--json`, the progress lines when stderr is not a terminal, SIGINT to the child during `copying`: `cancelled`, exit 1, the folder as before); read-only refusal before anything is opened (`read_only_cli.rs`, `read_only_no_write_events.rs`) |

What cannot be tested here: **a player** (no stick written by upstream's
pipeline has been loaded on a physical player; the operator's check is in
*Test copies*); **FAT32 and exFAT on Linux** (upstream tests filesystem
images on macOS only, and the SDK's Linux gate cannot attach one without
privileges: a stick formatted FAT32 and written from Linux is untested by
both); **a stick pulled for real**; HFS+ beyond the macOS image.

### Test copies and the end-to-end flow (cycle 4)

The rules stay: every write goes to a working copy under the test-copy
root, now with a USB folder inside it; nothing reads or writes the live
library or a mounted device. What the flow gains (S19):

- **The dev tool** (`tools/rbx-addtrack`): `usb-show --folder <dir> [--db
  <file>]`, `usb-verify --folder <dir>`, `usb-preview --db <file> --folder
  <dir> [--playlist <id>]... [--track <id>]...`, `usb-export` (the same,
  with `--cancel-after <events>` and `--abort-at
  <stage>`, which aborts the process in its progress callback), and
  `usb-list --folder <dir>` (every entry with its type, size, time and
  SHA-256, for the flow's diffs). Every input a flag; JSON on stdout; exit
  0, 1, 2 or 30.
- **`.rbx-work`**: the part `usb/` (a plain folder that resolves to
  itself), the state `exporting`, the count `usb_exports`.
- **`usb.sh --work <dir> --tool <path>`**: on a working copy with added
  tracks and playlists (after `playlist.sh` and `cues.sh`), each step with
  `usb/` listed before and after, the copy's `master.db` SHA-256 checked
  unchanged after every step:
  1. **An empty folder**: `usb-show`, the dry run, an export of one
     playlist, `usb-verify`.
  2. **The same again**: up to date, nothing written.
  3. **A second playlist**: the first re-exported.
  4. **Export Track**: a loose track.
  5. **A track taken out** of the first playlist in the copy
     (`edit_playlist`), then an export: its audio removed.
  6. **Cancel** after a few events: the folder as before.
  7. **Interrupted**: `--abort-at publishing`; `usb-show` says it needs
     recovery; the next export recovers and reads back.
  8. **Refusals** that change nothing: a folder that is a link, the copy's
     own `library/` as the folder, a playlist id not in the library.
  9. **Missing audio**: a track whose file is moved away, then an export:
     skipped and listed, the rest exported.

  Writes `reports/usb-report.json` and `.txt`. Exit 1 on any mismatch.
- **A copy of a real stick**: `take-stick.sh --from <folder> --name
  <name>` copies a stick's folder (its hidden files included) into
  `<root>/sticks/<name>/`, read-only, with its listing and SHA-256s, as
  `take-base.sh` takes a library; `usb.sh --stick <name>` runs steps 1 to
  5 on a working copy of it, so the reconciliation meets what rekordbox and
  a player really wrote. The operator takes the copy; no script reads a
  mounted device.
- **The player check**: `pack.sh` packs a working copy's `usb/` as well;
  the operator writes it, or exports with `rb usb export` (decision 4),
  to a stick set aside for testing and loads it on a player they own.
- **The flow** (`tools/rbx-addtrack/tests/acceptance.rs`): `usb.sh`
  between `cues.sh` and `delete.sh`; the final `diff` against the base
  allows no change to the library for these steps.
- `library-edits.md` (*Test copies*) and the new `usb-export.md` say all
  of it.

### Risks (cycle 4)

1. **No player has loaded a stick written by upstream's pipeline.** The
   format rests on upstream's emulator runs; the SDK's read-back uses the
   writer's own readers. The operator's player check (*Test copies*) is
   the first.
2. **The selection is app code mirrored.** About 300 lines restated, not
   called: a wrong field lands on a stick and a player without a check
   failing. Mitigation: the app's own test cases, each field compared with
   the index and `track_extras`, and the bump check's re-read of
   `commands.rs`, `device_settings.rs` and `preferences.ts`.
3. **Another writer's export is rewritten** (decision 5 (a)). Upstream has
   had most of its fixes here (`usb-export-pipeline.md`, *Safeguards from
   earlier fixes*). The crate verifies before it finalizes; the SDK's
   read-back of the kept playlists comes after, when the old generation is
   gone: it reports, it cannot roll back. The dry run says what would be
   kept, and `take-stick.sh` lets a real stick be tried on a copy first.
4. **FAT32 and exFAT written from Linux are untested** by upstream and the
   SDK (*Tests*): volume identity, the lock, renames and times on a `vfat`
   mount meet code that has only run on macOS images and Windows.
5. **The hidden input**: the crate copies My Settings from this machine's
   rekordbox settings folder when there is one (`lib.rs:2119`); on a
   machine with rekordbox, a folder gets the DJ's settings, as the app's
   stick would.
6. **Long runs**: a first export of a large selection takes many minutes;
   SIGKILL or a power cut mid-publication leaves a mixed generation until
   the next export.
7. **The stored paths** (decision 6 (a)): on a machine where the library's
   paths do not resolve, every track is missing: each is skipped, left out
   of its playlists and reported (decision 6, corrected 2026-12-12); the dry
   run says so first, naming each track's local path.

### Chosen for cycle 4

Not operator decisions; each follows from the rules above, and the
operator may change any before its slice starts.

| Question | Choice | Why |
|---|---|---|
| The call's shape | One write, `export_to_folder`, and three reads | One guard, one read-back, one write-site file |
| Upstream's types | Private; the caller gives ids | Nothing the app never sends can reach the crate (*What the SDK refuses first*) |
| Several playlists in one call | Taken: the held playlists, then each asked one | The app's Export Playlist takes one; several are what its runs one after another leave on the stick, in one publication |
| `--playlist` and `--track` together | Taken | Export Playlist then Export Track, as above |
| "Delete music not in any playlist" | Off, the app's default; no option in this cycle | Off keeps loose tracks; on is the app's preference, taken later if wanted |
| The preview before the call | Always (step 6) | Refusals before the crate makes a folder or a lock file; the app's Sync Manager estimates first too |
| A folder another writer holds | `folder_busy`, through upstream's non-waiting lease | The app's own refusal of a second export to a device, across processes; the crate would wait |
| `cancelled` and `can_cancel` | Upstream's closure; the app's `can_cancel` rule in the progress | As the crate and the app |
| Missing audio | Skipped and reported (the outcome's `skipped`; rb lists them); the preview lists them first (`missing`) | Decision 6, corrected 2026-12-12: the app's Export Playlist and Track run no preflight and the crate skips and reports; the Sync Manager's preflight (`validate_export_files`) is not one of the commands taken |
| The error words | The app's, for a full folder, a drive error, a folder gone | Mirror |
| Eject, keep-awake, several sticks at once | Not taken | App code around the call; a command-line user ejects and keeps the machine awake with the system's tools |
| A new JSON surface | `USB_SCHEMA_VERSION` 1 | An export is not a library edit |
| rb's `usb` group, ids only | `rb usb show`, `rb usb export` | `rb library ...` reads and writes the library; this writes a folder |

### Decisions (cycle 4)

Decisions 2 to 10 were the operator's, recorded 2026-12-09 and 2026-12-10
with the options they were chosen from in *Decisions recorded*
(*Operator, cycle 4*), each as the plan recommended and each the mirror
of rbxport's app: the app's whole selection (2); Export Playlist, Folder
and Track, SYNC later (3); any folder, a mounted stick included, no eject
(4); another writer's export as the crate takes it (5); the stored path
(6); the app's default stick settings (7); the app's default formats (8);
only the rekordbox app refuses, nothing lifts it (9); recovery only
through an export (10). Decisions 11 to 13 were the operator's on
2026-12-13. Five **marked departures** stand: decision 11 of
`more-edits.md` carried into 6 (a stored path not absolute here is
missing), the per-call preparation cache of 8, 11 (the root, its direct
children, the home folder and those above it refused), 12 (a folder
holding a symlink refused) and 13 (no failure after publication starts
hidden as a cancel).

### Slices (cycle 4)

SDK slices merge into `main` after review, each with targeted checks. rb
slices go on rb-cli's branch `chore/rbx-sdk-v0.14.0` as a draft PR, pinned
by `rev` to the SDK's `main` and moved forward as SDK slices merge
(`releasing.md`, *Development cycles*). Each slice's PR says which checks
ran. The riskiest first: the selection, then the write.

#### S16: the selection and the preview (SDK)

Branch `feat/usb-selection`. Agent: **`builder-deep`**: the cycle's mirror
of app code. Review: full, though it writes nothing: the write rests on it.
The new upstream crates (`rbl-export`, `rbl-pdb`, `rbl-onelibrary`,
`rbl-devices`) behind `rekordbox`, `cargo tree -d` clean and
`check-default-tree.sh` unchanged; the selection mirror with its sources;
`ExportRequest`, `ExportPreview`, `LibraryCopy::preview_export`; the
missing list; `USB_SCHEMA_VERSION`; the fixtures; `usb-export.md`
(*Selection*, *Preview*), `json-shape.md` (*USB*), `upstream-tracking.md`
(*App rules the SDK restates*).

Checks: `cargo fmt --check`; clippy for the `rekordbox` build;
`RBXPORT_TEST=1 cargo test --locked -p rbx-sdk --features rbx-sdk/rekordbox,rbx-sdk/test-support --test usb_selection --test usb_preview --test usb_preview_no_events --test schema_usb`;
`scripts/check-default-tree.sh`.

#### S17: `export_to_folder` (SDK)

Branch `feat/usb-export`, after S16. Agent: **`builder-deep`**: a new kind
of target, recovery, cancel and the read-back. Review: full.
`export_to_folder`, `ExportToFolderOptions`, `ExportOutcome`,
`ExportProgress`; the steps; the refusals and the pinned conflicts; the
cancel, interrupted and read-back tests; `usb/export.rs` (`[write]`), the
write-surface rule for upstream's export writes, the probe, the access
tests; the macOS image test; `usb-export.md` (*The write*), `access.md`,
`json-shape.md`, README.

Checks: fmt; clippy with and without `write`;
`RBXPORT_TEST=1 cargo test --locked -p rbx-sdk --features rbx-sdk/rekordbox,rbx-sdk/test-support,rbx-sdk/write --test usb_export --test usb_export_refusals --test usb_export_no_events --test usb_upstream_pins --test write_access --test write_access_no_events --test schema_usb`
(the Makefile's line with `HOME` and `XDG_CONFIG_HOME` empty);
`scripts/check-write-api.sh`; `scripts/check-write-surface.py`.

#### S18: the folder reads (SDK)

Branch `feat/usb-reads`, after S17. Agent: `builder`. Review: short
(reads through upstream's readers, the lease that never waits).
`read_folder`, `FolderInfo`, `verify_folder`, `FolderVerify`; their tests
(each state, both roots, the libraries disagreeing, no event in the
folder); `usb-export.md` (*Reads*).

Checks: as S16, with `--test usb_reads --test usb_reads_no_events`.

**As built (S18)**: the API as above; the JSON gained, additively, what
the reads needed to say (`usb-export.md`, *Reads*; `json-shape.md`,
*Folder info*, *Folder verify*). `FolderInfo` has `unreadable` (upstream's
reader's message when the libraries cannot be read: both roots, a file
that does not parse; rb's "unreadable"), `libraries` and `tracks` `null`
when the folder was not read, `db_id` a decimal string, and `selected` and
`automatic` `null` without a library (the app's rules need one);
`playlists` holds folders too, depth first. `FolderVerify` has
`schema_version`, `folder` and `state` (a busy folder and one with a
pending journal are not verified); `verify_databases` reads no audio and
no analysis file, so `audio_present` and `missing_audio` are the SDK's own
check of each track's audio on the folder, and `analysis_present`,
`hot_cues` and `memory_cues` are `null`. The write's folder checks are not
made by the reads: nothing is written.

#### S19: tooling and the end-to-end flow (SDK)

Branch `feat/usb-tooling`, after S18. Agent: `builder`. Review: short
(test tooling; no library code). The dev tool's `usb-*` commands,
`usb.sh`, `take-stick.sh`, the marker, `pack.sh`, the flow, the canary's
`write` test line, `library-edits.md` (*Test copies*).

Checks: `cargo clippy --locked --all-targets -p rbx-addtrack -- -D warnings`;
`RBXPORT_TEST=1 cargo test --locked -p rbx-addtrack`; `scripts/tests/run.sh`.

**As built (S19)**: as above, with these differences, each said in
`library-edits.md` (*Test copies*):

- **`usb.sh` makes its own tracks and playlists.** An export reads each
  track's audio from its stored path (decision 6), and no track a working
  copy has after `cues.sh` has one here (the base's name files that do not
  exist, `add.sh`'s are stored under its library prefix), so the script
  adds eight short click tracks with no path map (as `reload.sh` adds its
  two) and makes a folder with two playlists and two more at the top. These
  are library changes, counted in the marker (`adds`, `playlists`), and so
  is step 5's track taken out; the copy's `master.db` SHA-256 is checked
  against the recorded one after every step, so no export changes it. The
  flow's final `diff` allows usb.sh's tracks, their key rows, its playlists
  and entries, and nothing an export would write.
- **Step 7 ends a run at `publishing` and one at `finalizing`.** As S17
  found, upstream's journal does not exist yet at `publishing`, so a run
  ended there leaves only its stage (`usb-show` says `export`); the run
  ended at `finalizing` leaves the journal, and then `usb-show` says
  `recovery_pending`, the dry run `would_recover_first`, and the next export
  recovers and reads back.
- **`--abort-at` ends the process with `std::process::exit`**, at once in
  the progress callback (no destructor or clean-up runs, as a kill leaves
  it; exit 2 with `aborted_at`), rather than `abort()`, which would hand a
  core to the system's crash handler.
- **`take-stick.sh` keeps the copy in `sticks/<name>/folder/`**, with
  `stick.json` and `SHA256SUMS` beside it, so the folder holds only the
  stick's files. It refuses a folder holding a link, a FIFO or a device,
  and one that holds the test-copy root.
- **`pack.sh` refuses a copy `usb.sh` exported** (`usb_exports`, its first
  report), as every count before it, and packs a `usb/` that holds an export
  made by hand (*The player check*).
- **The canary** runs the USB tests as a second `write` line, with `HOME`
  and `XDG_CONFIG_HOME` an empty folder and `RBX_SDK_USB_TESTS=1`, so the
  first line's environment is unchanged.

#### R9: `rb usb export` (rb-cli)

After S16 and S17 (the pin moved past them). Review: full. The `usb` group,
`export` with its dry run, the skipped list, the progress line, the signal
flags around the call, the outcome text and JSON, the exit codes, README
(*Usage: `rb usb export`*), the allowlist entry.

Checks: `cargo fmt --check`; `cargo clippy --locked --all-targets -- -D warnings`;
`RBXPORT_TEST=1 cargo test --locked --test usb_export_cli --test read_only_cli --test read_only_no_write_events`;
`scripts/check-write-surface.py`.

#### R10: `rb usb show` (rb-cli)

After S18. Review: short. `show`, `--verify`, `--db`, text and JSON, the
exit codes, README.

Checks: as R9, with `--test usb_show_cli`.

#### End of cycle 4

1. **Nits**: the cycle's review nits, one cleanup PR per repo (short
   review), before the version PRs.
2. The SDK version PR, `0.14.0`: its `make check` is the cycle's one full
   SDK gate. **The on-demand macOS run is needed**: the cycle changes the
   program check a write meets (decision 9), adds `rbl-devices` (which has a macOS
   half, through Disk Arbitration), and the macOS image test
   runs only there; the workflow's `TESTS` gains `usb_export` and
   `usb_reads`. Then `make release-tag VERSION=0.14.0`.
3. On `chore/rbx-sdk-v0.14.0`: the pin moved to `tag = "v0.14.0"`, the
   lockfile updated, rb-cli's version `0.16.0`, its `make check` once; the
   PR is marked ready.
4. `make bump-consumers TAG=v0.14.0`: rb-cli is reported `PR-OPEN` and left
   alone.
5. Review and merge rb-cli's PR; tag `v0.16.0`.
6. The operator's player check (*Test copies*), after the release: a stick
   written from a test copy, loaded on a player.

#### Order (cycle 4)

```
SDK main:      S16 selection, preview ──> S17 export_to_folder ──> S18 folder reads ──> S19 tooling, flow
                                              │                        │
rb-cli branch:                                R9 (S16, S17)            R10 (S18)            (pinned by rev)

end of cycle:  nits ──> SDK 0.14.0 (full gate, macOS run, tag) ──> rb-cli 0.16.0 (pin the tag, full gate, tag)
```

R9 can start on S17's merge commit while S18 is built.

## Decisions recorded

### Operator, the survey (2026-12-09)

| # | Question | Decision |
|---|---|---|
| 1 | Take export, and when | **(a) After cues**: cycle 3 is cues as planned (`more-edits.md`, *Cycle 3 (planned): cues*); USB export to a folder (E1) becomes cycle 4. Not taken: (b) before cues; (c) not now. Decisions 2 to 9 stay open until cycle 4 is planned; 5(b) and 6(b), as recommended, are marked departures from rbxport's app and go to the operator as such. |

### Operator, cycle 4 (2026-12-09 and 2026-12-10)

Decisions 2 to 10, each as the plan recommended and each the mirror of
rbxport's app. Two parts are **marked departures**, by the operator's
choice: decision 11 of `more-edits.md` carried into 6, and the per-call
cache of 8.

| # | Question | Decision |
|---|---|---|
| 2 | How much of the app's selection the SDK mirrors | **(a) All of it for the commands taken**: `ExportSelection`, `held_on_stick`, `for_stick`, `track_export_selection` and the missing preflight (`src-tauri/src/commands.rs`), their sources named and re-read at each upstream bump. Not taken: (b) only `from_playlists_and_tracks`, the held playlists left as the folder has them (a departure: the app's Export Playlist refreshes them); (c) upstream's types public and the caller building them (rb holding the mirror). |
| 3 | Which of the app's export commands | **(a) Export Playlist, Export Folder and Export Track** (additive, `keep_unlisted`); SYNC in a later cycle. Not taken: (b) these and SYNC (`rb usb sync`) now; (c) SYNC only. None departs. |
| 4 | Where rb writes | **(a) Any folder, a mounted stick included**, with the app's guards: the volume's identity captured and checked through the run, the root spelling from the volume's file system as the app picks it; no eject. Not taken: (b) a folder only, a volume's mount point refused (a departure, stricter); (c) a listed volume only, with eject. |
| 5 | A folder that holds another writer's export | **(a) As the crate**: another library's rbxport export refused (upstream's conflict); a rekordbox export, or this library's from elsewhere, reconciled (its playlists kept, its byte-equal tracks adopted, disagreeing libraries refused); the dry run names the kind of folder, the read-back checks the kept playlists. Not taken: (b) any folder without this library's rbxport manifest refused before anything is written (a departure, stricter). |
| 6 | Where each track's audio is read from | **(a) As the app** (`source_audio`): the stored `FolderPath`, else the first alternate that is a file; a missing track listed by the dry run and refused or skipped per `skip_missing`; the path map only names the local path. With **decision 11 of `more-edits.md` carried over, a marked departure already taken for Reload Tag**: a stored path that is not absolute here is missing, never read from the working directory. Not taken: (b) the path map's local path (a departure); (c) the whole call refused when any track is missing (a departure). **Corrected 2026-12-12**: this was put to the operator on a wrong premise, that the app's Export Playlist and Track check for missing audio first and ask (the "Keep available copies and sync" question belongs to the Sync Manager's preflight, `validate_export_files`, `commands.rs:1465`, only). The operator then chose skip-and-report, as the app's Export Playlist and Track do: no `missing_audio` refusal and no `skip_missing` option; the write goes ahead and reports the skipped tracks; the preview's `missing` stays, as information the dry run shows beforehand. |
| 7 | What a folder gets besides the library | **(a) As the app with its default preferences**: a `DEVSETTING.DAT` from the DJ System defaults (3Band, Center, Half, Classic) on a folder with none; the reference menu rows; My Settings as the crate copies them; no options this cycle. Not taken: (b) the four DJ System choices as options (an addition, not a departure); (c) the crate alone, no `DEVSETTING.DAT` (a departure). |
| 8 | Formats, and upstream's preparation cache | **(a) The app's defaults**: both libraries, analysis, artwork; audio copied as it is; no Maximum CDJ compatibility, no XDJ-R1, no Verify all files. A preparation cache in the call's private temp folder, removed when the call returns: **a marked small departure**, since the app keeps its cache between runs (up to 8 GiB); the stick gets the same bytes. Not taken: (b) with Maximum CDJ compatibility; (c) with XDJ-R1 as well. |
| 9 | Which programs refuse a write to the folder | **(b) As the app**: only the rekordbox app refuses ("Quit rekordbox before syncing this USB."), checked at the start and again before the call, and nothing lifts it; rb's `usb export` takes no `--force`. Not taken: (a) the SDK's tier 2 with its override (a departure: stricter, and an override the app lacks); (c) (b) with an override (a departure). |
| 10 | Recovering an interrupted export | **(a) As the app**: only an export recovers; the reads, the dry run and read-only mode report a pending journal and stop. Not taken: (b) a call of its own and `rb usb recover` (a departure). |

### Operator, cycle 4 (2026-12-13)

| # | Question | Decision |
|---|---|---|
| 11 | Folders an export must never be given | **A marked departure, stricter than the app.** Refuse as `target_unsafe` when the target, after `canonicalize`, is: (1) `/`; (2) any folder directly under `/`: the canonical target has exactly one component, or equals the canonical form of one of `/`'s entries that is a symlink (`read_dir("/")`, resolving only the symlink entries: `/bin` to `/usr/bin`, macOS's `/tmp`, `/var`, `/etc` to `/private/...`, `/home` to `/var/home`); (3) the user's home folder or any folder above it, canonical, the home from `HOME` else the user database (`dirs::home_dir`), every folder refused when neither gives one; and macOS's `/System/Volumes/Data` explicitly. Everything else is allowed: a stick's mount under `/media/...` or `/Volumes/<name>`, a test folder under `/tmp/...`. A device mounted directly under `/` is refused too (give a folder on it), which the message and the docs say. The app is given only the mount points it lists, so it never meets such a folder; the SDK takes any folder (decision 4), where an export would write `Contents/`, `PIONEER/` and its lock file at the top. In the folder check the preview and the write share (`usb/folder.rs`, `system_folder`), tested on paths alone (no test points an export at such a folder) and through the write on the home folder (an empty temp folder under `make test-usb`). The rule replaced a first list of named folders after review. |
| 12 | A folder holding a symlink | **A marked departure, stricter than the app**: refuse as `target_unsafe`, naming the link, a folder with a symlink anywhere under it. Upstream follows links under its destination (`create_dir_all` of `Contents/`, the publication's renames, the removal of manifest-owned audio, the lock file's open), so a `Contents` link to a music folder would make an export write, and a later one delete, outside the folder. The folder is listed (as the read-back lists it: nothing followed) in the folder check, after every check that needs no listing, and the listing taken under the lease just before the call is checked again. |
| 13 | A cancel at the end of an export | **A marked departure, more honest than the app**: a cancel must not hide a failure after publication starts. Upstream maps any error to `Cancelled` when the flag is set as it returns (`lib.rs:1219`); its last cancel check is before `publishing` (`lib.rs:2287`), so a failure of the commit, the published generation's check, the seal, `finalize`, `check_root` or the clean-up after it would read as a cancel. The SDK latches at upstream's `publishing` event and from then on answers upstream's cancel with false, so the real error reaches its failure mapping. Tested with the flag set at `publishing` and the publication made to fail (a read-only `rekordbox/`): `failed`, not `cancelled`. |

## Not covered

- **Import** (cues, grids, history, ratings from a stick into the library):
  app code that writes `master.db` (`usb_import.rs:149`).
- **A stick's own playlists** edited on the stick (`device_library::apply`),
  grid edits on a stick (`device-grid-edits.md`), the jog-display image,
  formatting a drive.
- **LINK export** (`rbl-dbserver`, `rbl-nfs`), a different feature.
