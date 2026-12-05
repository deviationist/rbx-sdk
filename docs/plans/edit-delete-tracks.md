# Phase 3, next edits: edit a track's fields, and delete tracks

Status: proposed 2026-12-05; the operator's decisions recorded the same day
(*Decisions recorded*). Base branch: `main`. Slug: `edit-delete-tracks`. One
development cycle (`docs/releasing.md`, *Development cycles*): one SDK
release (`0.8.0`) and one rb-cli release (`0.9.0`). Builds on `add-track.md`
(the target rules, the test copies, the dev tool and its scripts),
`read-only.md` (the `write` feature and `AccessMode`) and `path-mapping.md`.
Upstream is read at the pinned tag, `v1.11.0`; every `file:line` below is
there.

## Why

`add_track` puts a track into a library copy. Two edits are still missing: a
track's fields corrected (artist, genre, key, rating, …) and a track taken
out of the collection. Upstream's library crate (`rbl-db`) writes both, and
its app runs them on libraries rekordbox opens. The SDK wraps those calls;
rb-cli is the first consumer.

## Goal

1. **Edit one field of one track** (`edit_track`, behind `write`), through
   the upstream call its app uses for that field, read back.
2. **Delete tracks**: rekordbox's Remove from Collection (`delete_tracks`,
   behind `write`), through upstream's own removal, read back.
3. **rb-cli**: `rb library edit` and `rb library delete`, with the key tag
   written on a key edit (`--write-key-tag`) the way `rb library add` writes
   it.
4. **Test copies only** while this is built: the dev tool and the scripts
   gain edit and delete, a fixture base with playlists, and the end-to-end
   flow the operator asked for: add, analyse, edit, delete.
5. **The library stays usable**: a library in use is refused, and the copy
   must reopen, pass `quick_check` and read back after every write
   (decision 5).

## The rules this round follows

- **Mirror upstream.** The SDK offers what upstream's library crates offer,
  no more and no less, by calling them; it never ports or copies their
  logic. Where only upstream's app (`src-tauri`) does something, this plan
  says so and plans no port. Upstream's behaviour is the specification,
  including what rekordbox does as upstream cites it (`[static …]`,
  `[OBS …]`).
- **Safety.** The operator: "let's ensure that we don't break anything.
  This goes for our audio files and Rekordbox DB file." Every write in this
  cycle goes to a test copy; *Safety* says how, and what each call may and
  may not change.
- **Access.** Writes need the `write` feature and `AccessMode::ReadWrite`
  (`docs/access.md`). rb writes by default; read-only mode is its switch.
- **Cycle.** Slices run targeted checks; one full gate at the end; one SDK
  release and one rb release (*Slices*).

## Non-goals

- **Undo.** Not a real choice here: see *Undo* under *What upstream offers*.
  The way back is the copy the caller keeps.
- **What only upstream's app does**: a typed BPM through its grid editor,
  all-or-none edits over a selection, the My Tag comment rule, the "Library
  Protection" preference, the confirm dialog (rb asks for `--yes` instead,
  decision 4).
- **Installing into a live library.** Unchanged from `add-track.md`: the SDK
  never installs, and nothing here writes a live library or its share folder.
- **Deleting files.** Upstream's removal leaves the audio, analysis and
  artwork files; so does the SDK.
- Cue, playlist and My Tag catalog edits, Reload Tag, the analysis lock and
  artwork (follow-ups; decision 1 settles what the first cycle takes).

## What upstream offers at `v1.11.0`

Read from upstream's checkout at the tag: `crates/rbl-db/src/write.rs`
(written `write.rs` below), the rest of `crates/rbl-db/src/`,
`docs/reference/library-undo.md`, `docs/user/analysis-settings.md`,
`docs/user/applescript.md`, and the app's `src-tauri/src/details.rs`,
`commands.rs`, `key_tag.rs`, `grid.rs`, `relocate.rs` and
`scripting/collection.rs`.

### Edits and deletes

Every write below also sets the row's `rb_local_usn` and `updated_at` and
moves the `agentRegistry` update counter, in one immediate transaction.
"Undo" says whether upstream's app records the action in its history.

