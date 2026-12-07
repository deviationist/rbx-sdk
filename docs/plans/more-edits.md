# More edits: My Tags, artwork, BPM, Reload Tag, the analysis lock, cues and playlists

Status: proposed 2026-12-06; the operator's decisions recorded 2026-12-07
(*Decisions recorded*), none left open. Base branch: `main`. Slug:
`more-edits`. The follow-ups of `edit-delete-tracks.md` (*Follow-ups*, and
the fields its decision 1 left out), surveyed together, with the cut for
the next development cycle (`docs/releasing.md`, *Development cycles*): one
SDK release
(`0.11.0`) and one rb-cli release (`0.13.0`). The rest is planned as later
cycles. Builds on `edit-delete-tracks.md` (the edit pattern), `write-checks.md`
(the two tiers and the override), `add-track.md` (the share folder, the test
copies) and `read-only.md` (`AccessMode`).

Upstream is read at the pinned tag, `v1.11.0`; every upstream `file:line`
below is there, and `write.rs` is `crates/rbl-db/src/write.rs`. SDK
`file:line`s are `main` at `4bca98f`; rb-cli's are `main` at `967e0a4`
(`0.12.0`).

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
   folder adds the share guard (*The share guard for edits*, cycle 2).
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
- `--dry-run`: reads the catalog and the track's tags; an id or name the
  catalog lacks is `would refuse (invalid_value)`; the sets are compared:
  `would change` or `unchanged`.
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

## Cycle 2 (planned): artwork and Reload Tag

Both write into the share folder, so they share one safety story and one
guard. Not started until cycle 1 is released.

### The share guard for edits

Moved from `add.rs` into `library/edit/target.rs` (shared, unchanged for
add) and widened for these two:

- `<folder of master_db>/share` is a folder (`share_missing`, a link is not
  taken); `share/PIONEER` and `share/PIONEER/Artwork`, when they exist, are
  plain folders (`target_unsafe`), as add checks today;
- **new**: every entry of `share/PIONEER/Artwork` named with three
  hexadecimal characters is a plain folder (`target_unsafe`). Upstream
  writes into `Artwork/<first three characters of a new UUID>/<UUID>/`
  through `create_dir_all`, which follows a link; one listing of that
  folder closes the hole.

### Artwork: a field of `edit_track`

**SDK.** `EditField::Artwork`, JSON `artwork`, column `ImagePath`, upstream
call `set_artwork_with_undo` (`write.rs:5032`). The value is the absolute
path of an image on this machine (no path map: it is not a library path),
or empty for Delete Artwork.

Refused before anything is written, in this order after the target and the
write checks:

