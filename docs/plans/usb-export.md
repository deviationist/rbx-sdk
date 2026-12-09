# USB export: a survey

Status: **a survey; decision 1 taken (after cues), decisions 2 to 8 open
until cycle 4 is planned.** Decision 9 was added with decision 1 and is open
too. Written 2026-12-09, to weigh USB export against the planned cues cycle
(`more-edits.md`, *Cycle 3 (planned): cues*); decision 1 recorded 2026-12-09
(*Decisions recorded*): cycle 3 is cues as planned, and export to a folder
(E1) becomes cycle 4. Base branch: `main`. Slug: `usb-export`. Nothing
beyond decision 1 is planned until the operator takes it; every other
recommendation below is one option among those listed.

Upstream is read at the pinned tag, `v1.11.0`; every upstream `file:line`
below is there. `lib.rs` alone means `crates/rbl-export/src/lib.rs`, and
`commands.rs` means `src-tauri/src/commands.rs`. SDK `file:line`s are `main`
at `18f1d15` (`0.12.0`).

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

## 6. Open decisions

Decision 1 is taken (*Decisions recorded*); 2 to 9 are open until cycle 4
is planned. Two of the recommendations, 5(b) and 6(b), would be **marked
departures from rbxport's app** and are to be put to the operator as such,
not taken as the default.

### 1. Take export, and when (taken: (a), 2026-12-09)

- **(a) After cues**: cycle 3 as planned, then E1 as cycle 4.
- (b) Before cues: E1 as cycle 3, cues after.
- (c) Not now: a *Further items* entry in `more-edits.md`, this survey kept
  as its reference.

Recommendation: **(a)**. Cues fit the pattern already built and close the
plan's last cycle; export is larger and opens a new target.

### 2. How the SDK gets upstream's `SourceTrack`s

- **(a) Mirror the app's selection** (`ExportSelection`,
  `commands.rs:1912`) in the SDK, from the same crate reads, marked as app
  code mirrored, with tests that pin it to upstream's fixture behaviour.
- (b) Expose upstream's types and let the caller build them: the SDK
  wraps only `export_cancellable`; rb would then hold the mirror.
- (c) Take only what the crate offers whole: folder reads and the read-back,
  no export.

Recommendation: **(a)**. The SDK already reads the same index and
`master.db`; keeping the mirror in one place keeps rb a thin consumer.

### 3. Which of upstream's modes

- (a) SYNC only: the folder holds exactly the selection; playlists and the
  audio this export wrote for them are taken off when no longer selected.
- **(b) Export Playlist, Folder and Track only** (`keep_unlisted`): adds,
  never takes off what an earlier export put there; a fresh write in an
  empty folder, a sync in a folder this library's export wrote.
- (c) Both, as two rb commands.

Recommendation: **(b)** for E1, (c) in E2. The additive mode removes only
audio this export wrote for tracks no longer in any playlist it holds;
SYNC also takes whole playlists off, the riskier of the two.

### 4. Where rb writes

- **(a) A folder only**: rb refuses a target that is the mount of a
  removable volume (`rbl_devices::list`); the user copies the folder to a
  stick themselves.
- (b) Any folder, a mounted stick included, with upstream's volume identity
  and the rekordbox check; no eject.
- (c) A mounted stick only, chosen from `rbl_devices::list`, with eject
  after a clean run, as the app's Sync Manager.

Recommendation: **(a)** for E1, then (b) once a stick written from a folder
has played on a player. The copy step of (a) is outside upstream's
journal, so a stick filled that way should be an empty one each time.

### 5. A folder that holds another writer's export

- (a) As upstream: another library's manifest is refused (upstream's own
  conflict, `snapshot.rs:301`); a rekordbox export is reconciled, its
  playlists and tracks carried, its byte-equal tracks adopted.
- **(b) Stricter, a marked departure from rbxport's app**: refuse any folder holding a library
  that has no manifest of this library (a rekordbox export, an empty-
  manifest stick, another library), before anything is written; accept an
  empty folder and one this library's export wrote.
