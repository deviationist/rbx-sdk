# More edits: My Tags, artwork, BPM, Reload Tag, the analysis lock, cues and playlists

Status: proposed 2026-12-06. Cycle 1 (the analysis lock, My Tags,
playlists): the operator's decisions recorded 2026-12-07 (*Decisions
recorded*), released 2026-12-07 as SDK `0.11.0` and rb-cli `0.13.0`.
Cycle 2 (artwork, Reload Tag): proposed 2026-12-07, the operator's
decisions 5 to 9 recorded 2026-12-07 (*Decisions recorded*), for SDK
`0.12.0` and rb-cli `0.14.0`. Cycle 3 (cues): planned. Base branch: `main`. Slug:
`more-edits`. The follow-ups of `edit-delete-tracks.md` (*Follow-ups*, and
the fields its decision 1 left out), surveyed together and cut into
development cycles (`docs/releasing.md`, *Development cycles*), each one SDK
release and one rb-cli release. Builds on `edit-delete-tracks.md` (the edit
pattern), `write-checks.md` (the two tiers and the override),
`add-track.md` (the share folder, the test copies) and `read-only.md`
(`AccessMode`).

Upstream is read at the pinned tag, `v1.11.0`; every upstream `file:line`
below is there, and `write.rs` is `crates/rbl-db/src/write.rs`. SDK
`file:line`s are `main` at `4bca98f`; rb-cli's are `main` at `967e0a4`
(`0.12.0`), but in *Cycle 2*, which names its own.

## Why

`edit_track` writes the plain fields and `delete_tracks` removes tracks.
What a DJ edits next is still missing: a track's My Tags, its artwork, its
analysis lock, its cues, and the playlists it sits in. Upstream's library
crate writes all of them, and its app runs them on libraries rekordbox opens.
This plan says what upstream offers for each, how the SDK wraps it, how rb
shows it, how each stays safe, and what fits one cycle.

## The rules this round follows

- **Mirror upstream.** The SDK calls upstream's library crates and never
  ports their logic. What only upstream's app (`src-tauri`) or its UI does is
  named as such and not planned. Where upstream's crate writes something its
  app never sends (a child under a playlist, say), the SDK refuses it before
  the call, as it refuses a colour outside 0 to 8 today; each such check is
  listed (*Chosen in this plan*) and pinned by a test that shows the crate
  would write it.
- **Follow rbxport's app as closely as possible.** What the SDK writes, and
  when it refuses, is what upstream's app (`src-tauri`) does around the
  same crate call. Any departure is the operator's explicit choice and is
  marked as such where it is planned (decision 7 is one: the image checks
  are stricter than the app's Add Artwork).
- **Safety.** The operator: "ensure that we don't break anything. This goes
  for our audio files and Rekordbox DB file." Every new write follows the
  pattern below (*The pattern every new write follows*). A call that writes
  files besides the database (artwork, Reload Tag's cover) has its own
  safety story: what is written, where, what the read-back checks, and what
  "unchanged" means.
- **rb's model.** Single operations (`--set` and `--from-json`, or a new
  subcommand where the edit is not one value), the full-screen form (`edit
  -i`) where a field fits it, `--dry-run` for every write, `--force` and
  `--no-interaction` for the write checks, and read-only mode as the switch
  that refuses every write. Each item says how it shows in each.
- **The cycle.** Slices run targeted checks; one full gate per release; one
  SDK and one rb release per cycle.
- **Reviews by risk.** A full review for every slice that adds or changes a
  write (SDK or rb); a short review for reads, tooling and docs; review nits
  batched into one cleanup PR per repo before the version PRs.

## Non-goals

- **Undo.** As in `edit-delete-tracks.md` (*Undo*): upstream's Undo is its
  app's session history; an rb run is one process. The way back is the copy
  the caller keeps.
- **What only upstream's app does**: the grid editor and its file journal
  (a typed BPM, left out by decision 2), the "Add My Tag to the Comments"
  preference,
  the selection loops with their roll back (`each_track`, `roll_back`,
  `src-tauri/src/commands.rs:5068`, `:5098`), the memory-cue policies of
  its cue panel (*Cues*), Convert Memory Cues to Hot Cues, the "Library
  Protection" preference.
- **Installing into a live library.** Unchanged: every write goes to a copy
  the caller owns.
- **Upstream writes outside the scope asked**: My Tag catalog edits, moving
  a playlist, Sort Items, intelligent playlists, playlist artwork, the Tag
  List, histories, relocation (*Further items*).

## What upstream offers at `v1.11.0`

Read from upstream's checkout at the tag: `write.rs`, the rest of
`crates/rbl-db/src/` (`details.rs`, `export_info.rs`, `import.rs`,
`track_path.rs`, `lib.rs`), `crates/rbl-index/src/lib.rs`,
`crates/rbl-anlz/src/grid.rs`, `docs/reference/library-undo.md`,
`docs/reference/manual-zero-bpm.md`, `docs/user/analysis-settings.md`,
`docs/user/applescript.md`, and the app's `src-tauri/src/details.rs`,
`commands.rs`, `cues.rs`, `grid.rs`, `analysis.rs` and
`scripting/my_tags.rs`.

### What every write does

Every write below runs `prepare` (`write.rs:5752`: the running check, for
the installed library only, and the first-write backup unless turned off),
then one immediate transaction that stamps each row it writes with a new
`rb_local_usn` and `updated_at` and moves `agentRegistry.localUpdateCount`.
The SDK opens the writer as it does today: `is_real_install: false`,
automatic backups off (the copy is the backup).

### Summary

"Simple" fits `--set` and the form as one value of one track; "structured"
needs its own call and command. "Undo" is whether upstream's app records
it (`library-undo.md`, *Audit*).

| Item | Upstream function (file:line) | Changes | Undo upstream | App-only around it | Shape |
|---|---|---|---|---|---|
| Analysis lock | `Writer::set_analysis_lock` `write.rs:4735` | `djmdContent.Analysed` bit 7 | no | its own legacy lock list (`GridEditor::set_locked`, `grid.rs:246`) | simple |
| My Tags of a track | `update_my_tags_with_undo` `:4080` (Replace, Add, Remove); `set_my_tags_with_undo` `:4160` and `put_my_tag_with_undo` `:4218` over it | `djmdSongMyTag` | yes | the comment preference (`refresh_comments`, `details.rs:332`); the selection loop | structured |
| Playlist create, rename, delete | `create_with_undo` `:1157`, `rename_with_undo` `:1395`, `delete_playlist_with_undo` `:1662` | `djmdPlaylist`, and on delete `djmdSongPlaylist` | yes | the tree's dialogs | structured |
| Playlist add, remove, reorder | `add_tracks_with_undo` `:2606`, `remove_tracks_with_undo` `:2525`, `reorder_with_undo` `:2913` | `djmdSongPlaylist` | yes | the window's slices of 100 (`commands.rs:4303`) | structured |
| Artwork | `set_artwork_with_undo` `:5032` → `set_artwork` `:5013` | `ImagePath`; an image copied into `share/PIONEER/Artwork/…` | yes (the path; the file stays) | the selection loop | simple (a path) |
| Reload Tag | `reload_tags_with_undo` `:5119` | each column the file's tags fill, lookup rows, a cover into the share | yes | the selection loop | structured (an action) |
| A typed BPM | the app: `grid::set_tempo` (`src-tauri/src/grid.rs:650`); the crate: `set_bpm_metadata` `:3783`, `set_bpm` `:5224`, `save_grid_revision_if_current` `:4711` | `BPM`; with a grid, the analysis files | the app's grid history | **the grid retime is app only** | left out (decision 2) |
| Cues and loops | `add_cue` `:3212`, `add_beat_loop` `:3351`, `move_cue` `:3385`, `move_hot_cue` `:3410`, `set_cue_colour` `:3283`, `set_cue_comment` `:3310`, `set_active_loop` `:3523`, `delete_cue` `:3492` | `djmdCue` of one track | yes | the taken-pad refusal, the memory-cue policies (`cues.rs:197`, `:227`) | structured |

### The analysis lock

- **Function**: `Writer::set_analysis_lock(content, on)` (`write.rs:4735`).
  One transaction: `Analysed = (COALESCE(Analysed, 0) & 127) | 128` to lock,
  `& 127` to unlock; the row's `rb_local_usn` and `updated_at`; the counter.
- **Refuses**: "Track no longer exists" when no live row matched (inside the
  transaction, before its commit, so nothing stays written).
- **Always writes**: the row is written and the counter moves even when the
  bit already holds the value asked for.
- **Undo**: none (`library-undo.md`: "lock: not recorded").
- **Around it, app only**: the GRID panel's lock (`grid::grid_lock`,
  `src-tauri/src/grid.rs:1057`) calls it and also clears the app's own
  legacy lock list.
- **Who honours it**: rekordbox (upstream: "rekordbox stores its analysis
  lock in bit 7 of Analysed", `grid.rs:112`) and upstream's app, whose grid
  editor and analysis refuse a locked track (`grid.rs:668`,
  `src-tauri/src/analysis.rs:660`; `analysis-settings.md`, *Preservation
  and locks*). Upstream's `set_analysis` keeps the bit (`write.rs:5722`).
  No SDK write re-analyses an existing track, so nothing in the SDK reads
  it to refuse.
- **Shape**: simple: one track, one flag. The SDK's reads already show it
  (`analysis.locked`, `crates/rbx-sdk/src/library/tracks.rs:235`).

### My Tags

- **Functions**: `update_my_tags_with_undo(content, tags, operation)`
  (`write.rs:4080`) with upstream's `MyTagOperation` `Replace`, `Add` or
  `Remove` (`:786`). `set_my_tags_with_undo` (`:4160`) is the same call with
  `Replace`; `put_my_tag_with_undo` (`:4218`) puts one tag on or takes it
  off by reading the set and replacing it.
- **What it changes**, in one transaction: the track's live
  `djmdSongMyTag` rows not in the new set are tombstoned
  (`rb_local_deleted = 1`); a tag new to the track gets a row at the end of
  that tag's list (`TrackNo` one past its highest, new `ID` and `UUID`).
  The rows written are stamped with the next update number (they share it:
  `djmdSongMyTag` is not among the tables upstream counts, `write.rs:102`);
  the counter moves only when a row was written. A set the track already
  has writes nothing.
- **Refuses**, before any write: `no track <id>`; `no My Tag <id>` for an id
  that is not a live tag (unknown, deleted, or a category's), on every
  operation, Remove included (`applescript.md`, *My Tag automation*).
- **Undo**: yes (`undo_tag_edit`, `:4170`).
- **Where the app uses it**: the Info tab replaces the set
  (`src-tauri/src/details.rs:307`); a tick in the My Tag panel adds or
  removes one tag on each selected track, rolled back on a failure
  (`details.rs:388`); AppleScript's `add my tags` and `remove my tags` call
  `update_my_tags_with_undo` with Add or Remove, one track per command
  (`src-tauri/src/scripting/my_tags.rs:65`).
- **App only**: with "Add My Tag to the Comments" on, the app rewrites the
  comment after the edit (`refresh_comments`, `details.rs:332`, over the
  crate's `refresh_my_tag_comment_with_undo`, `write.rs:4252`). AppleScript
  does not (`applescript.md`), and neither will the SDK.
- **Reads**: the catalog, `rbl_db::export_info::my_tags` (`export_info.rs:38`:
  every live category and tag with its id, `Seq`, name and parent), which
  upstream's automation serves; a track's tag ids, the `my_tags` of
  upstream's details read (`rbl_db::Library::track_details`,
  `crates/rbl-db/src/details.rs:323`, filled by `my_tags_of`, `:511`), as
  stored. Upstream's index holds the same memberships as numbers
  (`rbl_index::Library::my_tag_keys`, `crates/rbl-index/src/lib.rs:720`),
  which the tests compare; they are not the source.
  Two tags may share a name; upstream keeps both and tells them apart by id
  (`scripting/my_tags.rs:108`).
- **The catalog's own edits** (`create_my_tag` `:4426`, `rename_my_tag`
  `:4478`, `delete_my_tag` `:4529`, `reorder_my_tags_with_undo` `:4619`) are
  outside this scope (*Further items*).
- **Shape**: structured: a set of tag ids, three operations.

### Playlists

| Operation | Function | What it changes | Refuses (crate) | Writes on no change |
|---|---|---|---|---|
| Create a playlist or folder | `create_with_undo(name, parent, attribute, index)` `:1157` → `create_node` `:1108`, then `move_to` `:1441` when an index is given | a new `djmdPlaylist` row (new id, `UUID`, `Seq` one past the parent's highest, `Attribute` 0 or 1, `ImagePath` NULL); with an index, `Seq` of every child of the parent, one USN each | a parent that is not a live node (`no playlist or folder <parent>`); an attribute other than 0 or 1 | always a new row |
| Rename | `rename_with_undo(id, name)` `:1395` → `rename` `:1390` → `touch` `:5631` | `Name` | a node that is not live: its first read fails with SQLite's "no rows" (not a `WriteRefused`) | yes: `touch` always writes |
| Delete | `delete_playlist_with_undo(id)` `:1662` → `tombstone_subtree` `:6422` | the node, every node under it and every live `djmdSongPlaylist` row of each: `rb_local_deleted = 1`; per node, its live entries take one USN together, then the node the next (pinned). The parent's other children keep their `Seq` | `no playlist or folder <id>` | always |
| Add tracks | `add_tracks_with_undo(id, tracks, allow_duplicates)` `:2606` → `add_tracks_allowing` `:1767` | new `djmdSongPlaylist` rows at the end, numbered on from the last; a track already there is passed over unless `allow_duplicates` | `no playlist <id>`; an intelligent playlist (`refuse_if_smart` `:6790`); a track that is not live, which refuses the whole call (`:1810`) | no: nothing to add writes nothing |
| Remove tracks | `remove_tracks_with_undo(id, tracks)` `:2525` → `remove_tracks` `:2497` | every live row of each track in the playlist (a second copy too) tombstoned, then the rest numbered 1..n, only the rows whose number moves (`renumber` `:7067`) | an intelligent playlist | no: nothing found writes nothing |
| Reorder | `reorder_with_undo(id, order)` `:2913` → `reorder` `:2870` | the tracks named first, in the order given, then the rest in their order; every member's `TrackNo` rewritten, one USN each | an intelligent playlist | yes: every row, also those whose number stays |

- **What the crate does not refuse**, though upstream's app never sends it
  (the repeated and the doubled track aside, which the app does send on a
  drag in a playlist, every track in view; the crate numbers them wrongly
  either way):
  a parent that is a playlist or an intelligent playlist (`create_node_with`
  checks only that the parent exists, `:1112`); a folder as the target of
  an add, remove or reorder (`add_tracks_allowing` checks existence and
  "not intelligent" only); an order that names a track twice (it is written
  twice and the numbering gets a gap); a playlist that holds a track twice
  (`reorder` updates by track id, so both rows get the same number,
  `:2898-2901`); a name the app never sends (empty, a control character,
  white space at either end: its rename field trims, takes an empty name as
  a cancel and is one line; its creates use fixed names).
- **Two transactions**: a create at an index is `create_node` and then
  `move_to` (`:1168-1170`); a failure in the second leaves the new node at
  the end.
- **Undo**: every one is undoable in the app (`library-undo.md`,
  *Playlists, folders and intelligent playlists*).
- **Where the app uses them**: `create_playlist` (`commands.rs:3988`),
  `create_folder` (`:4114`), `rename_playlist` (`:4129`),
  `delete_playlist` (`:4171`), `add_tracks_to_playlist` (`:4303`, the window
  sends slices of 100 under one history entry), `remove_tracks_from_playlist`
  (`:4435`), `reorder_playlist` (`:5042`). The app's tree puts a new
  playlist inside a folder or beside a playlist, never inside one
  (`src/app/App.tsx:1716-1724`), and takes dropped tracks only on a playlist
  (`src/views/tree/TreeView.tsx:745`).
- **Asking first**: rekordbox asks OK or Cancel before a track leaves a
  playlist, and upstream's app asks too (`src/app/App.tsx:1704-1713`, citing
  rekordbox 7.2.19). The app deletes a playlist without asking, since it has
  Undo (`App.tsx:1901`).
- **Reads**: the SDK has the tree with each playlist's members in order
  (`LibraryCopy::playlists`, `crates/rbx-sdk/src/library/copy.rs:289`) and
  the numbered entries for a read-back (`library/edit/read.rs:335`).
- **Shape**: structured: six operations on a playlist, by id.

### Artwork

- **Functions**: `set_artwork_with_undo(content, image)` (`write.rs:5032`)
  reads the row's `ImagePath` (`track_edit`, `:4043`; a track that is not
  live fails here, before any file), then `set_artwork` (`:5013`).
