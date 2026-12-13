# USB export to a folder

Writing a player library to a folder: the audio under `Contents/`, the
analysis files and artwork, and the databases under `PIONEER/rekordbox/`
(`export.pdb`, `exportExt.pdb`, `exportLibrary.db`), through upstream's
export pipeline (`rbl-export`). This page has the selection the SDK builds
for it (*Selection*), the preview of an export (*Preview*), the reads of
what a folder holds (*Reads*, `read_folder` and `verify_folder`) and the
export itself (*The write*, `export_to_folder`). The selection, the
preview and the reads need the feature `rekordbox`; the write needs
`write` too (`access.md`).
The code is `crates/rbx-sdk/src/usb/`, the JSON shape is in
`json-shape.md` (*USB*).
The plan, with the operator's decisions (numbered below as there), is
`plans/usb-export.md`.

Status of this page: the selection and the preview are implemented (cycle
4, slice S16), the write (slice S17) and the reads (slice S18). Tests:
`tests/usb_selection.rs`
(the selection), `tests/usb_preview.rs` (the preview),
`tests/usb_preview_no_events.rs` (the preview writes nothing),
`tests/usb_reads.rs` (the reads: each state, each writer, both roots and
either one, two libraries that disagree, one that does not parse, missing
audio), `tests/usb_reads_no_events.rs` (the reads write nothing),
`tests/usb_export.rs` (the write, read back: each case of *The write*,
cancel, an interrupted export, the read-back's checks made to fail, and on
macOS only disk images), `tests/usb_export_refusals.rs` (each refusal,
nothing changed), `tests/usb_export_no_events.rs` (a refused export
writes nothing), `tests/usb_upstream_pins.rs` (what the write relies on in
upstream's export), `tests/schema_usb.rs` (the JSON), and the unit tests
in `src/usb/`. The tests run upstream's export, on temp folders; the
Makefile's line for them sets `HOME` and `XDG_CONFIG_HOME` to an empty
folder, because upstream's export copies the DJ's settings from this
machine's rekordbox settings folder
(`rbl_core::paths::rekordbox_settings_dir`), and each test checks there
is none before it exports. No test lists this machine's volumes: the
write's device list (for the root spelling) answers through a stand-in
(`testing::with_volume_file_system`), but on the macOS run's disk images. The `usb_*` tests run only with
`RBX_SDK_USB_TESTS=1`, which only `make test-usb` sets; every other test
line skips them, so they never run with the real `HOME`. `make test-usb`
builds them first with the environment as it is (`--no-run`), then runs
them with the empty `HOME`: built there, a compile wrapper that keeps
state under `HOME` would write into the empty folder.

End to end (slice S19): the dev tool's `usb-show`, `usb-verify`,
`usb-preview`, `usb-export` (with `--cancel-after` and `--abort-at`) and
`usb-list`, `scripts/testcopy/usb.sh` (the nine steps on a working copy's
`usb/`, the copy's `master.db` unchanged by each), `take-stick.sh` (a
stick's folder copied, read-only, for `usb.sh --stick`) and the player
check are in `library-edits.md` (*Test copies*, *The player check*); the
scripts give every `usb-*` call an empty `HOME` of the run's own. The
nightly canary runs the tests above as `make test-usb` runs them.

## The rule: rbxport's app, as closely as possible

Upstream's export crate takes built tracks and playlists
(`rbl_export::SourceTrack`, `SourcePlaylist`); rbxport's app builds them
from the library, in about 300 lines of `src-tauri/src/commands.rs`. The
SDK restates that code function by function (decision 2: all of it, for
the commands taken), from the same crate reads: the index
(`rbl_index::Library`) and one `rbl_db::export_info` read, on the SDK's
private copy of the library (`library.md`, *The copy rule*). Each restated
function names its source with `file:line` at the pinned tag, and
`upstream-tracking.md` (*App rules the SDK restates*) lists them, so every
upstream bump re-reads them.

Upstream's types never cross the SDK's API: a caller gives playlist and
track ids (`ExportRequest`) and gets the SDK's own types, so nothing the
app never sends can reach the crate through the SDK. The `testing` module
(feature `test-support`) is the one exception: `usb_export_inputs` gives a
test what the SDK would hand upstream, to compare each field and to run
upstream's export on it.

The departures from the app are the operator's, and marked:

- **A stored path that is not absolute here is never chosen as the
  source** (decision 6, with decision 11 of `plans/more-edits.md` carried
  over, as for Reload Tag): the app would take it, and read it from the
  working directory. Neither the preview nor the write hands it to
  upstream as it is (*The write*, *A path that is not absolute here*).
- **The preparation cache is the call's own** (decision 8): the app keeps
  one between runs (up to 8 GiB); the SDK gives upstream one in the call's
  private temp folder, removed when it returns. Nothing is converted
  (decision 8), so nothing is cached; the folder gets the same bytes.
- **`/`, every folder directly under it, and the user's home folder and
  every folder above it are refused** (`target_unsafe`; decision 11 of
  cycle 4, stricter than the app, which is given only the mount points it
  lists). A device mounted directly under `/` is refused too: give a folder
  on it.
- **A folder holding a symlink anywhere under it is refused**
  (`target_unsafe`, the link named; decision 12 of cycle 4, stricter than
  the app). Upstream's export follows links under its destination (the
  folders it makes, its publication's renames, the removal of audio its
  manifest owns), so a link such as `Contents` pointing at a music folder
  would let it write there, and a later export delete from it.
- **A failure after publication starts is never reported as a cancel**
  (decision 13 of cycle 4, more honest than the app): upstream turns any
  error into `Cancelled` while the cancel flag is set (`lib.rs:1219`), and
  its last cancel check is before publication (`lib.rs:2287`), so the SDK
  stops asking the caller's cancel from upstream's `publishing` event on
  (*Progress and cancel*).
- **The program check comes first, as the app's**, but the app's in-process
  guard against a second export to the same device ("An export to this
  device is already running.") is not mirrored: the folder's lock, asked
  without waiting (`folder_busy`), stands for it across processes. The
  app's `KeepAwake` (no idle sleep during an export) is not taken either:
  a caller keeps the machine awake with the system's tools.
- The app's locks around the reads (`edit_gate`, `analysis_write`) are not
  taken: the SDK reads a private copy no edit can change.

## Selection

`ExportRequest::add(playlists, tracks)`: playlist or folder ids
(`djmdPlaylist.ID`) and track ids (`djmdContent.ID`), each in its own
decimal spelling. The mode is `add` (decision 3): the app's Export
Playlist, Export Folder and Export Track, which add to what the folder
holds (upstream's `keep_unlisted`). The Sync Manager's SYNC is a later
cycle; `ExportRequest` and `ExportMode` are `#[non_exhaustive]` so it can
come without a break.

What the selection is, by the request (each the app's function at
`commands.rs`):

| Request | The app | What it selects |
|---|---|---|
| Playlists only | Export Playlist, Export Folder: `playlist_export_selection` `:1360` | The playlists the folder holds from this library (`held_on_stick` `:1339`), then each asked one not among them, in the order asked; built by `ExportSelection::from_playlists` `:1897`; then the loose tracks the folder's record names (`for_stick` `:2064`, through `for_stick_inspected` `:2076`) |
| Tracks only | Export Track: `track_export_selection` `:1698` | The held playlists, and in no playlist the folder's recorded loose tracks, then each asked track not among them |
| Both | Export Playlist, then Export Track (*Chosen for cycle 4*) | Export Track's selection with the asked playlists after the held ones: what the two runs one after another leave, in one selection |

The app takes one playlist per Export Playlist; the SDK takes several in
one call, which is what the app's runs one after another leave on the
folder.

How a selection is built (`ExportSelection::from_playlists_and_tracks`
`:1912`):

- **A folder** stands for every playlist under it at any depth and every
  folder under it, empty ones kept (`folder_contents` `:1833`).
- **An intelligent playlist** is what its rule admits now
  (`rbl_index::TrackSource::SmartPlaylist`), as the library reads list it.
- **Each track is built once**, however many selected playlists hold it;
  a playlist names its tracks by their index in the selection, repeats
  kept.
- **The folders above** every selected playlist and folder are added as
  folders, and the whole list is put in the library tree's order (`Seq`,
  then row; `tree_rank` `:1866`).
- **The library's identity** goes with it (`SyncSource`): its `DBID`, its
  cloud id, the whole playlist tree, and whether the folder is to be synced
  again on its own (`automatic`, the record's, else no). Each plain
  playlist carries when its entries last changed. The library's whole My
  Tag catalog goes too (`source_my_tag` `:1802`).
- **The held playlists** (`held_on_stick`): those the folder's rbxport
  manifest lists from this library, by its `DBID` (or, for an older
  manifest with none, when rekordbox's sync record names this library),
  that are not folders and are still in the library. Another library's
  manifest holds nothing for this one. Playlists the library has since
  deleted, folders, and playlists made on a player are not re-exported:
  `keep_unlisted` keeps them as the folder has them.
- **The recorded loose tracks**: Export Playlist adds the manifest's loose
  tracks when the manifest is this library's ("Delete music not in any
  playlist" off, the app's default, `src/lib/preferences.ts:434`). When it
  adds any, it builds the selection again from the playlists (not the
  folders) and the loose tracks, as the app does; an asked folder's empty
  subfolders then fall out of the selection, and `keep_unlisted` keeps
  them on the folder. Export Track takes the manifest's loose tracks
  whichever library wrote it, as the app does (an export to another
  library's folder is refused by upstream's export itself). A loose track
  the library no longer has is left off without a word.

One track (`source_track` `:2107`): the index's fields (title, artist,
album, genre, label, comment, dates, rating, colour, bitrate, sample rate,
file size, year), what analysis last wrote to the row (key, BPM, length,
analysis and artwork paths, from `rbl_db::export_info::track_extras`), the
library's cues (always given: they replace the cue lists on the folder),
the My Tags, the metadata the index does not hold. The analysis and
artwork paths are the share folder's: `<folder of the master.db
given>/share`, as the share check takes it (`library.md`, *Share check*).
The fields upstream's reconciliation fills (`device`, `fallback`, ...) are
left empty.

**Where the audio is read from** (decision 6, `source_audio` `:2711`): the
stored `FolderPath` when it is a file here; else the first of the row's
other paths, `rb_LocalFolderPath` then `OrgFolderPath`, that is; none of
them leaves the stored path, and the track is missing. A path that is not
absolute here is never chosen (decision 11 carried over): a library
made on Windows and read on Linux or macOS has every `C:/...` path
missing. The path map is not used to read (decision 6): it only names a
missing track's local path.

**Missing audio** (`missing`, built with the app's `missing_export_files`
`:1482`): each track of the whole built selection whose audio is not a
file here, once, with the selected playlists that hold it (each once, with
its folder breadcrumb, `Sets / Warm-up`), and `Untitled track` for one
with no title. It is the SDK's preview information, never a refusal
(decision 6, corrected 2026-12-12). The app runs that function only as the
Sync Manager's preflight (`validate_export_files`, `:1465`, on the ticked
playlists); its Export Playlist and Export Track have no such list, and
upstream's export skips missing audio and reports it as skipped after the
write. The SDK's write does the same: it goes ahead and reports the
skipped tracks.

What the SDK refuses that the app never sends, before the selection is
built: an id not in its own decimal spelling (`007`, `+7`), a playlist id
not in the tree (a history's included), a track id that is not a live
track (the app's selection would leave it off without a word), and a
request with no id at all.

## Preview

`LibraryCopy::preview_export(folder, request)`: the selection for the
request on the folder, and upstream's preview of it
(`rbl_export::plan::preview`, `crates/rbl-export/src/plan.rs:24`): what
an export would copy, keep, remove and miss, the space it needs, and
whether it would refuse. A read: it writes nothing, to the folder, the
library or anywhere else, and never recovers an interrupted export
(decision 10). rb's dry run asks it, and the write runs the same code
before it writes. The write does more than the preview, so the two can
differ: it recovers a pending journal first, and it gives upstream the
root spelling for a blank volume, its preparation cache and the volume's
identity, which the preview does not.

**Why not upstream's export.** Upstream's export makes `Contents/`, its
root's `USBANLZ/` and `rekordbox/` and the folder's lock file before its
first refusal (`lib.rs:1247` to `:1255`): calling it to find out whether
it would refuse would change an empty folder. `plan::preview` is the read
upstream's app uses for its estimate (`estimate_sync`, `commands.rs:1602`):
it reads the folder under a shared lease on an existing lock file (never
made), refuses a pending journal, applies the export's baseline checks
(another library's export, two libraries that disagree, a player's
edits), reconciles the selection with what the folder holds as the export
would, and estimates the tracks and the space.

The steps, in the order the write will take them:

1. **The folder** (*What the SDK refuses first*): not there, or not a
   folder: `not_found`; `target_unsafe` for a symlink (however it is
   spelled: `link/` too); for `/`, any folder
   directly under it (the resolved folder has one component, or is where
   one of `/`'s symlink entries resolves to: `/bin` to `/usr/bin`, macOS's
   `/tmp`, `/var` and `/etc` to `/private/...`), macOS's
   `/System/Volumes/Data`, and the user's home folder (`HOME`, else the
   user database; with neither, every folder is refused) or any folder
   above it, all resolved (a device mounted directly under `/` is refused
   too: give a folder on it; a folder below any of them, such as a stick's
   mount point under `/media/...` or `/Volumes/<name>`, is fine); inside
   the library's folder or the installed library's, or holding either
   (compared with links resolved); and, last, a folder holding a symlink
   anywhere under it, the link named (the folder is listed for it: entries
   stat'ed, nothing followed; a folder in it that cannot be read is not
   entered).
2. **The request**: no id: `nothing_to_export`; an id not in its own
   decimal spelling: `not_found`.
3. **The folder's lock, without waiting** (upstream's
   `try_read_lease`): another program holds it: `folder_busy`, and the
   folder is not read further. The shared lease is held to the end, so no
   export that takes the lock can start meanwhile. A folder without a lock
   file gets none, and then a writer that starts between this step and
   upstream's preview makes the preview's own `read_lease` wait for it.
4. **What the folder holds** (`folder`): its `state` (`recovery_pending`
   when an interrupted export's journal is there, else `export` with an
   export library or an rbxport manifest, else `empty`), its `writer`
   (`rbxport`: a manifest; `rekordbox`: rekordbox's sync record and no
   manifest; `unknown`), and `this_library` by `held_on_stick`'s rule.
5. **The ids in the library** (`not_found`, with the app's words "That
   playlist is not in the library."), then **the selection** and its
   **missing** audio, the folder's manifest and record read as they are.
6. **A pending journal**: `would_recover_first`, with the selection and
   the missing tracks but no estimate. Upstream's preview refuses such a
   folder ("This USB requires recovery before its space can be estimated.
   Sync it to recover.", `plan.rs:28`); only an export finishes or rolls
   it back.
7. **Upstream's preview**, with the write's options: `sync` the library's,
   `keep_unlisted`, the DJ System defaults' `exportLibrary.db` menu rows
   (upstream's reference rows), and the settings files the export would
   stage: a `DEVSETTING.DAT` from the DJ System defaults (3Band, Center,
   Half, Classic) when the folder's export root has none (decision 7, the
   app's `write_export`, `commands.rs:2579`). No conversion (decision 8),
   no XDJ-R1, no Verify all files, no overrides. The preparation cache is
   not given: upstream reads it only for a conversion, which is off.
   `defaults`, `sync` and `keep_unlisted` are in upstream's request
   digest, and a non-empty `settings_files` rules the up-to-date shortcut
   out on its own (`plan.rs:37`), so the preview's `up_to_date` is the
   export's own shortcut (`lib.rs:1284` to `:1300`) on the same inputs,
   bar the differences above and *Known limits*. A
   conflict is `would_refuse`, `conflict`, with upstream's message;
   libraries under both `PIONEER` and `.PIONEER` are upstream's conflict
   too.
8. **The space**: the folder's free space (`fs2::available_space`, as
   upstream's export reads it) against the estimate's peak. Upstream's
   export refuses when the sizes are known and the free space is short of
   the peak (`lib.rs:1332`): the preview says the same, `no_space`, with
   upstream's words, and keeps the counts and the space.

**The verdict.** `would_export`; `up_to_date` (nothing would be written:
upstream's preview takes the same shortcut as the export, `plan.rs:32` to
`:45`, the only estimate it gives that is not approximate);
`would_recover_first`; `would_refuse`, with `refusal` (`reason`,
`message`). Missing tracks do not change the verdict: the write skips
them and reports them (decision 6, corrected 2026-12-12).

**The selection as shown.** Each playlist and folder with its breadcrumb,
its entries, and its `origin`: `asked` (asked for, under an asked folder,
or a folder above something asked), `held` (on the folder from this
library, exported again from the library as it is now). After upstream's
preview has run, the playlists the folder holds that the selection does
not name follow as `kept`: another writer's, a player's, ones the library
has deleted; left as they are (`id` `null` when the playlist is not the
library's). The loose tracks, `asked` or `held`.

**The counts and the space** are upstream's estimate's, as the app's
estimate gives them: `tracks_new`, `tracks_changed`, `tracks_kept`
(`tracks_adopted` among them: tracks another writer put on the folder for
this library, of the source's size, kept rather than copied again),
`tracks_removed`, `tracks_missing`; `copy_bytes`, `reuse_bytes`,
`freed_bytes`, `peak_bytes`, `net_additional_bytes`, `available_bytes`,
`enough_space`, `approximate`, `unknown_size`.

**What it reads.** The copy's index and database; the share folder's
analysis and artwork files (stat'ed, by upstream's preview); each selected
track's audio (stat'ed); in the folder, its lock file (opened for reading
and locked shared), the manifest, rekordbox's record, both libraries
(read with upstream's readers: `exportLibrary.db` opened read-only), and
the entries upstream's reconciliation stats.

**Known limits.**

- A selected track whose stored path is not absolute here is listed
  missing by the SDK, and upstream's preview is handed the write's own
  stand-in path for it (*The write*, *A path that is not absolute here*),
  so the estimate never stats the working directory and agrees with the
  write. The stand-in under the library copy's private folder (used only
  when the one at the root of the file system is taken) is a new path each
  call.
- On Windows only, upstream's export also skips the up-to-date shortcut
  when a library file already on the folder must move to its newer
  spelling (`requested_audio_migration`, `lib.rs:738`, `cfg!(windows)` at
  `:739`), which its preview does not ask: there, such a folder can
  preview `up_to_date` and still be written.
- The preview never waits on a writer that holds the folder's lock when
  it starts; it can wait in two cases: a writer that starts after the
  non-waiting check on a folder that had no lock file (step 3), and a
  FIFO or another special file named `.rbxport-write.lock` or
  `PIONEER/rbxport/manifest.json`, which upstream's readers open and read
  as files.
- `Err` is for what is not a verdict: the library cannot be read, the
  folder's lock or an entry cannot be read for an I/O reason, or a call
  panicked.

## Reads

Two reads of a folder, with `rekordbox`: `read_folder(folder, library)`,
what it holds (`FolderInfo`), and `verify_folder(folder)`, upstream's
read-back of its databases (`FolderVerify`). rb's `usb show` asks them.
Neither writes, to the folder or anywhere else; neither recovers an
interrupted export (decision 10: only an export does, as in the app);
neither waits on a writer. The code is `crates/rbx-sdk/src/usb/reads.rs`.

**The order**, as the app's device read (`device_sync_state`,
`commands.rs:1731`), with the lease that does not wait:

1. **The folder**: not there, or not a folder: `Err`, `NotFound`. The
   write's folder checks (*What the SDK refuses first*: a link, `/`, the
   home folder, beside the library) are not made, since nothing is
   written: a folder is read wherever it is, and a link to one is
   followed.
2. **The folder's lock, without waiting** (upstream's `try_read_lease`,
   which opens an existing lock file for reading and makes none): another
   program holds it: `state` `busy`, and the folder is not read further.
   The shared lease is held while the folder is read, so no export can
   start writing meanwhile. The app takes the same lease waiting
   (`read_lease`); the SDK never waits.
3. **A pending journal** (`rbl_export::recovery_pending`):
   `recovery_pending`, and the folder is not read further: its files may
   be half of two generations. The app answers "This USB needs recovery.
   Sync it before browsing or ejecting it."; rb says the next
   `rb usb export` finishes or rolls it back.
4. **The rest**, with upstream's readers: the manifest
   (`Manifest::load`), rekordbox's record (`sync_record::read`), and both
   libraries (`snapshot::Snapshot::read`: `export.pdb` parsed with
   `rbl-pdb`, `exportLibrary.db` opened read-only), as the preview reads
   them. Not `device_library::read_without_recovery` (it waits on a
   writer) and not `rbl_export::verify` (it recovers first).

**How each state is told.** `busy` and `recovery_pending` as above. Then
`export` when either root holds `rekordbox/export.pdb` or
`rekordbox/exportLibrary.db`, or the folder holds rbxport's manifest; else
`empty` (as the preview's `folder.state`).

**`FolderInfo`.** `root`: the root upstream reads, `PIONEER` or
`.PIONEER`, by its own rule (the one holding `rekordbox/export.pdb`,
`rekordbox/exportLibrary.db` or `DEVSETTING.DAT`, `lib.rs:540`); `null`
with neither, and with both, which `both_roots` says (upstream's export
refuses such a folder and its readers read neither, so `unreadable` gives
its message). `libraries`: which files are there under the root (under
both without one): `device_library` (`export.pdb`), `my_tags`
(`exportExt.pdb`), `one_library` (`exportLibrary.db`), `xdj_r1` (`DBH/`).
`writer`: `rbxport` with a manifest, `rekordbox` with rekordbox's record
and no manifest, `unknown` with an export library and neither. `db_id`:
the manifest's `DBID`, else the record's. `written`: the manifest's time,
as it spells it. `tracks`: the export library's (`export.pdb`'s, else
`exportLibrary.db`'s). `loose`: the manifest's tracks in no playlist.
`playlists`: the export library's playlists and folders in tree order
(each folder before what it holds, siblings by their sequence), each with
its breadcrumb, its entries and the library id the manifest records for
it (matched by the device id the manifest gives it); the app lists a
stick's playlists from `export.pdb` too (`playlists_on_device`,
`commands.rs:1791`, names only, folders left out). A playlist whose
parents loop back on themselves (a corrupt tree) leads to no top: it is
listed after the others, at the top, by sequence, as the app lists every
playlist of the file whatever its parent, and `unreadable` names it.
`libraries_agree`: both libraries read and agree by upstream's rule for
a first sync (`Snapshot::check_baseline` with no manifest baseline: a track or
playlist the two describe differently stops a first sync from here), `null`
unless both are there. `unreadable`: upstream's reader's message when the
libraries could not be read (libraries under both roots, a file that does
not parse); what was read besides is still given. When they were read, it
names the playlists in a parent loop, if any.

**With a library** (`Some(&copy)`, a private copy): `this_library`, whether
the export is that library's by the app's `held_on_stick` rule
(`commands.rs:1339`: the manifest's `DBID` is the library's, or an older
manifest with none whose record names it; with no manifest, the record
names it); `selected`, the playlists the app ticks again for it
(`device_sync_state`: the manifest's, folders left out, when its `DBID` is
the library's and the folder holds rekordbox's record too, since the app
reads the library's `DBID` only then (`commands.rs:1743`): with this
library's manifest and no record, nothing is ticked; else the playlists
rekordbox's record ticks, when the record is the library's, that the
library has, with its names); and
`automatic`, the record's automatic sync when the record is the
library's. Without one, the three are `null`.

**`FolderVerify`.** Upstream's `verify_databases` (`lib.rs:2997`,
`verification.rs:65`), the pass upstream's export runs after publication:
both libraries present and parsed (`parsed`), each `export.pdb` track
record valid and agreeing with `exportLibrary.db` on hot-cue auto-load,
the two libraries equal (a difference is named in `errors`), and the
XDJ-R1 library's files as the manifest recorded them; `tracks`,
`playlists` and `playlist_entries` are its counts. It does not look at
audio or analysis files, so the SDK adds one check of its own: every
track's audio, as `export.pdb` names it, a file on the folder
(`audio_present`, `missing_audio`), as upstream's full verification counts
it (`verification.rs:272`); a path with a component that is not a plain
name is an error and is not looked up, and so is one that resolves outside
the folder (a link in a folder on the way), as upstream's `checked_under`
(`lib.rs:556`) refuses it; a link is not a file. `analysis_present`,
`hot_cues` and
`memory_cues` are `null`: nothing reads the analysis files. `ok`: the
folder holds an export, `parsed`, no audio missing and no errors
(upstream's `VerifyReport::is_ok`). An upstream error (a library that does
not parse, both roots) is in `errors`, with `parsed` false. A busy folder
and one with a pending journal are not verified: their `state` says why,
`ok` is false.

**What it reads.** In the folder: its lock file (opened for reading and
locked shared, when there is one), the manifest, rekordbox's record, both
libraries, `exportExt.pdb`'s and `DEVSETTING.DAT`'s presence, `DBH/`, and
for `verify_folder` the XDJ-R1 library's files when the manifest records
them and each track's audio (stat'ed). With a library: the copy's
`DBID` and playlist names. Nothing outside the folder and the copy.

**Errors.** `Err` only when the folder is not there or is not a folder
(`NotFound`), its lock file cannot be opened for an I/O reason (`Io`), or
a reader panicked (`Internal`). Everything about what the folder holds is
in the answer.

**Known limits.**

- On a folder with no lock file (never written by rbxport's pipeline),
  there is no lease to hold: an export that starts while the folder is
  read is not held off, and the read can see its first files. The read
  never waits either way.
- A FIFO or another special file named `.rbxport-write.lock`,
  `PIONEER/rbxport/manifest.json` or one of the libraries blocks the read
  that opens it, as for the preview.

## The write

`export_to_folder(master_db, folder, request, options, progress,
cancelled)` (feature `write`): the app's Export Playlist, Export Folder and
Export Track to a folder, through upstream's pipeline
(`rbl_export::export_cancellable`, `crates/rbl-export/src/lib.rs:1209`),
and a read-back of what it wrote. `options` is `ExportToFolderOptions`:
`access` (`ReadOnly` by default: `access.md`), `passphrase`, `path_map`
(only to name a skipped track's local path). There is no override:
rekordbox running refuses it, and nothing lifts that (decision 9).

The app's code it follows, at the pinned tag (`src-tauri/src/commands.rs`):
`reserve_export` (`:2210`) and `write_export` (`:2555`) for the checks and
the options, `write_export_registered` (`:2358`) for the progress and its
`can_cancel`, `for_stick` (`:2064`) for recovering first, `sync_error`
(`:2455`), `MEDIA_FAILED` (`:2496`) and `disconnected_during_export`
(`:2344`) for the words of a failure.

### The steps

1. **Read-only mode**: `refused`, `read_only_mode`, before anything is
   looked at: the library, the folder, the ids, the options; the progress
   callback and the cancel are not called.
2. **rekordbox** (the app, not its agent) running: `app_running`, "Quit
   rekordbox before syncing this USB.", first, as the app's
   `reserve_export` checks it. **The source and the target.** The
   `master.db` given is read as bytes for its SHA-256 (the read-back's),
   then into the SDK's private copy; the installed library is refused
   (`target_unsafe`). The folder's checks (*Preview*, step 1: `not_found`,
   `target_unsafe`, a symlink under the folder included).
3. **The ids** that need no library: `nothing_to_export`, `not_found`.
4. **The folder's lock, without waiting** (`try_read_lease`): another
   program holds it: `folder_busy`. The volume's identity is captured
   (`VolumeIdentity::capture`, as `reserve_export` does), checked again at
   step 7 and given to upstream as `expected_volume`. The lease is let go
   here: recovery takes the folder's lock itself.
5. **Recovery first**, as the app's `for_stick`: a folder with an
   interrupted export's journal is finished or rolled back
   (`rbl_export::recover`; stage `recovering`, which cannot be stopped),
   and the outcome says `recovered`. A recovery that fails is `failed`.
6. **The selection and upstream's preview**: `LibraryCopy::preview_export`'s
   own code (*Preview*), the folder's checks, the ids and the lease again
   (a writer may have started meanwhile; the lease is held from here to
   the call). A `would_refuse` is `refused` with its reason and message
   (`not_found`, `target_unsafe`, `folder_busy`, `no_space`, `conflict`),
   before upstream's export has made anything: upstream's export makes
   `Contents/`, its root's `USBANLZ/` and `rekordbox/` and the lock file
   before its first refusal (`lib.rs:1247` to `:1255`).
7. **Before**: the folder's listing (each entry's path, type, size and
   time; nothing followed), its manifest, both libraries read with
   upstream's reader (`Snapshot::read`), and the size and time of every
   selected track's audio and of the share files the selection names. A
   symlink in that listing is refused again (`target_unsafe`).
   rekordbox again, as the app's `write_export` checks it again: "Quit
   rekordbox before syncing this USB so only one application writes its
   libraries." The volume's identity again.
8. **The call**, with the app's options at its default preferences
   (decisions 4, 7, 8): `sync` the library's, `keep_unlisted`, the DJ
   System defaults (`defaults`, and a `DEVSETTING.DAT` for a folder with
   none), the root spelling the app picks from the volume's file system
   (`rbl_devices::list`, `ExportRoot::for_file_system`: `.PIONEER` on a
   blank HFS+ volume, else `PIONEER`; a folder that is no listed volume's
   mount point is `PIONEER`; the folder and each listed mount point are
   compared resolved, so `.`, `..` or a link on the way still finds the
   volume; the list, which asks the OS for every volume, is asked only
   when the folder is a mount point, on another device than its parent,
   since no other folder can match it), a preparation cache in the
   call's private temp folder, `expected_volume`; no conversion, no
   XDJ-R1, no Verify all
   files, no overrides. Every progress event is passed on. `Ok` but not
   verified is `failed`, "The exported generation was not verified.";
   `Cancelled` is `cancelled`; a conflict the preview did not show (the
   folder changed in between, or upstream's own space check) is `failed`
   with its message; any other error is `failed`, in the app's words for a
   full folder, a drive that failed a read or write, and a folder that went
   away.
9. **The read-back** (*The read-back*); a mismatch is `failed`, `internal`,
   with `read_back`, and `folder_changed`: the new generation is published,
   and the message says the folder holds an export that did not read back
   as expected and is not to be taken to a player.
10. The outcome: `exported`.

After any outcome but `exported`, the SDK asks `recovery_pending` itself
and reports it.

### Progress and cancel

`progress` gets an `ExportProgress` for each of upstream's events and the
SDK's own stages, unthrottled, on the calling thread: `recovering`,
`selecting`, `previewing` (the SDK's, before upstream's export), then
upstream's `planning`, `checking`, `copying`, `database`, `verifying`,
`publishing`, `finalizing`, then `reading_back`. Each carries `can_cancel`,
the app's rule: true up to and through `database`, false from `verifying`
on, and while recovering and reading back.

`cancelled` is asked by upstream between files, inside each file's copy
and before publication, and by the SDK between its own steps; it must be
cheap. A cancel before publication drops the stage and leaves the folder's
previous export: `cancelled`, with `folder_changed` naming what differs
from how the call found the folder (on a folder that had no export,
upstream's empty `Contents/`, `USBANLZ/` and `rekordbox/` and its lock
file; nothing when the cancel came before upstream's export; after a
recovery, what the recovery changed too). Publication cannot be stopped:
from upstream's `publishing` event on the SDK no longer asks `cancelled`
(decision 13 of cycle 4). Upstream turns any error into `Cancelled` while
the flag is set (`lib.rs:1219`), and its last cancel check is just before
that event (`lib.rs:2287`), so without this a failure of the publication,
of its check or of the clean-up after it would read as a cancel. A cancel
that comes after it changes nothing: the outcome is `exported`, or
`failed` with the real error.

A panic anywhere in the call is `failed`, `internal`. A panic in
`progress` or `cancelled` while upstream's export runs is caught where it
happens: before publication it stops the export as a cancel does (the
stage dropped, nothing published), after it the export runs to its end;
either way the outcome is `failed`, `internal`, "the progress callback
panicked: ..." (or "the cancel callback").

### Missing audio, and a path that is not absolute here

A selected track whose audio is not a file here is skipped by upstream
and left out of its playlists, as the app's Export Playlist and Track do
(decision 6, corrected 2026-12-12); when the folder holds a copy of it
from an earlier export, upstream keeps that copy instead and warns
(`source-unavailable`). The outcome's `skipped` lists each skipped track
with its id, title, stored path and the path map's local path (upstream
reports titles; the SDK matches each to the selection's missing list, in
order, and takes the ids from there; an up-to-date export lists the
missing tracks the last one skipped, which upstream's shortcut does not
report). The read-back lets a track be absent by those ids, and for a
failed track (`title: reason`) by the selected tracks whose title is
exactly the longest title the text starts with.

**A path that is not absolute here** (a library made on Windows read here)
is the one path the selection leaves as it is when none of a row's paths
is a file. Upstream would stat and read it from the working directory.
The write hands upstream, for such a track, a path that names no file:
`/.rbx-sdk-path-not-absolute-here/<the SHA-256 of the stored path>`, in a
folder at the file system's root that the SDK checks is not there before
each call (if it is, a folder in the call's private temp folder that is
not there instead). Upstream then treats the track as any missing source:
skipped, or the folder's copy kept. The path is the same every call, so an
unchanged selection stays up to date. Upstream records it: it is a key of
the folder manifest's `generation.inputs` (with no revision, as for any
missing source). The preview hands upstream's estimate the same path.
Pinned by `usb_export.rs` (a stored path `Cargo.toml`, a file in the
tests' working directory: skipped, not copied, and no path upstream
recorded is relative) and by the unit test in `usb/export.rs`.

### The read-back

Each a read, every check run, each mismatch named in `read_back.problems`:

1. **Databases**: upstream's `verify_databases`: both libraries parse and
   agree, and their track count is the export's report's. (It does not
   look at the audio; check 2 does.)
2. **Selection**, in both libraries, read with upstream's reader
   (`Snapshot::read`, which reads `export.pdb` with `rbl-pdb` and
   `exportLibrary.db` read-only; the length from `export.pdb`'s rows):
   every selected playlist and folder by its place in the tree, with its
   entries in order (a skipped or failed track left out); every selected
   track not skipped or failed with its title, artist, key, BPM and length
   as the selection built them (a track kept as the folder had it, with a
   warning, is not compared); its audio a file of the source's size; its
   analysis files parsing (`rbl-anlz`) and the extended file holding the
   library's cues (each slot and position); a track with cues in the
   library and no extended file is a mismatch.
3. **Kept playlists**: every playlist the folder held before (in each
   library) that the selection does not name (another writer's, a
   player's, one the library has since deleted) still there, in its place,
   with the same entries (by title). `kept_playlists` is how many.
4. **Other files**: every entry the folder held before keeps its type,
   size and time, unless an export writes it whoever owned it (the lock
   file; a stage or journal; in the export root `USBANLZ/`, `Artwork/`,
   `rbxport/` and the databases and rekordbox's sync record under
   `rekordbox/`), or it is audio under `Contents/` that the previous
   manifest owned (a copy the export made, not a library file already on
   the folder, not another writer's track it carried). A folder may go only
   from under `Contents/` or a place an export writes. `DEVSETTING.DAT` and
   the My Settings files are written only where there were none, so one
   that was there must stay as it was. The folders an operating system
   keeps at the top of a volume for its own use (`.Spotlight-V100`,
   `.fseventsd`, `.Trashes`, `.TemporaryItems`, `System Volume
   Information`) change on their own and are not compared; a folder that
   cannot be read is listed, not entered.
5. **Leftovers**: no `.rbxport-staging-*`, `.rbxport-retired-*` or
   `.rbxport-publication` on the folder.
6. **Source**: the `master.db` given has the SHA-256 it had at step 2; the
   selected audio files and the share files the selection names keep their
   size and time.

The readers are the writer's family: they prove the files parse and agree
with the selection, not that a player takes them. The read-back runs after
publication, when the previous generation is gone: it reports, it cannot
roll back.

### What it may change

In the folder: what *The read-back*, 4 allows, new entries, while it runs
its stage and journal, and with a pending journal what recovery restores
(and `<root>/rbxport/recovered-<ms>/`). Nothing else: not the library given
or its share folder, not a source audio file, not any other entry of the
folder, not a playlist this library did not put there. Outside the folder:
the private temp folders of the library's copy and of the call, removed
when it returns.

### Known limits (the write)

- The symlink check lists the folder; a link made between the last
  listing (under the lease, just before the call) and upstream's own
  writes is not seen.
- The lease is let go before recovery and again just before upstream's
  export: a writer that starts in between makes upstream's export (or its
  recovery) wait on the folder's lock, which upstream takes waiting.
- FAT32 and exFAT written from Linux are untested here (the Linux tests use
  folders; the macOS run writes FAT32 and HFS+ disk images), as upstream's
  are; a stick pulled for real is untested.
- An export killed during publication (SIGKILL, power) leaves a mixed
  generation until the next export recovers it; the preview says
  `would_recover_first` meanwhile.