| Operation | Upstream function (file:line) | What it changes | Undo upstream | Refuses | Where |
|---|---|---|---|---|---|
| Title, lyricist | `Writer::set_field_with_undo` `write.rs:3919` → `set_field` `:3854` → `touch` `:5631` | `djmdContent.Title`, `Lyricist`, as given | yes | — (the app: a title for more than one track) | crate |
| Artist, album, genre, label, original artist, composer, remixer | same → `touch_reference` `:5285`, `intern` `:6383` | `ArtistID`, `AlbumID`, `GenreID`, `LabelID`, `OrgArtistID`, `ComposerID`, `RemixerID`; the name trimmed, found by name or made as a new `djmdArtist`, `djmdAlbum`, `djmdGenre` or `djmdLabel` row (which stays, also after Undo); an emptied box points at `""` | yes | — | crate |
| Year, track number, disc number, DJ play count | same → `touch_number` `:5279`, `parse_number` `:6297` | `ReleaseYear`, `TrackNo`, `DiscNo`, `DJPlayCount`; empty is 0 | yes | not a whole number; above 9999 (year, track number), 999 (disc), 999,999 (play count) | crate |
| Key | same → `touch_key` `:5314` | `KeyID`: the `djmdKey` row with exactly that `ScaleName`; empty clears to NULL | yes | a name no `djmdKey` row has (no row is made: its `Seq` is unexplained) | crate |
| Rating | `set_rating_with_undo` `:3757` → `set_rating` `:3745` | `Rating`, 0 to 5 stars | yes | above 5 | crate |
| Colour | `set_color_with_undo` `:3821` → `set_color` `:3810` | `ColorID`, as text; the app's No Color is `"0"` (never NULL, which reads the same, so a NULL track already shows it) | yes | nothing (the app offers `"0"` and the ids 1 to 8: `COLOR_CHOICES`, `src/views/info/fields.ts:83`; `InfoPanel.tsx:386`) | crate |
| Comment | `set_comment_with_undo` `:3802` → `set_comment` `:3796` | `Commnt`, as given | yes | — | crate |
| Key into the file's tag (rekordbox's "Write the value to the ID3 tag") | `rbl_db::key_tag::swap_key` (`crates/rbl-db/src/key_tag.rs:140`), called by the app's `set_track_field` (`src-tauri/src/details.rs:656`) through `write_recorded` (`src-tauri/src/key_tag.rs:104`) | the audio file's `TKEY` (MP3, AIFF) or first `INITIALKEY` (FLAC), for the tracks whose key the edit changed, with the name as edited; after the library | the app's entry puts each file's key back with the library's (#507) | passes over WAV, M4A, a read-only file, a track with no path, a tag it cannot read strictly | **app**, composing crate calls |
| BPM typed in the info panel | crate: `set_field(Bpm)` → `set_bpm` `:5224` (20 to 400 BPM; the grid retimed into a new analysis folder). The app uses neither: `grid::set_tempo` (`src-tauri/src/grid.rs:650`; 0 or 40 to 499 BPM, its grid editor and grid history) over `set_bpm_metadata` `:3783` and `save_grid_revision_if_current` `:4711` | `BPM`; the `.DAT`, `.EXT`, `.2EX` grid | the app's grid history | the app: more than one track, a locked grid, a grid with tempo changes; `set_field_with_undo` refuses BPM | the app's path is **app only** |
| My Tags | `set_my_tags_with_undo` `:4160`, `update_my_tags_with_undo` `:4080`, `put_my_tag_with_undo` `:4218`; the app's "Add My Tag to the Comments" preference adds `refresh_my_tag_comment_with_undo` `:4252` | `djmdSongMyTag`; with the preference, `Commnt` | yes | a tag id the library does not hold | crate; the comment rule is the app's |
| Artwork | `set_artwork_with_undo` `:5032` → `set_artwork` `:5013` | `ImagePath`; the image copied into `share/PIONEER/Artwork/…` (left there when cleared or undone) | yes (the path) | not a JPEG or PNG | crate |
| Reload Tag | `reload_tags_with_undo` `:5119` | each column the file's tags change, lookup rows, embedded artwork | yes | a file it cannot read | crate |
| Analysis lock | `set_analysis_lock` `:4735` | bit 7 of `Analysed` | no | — | crate |
| Remove from Collection (menu, Delete key) | `delete_tracks` `:5520`; the app's `remove_from_collection` (`src-tauri/src/commands.rs:5029`) sends a slice of 100 per call | per track: `djmdContent.rb_local_deleted = 1`; every live `djmdSongPlaylist` row of the track tombstoned; each playlist it was in renumbered 1..n (`renumber_from` `:7077`); one USN per row | none: permanent; the app clears its whole history and asks first | nothing; an id that is not a live track is passed over | crate |
| Missing File Manager › Delete | `delete_track` `:5473`, one call per track (`src-tauri/src/relocate.rs:769`) | the same, one transaction per track | none | nothing | crate |
| Checked removal (scripting `remove collection tracks`, for companion apps) | `delete_tracks_checked` `:5526` (`src-tauri/src/scripting/collection.rs:15`) | the same, one transaction | none | the library's id is not the one given; no tracks or more than 200; a track's stored path is not the one given; another live track has the same file and is not in the batch | crate |
| Undo and Redo of a field edit | `undo_track_edit` `:4002`, `redo_track_edit` `:4009`, `check_track_edit` `:4023`, `step_track_edits_at_once` `:4363` | the exact stored value back | — | `Conflict` when the track no longer holds what the entry expects (#506) | crate; the history is the app's |
| One edit over several tracks | the app's `each_track` and `roll_back` (`src-tauri/src/commands.rs:5068`, `:5098`): one `*_with_undo` call per track; when one fails, the ones done are undone with `undo_track_edit` | — | one entry | — | **app only** |

Not editable upstream (module docs of `crates/rbl-db/src/details.rs` and
`TrackField`, `write.rs:221`): the album artist (it lives on the shared album
row), the mix name (`Subtitle`, written only by import and Reload Tag), the
"Message" and "Publish track information" fields (`DeliveryComment`,
`DeliveryControl`), `HotCueAutoLoad`. `contentCue` and `contentFile` are
refused outright (`Unsupported`, `write.rs:283`).

### What rekordbox does, as upstream cites it

- **A field edit over a selection writes only the tracks whose value
  differs** [static 7.2.19 `TrackInfoConcreteMediator::updateDB`
  @0x100371814; OBS rekordbox 7.2.14, #279]. Upstream's `*_with_undo` calls
  do the same per track: a track that already shows the value keeps its row,
  `rb_local_usn` and `updated_at`, and the edit comes back empty. The plain
  `set_*` calls always write.
- **Title is one track at a time**: rekordbox greys the box out for a
  selection [static 7.2.11 `TrackInfoConcreteMediator::isTrackEditabled`];
  the app refuses it (`src-tauri/src/details.rs:610`).
- **Empty values**: an emptied reference box writes `""` [OBS 7.2.14,
  Composer and Remixer, #279; the other boxes ASSUME]; an emptied number box
  writes 0 [OBS 7.2.14, #279]; a cleared key writes NULL [UNKNOWN what
  rekordbox writes].
- **The key tag**, with "Write the value to the ID3 tag" on (`writeKeyInTag`,
  off by default) [OBS rekordbox 7.2.14; static 7.2.19
  `DatabaseMediator::modifyTagData` @0x100c47d50]: after the library, only
  for the tracks the edit changed, with the name as edited whatever the key
  display format (`Am` stays `Am` under Alphanumeric); a cleared key empties
  the tag's key; a file it cannot write is passed over without a message.
- **Remove from Collection**: the Delete key in the Collection asks first,
  then passes every selected track to `DatabaseIF::removeFromCollection`
  [static 7.2.19 @0x1004069b8; manual 7.2.18 p.20]. A soft delete sets
  `rb_local_deleted = 1` and nothing else [OBS on 919 deleted rows, module
  docs of `write.rs`]. The app's wording: "This can't be undone. The files
  stay where they are."
- **rekordbox has no library Undo** [static 7.2.19: no browse, tree,
  collection or database code calls `juce::UndoManager`;
  `library-undo.md`, *rekordbox*].

### What a delete leaves

Upstream's removal changes `djmdContent` and `djmdSongPlaylist` only. It
leaves the audio file, the analysis files (`.DAT`, `.EXT`, `.2EX`, `.3EX`),
the artwork files, and the track's rows in `djmdCue`, `djmdSongHistory`,
`djmdSongTagList`, `djmdSongMyTag` and `djmdSongHotCueBanklist`. Upstream
does not say whether rekordbox tombstones any of those; it offers no choice,
so neither does the SDK.

### The gate

`Writer::open` (`write.rs:1020`) opens through `Library::open`, which refuses
a read-write open of the installed library while rekordbox runs or under
`RBXPORT_TEST` (`write_refusal_reason`, `crates/rbl-db/src/lib.rs:255`), and
refuses a library whose schema is degraded. `prepare` (`write.rs:5752`)
checks again before every write and takes the first-write backup unless
`disable_automatic_backups` (`:1038`) was called. The app adds a lock that
orders edits with its Undo (`edit_gate`) and the "Library Protection"
preference: app only.

### Undo

Upstream's Undo is its app's session history (`AppState::edit_history`: up
to 50 entries in memory, never saved; `library-undo.md`, *How library
history works*). The crate supplies the pieces (the `TrackEdit` each
`*_with_undo` returns, `undo_track_edit`, the conflict check), but `TrackEdit`
has private fields and no serialisation, so an entry cannot outlive the
process that made it, and the history that holds entries is app code. An rb
run is one process: a later run has nothing to undo with. rekordbox has no
library Undo either, and a delete has none upstream (permanent). So Undo is
out of this cycle without a choice to make; a long-running consumer that
wants in-process Undo is a follow-up.

### Batch

The crate's batches are `delete_tracks` (many tracks, one transaction),
`step_track_edits_at_once` (Undo or Redo of many edits at once) and
`write_my_tag_comments_with_undo`. A field edit over a selection is the app's
loop (`each_track`), all or none through `roll_back`: app code. So the SDK
edits one track per call, and rb applies the calls in order (decision 2).

## Design

### The target

`edit_track` and `delete_tracks` take the same target as `add_track`: a copy
the caller owns, in a folder of its own (`library-edits.md`, *The target*).
Refused before anything is written, with the same reasons and the same
checks: `not_at_rest` (any `-wal`, `-shm` or `-journal`, or rekordbox's
other library files, by a listing taken before any stat) and `target_unsafe`
(not there, a symlink, not a regular file, more than one hard link, the
installed library). Neither call writes the share folder, so `share_missing`
is add's alone; upstream's `LibraryLocation` still gets `<folder>/share` as
its share root, which these calls never write. The guard moves out of
`add.rs` into `library/edit/target.rs` (behind `write`), shared and
unchanged for add.

Upstream's `Writer` is opened on the copy as add opens it:
`is_real_install: false`, automatic backups off before the first write (the
copy is the backup). When the writer is dropped, no `-wal`, `-shm` or
`-journal` may remain.

### Editing a field: `edit_track`

```rust
#[cfg(feature = "write")]
pub fn edit_track(master_db: &Path, id: &str, edit: &FieldEdit, options: &EditTrackOptions) -> EditOutcome;

pub struct EditTrackOptions {
    pub access: AccessMode,          // default ReadOnly: refused before anything is looked at
    pub path_map: Option<PathMap>,   // only to report local_path; the edit opens no audio file
    pub passphrase: Option<String>,  // None: rekordbox's own; Debug never prints it
}

#[non_exhaustive]
pub enum EditField {
    Title, Artist, Album, Genre, Label, OriginalArtist, Composer, Remixer, Lyricist,
    Year, TrackNumber, DiscNumber, PlayCount, Key, Rating, Color, Comment,
}

pub struct FieldEdit { pub field: EditField, pub value: String }
```

One field of one track per call: the unit upstream writes. The value is
text, as upstream's information panel hands it over; the rules are
upstream's (*Edits and deletes*):

| `field` (JSON) | Upstream call | Column | Value |
|---|---|---|---|
| `title`, `lyricist` | `set_field_with_undo` | `Title`, `Lyricist` | stored as given |
| `artist`, `original_artist`, `composer`, `remixer` | `set_field_with_undo` | `ArtistID`, `OrgArtistID`, `ComposerID`, `RemixerID` | a name, trimmed: the `djmdArtist` row of that name, made when there is none; empty points at `""` |
| `album`, `genre`, `label` | `set_field_with_undo` | `AlbumID`, `GenreID`, `LabelID` | the same, in `djmdAlbum`, `djmdGenre`, `djmdLabel` |
| `year`, `track_number` | `set_field_with_undo` | `ReleaseYear`, `TrackNo` | a whole number 0 to 9999; empty is 0 |
| `disc_number` | `set_field_with_undo` | `DiscNo` | 0 to 999; empty is 0 |
| `play_count` | `set_field_with_undo` | `DJPlayCount` | 0 to 999,999; empty is 0 (Reset DJ Play Count is `0`) |
| `key` | `set_field_with_undo` | `KeyID` | the exact name of a `djmdKey` row the library has, trimmed; empty clears |
| `rating` | `set_rating_with_undo` | `Rating` | 0 to 5 |
| `color` | `set_color_with_undo` | `ColorID` | `1` to `8`, the ids upstream's app offers (their names are the library's `djmdColor`); `0` or empty is No Color, sent as `"0"` as the app sends it |
| `comment` | `set_comment_with_undo` | `Commnt` | stored as given |

The SDK checks only what it needs to pick the call: `rating` must parse as
a number, and `color` must be empty, `0` or `1` to `8`, which upstream's
crate does not check but its app never sends otherwise. Every other rule is
upstream's, and its refusal message is passed through. Upstream's
refusals of a value are told apart by their messages, each pinned against
upstream's source; any other refusal is a failure (step 6). A key name the
library does not have is refused, as upstream refuses it, and the message
lists the library's key names. The `*_with_undo` calls are used because they
are what upstream's app calls and they carry rekordbox's rule that a track
already showing the value is not written; the `TrackEdit` they return is
read for whether it is empty and then dropped (no Undo).

Refused before anything is written:

| Reason | When |
|---|---|
| `read_only_mode` | `access` is `ReadOnly`; checked first, nothing is looked at |
| `not_at_rest` | **the library is in use**: a listing of the copy's folder (taken before any stat) holds a `-wal`, `-shm` or `-journal` of any database, of any size, or rekordbox's own working files (`masterPlaylists6.xml`, `automixPlaylist6.xml`, `networkAnalyze6.db`, `networkRecommend.db`, `master.backup*.db`; names compared ignoring case). Checked before upstream's writer opens the copy, so nothing is opened for writing |
| `target_unsafe` | `master_db` is not there, is a symlink, is not a regular file, has more than one hard link, or is the installed library |
| `not_found` | the id is not a number as the library reads spell it (checked with the target, before upstream's writer opens the copy: such a track could be edited but not read back), or it is not a live track (checked after the writer opens the copy, before any write) |
| `invalid_value` | upstream refuses the value (its pinned messages), or `rating` is not a number, or `color` is not empty, `0` or `1` to `8` |

Steps, in order. The library does not change before step 6; every refusal
comes before it.

1. `access` is read-only: `refused`, `read_only_mode`. Nothing is looked at.
2. The target (*The target*). Then the id: one that is not a number in its
   own decimal spelling (`id.parse::<u64>()` gives it back as given) is
   `refused`, `not_found`, since the library reads address a track by its
   id as a number and the edit could not be read back.
3. Upstream's `Writer` on the copy, automatic backups off.
4. The id is not a live track (`Writer::has_track`, the id looked up as
   given): `refused`, `not_found`, after the writer opens the copy and
   before any write. Upstream's app passes such an id over; the SDK says
   so.
5. Before, in the writer's own session: the track's title and stored path,
   the field as the track details show it, the column as stored.
6. The upstream call. Its refusal of the value is `refused`,
   `invalid_value`, with upstream's message: only the pinned messages, for
   the fields whose call gives them (a number field's `is not a whole
   number` or `is outside 0 to`, a rating's `is not a rating between 0 and
   5`, a key's `is not a key the library knows`), which upstream makes
   before it writes anything. Any other `WriteRefused` (on any field, such
   as the update counter's, which comes inside upstream's transaction) is
   `failed`, `internal`, with upstream's message; it and any other error
   are `library_changed: true` (discard the copy).
7. After, in the same session: `changed` (the edit upstream returned is not
   empty), the column as stored, the field as shown.
8. The writer is dropped. No `-wal`, `-shm` or `-journal` may remain.
9. **The library still opens**: the copy is reopened and decrypted through
   a fresh private copy (`library.md`, *The copy rule*), and `quick_check`
   passes. Then the read-back: the track's details show `after`; the column
   holds `stored_after`; when `changed` is false, the row's `rb_local_usn`
   and `updated_at` are what they were. A mismatch is `failed`, `internal`,
   `library_changed: true`.
10. `edited`.

Every upstream call is guarded as in `add_track`: a panic is `failed`
(`internal`), with `library_changed` as that step knows it. Nothing unwinds
out of `edit_track`.

**Outcomes** (`status`):

| `status` | Fields |
|---|---|
| `edited` | `schema_version`, `id`, `title`, `field`, `value` (as given), `column`, `changed`, `before`, `after` (as the SDK's track details show the field: a name, a number, the colour's name in this library, text, or `null`), `stored_before`, `stored_after` (the column as stored: text, integer or `null`), `stored_path`, `local_path` (the library path through `path_map`), `mapped` (absent unless a map is set, as in the library reads) |
| `refused` | `schema_version`, `id`, `field`, `value`, `reason`, `message` |
| `failed` | `schema_version`, `id`, `field`, `value`, `error` (`{ kind, message }`), `library_changed` |

`reason` is one of `read_only_mode`, `target_unsafe`, `not_at_rest`,
`not_found`, `invalid_value`; the set may grow (`#[non_exhaustive]`).

### Deleting tracks: `delete_tracks`

```rust
#[cfg(feature = "write")]
pub fn delete_tracks(master_db: &Path, ids: &[String], options: &DeleteTracksOptions) -> DeleteOutcome;

pub struct DeleteTracksOptions {
    pub access: AccessMode,          // default ReadOnly
    pub path_map: Option<PathMap>,   // only to report local_path
    pub passphrase: Option<String>,
}
```

rekordbox's Remove from Collection, through upstream's `Writer::delete_tracks`:
every track given, in one transaction.

Refused before anything is written:

| Reason | When |
|---|---|
| `read_only_mode` | `access` is `ReadOnly`; checked first, nothing is looked at |
| `not_at_rest` | **the library is in use**: the same listing and the same files as for `edit_track`, checked before upstream's writer opens the copy |
| `target_unsafe` | as for `edit_track` |

No ids is `failed`, `invalid_options`, `library_changed: false`; an id that
is not a live track is not a refusal but goes to `not_found`, as upstream
passes it over.

Steps, in order. The library does not change before step 7.

1. `access` is read-only: `refused`, `read_only_mode`.
2. No ids: `failed`, `invalid_options`, `library_changed: false`. A
   repeated id is taken once.
3. The target.
4. Upstream's `Writer` on the copy, automatic backups off.
5. Before, in the writer's session: for each id, whether it is a live
   track; for each live one, its title, stored path, analysis path, artwork
   path and the playlists it is in (each playlist's members in order); the
   live track count. The ids that are not live tracks go to `not_found`, as
   upstream passes them over.
6. No live track: `deleted` with no tracks, and nothing is called.
7. `Writer::delete_tracks(<the live ids>)`. An error is `failed`,
   `library_changed: true`.
8. The writer is dropped; no `-wal`, `-shm` or `-journal` may remain.
9. **The library still opens**: reopened and decrypted through a fresh
   private copy, `quick_check` passes. Then the read-back: no id is a live
   track; no live `djmdSongPlaylist` row points at one; each playlist it was
   in holds its members before, less the removed ones, in the same order,
   numbered 1..n; the live track count is the count before less the tracks
   removed; upstream's `rows` is the tracks plus their memberships. A
   mismatch is `failed`, `internal`, `library_changed: true`.
10. `deleted`.

What upstream leaves stays (*What a delete leaves*): audio, analysis and
artwork files, cues, plays in histories, the Tag List, My Tags. The outcome
names, per track, the analysis and artwork paths the share folder still
holds, so a caller knows; the SDK removes nothing.

**Outcomes**:

| `status` | Fields |
|---|---|
| `deleted` | `schema_version`, `tracks` (each `{ id, title, stored_path, local_path, mapped, analysis_path, artwork_path, playlists }`, a playlist `{ id, name, path }` as in the library reads), `not_found` (ids), `rows` |
| `refused` | `schema_version`, `ids`, `reason`, `message` |
| `failed` | `schema_version`, `ids`, `error`, `library_changed` |

`reason`: `read_only_mode`, `target_unsafe`, `not_at_rest` (the table
above). The checked removal (`delete_tracks_checked`) is not wrapped
(decision 3), so its refusals do not appear.

### The key tag on a key edit

The SDK adds no call for it. Upstream's crate has none either: the pairing
of a key edit and the file's tag is its app's (`details.rs:656`). The SDK
gives the pieces, as it did for add (`analysed_key`): the edit's `changed`,
`after` and `local_path`, and `write_key` (`tags.md`, *The key tag*), which
is upstream's `key_tag::swap_key` with nothing expected, the call upstream's
app makes. rb composes them (*rb-cli*): for each `edited` outcome of `key`
with `changed: true`, `write_key(local_path, <the value as edited,
trimmed>)`, after the library edit, as upstream does. An emptied key empties
the tag's key. No key display format applies: an edited key is written as
edited.

### Access

Following `docs/access.md`:

- `edit_track` and `delete_tracks` exist only with `write`; their options
  carry `access`; the first statement of each refuses `ReadOnly`. Library
  code compares against `ReadOnly` and never names `ReadWrite`.
- The option, field and outcome types are inert and need `rekordbox` only.
- `tools/write-api-probe` names both, in the slice that adds each;
  `scripts/check-write-api.sh` then expects five of each error.
- `scripts/write-surface-allowlist.txt`: `library/edit/track_edit.rs` and
  `library/edit/delete.rs`, each `[write]` (upstream's `Writer` and its
  calls). The shared target guard writes nothing and has no entry.
- `tests/write_access.rs` and `tests/write_access_no_events.rs` cover both:
  read-only refuses before looking at the path, leaves the file's bytes and
  stat, and raises no inotify event.

### JSON

`EDIT_SCHEMA_VERSION` stays 1: two new outcome types on the edit surface are
additive by the versioning rule (`json-shape.md`, *Versioning rule*). The
fixture `tests/fixtures/schema-edit-v1.json` gains them; `json-shape.md`,
*Edits*, gains *Edit outcome* and *Delete outcome*. `AddOutcome` is
unchanged.

```json
{ "status": "edited", "schema_version": 1, "id": "123456789",
  "title": "click 120", "field": "genre", "value": "Techno",
  "column": "GenreID", "changed": true, "before": "House", "after": "Techno",
  "stored_before": "41", "stored_after": "987654321",
  "stored_path": "/Volumes/Music/set/click 120.aiff",
  "local_path": "/srv/music/set/click 120.aiff", "mapped": true }
```

```json
{ "status": "deleted", "schema_version": 1,
  "tracks": [{ "id": "123456789", "title": "click 120",
               "stored_path": "/Volumes/Music/set/click 120.aiff",
               "local_path": "/srv/music/set/click 120.aiff", "mapped": true,
               "analysis_path": "/PIONEER/USBANLZ/1a2/b3c4d5-e6f7-4a8b-9c0d-1e2f3a4b5c6d/ANLZ0000.DAT",
               "artwork_path": null,
               "playlists": [{ "id": "55", "name": "Warm-up", "path": ["Sets", "Warm-up"] }] }],
  "not_found": [], "rows": 2 }
```

## rb-cli: `rb library edit` and `rb library delete`

Both follow `rb library add`: `--db`, `RB_MASTER_DB`, the config file,
`RB_LIBRARY_PASSPHRASE`, `--path-map`, `--format`/`--json`, a `WriteGrant`
from the read-only gate, and a refusal in read-only mode (exit 2, naming
every lock) before the library or any file is opened. Tracks are given by id
or by `--local-path` (repeatable; not both), resolved through the SDK's
lookup by local path before anything is written, as `rb library track
--local-path` resolves it. A path that matches no track or several is
reported on stderr and left out, the others go on, and the exit code is 1.

```
rb library edit [OPTIONS] --set <FIELD=VALUE>... (<ID>... | --local-path <PATH>...)
      --db <PATH>              the library copy [default: $RB_MASTER_DB, else db in the config file]
      --set <FIELD=VALUE>      a field and its new value; repeatable; VALUE may be empty
      --write-key-tag          write an edited key into each changed track's file too (needs --set key=...)
      --path-map <FROM=TO>     library prefix to local prefix; repeatable [default: $RB_PATH_MAP, else path_map]
      --local-path <PATH>      a track by its local file instead of an id; repeatable
      --format <FORMAT>, --json
```

- **Order**: each `--set` in the order given, each to every track in input
  order: one SDK `edit_track` call per field and track, as rekordbox writes
  a selection field by field.
- **Fields**: the SDK's names (`title`, `artist`, `album`, `genre`,
  `label`, `original_artist`, `composer`, `remixer`, `lyricist`, `year`,
  `track_number`, `disc_number`, `play_count`, `key`, `rating`, `color`,
  `comment`). Any other name (`bpm`, `album_artist`, `mix_name`, …) is a
  usage error that lists them. The value is everything after the first `=`.
- **Title**: with more than one track, exit 2, as rekordbox and upstream
  allow a title for one track at a time.
- **The key tag** (`--write-key-tag`): after a key edit that changed the
  track, the edited name goes into the track's local file through the SDK's
  `write_key`, as `rb library add --write-key-tag` writes it: `unsupported`
  (WAV, M4A) and `read_only` are passed over (noted, exit 0); refused or
  failed undoes nothing and stops nothing (the edit stands, exit 1). An
  unchanged track's file is not written. Without `--set key=…` it is a usage
  error.
- **JSON**: JSON Lines, one SDK `EditOutcome` per field and track; with
  `--write-key-tag`, a key line gains `key_tag` after the SDK's fields (the
  SDK's `KeyWriteOutcome`, or `null` when no write was tried).
- **Text**: `<id>: <field>: <before> -> <after>`, or
  `<id>: <field>: unchanged (<after>)`; `-` for none. Refusals and failures
  go to stderr as `rb library add` writes them.
- **When the run stops**: a refusal about one track or value (`not_found`,
  `invalid_value`) lets the next be tried. A refusal about the copy
  (`not_at_rest`, `target_unsafe`, or a reason the SDK adds later) stops the
  run, and so does any failure; one with `library_changed: true` also means
  the copy is to be discarded (`library-edits.md`, *Several edits on one
  copy*). A closed output stops it as it stops `rb library add`.

```
rb library delete [OPTIONS] (<ID>... | --local-path <PATH>...)
      --db <PATH>, --path-map <FROM=TO>, --local-path <PATH>, --format <FORMAT>, --json   as above
      --yes                    required: confirms the removal (decision 4)
```

- **Confirmation**: `--yes` is required, as upstream's app and rekordbox ask
  before a removal that has no Undo. Without it, exit 2 before the library
  or any file is opened. It is checked after the read-only gate, which it
  never lifts, until rb has an interactive confirm.

- **One call**: every track in one SDK `delete_tracks` call, one
  transaction.
- **JSON**: one line, the SDK's `DeleteOutcome`.
- **Text**: per track,
  `<id>: removed from the collection and from N playlist(s): <title>; the file stays at <local path>`;
  an id not found goes to stderr as `<id>: not found`.

| Exit | `library edit` | `library delete` |
|---|---|---|
| 0 | every field edited on every track (changed or not); with `--write-key-tag`, each key written, passed over or not needed | every track removed |
| 1 | a track or value refused, or a failure; a key write refused or failed; output closed while work was left | an id or path not found; refused; failed |
| 2 | usage: no library, no `--set`, a malformed `--set`, an unknown field, `title` for several tracks, `--write-key-tag` without `--set key=`; a config error; read-only mode | usage: no library, no track, no `--yes`; a config error; read-only mode |

## Safety

### What each call may change, and what it must not

| Call | May change | Must not change |
|---|---|---|
| `edit_track` | the track's `djmdContent` row: the field's column, `rb_local_usn`, `updated_at`; a new `djmdArtist`, `djmdAlbum`, `djmdGenre` or `djmdLabel` row for a new name; `agentRegistry.localUpdateCount` | every other row and table; the share folder; every audio file |
| rb's `--write-key-tag` | the track's audio file: the key in its tag, by upstream's new-file-and-rename write, which compares the audio byte for byte before it renames (`tags.md`, *How a file is written*) | the audio data; every other tag item |
| `delete_tracks` | the removed tracks' `djmdContent` rows (`rb_local_deleted`, `rb_local_usn`, `updated_at`); their `djmdSongPlaylist` rows (tombstoned); `TrackNo`, `rb_local_usn` and `updated_at` of the other members of their playlists whose number moves; the counter | every other row (cues, histories, Tag List, My Tags, …); the share folder; every audio file |

The acceptance scripts check this table whole: the dev tool's `diff`
compares every table, row by row, and every analysis file byte for byte,
against a snapshot taken before each step. The audio files and the share
folder's files are checked by SHA-256 before and after.

### Test copies only

The hard rule of `add-track.md` holds for the whole cycle: **nothing reads or
writes the live library or its share folder**. The only library read is the
golden tests' frozen copy, to take a base. Every edit and delete writes a
working copy under the test-copy root, inside the Landlock sandbox of
`scripts/testcopy/` (`library-edits.md`, *The scripts*), or a fixture in a
test's temp folder. rb's tests use fixture libraries in temp folders and the
isolation test it already has. The key tag is written only into the working
copy's own generated audio (`<work>/audio/`) or a test's temp file, never a
music folder.

### The library stays usable (decision 5)

rekordbox is not run in this cycle. Two automated checks, both of which
`add_track` already has, stand in for it, for every edit and every delete:

1. **A library in use is refused.** `edit_track` and `delete_tracks` keep
   add's `not_at_rest` refusal through the shared target guard: no write
   when the copy's folder shows a library in use (a `-wal`, `-shm` or
   `-journal`, or rekordbox's own working files). It is checked before
   upstream's writer opens anything for writing (the refusal tables of
   *Editing a field* and *Deleting tracks*). Tested for edit and for
   delete, each file kind on its own.
2. **The library still opens after a write.** After each edit or delete
   the copy is reopened and decrypted (a fresh private copy), `quick_check`
   passes, and the read-back matches what was written. In the SDK's own
   steps (step 9 of each call), in its tests, and in the fixture flow
   below after every step: add, analyse, edit, delete.

### The fixture bases

- **`empty`** (as today): no tracks, an empty `djmdKey`.
- **`populated`** (new): `make-fixture-base.sh --shape default`, through the
  tool's `fixture --shape default`: upstream's fixture builder with its
  default shape (40 tracks, 3 playlists of 5 tracks, 2 history sessions of
  5 plays; the default shape makes no cues, and no track sits in two
  playlists), real schema, encrypted with upstream's fixture passphrase, no
  personal data. The tracks name files that do not exist. `fixture.json`
  records the shape and the track ids. It gives a delete what an empty base
  cannot: tracks in playlists, with plays.

They prove the calls and the tooling locally.

### The end-to-end flow: add, analyse, edit, delete

On a fixture base, all inside the sandbox, no real library anywhere:

1. `make-fixture-base.sh --name populated --shape default`.
2. `new-work.sh --base populated --label flow`.
3. `add.sh` (as today): the analysed click tracks (their analysis files and
   the key rows the analysis makes), the AIFF whose `TKEY` names a key the
   base lacks, and the row-only control.
4. `edit.sh` (new): the in-use case (`not_at_rest`), then the edit
   acceptance set (below) on the added tracks and on a fixture track, then
   the key edit with the key tag on the AIFF.
5. `delete.sh` (new): the in-use case, then an added track and a fixture
   track that sits in a playlist and a history session (the default shape
   has none in two playlists), then the same ids again (`not_found`).
6. After each of steps 3 to 5: `rbx-addtrack quick-check` (the copy
   reopened and decrypted, `quick_check`) and `readback` of the tracks the
   step touched.
7. `rbx-addtrack readback` and `diff` against the base: the base's tracks
   and the added ones, less the two deleted; every other row as the base
   had it, but for the rows each step may change.
8. `discard-work.sh`.

The end-to-end test (`tools/rbx-addtrack/tests/acceptance.rs`) runs this
flow under the watch it already keeps (the live, frozen-copy and music
stand-ins stat'ed, read and inotify-watched before and after; nothing may
change, and no output names them).

### The dev tool: `tools/rbx-addtrack`

Still the one workspace tool built with `write`; renaming it would touch the
probe check and every doc for no gain. New subcommands, same conventions
(every input a flag, JSON on stdout, exit 0, 1, 2 or 30):

| Command | Does | Writes |
|---|---|---|
| `edit --db <file> --id <id> --set <field=value>... [--path-map ...]` | `edit_track` per `--set`, in order; stops at any failure and at a refusal about the copy (*Several edits on one copy*) | the target |
| `delete --db <file> [--path-map ...] <id>...` | `delete_tracks` | the target |
| `write-key --work <dir> --file <audio> --key <key>`, `read-key --file <audio>` | the SDK's `write_key` and `read_key`, so `edit.sh` can write the key tag as rb does; `write-key` refuses (exit 1), before the SDK is called, a file whose canonical path is not under the working copy's `audio/` | the audio file given (`write-key` only) |
| `fixture --dir <empty folder> [--shape empty\|default]` | as today, with the shape | that folder |

### The scripts: `scripts/testcopy/`

| Script | Does |
|---|---|
| `make-fixture-base.sh --shape <empty\|default>` | as today; `default` builds the populated base |
| `edit.sh --work <dir> --tool <path>` | Once per working copy, which must be `ready` with its recorded SHA-256 after `add.sh`. Marks `editing` before each call and `ready` after it, with the new SHA-256; a refusal must leave the SHA-256 unchanged. Snapshots `library/` into `snapshots/edit-<step>/` before each step. The set, the in-use case first: every field set on a track and read back; the same value again (`changed: false`, the row's `rb_local_usn` and `updated_at` unchanged); each empty value upstream defines (`""` reference, 0, NULL key, no colour); a new artist name (one `djmdArtist` row more); refusals that change nothing: `year=abc`, `year=10000`, `rating=6`, `color=9`, a key the library lacks, an unknown id; a key edit to another row the library has, then `write-key` of the edited name into the AIFF in `audio/` and `read-key` back; the same on a WAV (`unsupported`); the in-use case (first): an empty `master.db-journal` the script makes beside the copy gives `not_at_rest` with the SHA-256 unchanged, and the script removes it. After each step, the tool's `quick-check` (reopened and decrypted, `quick_check`) and `diff` against its snapshot, which shows only what *Safety* allows. Writes `reports/edit-report.json` and `.txt`; exit 1 on any mismatch. |
| `delete.sh --work <dir> --tool <path> <id>...` | The same marks (`deleting`). The in-use case first, as in `edit.sh`. Deletes the ids given, runs `quick-check`, reads back, diffs against the snapshot (only what *Safety* allows; the analysis files and the audio unchanged byte for byte), then deletes them again and expects `not_found` with the SHA-256 unchanged. Writes `reports/delete-report.json` and `.txt`. |

`.rbx-work` gains the states `editing` and `deleting`, and counts edits and
deletes. `snapshots/` joins the working copy's parts: made by the scripts,
checked by `tc_inside_root` like the others, 0700 and 0600, and removed with
the working copy. A run that stops in either state leaves it, and the next run
refuses: discard the working copy and start again, as after `adding`.
`pack.sh` refuses an edited or deleted working copy (`edits` or `deletes`
in `.rbx-work` above 0, or `snapshots/`, `reports/edit-plan.json` or
`reports/delete-ids.txt` there): edits and deletes are not packed for the
rekordbox machine in this cycle. `compare-returned.sh` is not changed.

## Tests

| What | How |
|---|---|
| Fixtures | `testing::fixture_library` on upstream's builder, default shape (tracks in playlists, cues, history); `djmdKey` rows made for the tests with upstream's `ensure_detected_key`; generated audio for the key tag (AIFF, MP3, FLAC from the committed fixtures; a WAV) |
| Each field | set, read back through the details and the stored column; `changed: false` on the same value with `rb_local_usn` and `updated_at` unchanged; each empty value; a new reference name makes one lookup row, an existing one makes none; the key by exact name, an unknown key refused with the library's names in the message |
| Refusals | read-only first (no stat, no inotify event); every target guard (two hard links, a symlink, the installed library); `not_found`; each `invalid_value` with upstream's message; after each, the copy's SHA-256 unchanged |
| In use (decision 5) | for `edit_track` and for `delete_tracks` alike: each of `-wal`, `-shm` and `-journal` (empty and not) beside the copy, and each of rekordbox's working files, gives `not_at_rest`; `master.db` is never opened for writing (inotify: no open for write, no modify) and its SHA-256 is unchanged |
| Still opens (decision 5) | after every write in every test: the copy reopened and decrypted through a fresh private copy, `quick_check` passes, the read-back matches |
| Failure | an injected failure after the upstream call: `failed`, `library_changed: true` |
| Delete | tracks and their memberships tombstoned; each playlist renumbered 1..n with its order kept; USNs unique and the counter at the highest (as upstream's own test); cues, history plays, Tag List and My Tag rows and the analysis and artwork files untouched; `not_found`; a repeated id; a second delete of the same ids |
| No writes outside | inotify: with write access, `edit_track` and `delete_tracks` write nothing outside the target's folder but their private temp copies, and never an audio file or the share folder |
| Upstream pins | fail loudly when upstream changes what these calls write: the column per `TrackField`, the skip of an unchanged track by the `*_with_undo` calls, the empty-value rules, the key lookup, the rows `delete_tracks` changes and its renumbering. The nightly canary runs them with `write` |
| JSON | `tests/schema_edit.rs`: both outcomes, every status |
| Scripts | `scripts/tests/cases-testcopy.sh`: the new marks and states, `edit.sh` and `delete.sh` with a stub tool, a refusal that changes the SHA-256 (the script fails), an in-use file the stub does not refuse (the script fails), the in-use file removed after its case |
| End to end | the flow above in `acceptance.rs` |
| rb-cli | `tests/library_edit_cli.rs`, `tests/library_delete_cli.rs` on fixture copies: every exit code; the order of `--set` over the tracks; `title` with several tracks; `--local-path`; `--write-key-tag` writes only changed tracks, passes over WAV, and leaves the edit standing on a refused write; read-only refusal before anything is opened (`tests/read_only_cli.rs`, `tests/read_only_no_write_events.rs`); a closed output |

Every test runs under `RBXPORT_TEST=1` and reaches nothing outside its temp
folders. The script and end-to-end tests need Landlock and fail (they do not
skip) without it.

## Layout after this cycle

```
crates/rbx-sdk/src/library/edit/
  target.rs        the target guard, shared by add, edit and delete [write module, no write site]
  track_edit.rs    edit_track [write]
  delete.rs        delete_tracks [write]
  model.rs         + EditTrackOptions, EditField, FieldEdit, EditOutcome and its parts,
                     DeleteTracksOptions, DeleteOutcome and its parts
  read.rs          + the reads before and after (columns, memberships)
tools/rbx-addtrack/          + edit, delete, write-key, read-key, fixture --shape
tools/write-api-probe/       + edit_track, delete_tracks
scripts/testcopy/            + edit.sh, delete.sh; make-fixture-base.sh --shape
docs/library-edits.md        + Editing a field, Deleting tracks, the new scripts
docs/json-shape.md, docs/access.md, README.md (scope item 4)
rb-cli: src/library/edit.rs, src/library/delete.rs, README, write-surface allowlist
```

No new dependency, in the SDK or in rb-cli.

## Slices

One cycle. SDK slices merge into `main` after review, each with targeted
checks; rb slices go on rb-cli's branch `chore/rbx-sdk-v0.8.0` as a draft
PR, pinned by `rev` to the SDK's `main` and moved forward as SDK slices
merge (`releasing.md`, *Development cycles*).

### E1: `edit_track` (SDK)

Branch `feat/edit-track`. The target guard moved to `target.rs`;
`edit_track` and its types; the reads before and after; the probe, the
allowlist, the access tests; the schema fixture; `library-edits.md`
(*Editing a field*), `json-shape.md`, `access.md`, README scope item 4.

Targeted checks: `cargo fmt --check`;
`cargo clippy --locked --all-targets -p rbx-sdk --features rbx-sdk/rekordbox,rbx-sdk/test-support,rbx-sdk/write -- -D warnings`
and the same without `write` (the types build with `rekordbox` alone);
`RBXPORT_TEST=1 cargo test --locked -p rbx-sdk --features rbx-sdk/rekordbox,rbx-sdk/test-support,rbx-sdk/write --test edit_track --test edit_track_no_events --test edit_add --test edit_upstream_pins --test schema_edit --test write_access --test write_access_no_events`
(`edit_add` because the guard moved); `scripts/check-write-api.sh`;
`scripts/check-write-surface.py`.

### E2: `delete_tracks` (SDK)

Branch `feat/delete-tracks`, after E1 (it uses the shared guard). The same
pieces for delete, and the Makefile's `write` test line gains the new test
files of E1 and E2.

Targeted checks: as E1, with `--test edit_delete --test edit_delete_no_events`
in place of the edit tests.

### E3: the dev tool and the scripts (SDK)

Branch `feat/edit-delete-tooling`, after E2. The tool's new subcommands, the
populated fixture base, `edit.sh` and `delete.sh` with their in-use cases and
the reopen after each step, the marks, the end-to-end fixture flow (add,
analyse, edit, delete), the canary's `write` test line, `library-edits.md`
(*Test copies*). No packing: `pack.sh` refuses an edited or deleted working
copy, and `compare-returned.sh` stays as it is.

Targeted checks: `cargo clippy --locked --all-targets -p rbx-addtrack -- -D warnings`;
`RBXPORT_TEST=1 cargo test --locked -p rbx-addtrack` (the end-to-end flow);
`scripts/tests/run.sh` (the testcopy and canary cases);
`scripts/check-write-api.sh`.

### R1: `rb library edit` (rb-cli)

On `chore/rbx-sdk-v0.8.0`, once E1 has merged (pin moved to it). The
command, `--write-key-tag`, `--local-path`, the README section, the
allowlist entry (`sdk_write`: `edit_track` and `write_key`, run only with a
`WriteGrant`).

Targeted checks: `cargo fmt --check`; `cargo clippy --locked --all-targets -- -D warnings`;
`RBXPORT_TEST=1 cargo test --locked --test library_edit_cli --test read_only_cli --test read_only_no_write_events`;
`scripts/check-write-surface.py`.

### R2: `rb library delete` (rb-cli)

On the same branch, once E2 has merged. The command, its required `--yes`
(decision 4), the README section, the allowlist entry.

Targeted checks: as R1, with `--test library_delete_cli`.

### End of the cycle

1. The SDK version PR, `0.8.0`: its `make check` is the cycle's one full SDK
   gate. Then `make release-tag VERSION=0.8.0`.
2. On `chore/rbx-sdk-v0.8.0`: the pin moved to `tag = "v0.8.0"`, the
   lockfile updated, rb-cli's version `0.9.0`, its `make check` once; the PR
   is marked ready.
3. `make bump-consumers TAG=v0.8.0`: rb-cli is reported `PR-OPEN` and left
   alone.
4. Review and merge rb-cli's PR; tag `v0.9.0`.

## Order

```
SDK main:        E1 edit_track ──> E2 delete_tracks ──> E3 tool, scripts, end-to-end flow
                      │                  │
rb-cli branch:        └──> R1 rb edit    └──> R2 rb delete     (pinned by rev)

end of cycle:    SDK 0.8.0 (full gate, tag) ──> rb-cli 0.9.0 (pin the tag, full gate, tag)
```

E3's scripts and their stub-tool cases can be written while E2 is in
review. R1 can start on E1's merge commit while E2 is built.

## Risks

1. **A field's rules come from upstream's app as much as its crate.** The
   crate writes any colour id and any title on any number of tracks; the
   app limits both. The SDK takes the app's limits where it must choose
   (colour `0` to `8`, `0` for none and never NULL; title one track in
   rb), and says so.
2. **Lookup rows**: a new artist, album, genre or label name makes a row
   that stays when the track is edited again, as upstream leaves it. The
   diff counts them.
3. **Keys**: an edit names an existing `djmdKey` row exactly; a key in
   another notation is refused rather than translated, as upstream refuses
   it. The message lists the library's names.
4. **What a delete leaves**: cue, history, Tag List and My Tag rows of a
   removed track stay live, as upstream leaves them; whether rekordbox
   removes them is not documented upstream.
5. **Cost**: each call opens upstream's writer and reads back through a
   private copy of the whole library. Editing many fields on many tracks of
   a large copy is slow. Accepted for this cycle; a batch read-back is a
   follow-up.
6. **A key tag write that fails** leaves the library's key edited and the
   file's key as it was, with no Undo, as `rb library add --write-key-tag`
   leaves it. rb says so and exits 1.
7. **rekordbox versions**: upstream's observations span 7.2.11 to 7.2.19.
8. **rekordbox is not run in this cycle** (decision 5). That rekordbox
   accepts an edited or deleted copy rests on the writes being upstream's
   own, on the in-use refusal, and on the copy reopening with
   `quick_check` and the read-back after every write.

## Decisions recorded

### Operator (2026-12-05)

| # | Question | Decision |
|---|---|---|
| 1 | Which fields in the first cycle | The plain fields: title, artist, album, genre, label, original artist, composer, remixer, lyricist, year, track number, disc number, DJ play count, key (the key tag written by rb), rating, colour, comment. My Tags, artwork and a typed BPM are follow-ups. |
| 2 | An edit over several tracks | One track per SDK call; rb applies the calls in order. Settled by the mirror rule, not by the operator: the all-or-none loop (`each_track`, `roll_back`) is upstream's app code, and wrapping it would be a port. |
| 3 | Which removal the SDK wraps | `delete_tracks`, Remove from Collection. The checked removal (`delete_tracks_checked`) is not wrapped. |
| 4 | Does `rb library delete` ask first | `--yes` is required; without it, exit 2 before anything is opened. |
| 5 | A rekordbox session in this cycle | None. Two automated checks instead, both of which add already has (*The library stays usable*): a library in use is refused (`not_at_rest`, from the shared target guard, before anything is opened for writing; in each call's refusal table and tested for edit and for delete), and the library still opens after a write (reopened and decrypted, `quick_check` passes, the read-back matches; in the SDK tests and in the fixture flow: add, analyse, edit, delete). No packing for edits and deletes. |

## Open questions

None outstanding.

## Follow-ups

- The fields decision 1 leaves out: My Tags, artwork, BPM, Reload Tag, the
  analysis lock; cue and playlist edits.
- The checked removal, when a consumer removes files.
- In-process Undo for a long-running consumer, if one needs it.
- A batch read-back for many edits at once.
- Installing into a live library stays a later round (`add-track.md`).