- **With an image**: the extension must be `jpg`, `jpeg` or `png`, any case
  (else `<path> is not a JPEG or PNG`, before anything is read); the whole
  file is read; a new UUID names the folder
  `/PIONEER/Artwork/<its first three characters>/<UUID>/`;
  `write_artwork_sizes` (`:6903`) writes `artwork.<ext>` with the bytes as
  given and, when they decode, `artwork_m.jpg` (240×240) and
  `artwork_s.jpg` (80×80), cut to the middle square. Each file goes through
  `rbl_core::durable::write`: a temporary file in the folder, flushed,
  renamed into place, the folder synced. **Then** the row: `ImagePath`
  points at `artwork.<ext>` (`touch`, which runs `prepare` and the
  transaction). So the files are written before the database; a failure in
  between leaves them with nothing pointing at them.
- **Without an image** (Delete Artwork): `ImagePath` becomes `""`; the files
  stay.
- **What it does not check**: that the bytes are an image. An undecodable
  file lands as given, without the small sizes (`:6900-6902`), while
  upstream's embedded-cover path validates before it publishes
  (`save_embedded_cover`, `:6317`).
- **Always writes**: a new image always makes a new folder and a new path;
  clearing a track that already holds `""` writes the row again.
- **Undo**: yes, the path only; the copied files stay.
- **Where the app uses it**: Add Artwork and Delete Artwork
  (`details.rs:542`, `:573`), once per selected track, so each track gets
  its own copy; the app's picker offers `jpg`, `jpeg` and `png`
  (`src/ipc/client.ts:561`) and asks before a delete
  (`src/views/info/InfoPanel.tsx:855`).
- **Shape**: simple: one track, one value (an image path), but it writes
  files.

### Reload Tag

- **Function**: `reload_tags_with_undo(content)` (`write.rs:5119`).
- **Which file**: the track's stored path as upstream resolves it on this
  machine (`Library::track_paths`, `lib.rs:590`; `TrackPaths::resolve`,
  `track_path.rs:163`): rekordbox's drive substitution and a cloud
  track's local copy, **not the SDK's path map**. The tags are read with
  `rbl_db::import::read_tags` (`import.rs:345`) before the transaction; a
  file it cannot read refuses the call (`WriteRefused` with the read error),
  before any write.
- **What it changes**, in one transaction, for each tag the file fills:
  `Title`, `Commnt`, `Subtitle`, `Lyricist`, `ISRC`; `ArtistID`, `GenreID`,
  `LabelID`, `OrgArtistID`, `ComposerID`, `RemixerID` (a new lookup row for
  a new name); `AlbumID` (`tagged_album`, which may make an album row with
  its album artist); `KeyID` (`tag_key_id`, `:6861`, which makes a
  `djmdKey` row for a key name the library lacks, unlike a typed key);
  `ReleaseYear`, `ReleaseDate`, `TrackNo`, `DiscNo`; `FileType` for MP4;
  `BPM` only for a track with no analysis (`can_reload_tempo`, `:6340`);
  and, for a track with no artwork, the file's embedded cover written into
  the share and `ImagePath` (`save_embedded_cover`, `:6317`; a cover that
  fails is logged and passed over, `:5191`). The cover is written while the
  transaction is open.
- **Always writes**: every column the file fills is written with its own
  USN, also when its value is the same; the edits returned name only the
  columns that changed. An empty tag leaves its column.
- **Undo**: yes (one entry per selection, `commands.rs:4362`).
- **Shape**: structured: an action with no value.

### A typed BPM

- **The app** types a BPM through its grid editor: `set_track_field` hands
  `bpm` to `grid::set_tempo` (`details.rs:613-641`, `grid.rs:650`). It takes
  0 or 40 to 499 BPM (`grid.rs:656-660`), refuses a locked track
  (`grid.rs:668`) and a grid with tempo changes, plans the new grid with
  the crate's `rbl_anlz::grid` (`crates/rbl-anlz/src/grid.rs`), backs up and
  publishes the `.DAT` and `.EXT` through **its own file journal**
  (`src-tauri/src/file_journal.rs`), then writes the row with
  `save_grid_revision_if_current` (`write.rs:4711`), and records a grid
  history entry. Where no grid moves (a track with no analysis, the zero
  "beatless" marker, a grid already at that tempo) it writes the BPM column
  alone with `set_bpm_metadata` (`write.rs:3783`, a compare-and-set on the
  BPM and analysis path read before; `manual-zero-bpm.md`).
- **The crate** refuses BPM in `set_field_with_undo` ("BPM history belongs
  to the beat grid editor", `:3926`). Its `set_field(Bpm)` → `set_bpm`
  (`:5224`) retimes the grid into a new analysis folder (new `.DAT`, `.EXT`
  and `.2EX`, `PQT2` dropped, other files copied), takes 20 to 400 BPM, and
  checks neither the lock nor tempo changes; the app does not call it.
- **Shape**: left out (decision 2).

### Cues and loops

- **Functions** (all on `djmdCue` of one track; the analysis files' cue
  sections are not written, by the crate or by the app's cue commands,
  `src-tauri/src/cues.rs:1-17`):

| Edit | Function | Refuses (crate) | Writes on no change |
|---|---|---|---|
| A memory or hot cue | `add_cue(track, kind, position_ms)` `:3212` | kind 4 or above 17; `no track` | always adds |
| A loop | `add_beat_loop(track, kind, in, out, beat_loop)` `:3351` (`add_loop` `:3331` over it) | an end not after the start; a zero length; as `add_cue` | always adds; **two transactions** (`add_cue`, then the out point and length) |
| Move | `move_cue(cue, position_ms)` `:3385` | nothing (a missing cue writes 0 rows) | yes |
| Another pad | `move_hot_cue(cue, kind)` `:3410` | not a pad rekordbox has; a memory cue; `no cue` | no (the same pad writes nothing) |
| Colour | `set_cue_colour(cue, colour)` `:3283` | outside rekordbox's palette; a missing cue fails its read | yes |
| Comment | `set_cue_comment(cue, text)` `:3310` | nothing | yes |
| Active Loop | `set_active_loop(cue, on)` `:3523` | not a memory loop; `no cue` | no |
| Delete | `delete_cue(cue)` `:3492` | nothing (0 rows) | — |

- **What the crate does not refuse**: a hot cue on a pad that already holds
  one, which would leave two cues on the pad (`add_cue` inserts without
  looking). The app refuses it ("Hot Cue A has been set since",
  `cues.rs:249`).
- **App only**: the memory panel's policy, a memory cue within 20 ms of
  one already there is that one (nothing written) and at most 10 memory
  cues or loops (`cues.rs:197`, `:227`); the loop length from a fraction
  (`beat_fraction`, `:384`); a missing cue reported from 0 rows
  (`cues.rs:107-170`); Convert Memory Cues to Hot Cues.
- **Reads**: `rbl_index::Library::cues_of` (`crates/rbl-index/src/lib.rs:623`,
  each cue's id, position, end, kind and colours),
  `rbl_db::details::cue_comments` (`details.rs:278`),
  `Writer::cue_owner` (`write.rs:3475`) and `Writer::cue_rows` (`:3568`,
  every `djmdCue` column a cue edit changes) inside the writer's session.
  The SDK today counts cues only (`library/details.rs:19`).
- **Undo**: yes, one entry per command (`library-undo.md`, *Cue and loop
  Undo*).
- **Shape**: structured: eight edits, addressed by track or by cue id.

### What "unchanged" means, per call

A call that writes nothing when nothing changes leaves the row, its
`rb_local_usn` and `updated_at`, and the counter as they were; the read-back
checks that. A call that always writes moves them even when the value stays.
The SDK calls each as upstream's app calls it, reports `changed` (did the
value change) and checks in the read-back what the call does.

| Writes nothing on no change | Always writes |
|---|---|
| `update_my_tags_with_undo`, `add_tracks_allowing`, `remove_tracks`, `move_hot_cue` to its own pad, `set_active_loop` to its state, every `*_with_undo` field call of `edit_track` today | `set_analysis_lock`, `rename`, `reorder`, `set_artwork` (a set always changes; a clear of `""` writes again), `reload_tags_with_undo` (every filled column), `move_cue`, `set_cue_colour`, `set_cue_comment` |

## Where the SDK and rb stand

- **SDK** (`0.10.0`): `add_track`, `edit_track` (the 17 plain fields,
  `library/edit/track_edit.rs:123`), `delete_tracks`, all through the shared
  guard (`library/edit/target.rs:92`) with both write checks and
  `override_write_checks`. Reads: tracks, details (cue counts,
  `analysis.locked`, playlists), the playlist tree with members, key names,
  colours, `row_snapshot` (`ImagePath`, `Analysed`), `write_checks`. No My
  Tag read, no cue list, no artwork path on the details.
- **rb** (`0.12.0`): `rb library add`, `edit` (`--set`, `--from-json`,
  `--local-path`, `-i` with the form and the `fzf` picker,
  `--write-key-tag`), `delete --yes`; `--dry-run` on all three; `--force`
  and `--no-interaction`; read-only mode; `rb library playlists` (a read).

## The pattern every new write follows

Every new SDK write is a function behind `write`, with options carrying
`access` and `override_write_checks`, and these steps:

1. `access` is read-only: `refused`, `read_only_mode`. Nothing is looked at.
2. **The target and the write checks**: the shared guard
   (`library/edit/target.rs:92`), unchanged: tier 1 (`not_at_rest`), the
   target (`target_unsafe`), tier 2 (`app_running`); with the override the
   tiers are recorded in `overridden_checks`. A call that writes the share
   folder adds the share guard (*Cycle 2*, *The share guard*): here, or,
   for Reload Tag, at step 5, once the row shows whether a cover may be
   written.
3. **Arguments that need no library**: ids in their own decimal spelling
   (`not_found` otherwise, as `edit_track` does), values parsed where the
   SDK must pick the call. Refused before anything is opened for writing.
4. Upstream's `Writer` on the copy, automatic backups off.
5. **What must exist**, read in the writer's session (the track with
   `Writer::has_track`, `write.rs:3995`; the playlist, the parent, the
   tags, the cue): `not_found` or the item's own reason, before any write.
6. **Before**, in the writer's session: what the read-back compares.
7. **The upstream call**, guarded (a panic is `failed`, `internal`).
   Upstream's refusals of the input, told apart by messages pinned against
   upstream's source, are `refused` with upstream's message; any other
   error is `failed`, `library_changed: true`.
8. **After**, in the same session.
9. The writer is dropped. No sidecar file of the database may remain; with
   the override, those left are recorded instead.
10. **The library still opens**: reopened and decrypted through a fresh
    private copy, `quick_check` passes, and the call's read-back matches. A
    mismatch is `failed`, `internal`, `library_changed: true`.
11. The outcome.

Several calls on one copy follow `library-edits.md` (*Several edits on one
copy*): a refusal about one item lets the next be tried; one about the copy,
and any failure, stops the run.

**Access**, as for the others (`docs/access.md`): each new function exists
only with `write`; its options, change and outcome types need `rekordbox`
only; `tools/write-api-probe` names it and `scripts/check-write-api.sh`
counts it; each new write-site file is a `[write]` entry of
`scripts/write-surface-allowlist.txt`; `tests/write_access.rs` and
`tests/write_access_no_events.rs` cover it (read-only refuses before the
path is looked at, leaves its bytes and stat, raises no inotify event).

**JSON**: new outcome types and fields on the edit surface are additive, so
`EDIT_SCHEMA_VERSION` stays 1; new read fields and types on the library
surface are additive, so `LIBRARY_SCHEMA_VERSION` stays 1 (`json-shape.md`,
*Versioning rule*). The Rust API grows: `EditField::ALL` (`[EditField; 17]`,
`library/edit/model.rs:437`) changes length with each new field, which is
the cycle's minor bump.

**rb**, for every new write: the read-only gate first (exit 2, naming every
lock, before anything is opened); `--dry-run` writes nothing and runs in
read-only mode; `--force` runs `write_checks` once before the first write,
then the warning and the question (`--no-interaction` is the yes; without
a terminal and without it, exit 2), and the outcomes' `overridden_checks`
are compared with what the warning showed, as `rb library edit` does today
(README, *Write checks: `--force`*).

---

## Cycle 1: the analysis lock, My Tags, playlists

The cut the operator chose (decision 1). Every write in it is
a database write through upstream's crate. No new kind of file is written.

### The analysis lock: a field of `edit_track`

**SDK.** `EditField::AnalysisLock`, JSON `analysis_lock`, column
`Analysed`, upstream call `set_analysis_lock` (`write.rs:4735`).

| `field` | Upstream call | Column | Value |
|---|---|---|---|
| `analysis_lock` | `set_analysis_lock` | `Analysed`, bit 7 | `1` locks; `0` or empty unlocks (trimmed). Anything else is `invalid_value`, an SDK check that picks the flag, as `rating` must parse |

- `before` and `after` are the reads' `analysis.locked` as `1` or `0`
  (`FieldValue::Integer`); `stored_before` and `stored_after` are `Analysed`
  as stored.
- `changed` is bit 7 differing before and after: the call returns no edit.
- **The read-back**, beyond step 10: bit 7 as asked; every other bit of
  `Analysed` as it was; the row written (its `rb_local_usn` above the one
  before), **also when `changed` is false**, since upstream writes it
  either way. The rule of today's fields (unchanged means not written) does
  not apply to this one, and the docs say so.
- Refusals: those of `edit_track` (`read_only_mode`, `not_at_rest`,
  `target_unsafe`, `app_running`, `not_found`, `invalid_value`). Upstream's
  "Track no longer exists" cannot come after step 5's `has_track` but for a
  race: then `failed`, `library_changed: true`.

**May change**: `Analysed` (bit 7), `rb_local_usn`, `updated_at` of the
track's row; the counter. **Must not**: every other column and row, the
share folder, every audio file.

**rb.**

- `--set analysis_lock=1` and `--set analysis_lock=0` (empty is 0), on ids
  or `--local-path`, in `--set`'s order.
- `--from-json`: `"analysis_lock": 1` or `"1"`.
- The form: an `analysis_lock` row, `locked` or `unlocked`; Enter or Space
  flips it, Delete unlocks, `r` puts it back; the review shows
  `analysis_lock: unlocked -> locked`.
- `--dry-run`: compares with `analysis.locked`; an unchanged lock says
  `unchanged (written again)`, since the row is written either way.
- Text: `<id>: analysis_lock: unlocked -> locked`. JSON: the SDK's
  `EditOutcome`.
- `--force`, `--no-interaction`, read-only mode: as `rb library edit`.

### My Tags: `edit_my_tags`, and two reads

**SDK reads** (`rekordbox`):

