# USB export to a folder

Writing a player library to a folder: the audio under `Contents/`, the
analysis files and artwork, and the databases under `PIONEER/rekordbox/`
(`export.pdb`, `exportExt.pdb`, `exportLibrary.db`), through upstream's
export pipeline (`rbl-export`). This page has the selection the SDK builds
for it (*Selection*) and the preview of an export (*Preview*); the write
itself comes in a later slice. Feature `rekordbox`; the code is
`crates/rbx-sdk/src/usb/`, the JSON shape is in `json-shape.md` (*USB*).
The plan, with the operator's decisions (numbered below as there), is
`plans/usb-export.md`.

Status of this page: the selection and the preview are implemented (cycle
4, slice S16). Tests: `tests/usb_selection.rs` (the selection),
`tests/usb_preview.rs` (the preview), `tests/usb_preview_no_events.rs`
(the preview writes nothing), `tests/schema_usb.rs` (the JSON), and the
unit tests in `src/usb/`. The tests run upstream's export themselves, on
temp folders, to make the folders the preview reads; the Makefile's line
for them sets `HOME` and `XDG_CONFIG_HOME` to an empty folder, because
upstream's export copies the DJ's settings from this machine's rekordbox
settings folder (`rbl_core::paths::rekordbox_settings_dir`), and each test
checks there is none before it exports. The `usb_*` tests run only with
`RBX_SDK_USB_TESTS=1`, which only `make test-usb` sets; every other test
line skips them, so they never run with the real `HOME`.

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
  working directory. Upstream's preview still stats such a path, relative
  to the working directory (*Known limits*); the write must never hand it
  to upstream's export (S17).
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
   folder: `not_found`; a symlink, or inside the library's folder or the
   installed library's, or holding either (compared with links resolved):
   `target_unsafe`.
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
  missing by the SDK, but upstream's preview is handed the path as stored
  (its key on the folder, as the app's), and stats it relative to the
  working directory. When a file of that relative name is there, upstream
  counts the track as present: `tracks_missing`, `tracks_new`, the byte
  counts and the `no_space` check can then differ from what the write
  will do. The write must never hand such a path to upstream's export
  (S17).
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