| Reason | When |
|---|---|
| `share_missing`, `target_unsafe` | the share guard above; for a set only (a clear writes no file) |
| `invalid_value` | the path is not absolute; it is not a regular file after links are followed (a FIFO or a device would block upstream's read); it is over 32 MiB (upstream reads it whole); its extension is not `jpg`, `jpeg` or `png` in any case (upstream's own refusal, pinned, checked first so it comes before anything is read); its first bytes are not a JPEG or PNG signature (the SDK's, *Chosen in this plan*) |
| `not_found` | as `edit_track` |

**What is written** (a set): a new folder
`share/PIONEER/Artwork/<three characters>/<UUID>/` holding `artwork.<ext>`
(the image's bytes as given) and, when the image decodes, `artwork_m.jpg`
and `artwork_s.jpg`; each by upstream's durable write (a temporary file in
that folder, renamed into place). Then the row: `ImagePath`
`/PIONEER/Artwork/<three>/<UUID>/artwork.<ext>`. A clear writes `""` and no
file; the old image's files stay in both cases.

**Outcome**: `edited` gains `artwork_files`, present for `artwork` only:
the share-relative paths of the files the call wrote, in name order.
`failed` gains `share_changed` for `artwork`: true once upstream's call
began, since its files come before the row.

**The read-back** (step 10, beyond the row):

- `ImagePath` is `after`;
- the new folder's canonical path is under the share's canonical
  `PIONEER/Artwork`, and it holds exactly `artwork_files`;
- `artwork.<ext>` has the SHA-256 the image had before the call;
  `artwork_m.jpg` and `artwork_s.jpg`, when listed, start with a JPEG
  signature and are not empty;
- a listing of `share/PIONEER/Artwork` before and after differs by the new
  folder and, when it was new, its three-character parent; nothing else in
  the share changed;
- the image given is unchanged (bytes and mtime).

**What "unchanged" means**: a set always changes the row and writes new
files (`changed: true`). A clear of a track whose `ImagePath` is already
`""` writes the row again with `changed: false`; NULL to `""` is
`changed: true`, though both show no artwork. The read-back expects the row
written in each case.

**May change**: the row's `ImagePath`, `rb_local_usn`, `updated_at`; the
counter; one new folder with up to three files under
`share/PIONEER/Artwork/`. **Must not**: any other file of the share (the old
artwork included), the image given, every audio file, every other row.

**Reads**: `TrackDetails.artwork_path` (additive), the stored `ImagePath`,
or `null` for none.

**rb.**

- `--set artwork=<IMAGE>`: a path, relative to the working directory; on
  several tracks, one copy per track, as upstream's app files the image for
  each selected track (`details.rs:542`). `--set artwork=` removes the
  track's artwork; the files stay (rb says so).
- `--from-json`: `"artwork": "<path>"`.
- The form: an `artwork` row showing the stored path or `-`; Enter takes a
  typed path, Delete removes; the review names the image and that its files
  stay on removal.
- `--dry-run`: the share guard and the image checks as the SDK makes them
  (through a read of the share and the image, writing nothing); `would
  change`, or `unchanged (written again)` for clearing none.
- Text: `<id>: artwork: - -> /PIONEER/Artwork/1a2/…/artwork.jpg (3
  files)`.
- `--fields` gains `artwork_path`.

### Reload Tag: `reload_tags`

**SDK**:

```rust
#[cfg(feature = "write")]
pub fn reload_tags(master_db: &Path, id: &str, options: &EditTrackOptions) -> ReloadOutcome;
```

- One track per call, through `reload_tags_with_undo` (`write.rs:5119`).
- **The file is the stored path as upstream resolves it**, not the path
  map's local path: the SDK resolves it with upstream's own
  `Library::track_paths().resolve` and refuses, before the writer opens,
  a path that is not a regular file this user can read: `file_unreachable`,
  naming the path. So a library whose stored paths are another machine's
  (`/Volumes/...` where the files are elsewhere) cannot be reloaded; the
  docs say so, and upstream would refuse it too (its read comes before any
  write).
- The share guard, since a cover may be written.
- Before and after: the whole `djmdContent` row (every column), in the
  writer's session; the audio file's SHA-256; a listing of
  `share/PIONEER/Artwork`.
- **The read-back**: the columns that differ are among upstream's reload
  set (*Reload Tag*, above) plus `rb_local_usn` and `updated_at`; the audio
  file's SHA-256 is unchanged; the share differs by at most one new artwork
  folder, and then `ImagePath` names its `artwork.<ext>`; new lookup rows
  only in `djmdArtist`, `djmdAlbum`, `djmdGenre`, `djmdLabel` and
  `djmdKey`.
- **Outcome** `reloaded`: `id`, `title`, `stored_path`, `file` (as upstream
  resolved it), `changes` (`[{ column, before, after }]`, the columns whose
  value changed), `artwork_files` (a cover written, or `[]`), `rows`,
  `overridden_checks`. "Unchanged": upstream writes every column the file
  fills, so the row moves whenever the file has a tag, with `changes` empty.

**May change**: the reload set of the track's row; new lookup rows; the
counter; one artwork folder. **Must not**: the audio file, every other row,
every other share file.

**rb**: `rb library reload-tags [OPTIONS] (<ID>... | --local-path
<PATH>...)`: one SDK call per track, in order, with `--set`'s stop rule.
`--dry-run` reads each track's file with the SDK's tag read and lists the
fields whose tags differ from the row; it says what it cannot know (the
album and its album artist as upstream merges them, the lookup ids, whether
a cover is written). No form: an action. `--force`, `--no-interaction`,
read-only mode as for edit.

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
2. **Calls that always write.** The lock, a reorder, an artwork clear,
   Reload Tag and three cue edits move the row's USN on no change, so
   rekordbox's sync sees a change. The SDK says `changed: false` and the docs
   and rb say the row was written again. A rename would too, but upstream's
   app does not call it for the name a node has, and neither does the SDK.
3. **Two-transaction calls.** A create at an index and a loop are two
   upstream transactions; a failure between them leaves a partial edit
   (`library_changed: true`: discard the copy).
4. **Refusals are text.** Upstream gives one error type for every refusal,
   so the SDK tells them apart by pinned messages; an upstream rewording
   fails the pin tests instead of passing as another refusal.
5. **Artwork files come before the row** (cycle 2): a failure after the
   files leaves them unreferenced in the share (`share_changed: true`).
6. **Reload Tag reads the stored path** (cycle 2), not the path map: on a
   machine where the stored paths are not local it is always refused.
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

### Operator (2026-12-07)

Each as the plan recommended.

| # | Question | Decision |
|---|---|---|
| 1 | The cut for this cycle | **(a) The database-only edits**: the analysis lock, My Tags on a track, and the six playlist edits (create, rename, delete, add, remove, reorder), in SDK `0.11.0` and rb `0.13.0`. Artwork and Reload Tag in cycle 2, cues in cycle 3. Not taken: (b) without playlist create, rename and delete; (c) artwork and Reload Tag first. |
| 2 | A typed BPM | **(a) Left out.** Upstream's app types a BPM through its grid editor (`grid::set_tempo`, `src-tauri/src/grid.rs:650`), with its own file journal and grid history: app code; the crate's field call refuses BPM (`write.rs:3926`). Not taken: (b) the BPM column alone through `set_bpm_metadata` (sketched under *A typed BPM*); (c) the crate's retime, `set_bpm`. |
| 3 | How rb names a My Tag | **(b) By id, or by `<category>/<name>`**, resolved through the catalog before anything is written; a name that matches no tag, or two, is reported and that edit left out, exit 1; a name with a comma is given by its id. Not taken: (a) ids only; (c) names only. |
| 4 | `--yes` on `rb library playlist remove` and `delete` | **Required**, as proposed: rb has no Undo, rekordbox and upstream's app ask before a track leaves a playlist, and a delete takes a folder's contents. Without it, exit 2 before anything is opened; `--dry-run` never needs it. As `rb library delete` (`edit-delete-tracks.md`, decision 4). |

## Chosen in this plan

Not operator decisions; each follows from the rules above, and the operator
may change any before its slice starts.

| Question | Choice | Why |
|---|---|---|
| The analysis lock's home | A field of `edit_track` (`analysis_lock`) | One value, one column, one track: `--set` and the form as they are |
| My Tags' home | Its own call, `edit_my_tags`, with upstream's three operations | A set, not a value; `update_my_tags_with_undo` is upstream's one call for all three |
| Playlists' home | One call, `edit_playlist`, with a change enum | One guard, one read-back framework, one write-site file, one probe entry |
| Artwork's home (cycle 2) | A field of `edit_track` (`artwork`), the image path its value | One track per call, as upstream's app files the image per track; one output stream in rb; the share checks and the file read-back in a module of their own |
| Calls upstream always writes | Called anyway; `changed` says whether the value changed; the read-back expects the row written. But a rename to the name the node has: not called (S4's review) | Skipping would be a rule upstream does not have; upstream's app does have it for a rename |
| Checks where the crate writes what the app never sends | Refused first: a parent that is not a folder, a name the app never sends, a target that is not a playlist, a repeated or doubled track in a reorder; in cycle 3 a taken pad | The crate would write a tree, a numbering or a pad rekordbox never makes; the same footing as `color` 0 to 8 |
| A track not live in an add | The whole call refused, naming the ids | Upstream refuses the whole call (`write.rs:1810`) |
| The My Tag comment preference | Not taken | The app's preference; upstream's automation leaves the comment |
| The cue panel's 20 ms and ten-cue rules (cycle 3) | Not taken; the taken-pad refusal is | The pad refusal keeps the library whole; the others are the panel's policy. Revisited when cycle 3 is planned |
| The artwork image (cycle 2) | A regular file, at most 32 MiB, with a JPEG or PNG signature | Upstream reads any file with that extension whole and files undecodable bytes as given; its own embedded-cover path validates first |

## Open decisions

None: decisions 1 to 4 are taken (*Decisions recorded*).

## Follow-ups

- Cycle 2 (artwork, Reload Tag) and cycle 3 (cues), as planned above, each
  with its own plan update before it starts.
- The *Further items*: My Tag catalog edits, playlist move, Sort Items,
  intelligent playlists, playlist artwork, the comment preference.
- A playlist picker (`fzf`) for `rb library playlist`, and a cue form.
- A batch read-back for many edits on one copy (`edit-delete-tracks.md`).