```rust
impl LibraryCopy {
    /// The My Tag catalog: categories in their order, each with its tags in
    /// their order. Upstream's `rbl_db::export_info::my_tags`.
    pub fn my_tags(&self) -> Result<Vec<MyTagCategory>, LibraryError>;
}
pub struct MyTagCategory { pub schema_version: u32, pub id: String, pub name: String, pub tags: Vec<MyTag> }
pub struct MyTag { pub id: String, pub name: String }

// TrackDetails gains (additive):
pub my_tags: Vec<MyTagRef>,     // the track's tags: { id, name, category }
```

`TrackDetails.my_tags` names, through the catalog, the tag ids of
upstream's details read (`rbl_db::Library::track_details`, its `my_tags`,
`crates/rbl-db/src/details.rs:323`, `:511`), which the SDK's details read
already calls and upstream's app gives its Info tab: the ids as stored, the
catalog's and the writer's. Upstream's index holds the same memberships as
numbers, as rekordbox compares them (`rbl_index::Library::my_tag_keys`,
`crates/rbl-index/src/lib.rs:720`); the tests compare the two. Two tags with
one name stay two entries with their ids. `MyTagCategory` carries
`schema_version` because rb prints it as a line of its own, as it prints a
playlist node.

**SDK write**:

```rust
#[cfg(feature = "write")]
pub fn edit_my_tags(master_db: &Path, id: &str, edit: &MyTagEdit, options: &EditTrackOptions) -> MyTagsOutcome;

#[non_exhaustive]
pub enum MyTagOp { Replace, Add, Remove }        // upstream's MyTagOperation
pub struct MyTagEdit { pub op: MyTagOp, pub tags: Vec<String> }   // tag ids, as the catalog gives them
```

- One track per call, through `update_my_tags_with_undo` (`write.rs:4080`),
  the call upstream's app and automation make for all three operations.
  `EditTrackOptions` is reused: `access`, `path_map` (only to report
  `local_path`), `passphrase`, `override_write_checks`.
- Refused before anything is written: `read_only_mode`, `not_at_rest`,
  `target_unsafe`, `app_running`, `not_found` (the id, at steps 3 and 5),
  `invalid_value` (a tag upstream refuses: `no My Tag <id>`, pinned; it
  covers unknown, deleted and category ids, on every operation). Replace
  with no tags clears the track's tags; Add or Remove with none writes
  nothing (`changed: false`).
- Before and after, in the writer's session: the track's live memberships
  with their tag names and categories.
- **The read-back**: the track's tags, through `TrackDetails.my_tags`, are
  `after`; when `changed` is false, no `djmdSongMyTag` row and the counter
  moved (upstream writes nothing then).

**Outcome** (`status`): `edited` with `field: "my_tags"`, so every line of
`rb library edit` has a `field`:

| `status` | Fields |
|---|---|
| `edited` | `schema_version`, `id`, `title`, `field` (`"my_tags"`), `op` (`replace`, `add`, `remove`), `tags` (as given), `changed`, `before`, `after` (each a list of `{ id, name, category }`), `rows`, `stored_path`, `local_path`, `mapped`, `overridden_checks` |
| `refused` | `schema_version`, `id`, `field`, `op`, `tags`, `reason`, `message` |
| `failed` | `schema_version`, `id`, `field`, `op`, `tags`, `error`, `library_changed` |

```json
{ "status": "edited", "schema_version": 1, "id": "123456789", "title": "click 120",
  "field": "my_tags", "op": "add", "tags": ["67"], "changed": true,
  "before": [{ "id": "71", "name": "Peak", "category": "Situation" }],
  "after": [{ "id": "71", "name": "Peak", "category": "Situation" },
            { "id": "67", "name": "Warm-up", "category": "Situation" }],
  "rows": 1, "stored_path": "/Volumes/Music/set/click 120.aiff",
  "local_path": "/srv/music/set/click 120.aiff", "mapped": true,
  "overridden_checks": null }
```

**May change**: the track's `djmdSongMyTag` rows (new rows; tombstoned
rows); the counter. **Must not**: `djmdMyTag` (the catalog),
`djmdContent` (the comment included), other tracks' memberships, the share
folder, every audio file.

**rb.**

- `rb library my-tags [--json]`: the catalog, a read. Text:
  `<category>: <tag> (<id>)`, one line per tag in the catalog's order; JSON:
  one line per category, the SDK's `MyTagCategory`.
- `rb library edit`: three field forms, in `--set`'s order with the others:
  - `--set my_tags=<TAGS>` replaces the track's tags (empty: none);
  - `--set my_tags+=<TAGS>` adds;
  - `--set my_tags-=<TAGS>` removes.

  `<TAGS>` is a comma-separated list; each tag is an id or, by decision 3,
  `<category>/<name>`. Names are resolved through the catalog before
  anything is written; a name that matches no tag or two is reported on
  stderr and that edit is left out, exit 1, as a `--local-path` that
  matches no track. Ids go to the SDK as given.
- `--from-json`: the keys `my_tags`, `my_tags+` and `my_tags-`, with a
  string value as `--set` takes it.
- The form: a `my_tags` row showing the names (`Situation/Peak,
  Situation/Warm-up`, or `-`); Enter opens a checklist of the catalog by
  category (Space ticks, Enter keeps, Esc drops); the review shows
  `my_tags: +Warm-up -Peak`; the change is written as one Replace with the
  ticked set, as the Info tab writes it.
- `--dry-run`: reads the catalog and the track's tags (with
  `track_my_tag_ids`, hidden memberships included); a category id is
  `would refuse (invalid_value)`; an id the catalog lacks is not predicted
  as a refusal (it may be a live tag whose category is gone) but noted,
  `not_known: my_tag_id_not_in_catalog`; the sets are compared:
  `would change` or `unchanged`. (As built in rb 0.13.0.)
- Text: `<id>: my_tags: Peak -> Peak, Warm-up`, or `unchanged (Peak)`.
  JSON: the SDK's outcome.
- `--fields` for `rb library track` gains `my_tags`.
- `--force`, `--no-interaction`, read-only mode: as `rb library edit`.

### Playlists: `edit_playlist`

**SDK**:

```rust
#[cfg(feature = "write")]
pub fn edit_playlist(master_db: &Path, change: &PlaylistChange, options: &EditPlaylistOptions) -> PlaylistOutcome;

#[non_exhaustive]
pub enum PlaylistChange {
    Create { name: String, parent: Option<String>, kind: NewPlaylistKind, index: Option<usize> },
    Rename { id: String, name: String },
    Delete { id: String },
    AddTracks { id: String, tracks: Vec<String>, allow_duplicates: bool },
    RemoveTracks { id: String, tracks: Vec<String> },
    Reorder { id: String, order: Vec<String> },
}
#[non_exhaustive]
pub enum NewPlaylistKind { Playlist, Folder }
pub struct EditPlaylistOptions {
    pub access: AccessMode,             // default ReadOnly
    pub passphrase: Option<String>,
    pub override_write_checks: bool,
}
```