- (c) As (b), and also refuse a folder this library's export wrote from
  another program (rbxport on another machine), by a marker of the SDK's
  own.

Recommendation: **(b)** for E1, (a) considered in E2 with its own tests
against `rekordbox_stick.rs`'s shapes. (c) needs a file upstream does not
write.

### 6. Where each track's audio is read from

- (a) The stored path, as rbxport's app (`source_audio`,
  `commands.rs:2711`): export works only where the library's paths resolve.
- **(b) The path map's local path** (`PathMap::map_path`,
  `crates/rbx-sdk/src/path_map.rs:290`), **a marked departure from
  rbxport's app**; a track
  whose file is not there is reported in the dry run and skipped by the
  write, as upstream skips a missing source.
- (c) As (b), but the whole call refused when any selected track's file is
  missing.

Recommendation: **(b)**, with rb's dry run listing the missing tracks and
the write asking before it goes on, as the app's preflight does
(`missing-export-context.md`).

### 7. What a folder gets besides the library

- **(a) What the crate writes on its own**: the crate's reference settings
  rows, no `DEVSETTING.DAT`, My Settings only from this machine's rekordbox
  settings folder when one exists; documented, and kept absent in tests.
- (b) As (a), and the SDK refuses to run while that settings folder exists,
  so no file from this machine reaches a stick unasked.
- (c) Stick defaults as an option (the app's DJ System choices:
  `defaults`, and a `DEVSETTING.DAT` the SDK builds from them).

Recommendation: **(a)**. (c) means mirroring `device_settings.rs` as well.

### 8. Formats

- **(a) What upstream always writes**: both libraries, analysis, artwork;
  audio copied as it is; no conversion, no XDJ-R1.
- (b) (a) plus Maximum CDJ compatibility (WAV, AIFF or MP3), converting in
  the folder's stage, no cache on the machine.
- (c) (b) plus XDJ-R1 support.

Recommendation: **(a)** for E1. Conversion is upstream's own and well
tested, but it is the longest part of a run; the XDJ-R1 library is
experimental upstream.

### 9. Which programs refuse a write to the folder

The SDK's write checks (tier 2, `apps_running`) refuse while rekordbox, its
agent or rbxport runs. Upstream's app checks only for the rekordbox app
before a USB write (`is_rekordbox_app_running`,
`crates/rbl-db/src/lib.rs:229`, used at `commands.rs:2211` and `:2572`):
rekordbox rewrote a stick's databases within a minute of seeing it, while
the agent changed no file on a stick (`usb-export-pipeline.md`,
*rekordbox-running checks*).

- **(a) The SDK's tier 2 as it is**: rekordbox, its agent and rbxport
  refuse, with `override_write_checks` as today. Stricter than rbxport's
  app, **a marked departure**.
- (b) As rbxport's app: only the rekordbox app refuses a write to the
  folder; the agent and rbxport do not (the crate's own lock already stops
  a second rbxport writer on the same folder).
- (c) As (b), plus rbxport, since a running rbxport may start its own
  export to the same stick.

Recommendation: **(a)**, one check for every SDK write, put to the operator
as a departure. The cost is a refusal (or `--force`) while the agent runs,
which on a machine with rekordbox installed is most of the time.

## Decisions recorded

### Operator (2026-12-09)

| # | Question | Decision |
|---|---|---|
| 1 | Take export, and when | **(a) After cues**: cycle 3 is cues as planned (`more-edits.md`, *Cycle 3 (planned): cues*); USB export to a folder (E1) becomes cycle 4. Not taken: (b) before cues; (c) not now. Decisions 2 to 9 stay open until cycle 4 is planned; 5(b) and 6(b), as recommended, are marked departures from rbxport's app and go to the operator as such. |

## Not covered

- **Import** (cues, grids, history, ratings from a stick into the library):
  app code that writes `master.db` (`usb_import.rs:149`).
- **A stick's own playlists** edited on the stick (`device_library::apply`),
  grid edits on a stick (`device-grid-edits.md`), the jog-display image,
  formatting a drive.
- **LINK export** (`rbl-dbserver`, `rbl-nfs`), a different feature.