`parent: None` is the top of the tree (upstream's `ROOT`, `write.rs:144`);
`index` counts from 0 among the parent's children, as upstream's `move_to`
counts it, and `None` puts the node last. The type is `PlaylistChange`, not
`PlaylistEdit`, which is an upstream type.

| Change | Upstream call | The SDK refuses first | Upstream's refusals (pinned) | The read-back |
|---|---|---|---|---|
| `Create` | `create_with_undo` | a parent that is not a live folder: `not_found`, or `wrong_kind` for a playlist or an intelligent playlist; a name the app never sends: `invalid_value` | `no playlist or folder <parent>` | one node more under the parent, of the kind asked, named as given, at `index` (or last); every other node as it was, by id, name, parent and order; no membership changed |
| `Rename` | `rename_with_undo` | a node that is not live: `not_found`; a name the app never sends: `invalid_value`. The name the node has: not called (as the app) | — | the node's name; nothing else in the tree |
| `Delete` | `delete_playlist_with_undo` | a node that is not live: `not_found` | `no playlist or folder <id>` | the node and every node under it gone, their memberships gone, the other nodes as they were (siblings keep their `Seq`), the live track count unchanged |
| `AddTracks` | `add_tracks_with_undo` | no tracks: `failed`, `invalid_options`; a target that is not live (`not_found`) or not a playlist (`wrong_kind`: a folder, an intelligent playlist); a track id not in its decimal spelling or not a live track: `not_found`, naming them, and nothing is added, as upstream refuses the whole call; a track named twice: `invalid_value` (with `allow_duplicates` upstream adds it twice) | an intelligent playlist (`refuse_if_smart`'s message): `wrong_kind`; `no playlist <id>` and a track no longer live: `not_found`; each `refused` only when the session reads nothing written | the members before, then the tracks added, numbered on from the last; a track already there passed over unless `allow_duplicates` |
| `RemoveTracks` | `remove_tracks_with_undo` | no tracks: `invalid_options`; a target that is not live or not a playlist; a track named twice: `invalid_value` | as above | the members before less every row of those tracks, in their order, numbered 1..n; ids not in the playlist in `not_in_playlist` (upstream passes them over) |
| `Reorder` | `reorder_with_undo` | no tracks: `invalid_options` (the app never sends an empty order); a target that is not live or not a playlist; an order that names a track twice, or a playlist that holds a track twice: `invalid_value` (upstream would number them wrongly) | as above | the tracks named first in the order given, then the rest in their order, numbered 1..n; ids not in the playlist in `not_in_playlist` |

- `reorder` writes on no change (*What "unchanged" means*): `changed:
  false`, and the read-back expects the rows written. A rename to the name
  the node has is not called, as upstream's app does not call it (its
  rename field takes it as a cancel): `changed: false`, `rows: 0`, nothing
  written (S4's review). An add with nothing new and a remove with nothing
  found write nothing.
- A create at an index is two upstream transactions: a failure in the
  second is `failed`, `library_changed: true`.
- A name upstream's app never sends is refused, `invalid_value`: empty, a
  control character (C0 or DEL), white space at either end. A repeated or
  long name is stored as given, as the app stores it (S4's review).
- A member edit of a playlist whose `Attribute` or track entries upstream
  cannot read (an `Attribute` not stored as an integer; an entry whose
  `ID` is not text, or a live one whose `ContentID` is not text or whose
  `TrackNo` is not an integer) is refused, `invalid_value`: each of the
  three calls fails on them before it writes (pinned).
- Every refusal, as for the other writes, comes before step 7.

**Outcome**: `status` `edited` with `op`:

| `status` | Fields |
|---|---|
| `edited` | `schema_version`, `op` (`create`, `rename`, `delete`, `add_tracks`, `remove_tracks`, `reorder`), `playlist` (`{ id, name, kind, path }` as the reads give it: the new node, the renamed one, the deleted root), `changed`, `rows`, `overridden_checks`; and per op: `index` (create); `before`, `after` (rename: names; add, remove, reorder: member ids in order); `removed` (delete: each node `{ id, name, kind, path, track_count }`); `not_in_playlist` (remove, reorder) |
| `refused` | `schema_version`, `op`, `id` (or `parent` for a create), `reason`, `message` |
| `failed` | `schema_version`, `op`, `id`, `error`, `library_changed` |

`reason`: `read_only_mode`, `not_at_rest`, `target_unsafe`, `app_running`,
`not_found`, `wrong_kind`, `invalid_value`; the set may grow.

```json
{ "status": "edited", "schema_version": 1, "op": "add_tracks",
  "playlist": { "id": "55", "name": "Warm-up", "kind": "playlist", "path": ["Sets", "Warm-up"] },
  "changed": true, "rows": 2, "before": ["101", "102"], "after": ["101", "102", "103", "104"],
  "overridden_checks": null }
```

**May change**, by change: see *What each call may change*.

**rb**: a new command, `rb library playlist`, beside the read `rb library
playlists`, as `track` stands beside `tracks`:

```
rb library playlist create  [OPTIONS] <NAME> [--parent <ID>] [--folder] [--at <N>]
rb library playlist rename  [OPTIONS] <ID> <NAME>
rb library playlist delete  [OPTIONS] --yes <ID>
rb library playlist add     [OPTIONS] <PLAYLIST> (<TRACK>... | --local-path <PATH>...) [--allow-duplicates]
rb library playlist remove  [OPTIONS] --yes <PLAYLIST> (<TRACK>... | --local-path <PATH>...)
rb library playlist reorder [OPTIONS] <PLAYLIST> (<TRACK>... | --local-path <PATH>...)
      --db <PATH>, --path-map <FROM=TO> (for --local-path), --format <FORMAT>, --json
      --dry-run, --force, --no-interaction, --read-only
```

- One SDK call per command. `--at` counts from 1 (rb's own); rb passes
  `N - 1`. An empty `<NAME>` is a usage error (exit 2).
- **`delete` and `remove` need `--yes`** (decision 4), as `rb library
  delete`: rb has no Undo; rekordbox and upstream's app ask before a track
  leaves a playlist, and a delete takes the nodes under a folder and every
  membership with them. Without it, exit 2 before anything is opened
  (`--dry-run` never needs it). `--yes --force` still asks the in-use
  question unless `--no-interaction`.
- `--local-path` resolves tracks as `rb library edit` resolves them, before
  anything is written; a path that matches no track or several is reported
  and left out, exit 1.
- No form: none of these is a field of a track. A playlist picker (`fzf`,
  as I3's) for a left-out `<PLAYLIST>` is a follow-up.
- `--dry-run`: reads the tree and the members through a private copy and
  says what the change would do: `would create playlist "Warm-up" under
  Sets at 3`; `would rename "Old" to "New"` (or `unchanged`, nothing
  written); `would delete folder "Sets": 2 playlists, 14 entries; the
  tracks stay in the collection`; `would add 3 (2 already in it)`; `would
  remove 2 (1 not in it)`; the new order. Each SDK refusal the reads can
  foresee is `would refuse (<reason>)`. JSON: rb's dry-run shape, as edit's
  (`would_change`, `unchanged`, `would_refuse`, a `summary` line with
  `overridden_checks`).
- Text: `playlist 55 "Warm-up": added 2 track(s) (2 already in it)`,
  `playlist 88 "New" created under Sets at 3`, `folder 12 "Sets" deleted
  with 2 playlist(s) and 14 track entries; the tracks stay in the
  collection`.
  JSON: one line, the SDK's `PlaylistOutcome`.

| Exit | `library playlist` |
|---|---|
| 0 | the change made, or nothing to change |
| 1 | refused (`not_found`, `wrong_kind`, `invalid_value`, the copy), failed, a `--local-path` not found; with `--force`, any answer but `y` |
| 2 | usage (an empty name, no tracks, `--at 0`); `delete` or `remove` without `--yes`; `--force` without a terminal and without `--no-interaction`; a config error; read-only mode |

### What each call may change

| Call | May change | Must not change |
|---|---|---|
| `edit_track`, `analysis_lock` | the track's `Analysed` (bit 7), `rb_local_usn`, `updated_at`; the counter | every other column and row; the share folder; every audio file |
| `edit_my_tags` | the track's `djmdSongMyTag` rows (new, tombstoned); the counter | `djmdMyTag`; `djmdContent`; other tracks' memberships; the share folder; every audio file |
| `edit_playlist`, create | one new `djmdPlaylist` row; with an index, `Seq`, `rb_local_usn`, `updated_at` of the parent's other children; the counter | every other row and table; the share folder; every audio file |
| rename | the node's `Name`, `rb_local_usn`, `updated_at`; the counter (nothing for the name the node has) | as above |
| delete | `rb_local_deleted`, `rb_local_usn`, `updated_at` of the node, the nodes under it and their live `djmdSongPlaylist` rows; the counter | `djmdContent`; other nodes and their members; as above |
| add tracks | new `djmdSongPlaylist` rows of that playlist; the counter | the playlist's other rows; as above |
| remove tracks | the tracks' rows in that playlist (tombstoned); `TrackNo`, `rb_local_usn`, `updated_at` of its members whose number moves; the counter | other playlists; as above |
| reorder | `TrackNo`, `rb_local_usn`, `updated_at` of every member of that playlist; the counter | as above |

The acceptance scripts check this table whole, as for edit and delete: the
dev tool's `diff` compares every table row by row, and every analysis file
byte for byte, against a snapshot taken before each step; the audio files
and the share folder by SHA-256 before and after.

### Tests (cycle 1)

| What | How |
|---|---|
| The lock | set and clear on a fixture track whose `Analysed` has other bits set (kept); the same value again: `changed: false`, the row written once; `2`, `yes`: `invalid_value`, nothing written |
| My Tags | Replace, Add and Remove with the fixture's Situation tags; the same set again: no row, the counter unchanged; an unknown id, a category id and a deleted tag on each operation: `invalid_value` with upstream's message, the copy's SHA-256 unchanged; other tracks' memberships unchanged; `TrackNo` continues per tag |
| My Tag reads | the catalog in upstream's order; two tags with one name both listed; `TrackDetails.my_tags` |
| Playlist tree | create a playlist and a folder at the top and in a folder, at an index (siblings renumbered) and last; a playlist or intelligent playlist as the parent: `wrong_kind`; a missing parent: `not_found`; rename, and rename to the same name (`changed: false`, not written); delete a playlist with members, and a folder with a nested playlist: all tombstoned, the tracks live, the siblings' `Seq` kept |
| Members | add (at the end; already there passed over; with `allow_duplicates` added again; a track not live refuses the whole call; a folder or intelligent playlist refused); remove (every copy; renumbered; an id not in it in `not_in_playlist`); reorder (a partial order; a repeated id and a playlist with a track twice refused; the same order: `changed: false`, written) |
| Write checks | each new call: `not_at_rest` and `app_running` without the override, written with it (`tests/write_checks.rs`) |
| In use, still opens | each new call: each sidecar file refuses with no write event; after every write the copy reopens, passes `quick_check` and reads back |
| Failure | an injected failure after the upstream call: `failed`, `library_changed: true` |
| Upstream pins | every pinned message; each crate behaviour the SDK relies on or guards: the lock, `rename` and `reorder` write on no change; `update_my_tags_with_undo` writes nothing on no change; the crate would create a child under a playlist, add to a folder, and number a repeated or doubled track wrongly. The nightly canary runs them with `write` |
| No writes outside | inotify: nothing written outside the target's folder but the private copies; never the share folder or an audio file |
| JSON | `tests/schema_edit.rs`: the new outcomes, every status; `tests/schema_library.rs`: `my_tags`, the catalog |
| rb | `tests/library_edit_cli.rs` (the lock, the three My Tag forms, names and ids, a name that matches two), `tests/library_my_tags_cli.rs`, `tests/library_playlist_cli.rs` (every op, every exit code, `--yes`, `--local-path`), the dry runs, the form's new rows, read-only refusal before anything is opened (`tests/read_only_cli.rs`, `tests/read_only_no_write_events.rs`), `--force` and `--no-interaction` |

Every test runs under `RBXPORT_TEST=1` and reaches nothing outside its temp
folders.

### Test copies and the end-to-end flow

Unchanged rules: every write goes to a working copy under the test-copy
root, or to a fixture in a test's temp folder; nothing reads or writes the
live library or its share folder. The `populated` fixture base already has
what this cycle needs: upstream's fixture builder makes the My Tag category
Situation with Peak and Warm-up (`crates/rbl-db/src/fixture.rs:116`) and
three playlists of five tracks; folders are made by the flow.

- **The dev tool** (`tools/rbx-addtrack`) gains `my-tags --db <file> --id
  <id> --op replace|add|remove <tag>...` and `playlist --db <file> <op>
  ...`, same conventions (every input a flag, JSON on stdout, exit 0, 1, 2
  or 30), and `edit --set analysis_lock=...` through the existing `edit`.
- **The scripts** (`scripts/testcopy/`): `edit.sh` gains the lock and My Tag
  cases; a new `playlist.sh` runs the playlist set with its in-use case
  first, the marks (`playlisting`) and a snapshot before each step.
  `.rbx-work` counts the new edits; `pack.sh` keeps refusing an edited copy.
- **The flow** (`tools/rbx-addtrack/tests/acceptance.rs`): add, analyse,
  edit (fields, the lock, My Tags), playlist (a folder, a playlist in it,
  the added tracks and a fixture track added, reordered, one removed, the
  playlist renamed, the folder deleted), delete; after each step
  `quick-check` and `diff` against its snapshot, which shows only what *What
  each call may change* allows.

---

## Cycle 2: artwork and Reload Tag

Proposed 2026-12-07, after cycle 1's release (SDK `0.11.0`, rb-cli
`0.13.0`). The cut: artwork (set and clear) and Reload Tag, in one SDK
release (`0.12.0`) and one rb-cli release (`0.14.0`). Five choices are the
operator's, decisions 5 to 9, recorded 2026-12-07 (*Decisions recorded*):
the plan below is written as decided. Decision 7 is a marked departure from
rbxport's app; decision 9 follows the app, against the planner's
recommendation.
Upstream is still read at `v1.11.0`; SDK `file:line`s in this section are
`main` at `e01f514` (`0.11.0`), rb-cli's are `main` at `97c1a68` (`0.13.0`).

What is new: until now only an add wrote into the share folder (its own
analysis files, and the embedded cover upstream's import files). Both items
here are edits that write files there, through upstream's calls, and Reload
Tag is the first edit that reads an audio file. So the cycle adds what the
pattern (*The pattern every new write follows*) did not have: a share guard
that covers every folder upstream's artwork writes go through, and a
read-back of the files as well as the rows.

### Where the SDK and rb stand (after cycle 1)

- **SDK** (`0.11.0`): `add_track`, `edit_track` (18 fields, the analysis
  lock among them: `EditField::ALL`, `library/edit/model.rs:443`),
  `edit_my_tags`, `delete_tracks`, `edit_playlist`. Only `add_track` checks
  the share folder (`check_target` and `plain_share_folders`,
  `library/edit/add.rs:221`, `:244`). `TrackDetails` has no artwork path
  (`row_snapshot` and the delete outcome carry `ImagePath` as stored);
  `tags::read_tags` and `tags::read_artwork` (`tags/read.rs:25`, `:55`) read
  a file's tags and picture through upstream's read.
- **rb** (`0.13.0`): `rb library edit` (`--set`, `--from-json`, `-i`,
  `--dry-run`), `my-tags`, `playlist`, `delete`, `add`; `rb tags artwork`
  prints a file's embedded picture. rb's add preview repeats the share
  checks in its own code (`check_share`, `src/library/add_preview.rs:391`).

### The share guard

Every call that can write into the share folder runs it after the target
guard and the write checks, before anything is opened for writing (S7). It
moves out of `add.rs` into a module built with `rekordbox` that only lists
and stats (`library/share_check.rs`), so the write guard and a public read
are the same code, as the `not_at_rest` refusal and the `write_checks` read
share `library/in_use.rs`:

```rust
/// The copy's share folder, checked as a write into it checks it: the
/// folder, then each folder upstream writes through. Lists and stats only.
pub fn share_check(master_db: &Path) -> Result<PathBuf, ShareProblem>;
pub struct ShareProblem { pub reason: ShareReason, pub message: String }   // share_missing | target_unsafe
```

| Check | Refused | Why |
|---|---|---|
| `<folder of master_db>/share` is a folder, not a link | `share_missing` | as an add checks it today |
| `share/PIONEER`, `share/PIONEER/Artwork` and `share/PIONEER/USBANLZ`, where they exist, are plain folders | `target_unsafe` | as an add checks them today |
| **New**: every entry of `share/PIONEER/Artwork` whose name is three hexadecimal characters, in any letter case, is a plain folder (not a link, not a file); a folder that cannot be listed is refused too | `target_unsafe` | upstream picks the folder inside its call, the first three characters of a new UUID (`Rng::uuid4`, lower-case hex, `crates/rbl-core/src/ids.rs:86`), and makes it with `rbl_core::durable::create_dir_all` (`crates/rbl-core/src/durable.rs:213`, over `std::fs::create_dir_all`), which follows a link. The SDK cannot know the name before the call, so it checks every name upstream could pick. Any case, because on a case-insensitive file system `ABC` is the folder `abc` |

- **Who runs it**: `add_track` (its import files a file's embedded cover in
  one of these folders: `import_covers`, `write.rs:3087`, then
  `import_artwork` `:5042` and `save_embedded_cover` `:6317`, so the new
  check closes the same hole for an add); an artwork set; Reload Tag on a
  track with no artwork, the one case where its call may write a cover. An
  artwork clear, and a reload of a track that has artwork, write no file and
  need no share folder.
- **What it cannot see**: a link made in the share after the listing and
  before upstream's call, by another program on the same copy (the write
  checks look for the database's sidecar files and the programs running,
  not for what changes the share). An artwork set's or a reload cover's
  read-back then finds the new folder outside the share's canonical path
  and fails; an add's read-back does not look where its cover went, so an
  add runs the guard again at step 7, with its second write checks (S7's
  review), which leaves only the moment between that listing and the
  import. A mount point under the share is not looked for, as for an add
  today.
- **`USBANLZ` too** (S7's review): the same rule for
  `share/PIONEER/USBANLZ`'s three-character entries, where an add's
  analysis files go (`<b>/<rest of the row's UUID>/`), so a link there is
  refused before the import instead of failing the add after it. Names
  are compared with the code points HFS+ ignores removed, then NFKC and
  lower-cased.
- **The add's contract changes** by one `target_unsafe` case:
  `library-edits.md` (*The target and the write checks*) says so, and rb's
  add preview calls `share_check` instead of its own copy (R5).

### Artwork: a field of `edit_track`

**Upstream** (*Artwork*, above). `set_artwork_with_undo(content, image)`
(`write.rs:5032`) reads the row's `ImagePath` (`track_edit`, `:4043`; a
track that is not live fails there, before any file), then `set_artwork`
(`:5013`): the extension (`jpg`, `jpeg` or `png` in any case, else `<path>
is not a JPEG or PNG`); the whole image read with `std::fs::read`; a new
UUID; `write_artwork_sizes` (`:6903`): `artwork.<ext>` with the bytes as
given and, when they decode, `artwork_m.jpg` (240×240) and `artwork_s.jpg`
(80×80) cut to the middle square, each through `rbl_core::durable::write`
(`durable.rs:235`: a temporary file in the folder, flushed, renamed into
place, the folder synced); **then** the row (`touch_content`, `:5621`:
`ImagePath`, a new `rb_local_usn`, `updated_at`, the counter, in one
transaction). With no image: `ImagePath` becomes `""` and no file is
written.

**Upstream's app around it**: Add Artwork and Delete Artwork
(`src-tauri/src/details.rs:542`, `:573`), once per selected track
(`each_track`, `commands.rs:5068`, rolled back on a failure). The picker
offers `jpg`, `jpeg` and `png` (`src/ipc/client.ts:561`) and its path goes
to the crate as it is: the app resizes nothing and makes no thumbnail of
its own (the crate makes the two small sizes). The app asks before Delete
Artwork (`src/views/info/InfoPanel.tsx:856`), and its Remove button is off
for one track with no artwork (`InfoPanel.tsx:271`, `:887`); for a
selection it is on once the first track has artwork or the tracks differ
(`:220`), so a mixed selection writes `""` over none.

**SDK reads (S8)**, with `rekordbox`:

```rust
// TrackDetails gains (additive):
pub artwork_path: Option<String>,   // ImagePath as upstream's index gives it, share-relative; None for NULL or ""

/// The image checks an artwork edit makes, as a read, so rb's dry run and
/// form ask the same code. Reads the file once, at most 32 MiB and one
/// byte; writes nothing.
pub fn check_artwork_image(path: &Path) -> Result<ArtworkImage, ArtworkImageRefusal>;
pub struct ArtworkImage {
    pub schema_version: u32, pub path: String, pub format: ArtworkFormat,   // jpeg | png
    pub size: u64, pub sha256: String, pub width: u32, pub height: u32,
}
pub struct ArtworkImageRefusal { pub reason: ArtworkImageReason, pub message: String }
```

- `artwork_path` is upstream's `rbl_index::Library::artwork_path_of`
  (`crates/rbl-index/src/lib.rs:647`), the read upstream's app makes for its
  Artwork tab (`src-tauri/src/details.rs:109`).
- **The image checks**, in this order (decision 7). **Knowingly stricter
  than rbxport, by the operator's choice**: the app's Add Artwork
  (`src-tauri/src/details.rs:542`) passes the chosen file straight to
  `set_artwork_with_undo`, which checks only the extension; the SDK
  refuses, before anything is written, files the app would file:

| Reason | Refused when | Why |
|---|---|---|
| `not_absolute` | the path is relative | the SDK has no working directory to join it to; rb joins it |
| `not_jpeg_or_png` | the extension is not `jpg`, `jpeg` or `png` in any case | upstream's own rule, with its message (`<path> is not a JPEG or PNG`, pinned). First, before the file is looked at |
| `not_a_file` | the path is not there, or is not a regular file once links are followed (a folder, a FIFO, a socket, a device) | upstream reads the file whole: a FIFO would block it, a device could be endless. Checked from the metadata, never by opening |
| `too_large` | over 32 MiB by its size; the read stops at 32 MiB and one byte, so a file that grows is refused too | upstream holds the whole file in memory and decodes it |
| `wrong_signature` | the first bytes are not JPEG's (`FF D8 FF`) for `jpg` or `jpeg`, or PNG's (`89 50 4E 47 0D 0A 1A 0A`) for `png` (the SDK's `sniff_mime`, `tags/artwork.rs:9`) | upstream files the bytes under the extension given; its own embedded-cover path names the file by its bytes (`save_embedded_cover`, `write.rs:6322-6328`) |
| `undecodable` | upstream's `image` crate does not decode it (`image::load_from_memory`, the JPEG and PNG decoders upstream builds, within the crate's default memory limit) | as upstream checks an embedded cover before it publishes it (`write.rs:6329-6331`); so upstream always writes the two small sizes, and the read-back expects three files |
| `unreadable` | the read fails | |

- **`image`** comes in as `sysinfo` did: upstream's own line in `rbl-db`'s
  manifest (`image = { version = "0.25", default-features = false, features
  = ["jpeg", "png"] }`, `crates/rbl-db/Cargo.toml:33`), optional under
  `rekordbox`, so the tree gains no package. The width and height are for
  rb's review and dry run.

**SDK write (S9)**: `EditField::Artwork`, JSON `artwork`, column
`ImagePath`, upstream call `set_artwork_with_undo`. `EditField::ALL`
becomes `[EditField; 19]` (the cycle's minor bump). The value is an image's
absolute path (Add Artwork) or empty (Delete Artwork). It is never mapped:
the image is a file on this machine, not a library path.

The steps, numbered as in *The pattern every new write follows*:

1. Read-only: `refused`, `read_only_mode`; the image is not looked at.
2. The target guard and the write checks; then, for a set, the share guard
   (`share_missing`, `target_unsafe`).
3. The id; for a set, `check_artwork_image`: any refusal is
   `invalid_value` with its message. Its size and SHA-256 are kept for the
   read-back.
4. Upstream's `Writer` on the copy, backups off, its share root the folder
   step 2 checked.
5. `has_track` (`not_found`); the track's row as stored, every column. **A
   clear of a track that shows no artwork** (`ImagePath` NULL or `""`) **is
   not called**: `changed: false`, nothing written (*Chosen for cycle 2*).
6. Before, in the session: a mark of every table but `djmdContent` and
   `agentRegistry` (`read::table_marks`, `library/edit/read.rs:967`); for a
   set, a listing of `share/PIONEER/Artwork` two levels deep (each
   three-character folder, and each entry in it with its type).
7. The call, guarded, given a private copy of the bytes step 3 checked,
   removed when the call returns (decision 10). The copy and the listing
   are made first and the share guard runs again last, right before the
   call. Upstream's extension
   refusal cannot follow step 3 (the same rule); it stays pinned, so an
   upstream that changes it shows. Any error is `failed`, `library_changed: true`, and for
   a set the listing is taken again (*A failure*, below).
8. After, in the session: the row, the edit upstream returned, the listing.
9. The writer is dropped; no sidecar file of the database may remain (with
   the override, recorded).
10. **The read-back**, on a fresh private copy:
    - `quick_check`; `TrackDetails.artwork_path` and `ImagePath` as stored
      are `after`;
    - every other column of the row as it was, but `rb_local_usn` (above
      the one before) and `updated_at`; no other table moved;
    - for a set, `ImagePath` is `/PIONEER/Artwork/<b>/<uuid>/artwork.<ext>`:
      a plain share-relative path (no `.`, `..`, empty name or backslash:
      the rule of `summary::under_share`, `library/edit/summary.rs:22`),
      `<uuid>` in upstream's shape (8-4-4-4-12 lower-case hex), `<b>` its
      first three characters, `<ext>` the extension given, in lower case;
    - the listing after is the one before plus `<b>/<uuid>` (and `<b>` when
      it is new): nothing gone, nothing else new;
    - `<b>/<uuid>` is a plain folder whose canonical path lies under the
      share's canonical `PIONEER/Artwork`, holding exactly `artwork.<ext>`,
      `artwork_m.jpg` and `artwork_s.jpg`, each a regular file with one
      link (each is a new file renamed into a new folder, so no write lands
      on an inode another name shares);
    - `artwork.<ext>` holds the bytes step 3 read (size and SHA-256);
      `artwork_m.jpg` and `artwork_s.jpg` decode as JPEG at 240×240 and
      80×80;
    - the image given has the size, SHA-256 and mtime step 3 saw;
    - for a clear, `ImagePath` is `""`.
11. The outcome.

**Outcome**: `edited` gains `artwork_files`, present for `artwork` only:
each file the call wrote, `{ path, size, sha256 }` (the add's `WrittenFile`,
`library/edit/model.rs:108`), the path share-relative, in name order; `[]`
for a clear. `failed` gains `share_changed` and `share_files`, present for
`artwork` and `reload_tags` only (*A failure*). `EditRefusalReason`
(`model.rs:611`) gains `share_missing`, an additive variant of a
`#[non_exhaustive]` enum (`json-shape.md`, *Versioning rule*).

```json
{ "status": "edited", "schema_version": 1, "id": "123456789", "title": "click 120",
  "field": "artwork", "value": "/srv/covers/click.png", "column": "ImagePath",
  "changed": true, "before": null,
  "after": "/PIONEER/Artwork/3f2/3f2a9c1e-8d4b-4c2a-9e1f-0b7d5a6c4e21/artwork.png",
  "stored_before": "",
  "stored_after": "/PIONEER/Artwork/3f2/3f2a9c1e-8d4b-4c2a-9e1f-0b7d5a6c4e21/artwork.png",
  "artwork_files": [
    { "path": "/PIONEER/Artwork/3f2/3f2a9c1e-8d4b-4c2a-9e1f-0b7d5a6c4e21/artwork.png", "size": 48213, "sha256": "…" },
    { "path": "/PIONEER/Artwork/3f2/3f2a9c1e-8d4b-4c2a-9e1f-0b7d5a6c4e21/artwork_m.jpg", "size": 9120, "sha256": "…" },
    { "path": "/PIONEER/Artwork/3f2/3f2a9c1e-8d4b-4c2a-9e1f-0b7d5a6c4e21/artwork_s.jpg", "size": 2311, "sha256": "…" } ],
  "stored_path": "/Volumes/Music/set/click 120.aiff",
  "local_path": "/srv/music/set/click 120.aiff", "mapped": true,
  "overridden_checks": null }
```

**What "unchanged" means**:

| Edit | Called | `changed` | The row |
|---|---|---|---|
| A set, also of the image the track shows | yes | `true`: a new folder and a new path every time | written |
| A clear of a track with artwork | yes | `true` | written (`""`) |
| A clear of a track without (NULL or `""`) | no | `false` | not written; no file |

**The old artwork's files stay** where they are, on a set and on a clear,
as upstream leaves them (its own words: "the file is left where it is",
`set_artwork`'s comment; its app's Undo puts the path back and keeps the
copies). `before` names the old path. The SDK never removes a file of the
share: another track may name the same file, and the share is the
library's.

**A failure**: before step 7 nothing is written, in the database or the
share. From step 7 on it is `failed`, `library_changed: true`: discard the
copy. Upstream writes the files before the row, so a failure in between
leaves files no row names. The SDK lists `share/PIONEER/Artwork` again:
`share_changed` is `true` when the listing finds a new entry or cannot be
taken, and `share_files` names the new files, share-relative (absent when
the listing failed). They are reported, not removed (decision 6).

**May change**: the track's `ImagePath`, `rb_local_usn`, `updated_at`; the
counter; for a set, one new folder `share/PIONEER/Artwork/<b>/<uuid>/` (and
`<b>` when new) with its three files. **Must not**: every other column, row
and table; every other file of the share, the old artwork's included; the
image given; every audio file.

**Write sites**: the SDK writes no file here; upstream's call does, inside
`set_artwork_with_undo`, as its import files an add's cover. The
`db_writer` entry of `track_edit.rs` in `scripts/write-surface-allowlist.txt`
names the new call and that it writes artwork files into the share.

**rb (R5)**:

- `--set artwork=<IMAGE>`: the image's path; a relative one is joined to
  the working directory, as `rb library add` joins its paths; never through
  the path map. On several tracks each gets its own copy (one folder per
  track), as upstream's app files the image per track. `--set artwork=`
  clears (decision 8): the output names the old path and says its files
  stay; a track without artwork is `unchanged`, with nothing written.
- `--from-json`: `"artwork": "<path>"`, joined as for `--set`; `""` clears.
- **Before anything is written**, and before the `--force` question, each
  image is checked once with `check_artwork_image`; one it refuses is
  reported on stderr and that edit left out, exit 1, as a My Tag name that
  does not resolve.
- **An artwork set needs the share folder**, as an add does
  (`share_missing` names it). The README says so: until now an edit needed
  none.
- **The form**: an `artwork` row after `My Tags`, showing the stored path
  or `-`. Enter edits a path (text, joined to the working directory when
  kept); on keep the check runs, and the row shows `PNG 300×100, 48 kB`, or
  the refusal, which leaves the row as it was. Delete clears (not on a
  track without artwork); `r` puts it back. The review: `artwork: - ->
  /srv/covers/click.png (PNG 300×100), filed as a new copy in the share`, or
  `artwork: /PIONEER/Artwork/… -> - (its files stay in the share)`, and the
  command line. After the `y` the track is read again as today, and the
  image checked again: another SHA-256 than the review's writes nothing,
  exit 1.
- **`--dry-run`**: `share_check` and the image check, reads only: `would
  change: - -> /srv/covers/click.png (PNG 300×100; 3 files)`,
  `would refuse (target_unsafe: …)`, or, for a clear of none, `unchanged (no
  artwork; nothing written)`. A refused image is left out on stderr before
  the plan runs, exactly as the edit leaves it out, so the dry run and the
  edit agree on lines and exit codes. (As built in rb 0.14.0.)
- **Text**: `10001: artwork: - -> /PIONEER/Artwork/3f2/…/artwork.png (3
  files)`; a clear, `10001: artwork: /PIONEER/Artwork/… -> - (the files
  stay)`. JSON: the SDK's `EditOutcome`.
- `--fields artwork_path` for `rb library track`.
- `--force`, `--no-interaction` and read-only mode as for every `rb library
  edit`. rb's add preview calls `share_check`, so it shows the new refusal.

### Reload Tag: `reload_tags`

**Upstream**: `reload_tags_with_undo(content)` (`write.rs:5119`):

1. `prepare` (nothing, on a copy that is not the installed library, with
   backups off).
2. The stored path (`Library::stored_path`, `lib.rs:609`); none is `no
   track <id>`.
3. The file: `track_paths().resolve(&stored)` (`lib.rs:590`,
   `track_path.rs:163`): rekordbox's drive substitution, a cloud track's
   copy on this machine. This is the reads' `library_path` (`library.md`,
   *Where `library_path` comes from*), never the path map's `local_path`.
4. The tags: `rbl_db::import::read_tags` (`import.rs:345`), which opens the
   file read-only (`File::open` and lofty's `Probe::open`, `:307`, `:316`).
   A failure is `WriteRefused` with the read's message (`… is not a file`,
   `… is not a format rekordbox plays`, `could not read …`: `ImportError`,
   `:187`), before any write. A file with no title tag gives its file name
   as the title (`:479`).
5. One immediate transaction. Each column the tags fill is written with an
   update number of its own (`next_usn` and the counter, per column), also
   when its value stays: `Title`, `Commnt`, `Subtitle`, `Lyricist`, `ISRC`;
   `ArtistID`, `GenreID`, `LabelID`, `OrgArtistID`, `ComposerID`,
   `RemixerID` (by name, a new row for a new one: `intern`, `:6383`);
   `AlbumID` (`tagged_album`, `:6357`, with its album artist); `KeyID`
   (`tag_key_id`, `:6861`: the row named exactly as the tag spells the key,
   else a new one); `ReleaseYear`, `ReleaseDate`, `TrackNo`, `DiscNo`;
   `FileType` for MP4; `BPM` only for a track with no analysis
   (`can_reload_tempo`, `:6340`); and, for a track with no artwork, the
   file's picture **written into the share while the transaction is open**
   (`save_embedded_cover`, `:6317`: a JPEG or PNG that decodes, anything
   else passed over; an error is logged and passed over, `:5191`) and
   `ImagePath`.
6. It returns how many columns it wrote and an edit for each column whose
   value changed.

So every reload writes the row (the title at least), and a failure inside
the transaction rolls the rows back but not a cover already written.
Upstream's app runs it on the selection with one Undo, rolled back on a
failure (`commands.rs:4362`), and asks nothing first (`src/app/App.tsx:2198`).

**The audio file is read, never written.** Upstream's reload has no write
to it (its read opens the file read-only); the SDK calls no tag writer in
this call; the tests watch the file through every reload (*Tests (cycle
2)*), and the read-back compares its size, mtime and SHA-256.

**The stored path.** Upstream reads the file the library resolves on this
machine, and its crate has no call that reads the tags from a path the
caller gives (`v1.11.0`). On a machine where the library's paths are
another machine's (`/Volumes/...` where the files sit elsewhere), every
reload is refused: by upstream's read, and first by the SDK's check. What
the SDK does about it:

- **It never works around it.** Reading the tags from the mapped path and
  writing them itself would port upstream's reload (which tag fills which
  column, the album and key rules, the lookup rows); pointing `FolderPath`
  at the local file for the call would be two more writes of the row.
  Neither is planned, and nothing writes the audio file.
- **It says so first.** A track whose resolved file is not a regular file
  here is refused `file_unreachable` before anything is opened for writing;
  the message names the path upstream would read and, when the path map
  covers it, the `local_path` the map gives ("Reload Tag reads the path the
  library resolves on this machine; the path map is not used").
- **Where it works**: on the machine whose paths the library stores, every
  track whose file is there; elsewhere, the tracks added without a map,
  whose stored path is their local path. `rb library paths --db <copy>`
  with no map lists which library paths are files here.

Decision 5: taken, as planned.

**SDK (S10)**:

```rust
#[cfg(feature = "write")]
pub fn reload_tags(master_db: &Path, id: &str, options: &EditTrackOptions) -> ReloadOutcome;
```

One track per call, through `reload_tags_with_undo`. `EditTrackOptions` is
reused (`path_map` only to report `local_path`). The steps:

1. Read-only: `read_only_mode`; nothing is looked at.
2. The target guard and the write checks.
3. The id.
4. Upstream's `Writer` on the copy, backups off.
5. `has_track` (`not_found`). In the session, the stored path and the file,
   resolved with the writer's own `track_paths()`, the handle upstream's
   call uses, so the file checked is the file read. Refused, before any
   write:
   - `file_unreachable`: not there, or not a regular file once links are
     followed;
   - `unsupported_format`: not a format upstream reads (`is_importable`,
     `library/importable.rs:26`, upstream's `is_audio`);
   - `unreadable`: its tags cannot be read (the SDK's `tags::read_tags`,
     over upstream's read);
   - for a track with no artwork (`ImagePath` NULL or `""`): the share
     guard (`share_missing`, `target_unsafe`).
6. Before, in the session: the track's row as stored, every column; every
   row of `djmdArtist`, `djmdAlbum`, `djmdGenre`, `djmdLabel` and
   `djmdKey`; a mark of every other table but `agentRegistry`; the counter;
   the audio file's size, mtime and SHA-256; for a track with no artwork,
   the artwork listing, and whether the file holds a picture and of which
   format (`tags::read_artwork`).
7. The call, guarded. Upstream's refusals, pinned: `no track <id>`
   (`not_found`) and its three read messages (`file_unreachable`,
   `unsupported_format`, `unreadable`), each `refused` only when a reread in
   the session shows the row, the counter and the listing as they were
   (upstream reads before its transaction, so they are). Any other error is
   `failed`, `library_changed: true`, and the listing is taken again.
8. After: the row, the edits upstream returned, the listing.
9. The writer is dropped; sidecar files as for every write.
10. **The read-back**, on a fresh private copy:
    - `quick_check`;
    - the columns that differ from before are among the reload set (below)
      and `rb_local_usn`, `updated_at`; those whose value changed are
      exactly upstream's edits' columns; `rb_local_usn` is above the one
      before (the title is always written);
    - every lookup row there before is as it was; rows were added only to
      the five lookup tables (`djmdArtist`, `djmdAlbum`, `djmdGenre`,
      `djmdLabel`, `djmdKey`), live, each named by a value of the file's
      tags and named by the track's row (or, for an album artist, by its new
      album), and each listed in the outcome's `new_rows`; a new `djmdKey`
      row is named exactly as the tag spells the key;
    - no other table moved;
    - the audio file's size, mtime and SHA-256 are as before;
    - a cover: when `ImagePath` went from none to a path, the artwork
      read-back of S9 (the folder in place and alone, its three files,
      `artwork.<ext>` holding the bytes `read_artwork` gave); otherwise the
      listing as before.

**The reload set**: `Title`, `Commnt`, `Subtitle`, `Lyricist`, `ISRC`,
`ArtistID`, `GenreID`, `LabelID`, `OrgArtistID`, `ComposerID`,
`RemixerID`, `AlbumID`, `KeyID`, `ReleaseYear`, `ReleaseDate`, `TrackNo`,
`DiscNo`, `FileType`, `BPM`, `ImagePath`, and `rb_local_usn`,
`updated_at`. A tag the file leaves empty leaves its column (the title
aside, above).

**The key** (decision 9: as rbxport's app). Upstream looks the tag's key up
by its exact name and makes a row for any other (`tag_key_id`,
`write.rs:6861`). The app's Reload Tag (`src-tauri/src/commands.rs:4362`)
calls `reload_tags_with_undo` with no key check of its own, so a key the
library holds under another name (`8A` in a library that names it `Am`)
gets a new `djmdKey` row named as the tag spells it. The SDK does the same:
no key check, no refusal. The new row is in the outcome's `new_rows`, and
the read-back checks it (a live row, named exactly as the tag's key, the
one the track's `KeyID` names). This differs from `add_track`, which never
leaves a row for a key the library holds under another name (`fix_row`,
`library/edit/add.rs:691`; `library-edits.md`, *Keys*); the docs say so,
and rb's dry run names the row a reload would make.

**Outcome** (`status`):

| `status` | Fields |
|---|---|
| `reloaded` | `schema_version`, `id`, `title` (before), `stored_path`, `file` (the path upstream read), `local_path`, `mapped`, `changed` (a value changed), `columns_written` (upstream's count), `changes` (each `{ column, before, after }` as stored, with `before_name` and `after_name` for the lookup columns), `new_rows` (each `{ table, id, name }`), `cover` (`written`; `kept`: the track had artwork; `none`: the file holds no picture; `passed_over`: it holds one upstream did not take), `artwork_files` (the cover's, or `[]`), `overridden_checks` |
| `refused` | `schema_version`, `id`, `reason`, `message`, `file` (when known) |
| `failed` | `schema_version`, `id`, `error`, `library_changed`, `share_changed`, `share_files` |

`reason`: `read_only_mode`, `not_at_rest`, `target_unsafe`, `app_running`,
`not_found`, `share_missing`, `file_unreachable`, `unsupported_format`,
`unreadable` (`EditRefusalReason`, which gains the new ones additively).

```json
{ "status": "reloaded", "schema_version": 1, "id": "123456789", "title": "click 120",
  "stored_path": "/srv/music/set/click 120.aiff", "file": "/srv/music/set/click 120.aiff",
  "local_path": "/srv/music/set/click 120.aiff", "changed": true, "columns_written": 6,
  "changes": [
    { "column": "Title", "before": "click 120", "after": "Click (Extended)" },
    { "column": "ArtistID", "before": "2001", "after": "2002",
      "before_name": "Someone", "after_name": "Someone Else" } ],
  "new_rows": [{ "table": "djmdArtist", "id": "2002", "name": "Someone Else" }],
  "cover": "kept", "artwork_files": [], "overridden_checks": null }
```

**What "unchanged" means**: a reload always writes the row (every column
the tags fill, the title at least) with new update numbers, also when no
value changes: `changed: false`, `changes` empty, `columns_written` above
0, and rekordbox takes the row as changed. The SDK calls it anyway, as
upstream's app does; rb's dry run says when nothing would change.

**A failure**: as for artwork; and a failure inside upstream's transaction
after its cover was written leaves the cover's files with no row naming
them (`share_changed`).

**May change**: the reload set of the track's row; new rows in the five
lookup tables; the counter; for a track with no artwork, one new artwork
folder. **Must not**: the audio file (its bytes, its size, its mtime);
every other column, row and table; every lookup row already there; every
other file of the share.

**Access and write sites**: `reload_tags` exists only with `write`; its
outcome types need `rekordbox` only. A new `[write]` file,
`library/edit/reload.rs` (upstream's `Writer` and its one call; no SQL of
its own). `tools/write-api-probe` names it, `scripts/check-write-api.sh`
counts it, and `tests/write_access.rs` and `write_access_no_events.rs`
cover it.

**rb (R6)**:

```
rb library reload-tags [OPTIONS] <ID>...
rb library reload-tags [OPTIONS] --local-path <PATH>...
rb library reload-tags --dry-run [OPTIONS] ...   # what each reload would do; writes nothing
      --db <PATH>, --path-map <FROM=TO> (for --local-path and local_path), --format <FORMAT>, --json
      --force, --no-interaction, --read-only
```

- One SDK call per track, in input order, with `rb library edit`'s stop
  rule (a refusal about the track lets the next run; one about the copy,
  and any failure, stop the run).
- No `--yes`: upstream's app asks nothing before Reload Tag (*Chosen for
  cycle 2*); the dry run shows each change first.
- `--local-path` finds the track through the map, as `rb library edit`
  does; the file read is still the library path, and a refusal says so:
  `10001: refused (file_unreachable): Reload Tag reads
  /Volumes/Music/set/a.aiff (the path the library resolves here), not
  /srv/music/set/a.aiff (the path map's): the library's paths are another
  machine's` (rb's usual refusal frame, as built in rb 0.14.0).
- No form: an action with no value.
- `--dry-run`, through a private copy and the SDK's tag read of each
  track's library path: `would reload /srv/music/set/a.aiff: title "click
  120" -> "Click (Extended)", artist "Someone" -> "Someone Else" (a new
  artist); written again: genre, year; a cover would be filed (JPEG
  600×600)`; `would reload; nothing would change (5 columns written
  again)`; `would refuse (file_unreachable: …)`; `key 8A: a new key row
  "8A" (this library names the key Am)`. It says what it cannot know: the
  ids of new rows, and which album upstream picks for an album name and its
  album artist.
- Text: `10001: reloaded: title: "click 120" -> "Click (Extended)"; artist:
  Someone -> Someone Else (new); 6 columns written`; `10001: reloaded,
  nothing changed (5 columns written again)`; `10001: cover filed:
  /PIONEER/Artwork/3f2/…/artwork.jpg (3 files)`. JSON: one line per track,
  the SDK's `ReloadOutcome`.
- `--force`, `--no-interaction` and read-only mode as for `rb library
  edit`. rb's write-surface allowlist gains `reload_tags`, run only with a
  `WriteGrant`.

| Exit | `library reload-tags` |
|---|---|
| 0 | every track reloaded (changed or not) |
| 1 | a track refused or failed; a `--local-path` not found; with `--force`, any answer but `y` |
| 2 | usage; `--force` without a terminal and without `--no-interaction`; a config error; read-only mode |

### What each call may change (cycle 2)

| Call | May change | Must not change |
|---|---|---|
| `add_track` | as before (the share guard's new check refuses more and writes nothing new) | as before |
| `edit_track`, `artwork` set | the track's `ImagePath`, `rb_local_usn`, `updated_at`; the counter; one new folder `share/PIONEER/Artwork/<b>/<uuid>/` (and `<b>` when new) with `artwork.<ext>`, `artwork_m.jpg`, `artwork_s.jpg` | every other column, row and table; every other file of the share (the old artwork's included); the image given; every audio file |
| `edit_track`, `artwork` clear | the track's `ImagePath` (`""`), `rb_local_usn`, `updated_at`; the counter (nothing at all for a track without artwork) | as above, and the whole share |
| `reload_tags` | the reload set of the track's row; new rows in `djmdArtist`, `djmdAlbum`, `djmdGenre`, `djmdLabel`, `djmdKey`; the counter; for a track with no artwork, one new artwork folder | the audio file; every other column, row and table; every lookup row already there; every other file of the share |

### Tests (cycle 2)

| What | How |
|---|---|
| The share guard | a link, a file and an upper-case link (`ABC`) among `Artwork`'s three-character entries: `target_unsafe` for an add, an artwork set and a reload of a track with no artwork, nothing written, the link's target folder still empty; other names (`misc`, `abcd`) not looked at; a clear, and a reload of a track with artwork, need no share folder |
| The image check | each refusal of its table, among them a FIFO named `x.jpg` refused without being opened (the test does not block), a file of 32 MiB and one byte refused by its size, PNG bytes named `.jpg`, a PNG signature that does not decode; a link to a good image taken; the facts (format, size, SHA-256, width, height) of a JPEG and a PNG |
| Artwork set | on a fixture track with no artwork and on one with: the new folder with three files, `artwork.<ext>` the image byte for byte, the small sizes 240 and 80 from a 300×100 image (cut to the middle), the old folder untouched, the image's bytes and mtime unchanged, `artwork_path` read back, every other column and table unchanged; an upper-case `.JPEG` filed as `artwork.jpeg` |
| Artwork clear | a track with artwork: `""`, its files stay; a track with NULL and one with `""`: not called, the copy's SHA-256 unchanged |
| Reload Tag | on a fixture track whose file is tagged (the SDK's `testing` helpers): after an `edit_track` of its title, artist and genre, the reload puts the tags back (`changes`); an artist the library lacks makes one row (`new_rows`); the same reload again changes nothing and writes the row (`changed: false`, the update number moved); a file with no title tag gives its file name; a track with no artwork whose file has a cover: filed (`written`); with no picture (`none`); with a GIF (`passed_over`); an analysed track keeps its BPM |
| Reload refusals | a stored path that is not a file here (`file_unreachable`, the message naming the mapped path), a text file with an audio name (`unreadable`): each with the copy's SHA-256 unchanged |
| Reload Tag and the key | a tag key the library holds in another notation (`8A` where it has `Am`): reloaded, one new `djmdKey` row named `8A`, the track's `KeyID` on it, the row in `new_rows`; a key the library has by that exact name: no new row |
| The audio file | an inotify watch on the audio file and its folder through every reload test: no modify, close-write, attribute, create, delete or move event; its size, mtime and SHA-256 unchanged |
| Write checks, in use, still opens | as in cycle 1, for `artwork` and `reload_tags` |
| Failure | a trigger that aborts the row's update (upstream's own test does it for a reload, `crates/rbl-db/tests/writes.rs:4141`): `failed`, `library_changed: true`, `share_changed` and `share_files` naming the files upstream wrote before the row (artwork) or in its transaction (a reload's cover), which are still there |
| Upstream pins | the crate files bytes that do not decode as given, without the small sizes (`writes.rs:2750`); a clear writes the row on no change; a reload writes every filled column with its own update number, takes the title from the file name, makes a key row named as the tag spells it, and writes its cover before its transaction commits; `create_dir_all` follows a linked three-character folder (on a temp share: why the guard exists); each pinned message. The nightly canary runs them with `write` |
| No writes outside | inotify: an artwork set writes only in its new folder (and a new three-character folder) and the private copies; a clear, and a reload of a track with artwork, write nothing in the share |
| JSON | `tests/schema_edit.rs`: `artwork` edited, `share_changed`, `reloaded`, every status; `tests/schema_library.rs`: `artwork_path`, `ArtworkImage` |
| rb | `tests/library_edit_cli.rs` (a set, a clear, a relative path, a refused image, several tracks), `library_edit_json_cli.rs`, `library_edit_form_pty.rs` (the row and the review), `library_edit_dry_run_cli.rs`, a new `library_reload_cli.rs` (every exit code, `--local-path` through a map, the dry run), `library_add_preview_cli.rs` (the new refusal), read-only refusal before anything is opened (`read_only_cli.rs`, `read_only_no_write_events.rs`), `--force` and `--no-interaction` |

Every test runs under `RBXPORT_TEST=1` and reaches nothing outside its temp
folders.

### Test copies and the end-to-end flow (cycle 2)

The rules stay: every write goes to a working copy under the test-copy root
or to a fixture in a test's temp folder; nothing reads or writes the live
library, its share folder or the music folders; image and audio files are
only read. What the flow gains (S11) to prove artwork and Reload Tag on a
copy of a real library as well as on the fixture bases:

- **Images**: a new working-copy part, `images/` (it must resolve to
  itself, as `audio/` does), filled by `lib/tc.py` with the standard
  library only: a 300×100 PNG (`zlib`), a small JPEG whose bytes are in the
  script, `UPPER.JPEG`, PNG bytes named `.jpg`, text named `.png`, a PNG
  signature that does not decode, a sparse file of 32 MiB and one byte
  named `.png`, a FIFO named `.jpg`, a link `link.jpg` to the JPEG, and
  `cover.gif`.
- **A reload track**: an AIFF (`tc.py` already tags one for the key track)
  with a title, an artist, an album, a genre, a comment, a key in the
  base's notation and a front cover (the JPEG), in `audio/reload/`, added
  by `reload.sh` itself with the tool's `add` and **no path map**, so its
  stored path is its local path and upstream can read it. The tracks
  `add.sh` adds are stored under `--library-prefix`, a path the writing
  machine does not have: they are the refusal case.
- **The dev tool**: `reload-tags --db <file> --id <id> [--path-map
  <pairs>]` (one `reload_tags` call; exit 0, 1 or 2); `artwork-check
  --image <file>` and `share-check --db <file>` (the two reads); an
  artwork edit through the existing `edit --set artwork=<path>`; `readback`
  gains `artwork_path` and, for a track with one, the files of its folder
  (name, size, SHA-256, and a JPEG's or PNG's width and height); `diff`
  gains the `share/PIONEER/Artwork` tree on both sides (each file by path
  and SHA-256: new, gone, changed).
- **`.rbx-work`**: the states `artworking` and `reloading`, the counts
  `artworks` and `reloads`. `pack.sh` refuses a copy with either above 0,
  or with `snapshots/artwork-*` or `snapshots/reload-*`: edits are still
  not packed for the rekordbox machine.
- **`artwork.sh --work <dir> --tool <path>`**: once per working copy, which
  must be `ready` with its recorded SHA-256. Each step with `library/`
  copied to `snapshots/artwork-<step>/` first, the copy marked
  `artworking`, then `ready` with the new SHA-256 (a refusal must leave the
  SHA-256 and the share as they were); after each, `quick-check`, the
  `diff` against the snapshot (only what *What each call may change (cycle
  2)* allows: the row's three columns, the counter, the one new folder),
  the `readback`, and the SHA-256 of every file under `library/share/`
  (unchanged but for the new folder, whose files are the outcome's
  `artwork_files`), `images/` and `audio/` (unchanged). The steps:
  1. **In use**: the empty `master.db-journal`; a set refused
     `not_at_rest`; the file removed however the run ends.
  2. **A set** on an added track with no artwork (the PNG): a new folder,
     three files, `artwork.png` the image byte for byte.
  3. **The same image again**: a second folder; the first stays byte for
     byte.
  4. **`UPPER.JPEG`** on the base's first track: `artwork.jpeg`.
  5. **A clear** of that track: `""`, its files stay; **the same again**:
     `unchanged`, nothing written.
  6. **Refusals** that change nothing: each bad image, a relative path, a
     missing file, `cover.gif` (upstream's message); then a link at
     `library/share/PIONEER/Artwork/<a three-character name not in use>` to
     an empty folder `<work>/trap/`: a set refused `target_unsafe`, and
     `trap/` still empty. The link is removed however the run ends.

  Writes `reports/artwork-report.json` and `.txt`. Exit 1 on any mismatch.
- **`reload.sh --work <dir> --tool <path> <track id>...`**, the ids those
  whose files are not here (an `add.sh` track, a base track): once per
  working copy. The reload track is added first (marked `adding`, then
  `ready`) and its stored path checked to be its local path. Then the
  steps, snapshotted and checked as `artwork.sh`'s, with the copy marked
  `reloading`, and the reload track's file checked by size, mtime and
  SHA-256 after every step:
  1. **In use**: refused `not_at_rest`.
  2. **A reload with nothing to change**: `changed: false`, the row
     written, `cover: kept`.
  3. **After edits** of its title, its artist (to a new name) and its genre
     with the tool's `edit`: the reload puts the tag values back; the
     edit's new artist row stays (upstream leaves it).
  4. **After a clear** of its artwork: the reload files the cover (`cover:
     written`) in a new folder whose `artwork.jpg` is the file's picture
     byte for byte.
  5. **Refusals** that change nothing: each id given (`file_unreachable`),
     an id no live track has (`not_found`).

  Writes `reports/reload-report.json` and `.txt`. Exit 1 on any mismatch.
- **On a copy of a real library** (a base from `take-base.sh`):
  `artwork.sh` runs as on a fixture base (the working copy's share starts
  empty but for `USBANLZ`, so a base track's old artwork names a file the
  copy lacks, which a set and a clear leave alone); `reload.sh` proves the
  write on its own track and the refusal on the base's tracks, whose stored
  paths are the rekordbox machine's.
- **The flow** (`tools/rbx-addtrack/tests/acceptance.rs`): `artwork.sh` and
  `reload.sh` between `playlist.sh` and `delete.sh`, under the end-to-end
  test's watch, with an inotify watch on `audio/` and `images/` that must
  see no write event during those two scripts; the final `diff` against
  the base allows the artwork folders, the reload track and its rows.
- `library-edits.md` (*Test copies*) says all of it.

### Risks (cycle 2)

1. **Files before the row.** An artwork set writes its files, then the row;
   a reload writes its cover inside its transaction. A failure in between
   leaves files no row names: reported (`share_changed`, `share_files`),
   not removed; discard the copy.
2. **The share guard is a listing.** It sees what the share holds when it
   runs; a link made between the listing and upstream's call is caught by
   an artwork set's or a reload cover's read-back, after the write. An
   add's read-back does not look where its cover went: the add lists again
   at step 7, just before the import, which narrows that window but does
   not close it. The write checks (sidecar files, programs running) do not
   look for such a link.
3. **Reload Tag reads the stored path**, not the path map: on a machine
   where the library's paths are another machine's it is refused for every
   track (decision 5).
4. **Reload Tag overwrites.** Every column the file's tags fill, and the
   title from the file name when the file has no title tag, with no Undo in
   rb: an edit made in rekordbox to those fields is replaced. The dry run
   shows each change; the copy is the way back.
5. **A second name for a key.** As rbxport's app, a reload makes a
   `djmdKey` row for a key the library holds under another name (decision
   9), which an add never leaves; rekordbox's key list then shows the key
   twice. It is reported in `new_rows` and shown by the dry run.
6. **Always written.** A reload moves the row's update number even when
   nothing changes, and an artwork set always makes a new folder; rekordbox
   takes the row as changed.
7. **Images from outside.** The SDK's check and upstream's write both
   decode the image with the `image` crate, within its default memory limit
   (an image that needs more is refused, `undecodable`); a panic in either
   is caught by the call's guard (`failed`, `internal`).
8. **Letter case.** The guard's any-case match matters on a
   case-insensitive file system; the on-demand macOS run (`releasing.md`)
   runs before the release, since the target guards change.
9. **rekordbox is not run in this cycle either**: that it draws the artwork
   and takes the reloaded rows rests on the writes being upstream's own and
   on the read-back. Packing an edited copy for the operator's check on the
   rekordbox machine is a follow-up.

### Chosen for cycle 2

Not operator decisions; each follows from the rules above, and the operator
may change any before its slice starts.

| Question | Choice | Why |
|---|---|---|
| Artwork's home | A field of `edit_track` (`artwork`), the image path its value | One track per call, as upstream's app files the image per track; `--set`, `--from-json` and the form as they are; the share checks and the file read-back in a module of their own |
| Reload Tag's home | Its own call, `reload_tags`, and its own command | An action with no value; its outcome is a list of columns, not one field |
| Resizing the image | None, in the SDK or in rb | Upstream's app sends the picked file as it is; the crate keeps its bytes and makes the 240 and 80 squares itself |
| The image path | Never mapped | It is a file on this machine, not a library path |
| A clear of a track without artwork | Not called: `changed: false`, nothing written | Upstream's app offers no Delete Artwork for one track without artwork; writing `""` over none would change nothing but the update number |
| The old artwork's files | Left in place, named in `before` | Upstream leaves them; another track may name them; the share is the library's |
| The share check | One function, `share_check`: a public read and the write guard | rb's previews and the SDK's writes cannot disagree, as with `write_checks` |
| The image check | One function, `check_artwork_image`: a public read and the write's step 3 | The same, for rb's dry run and form |
| Reload Tag and the share | The share guard only for a track with no artwork | Only then can upstream's call write a cover; a copy without a share folder can reload tracks that have artwork |
| `--yes` on `rb library reload-tags` | Not needed | Upstream's app asks nothing before Reload Tag; the dry run shows each change |
| `image` | Upstream's own line, under `rekordbox` | The tree gains no package |

### Decisions (cycle 2)

Decisions 5 to 11 were the operator's, recorded 2026-12-07 (11 after S10's
review) with the
options they were chosen from in *Decisions recorded*: Reload Tag taken
(5), orphan files reported and left (6), the full image check, knowingly
stricter than rbxport (7), a plain clear (8), the tag key as rbxport's app
makes it (9), upstream's artwork call given a private copy of the
checked bytes (10, after S8's review; a marked small departure), and a
stored path that is not absolute here refused (11, after S10's review; a
marked departure).

### Slices (cycle 2)

SDK slices merge into `main` after review, each with targeted checks. rb
slices go on rb-cli's branch `chore/rbx-sdk-v0.12.0` as a draft PR, pinned
by `rev` to the SDK's `main` and moved forward as SDK slices merge
(`releasing.md`, *Development cycles*). Each slice's PR says which checks
ran.

#### S7: the share guard (SDK)

Branch `feat/share-guard`. Agent: `builder`. Review: full (the guard in
front of every write into the share). `library/share_check.rs`
(`rekordbox`; lists and stats), `share_check` public, the add's checks moved
onto it, the new check; `library-edits.md` (*The target and the write
checks*), `library.md`.

Checks: `cargo fmt --check`; clippy for the `rekordbox` build and with
`write`;
`RBXPORT_TEST=1 cargo test --locked -p rbx-sdk --features rbx-sdk/rekordbox,rbx-sdk/test-support,rbx-sdk/write --lib --test edit_add --test edit_add_no_events --test library_share_check`;
`scripts/check-write-surface.py`.

#### S8: artwork reads (SDK)

Branch `feat/artwork-reads`. Agent: `builder`. Review: full, though it
writes nothing: the write's step 3 rests on its checks.
`TrackDetails.artwork_path`, `check_artwork_image`, `ArtworkImage`, the
`image` dependency; `library.md` (*Lists for an edit form*),
`json-shape.md` (*Library*).

Checks: fmt; clippy for the `rekordbox` build;
`RBXPORT_TEST=1 cargo test --locked -p rbx-sdk --features rbx-sdk/rekordbox,rbx-sdk/test-support --test library_artwork --test schema_library`;
`cargo tree -d` shows no second `image`.

#### S9: artwork, the write (SDK)

Branch `feat/edit-artwork`, after S7 and S8. Agent: **`builder-deep`**: the
first edit that writes files, and the read-back of files. Review: full.
`EditField::Artwork`; its steps and read-back; `share_missing`;
`artwork_files`, `share_changed`, `share_files`; the allowlist reason of
`track_edit.rs`; `library-edits.md` (*Artwork*, *Write sites*),
`json-shape.md`, README.

Checks: fmt; clippy with and without `write`;
`RBXPORT_TEST=1 cargo test --locked -p rbx-sdk --features rbx-sdk/rekordbox,rbx-sdk/test-support,rbx-sdk/write --test edit_track --test edit_track_no_events --test edit_upstream_pins --test write_checks --test schema_edit`;
`scripts/check-write-surface.py`.

#### S10: `reload_tags` (SDK)

Branch `feat/reload-tags`, after S9, whose artwork read-back a cover
reuses. Agent: **`builder-deep`**: a new write surface that reads an audio
file. Review: full. `reload_tags`, `ReloadOutcome`, the new reasons, the
new `djmdKey` row checked as any new lookup row (decision 9),
`library/edit/reload.rs` (`[write]`), the probe,
the allowlist, the access tests; `library-edits.md` (*Reload Tag*),
`json-shape.md`, `access.md`, README; the Makefile's test lines gain the
new test files of S7 to S10.

Checks: as S9, with `--test edit_reload --test edit_reload_no_events --test write_access --test write_access_no_events`;
`scripts/check-write-api.sh`.

#### S11: tooling and the end-to-end flow (SDK)

Branch `feat/artwork-reload-tooling`, after S9 and S10. Agent: `builder`.
Review: short (test tooling; no library code). The dev tool's
`reload-tags`, `artwork-check`, `share-check`, and its `readback` and `diff`
additions; `tc.py`'s images and reload track; `artwork.sh`, `reload.sh`;
the marker; `pack.sh`; the flow; the canary's `write` test line;
`library-edits.md` (*Test copies*).

Checks: `cargo clippy --locked --all-targets -p rbx-addtrack -- -D warnings`;
`RBXPORT_TEST=1 cargo test --locked -p rbx-addtrack`; `scripts/tests/run.sh`.

#### R5: artwork in rb (rb-cli)

After S8 and S9 (the pin moved past them). Review: full. `artwork` in
`--set`, `--from-json`, the form and the dry run; `--fields artwork_path`;
the add preview on `share_check`; README (an artwork set needs the share
folder).

Checks: `cargo fmt --check`; `cargo clippy --locked --all-targets -- -D warnings`;
`RBXPORT_TEST=1 cargo test --locked --test library_edit_cli --test library_edit_json_cli --test library_edit_dry_run_cli --test library_edit_form_pty --test library_add_preview_cli --test read_only_cli --test read_only_no_write_events`
and the form's unit tests; `scripts/check-write-surface.py`.

#### R6: `rb library reload-tags` (rb-cli)

After S10. Review: full. The command, its dry run, the refusal's wording
for a track found through the map, README, the allowlist entry.

Checks: fmt and clippy as R5;
`RBXPORT_TEST=1 cargo test --locked --test library_reload_cli --test read_only_cli --test read_only_no_write_events`;
`scripts/check-write-surface.py`.

#### End of cycle 2

1. **Nits**: the cycle's review nits, one cleanup PR per repo (short
   review), before the version PRs.
2. The SDK version PR, `0.12.0`: its `make check` is the cycle's one full
   SDK gate, and the on-demand macOS run goes on its branch (the share
   guard is a target guard: `releasing.md`, *The on-demand macOS run*).
   Then `make release-tag VERSION=0.12.0`.
3. On `chore/rbx-sdk-v0.12.0`: the pin moved to `tag = "v0.12.0"`, the
   lockfile updated, rb-cli's version `0.14.0`, its `make check` once; the
   PR is marked ready.
4. `make bump-consumers TAG=v0.12.0`: rb-cli is reported `PR-OPEN` and left
   alone.
5. Review and merge rb-cli's PR; tag `v0.14.0`.

#### Order (cycle 2)

```
SDK main:      S7 share guard ──┐
               S8 artwork reads ┴──> S9 artwork ──> S10 reload_tags ──> S11 tooling, flow
                                        │                 │
rb-cli branch:                          R5 (S8, S9)       R6 (S10)          (pinned by rev)

end of cycle:  nits ──> SDK 0.12.0 (full gate, macOS run, tag) ──> rb-cli 0.14.0 (pin the tag, full gate, tag)
```

S7 and S8 can start together. R5 can start on S9's merge commit while S10
is built.

---

## Cycle 3 (planned): cues

### SDK

**Read**: `LibraryCopy::cues(id) -> Result<Vec<CueInfo>, LibraryError>`, the
track's cues in position order: `{ id, kind (memory, hot with its letter,
active_loop), position_ms, end_ms (null for a cue point), colour,
memory_colour, comment, beat_loop }`, from `rbl_index::Library::cues_of`
and `rbl_db::details::cue_comments`.

**Write**:

```rust
#[cfg(feature = "write")]
pub fn edit_cue(master_db: &Path, change: &CueChange, options: &EditTrackOptions) -> CueOutcome;

#[non_exhaustive]
pub enum CueChange {
    Add { track: String, pad: CuePad, position_ms: u32 },
    AddLoop { track: String, pad: CuePad, in_ms: u32, out_ms: u32, beats: Option<(u16, u16)> },
    Move { cue: String, position_ms: u32 },
    Pad { cue: String, letter: char },
    Colour { cue: String, colour: Option<u8> },
    Comment { cue: String, comment: String },
    ActiveLoop { cue: String, on: bool },
    Delete { cue: String },
}
pub enum CuePad { Memory, Hot(char) }   // the app's CueKind; the letter A to P
```

- Each change calls what upstream's app calls for it (`cues::apply`,
  `src-tauri/src/cues.rs:107`).
- The SDK refuses first: a cue that is not live (`not_found`, through
  `cue_owner`, as the app reports 0 rows); **a hot cue on a pad that holds
  one** (`pad_taken`, as the app's `apply_recorded`, `cues.rs:249`: the
  crate would put a second cue on the pad).
- Upstream's refusals, pinned: a kind it does not use, an end not after the
  start, a zero length, a pad rekordbox does not have, a memory cue moved to
  a pad, a colour outside the palette, an Active Loop that is not a memory
  loop, `no track`, `no cue`: `invalid_value` or `not_found`.
- Before and after: the track's `djmdCue` rows through `Writer::cue_rows`.
- **The read-back**: only the rows the change names differ, plus the pads a
  pad move shifts and the Active Loop a new one clears; every other track's
  cues unchanged; the analysis files unchanged byte for byte.
- An `AddLoop` is two upstream transactions: a failure after the first
  leaves a cue with no end: `failed`, `library_changed: true`.

**May change**: `djmdCue` rows of the one track (new rows; the columns of
upstream's `CUE_STATE`, `write.rs:888`; `rb_local_usn`, `updated_at`); the
counter. **Must not**: `djmdContent`, the analysis files, other tracks'
cues, the hot cue banks.

### rb

```
rb library cues <ID>                                         the track's cues, with ids (a read)
rb library cue add <TRACK> (--memory | --hot <A-P>) --at <TIME>
rb library cue loop <TRACK> (--memory | --hot <A-P>) --in <TIME> --out <TIME> [--beats <N|1/N>]
rb library cue move <CUE> --at <TIME>
rb library cue pad <CUE> <A-P>
rb library cue colour <CUE> (<COLOUR> | none)
rb library cue comment <CUE> <TEXT>
rb library cue active-loop <CUE> (on | off)
rb library cue delete <CUE>
```

`<TIME>` is milliseconds or `m:ss.fff`. `--dry-run`, `--force`,
`--no-interaction` and read-only mode as for edit. A cue delete is one row
and needs no `--yes`, as rekordbox deletes a cue without asking. No form in
that cycle.

---

## A typed BPM: left out (decision 2)

Not planned: upstream's app types a BPM through its grid editor, which is
app code. Kept here only as a sketch, should a consumer ever need the BPM
column alone (option (b) of the decision, not taken):
`EditField::Bpm`, JSON `bpm`, column `BPM` (hundredths), upstream call
`set_bpm_metadata(id, bpm_before, analysis_path_before, bpm_x100)`
(`write.rs:3783`), the before values read in the writer's session (its
compare-and-set then refuses a change in between: "The track's BPM or
analysis changed", pinned, `failed`). Value: `0` or 40 to 499 with up to
two decimals (upstream's app's range). Refused: a track whose analysis lock
is set (`locked`, as the app refuses); a non-zero BPM on a track with an
analysis path (`grid_owned`: "an analysed track's BPM is its grid's;
upstream's app retimes the grid, which the SDK does not do"). No analysis
file is written. rb: `--set bpm=128.5`, the form's `bpm` row, the dry run.

## Further items

Upstream crate calls outside this scope, for a later plan if wanted:

- **My Tag catalog**: `create_my_tag` (`write.rs:4426`, the new tag named as
  rekordbox names it, at most 50 per category), `rename_my_tag` (`:4478`,
  refuses an empty name and a sibling's name), `delete_my_tag` (`:4529`,
  takes the tag off every track; permanent in the app), and
  `reorder_my_tags_with_undo` (`:4619`).
- **Playlists**: move (`move_with_undo`, `:1488`, which refuses a folder
  into itself but not a playlist as the parent), Sort Items
  (`sort_children_with_undo`, `:1551`), intelligent playlists
  (`create_smart_playlist_with_undo` `:1176`, `set_smart_list_with_undo`
  `:1314`), playlist artwork (`set_playlist_artwork_with_undo`, `:1321`,
  the artwork safety story again).
- **The comment preference**: `refresh_my_tag_comment_with_undo` after a My
  Tag edit, as an option, if a consumer keeps rekordbox's "Add My Tag to the
  Comments" on.

---

## Slices (cycle 1)

SDK slices merge into `main` after review, each with targeted checks. rb
slices go on rb-cli's branch `chore/rbx-sdk-v0.11.0` as a draft PR, pinned
by `rev` to the SDK's `main` and moved forward as SDK slices merge
(`releasing.md`, *Development cycles*).

### S1: My Tag reads (SDK)

Branch `feat/my-tag-reads`. Agent: `builder`. Review: short (a read).
`LibraryCopy::my_tags`, `MyTagCategory`, `MyTag`, `TrackDetails.my_tags`;
`docs/library.md` (*Lists for an edit form*), `json-shape.md` (*Library*).

Checks: `cargo fmt --check`; clippy for the `rekordbox` build;
`RBXPORT_TEST=1 cargo test --locked -p rbx-sdk --features rbx-sdk/rekordbox,rbx-sdk/test-support --test library_my_tags --test schema_library`.

### S2: the analysis lock (SDK)

Branch `feat/edit-analysis-lock`. Agent: `builder`. Review: full (a write).
`EditField::AnalysisLock`; the call and its read-back (the row written on no
change); `library-edits.md` (*Editing a field*: the row, and the
"unchanged" rule per field), `json-shape.md`.

Checks: fmt; clippy with and without `write`;
`RBXPORT_TEST=1 cargo test --locked -p rbx-sdk --features rbx-sdk/rekordbox,rbx-sdk/test-support,rbx-sdk/write --test edit_track --test edit_track_no_events --test edit_upstream_pins --test schema_edit`.

### S3: `edit_my_tags` (SDK)

Branch `feat/edit-my-tags`, after S1. Agent: `builder`. Review: full.
The call, its types and outcome, `library/edit/my_tags.rs` (`[write]`), the
probe, the allowlist, the access and write-check tests, the schema fixture;
`library-edits.md` (*My Tags*), `json-shape.md`, `access.md`, README.

Checks: fmt; clippy with and without `write`; the test line with
`--test edit_my_tags --test edit_my_tags_no_events --test edit_upstream_pins --test write_checks --test write_access --test write_access_no_events --test schema_edit`;
`scripts/check-write-api.sh`; `scripts/check-write-surface.py`.

### S4: `edit_playlist`, the tree (SDK)

Branch `feat/edit-playlist-tree`. Agent: **`builder-deep`**: a new write
surface, the tree's read-back, and the checks that close the crate's holes.
Review: full. `PlaylistChange` with `Create`, `Rename` and `Delete` (the
enum is `#[non_exhaustive]`, so S5's three are additive),
`EditPlaylistOptions`, `PlaylistOutcome`,
`library/edit/playlist.rs` (`[write]`), the probe, the allowlist, the tests;
`library-edits.md` (*Playlists*), `json-shape.md`, `access.md`, README.

Checks: as S3, with `--test edit_playlist --test edit_playlist_no_events`.

### S5: `edit_playlist`, the members (SDK)

Branch `feat/edit-playlist-members`, after S4. Agent: `builder`. Review:
full. `AddTracks`, `RemoveTracks`, `Reorder`; their checks (a folder as
target, a repeated id, a doubled track) and read-backs; the Makefile's
`write` test line gains the new test files of S2 to S5.

Checks: as S4.

### S6: tooling and the end-to-end flow (SDK)

Branch `feat/more-edits-tooling`, after S3 and S5. Agent: `builder`.
Review: short (test tooling; no library code). The dev tool's `my-tags` and
`playlist`, `edit.sh`'s new cases, `playlist.sh`, the marks, the flow, the
canary's `write` test line, `library-edits.md` (*Test copies*).

Checks: `cargo clippy --locked --all-targets -p rbx-addtrack -- -D warnings`;
`RBXPORT_TEST=1 cargo test --locked -p rbx-addtrack`; `scripts/tests/run.sh`.

### R1: the lock in rb (rb-cli)

After S2 (the pin moved past it). Review: full. `analysis_lock` in `--set`,
`--from-json`, the form, the dry run; README.

Checks: `cargo fmt --check`; `cargo clippy --locked --all-targets -- -D warnings`;
`RBXPORT_TEST=1 cargo test --locked --test library_edit_cli --test read_only_cli --test read_only_no_write_events`
and the form's unit tests; `scripts/check-write-surface.py`.

### R2: My Tags in rb (rb-cli)

After S1 and S3. Review: full. `rb library my-tags`; `my_tags`, `my_tags+`,
`my_tags-` in `--set` and `--from-json`, with names per decision 3; the
form's checklist; the dry run; `--fields my_tags`; README; the allowlist
entry (`edit_my_tags`, run only with a `WriteGrant`).

Checks: as R1, with `--test library_my_tags_cli`.

### R3: `rb library playlist create|rename|delete` (rb-cli)

After S4. Review: full. The command, `delete --yes`, the dry runs, README,
the allowlist entry.

Checks: as R1, with `--test library_playlist_cli`.

### R4: `rb library playlist add|remove|reorder` (rb-cli)

After S5. Review: full. The three, `remove --yes`, `--local-path`,
`--allow-duplicates`, the dry runs, README.

Checks: as R3.

### End of the cycle

1. **Nits**: the review nits of the cycle, batched into one cleanup PR per
   repo (short review), before the version PRs.
2. The SDK version PR, `0.11.0`: its `make check` is the cycle's one full
   SDK gate. Then `make release-tag VERSION=0.11.0`.
3. On `chore/rbx-sdk-v0.11.0`: the pin moved to `tag = "v0.11.0"`, the
   lockfile updated, rb-cli's version `0.13.0`, its `make check` once; the
   PR is marked ready.
4. `make bump-consumers TAG=v0.11.0`: rb-cli is reported `PR-OPEN` and left
   alone.
5. Review and merge rb-cli's PR; tag `v0.13.0`.

## Order

```
SDK main:      S1 reads ──> S3 edit_my_tags ──┐
               S2 lock                         ├──> S6 tooling, flow
               S4 playlist tree ──> S5 members ┘
                 │      │              │      │
rb-cli branch:   R1 (S2)  R2 (S1, S3)   R3 (S4)  R4 (S5)       (pinned by rev)

end of cycle:  nits ──> SDK 0.11.0 (full gate, tag) ──> rb-cli 0.13.0 (pin the tag, full gate, tag)
```

S1, S2 and S4 can start together. R1 can start on S2's merge commit while
S3 and S4 are built.

## Risks

1. **Holes the crate leaves to its app.** A child under a playlist, a folder
   as an add target, a repeated or doubled track in a reorder, and (cycle 3)
   a second cue on a pad: the crate writes them, upstream's app never sends
   them. The SDK refuses each before the call, and a pin test shows the
   crate would write it, so an upstream that adds its own check shows up.
2. **Calls that always write.** The lock, a reorder, Reload Tag and three
   cue edits move the row's USN on no change, so rekordbox takes the row as
   changed. The SDK says `changed: false` and the docs and rb say the row
   was written again. A rename would too, and so would an artwork clear of
   a track without artwork, but upstream's app does not call either there,
   and neither does the SDK.
3. **Two-transaction calls.** A create at an index and a loop are two
   upstream transactions; a failure between them leaves a partial edit
   (`library_changed: true`: discard the copy).
4. **Refusals are text.** Upstream gives one error type for every refusal,
   so the SDK tells them apart by pinned messages; an upstream rewording
   fails the pin tests instead of passing as another refusal.
5. **Artwork files come before the row** (cycle 2): a failure after the
   files leaves them unreferenced in the share (`share_changed: true`).
   Cycle 2's risks in full: *Cycle 2*, *Risks (cycle 2)*.
6. **Reload Tag reads the stored path** (cycle 2), not the path map: on a
   machine where the stored paths are not local it is always refused
   (decision 5).
7. **Duplicate My Tag names**: ids are the address; names in rb are a
   convenience that refuses a name two tags share.
8. **Cost**: each call reopens and reads back the whole library through a
   private copy; many playlist edits on a large copy are slow. A batch
   read-back stays a follow-up.
9. **rekordbox is not run in this cycle**, as for edit and delete: that it
   accepts the edited copy rests on the writes being upstream's own, the
   in-use refusal, and the copy reopening with `quick_check` and the
   read-back after every write.

## Decisions recorded

### Operator, cycle 1 (2026-12-07)

Each as the plan recommended.

| # | Question | Decision |
|---|---|---|
| 1 | The cut for this cycle | **(a) The database-only edits**: the analysis lock, My Tags on a track, and the six playlist edits (create, rename, delete, add, remove, reorder), in SDK `0.11.0` and rb `0.13.0`. Artwork and Reload Tag in cycle 2, cues in cycle 3. Not taken: (b) without playlist create, rename and delete; (c) artwork and Reload Tag first. |
| 2 | A typed BPM | **(a) Left out.** Upstream's app types a BPM through its grid editor (`grid::set_tempo`, `src-tauri/src/grid.rs:650`), with its own file journal and grid history: app code; the crate's field call refuses BPM (`write.rs:3926`). Not taken: (b) the BPM column alone through `set_bpm_metadata` (sketched under *A typed BPM*); (c) the crate's retime, `set_bpm`. |
| 3 | How rb names a My Tag | **(b) By id, or by `<category>/<name>`**, resolved through the catalog before anything is written; a name that matches no tag, or two, is reported and that edit left out, exit 1; a name with a comma is given by its id. Not taken: (a) ids only; (c) names only. |
| 4 | `--yes` on `rb library playlist remove` and `delete` | **Required**, as proposed: rb has no Undo, rekordbox and upstream's app ask before a track leaves a playlist, and a delete takes a folder's contents. Without it, exit 2 before anything is opened; `--dry-run` never needs it. As `rb library delete` (`edit-delete-tracks.md`, decision 4). |

### Operator, cycle 2 (2026-12-07)

5 to 8 as the plan recommended; 9 against the recommendation, to follow
rbxport's app; 10 after S8's review, a marked small departure from
rbxport's app; 11 after S10's review, a marked departure from rbxport's
app.

| # | Question | Decision |
|---|---|---|
| 5 | Take Reload Tag at all, given that it reads only the stored path | **(a) Taken as planned**: refused `file_unreachable` before anything is opened for writing wherever the stored path is not a file here, the message naming the path map's local path. Not taken: (b) artwork only, Reload Tag left out of the cycle. |
| 6 | Orphan files after a failure (an artwork set's files, a reload's cover) | **(a) Reported and left**: `share_changed` and `share_files` name them; the copy is to be discarded (`library_changed: true`). Not taken: (b) the SDK removes the folder it can show the call made. |
| 7 | Checks on the image | **(a) The full check**: a regular file, at most 32 MiB, a signature matching the extension, and an image that decodes. **Knowingly stricter than rbxport, by the operator's choice**: the app's Add Artwork (`src-tauri/src/details.rs:542`) passes the chosen file straight to `set_artwork_with_undo`, which checks only the extension. Not taken: (b) without the decode; (c) upstream's rule and the regular-file check alone. |
| 8 | Delete Artwork in rb (`--set artwork=`) | **(a) A plain clear**, no `--yes`; the output says the files stay and names them. Not taken: (b) `--yes` for a clear; (c) no clear in this cycle. |
| 9 | Reload Tag and a tag key the library holds under another name | **(a) As rbxport's app**, changed from the planner's recommendation (b): the app's Reload Tag (`src-tauri/src/commands.rs:4362`) calls `reload_tags_with_undo` with no key check, so the key gets a new `djmdKey` row named as the tag spells it. The SDK does the same, reports the row in `new_rows`, and the read-back checks it; no refusal. Not taken: (b) refused first; (c) fixed after the call as `add_track` fixes it. |
| 10 | What upstream's artwork call is given (recorded 2026-12-07, after S8's review) | **A private copy of the checked bytes**: the image check keeps the exact bytes it read (a crate-internal variant of `check_artwork_image` that gives them with the `ArtworkImage`); the SDK writes them to a new file, `image.<ext>` with the image's extension in lower case (as upstream lowers it: `UPPER.JPEG` is filed as `artwork.jpeg`), in a mode-0700 folder of its own under the system's temp directory, and gives that file to `set_artwork_with_undo`, so upstream files exactly the bytes that were checked. It closes the gap between the check and upstream's read, and a file swapped for a FIFO after the check cannot hang upstream's `std::fs::read`. The copy is removed when the call returns, in every outcome the process lives through (a process killed outright, `SIGKILL` or an abort, leaves it in the temp directory). **A marked small departure from rbxport, by the operator's choice**: the app gives the call the chosen file itself. Not taken: the image given straight to the call, as the app does (the read-back would then catch a change after the check, but only after the write). `library-edits.md`, *Artwork* |
| 11 | Reload Tag and a stored path that does not resolve to an absolute path here (recorded after S10's review) | **Refused `file_unreachable`**, before anything is opened for writing, with the message of a file that is not here (the path map's local path named when the map covers it) and a clause saying the path is not absolute here. Upstream would read such a path from the process's working directory, which is not where the library keeps the file. **A marked departure from rbxport, by the operator's choice**: the app passes the resolved path straight to its read. It also fires for every track of a library made on Windows and read on Linux or macOS (`C:/Music/a.mp3` is not absolute there). `library-edits.md`, *Reload Tag* |

## Chosen in this plan

Not operator decisions; each follows from the rules above, and the operator
may change any before its slice starts.

| Question | Choice | Why |
|---|---|---|
| The analysis lock's home | A field of `edit_track` (`analysis_lock`) | One value, one column, one track: `--set` and the form as they are |
| My Tags' home | Its own call, `edit_my_tags`, with upstream's three operations | A set, not a value; `update_my_tags_with_undo` is upstream's one call for all three |
| Playlists' home | One call, `edit_playlist`, with a change enum | One guard, one read-back framework, one write-site file, one probe entry |
| Calls upstream always writes | Called anyway; `changed` says whether the value changed; the read-back expects the row written. But a rename to the name the node has: not called (S4's review) | Skipping would be a rule upstream does not have; upstream's app does have it for a rename |
| Checks where the crate writes what the app never sends | Refused first: a parent that is not a folder, a name the app never sends, a target that is not a playlist, a repeated or doubled track in a reorder; in cycle 3 a taken pad | The crate would write a tree, a numbering or a pad rekordbox never makes; the same footing as `color` 0 to 8 |
| A track not live in an add | The whole call refused, naming the ids | Upstream refuses the whole call (`write.rs:1810`) |
| The My Tag comment preference | Not taken | The app's preference; upstream's automation leaves the comment |
| The cue panel's 20 ms and ten-cue rules (cycle 3) | Not taken; the taken-pad refusal is | The pad refusal keeps the library whole; the others are the panel's policy. Revisited when cycle 3 is planned |

Cycle 2's choices (artwork's and Reload Tag's homes, the clear, the old
files, the two checks as reads) are in *Cycle 2*, *Chosen for cycle 2*; the
image checks are decision 7, the tag key decision 9.

## Open decisions

None: decisions 1 to 4 (cycle 1) and 5 to 11 (cycle 2) are taken
(*Decisions recorded*).

## Follow-ups

- Cycle 3 (cues), as planned above, with its own plan update before it
  starts.
- After cycle 2: packing an artwork-edited or reloaded copy for the
  operator's check on the rekordbox machine (*Risks (cycle 2)*, 9).
- The *Further items*: My Tag catalog edits, playlist move, Sort Items,
  intelligent playlists, playlist artwork (cycle 2's share guard and image
  check apply to it as they are), the comment preference.
- A playlist picker (`fzf`) for `rb library playlist`, and a cue form.
- A batch read-back for many edits on one copy (`edit-delete-tracks.md`).
