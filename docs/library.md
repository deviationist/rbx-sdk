# Library reads

Reading a `master.db`: list, search and sort tracks, list playlists, folders
and histories with their tracks, and give one track's details. Read only.
Feature `rekordbox`; the code is `crates/rbx-sdk/src/library/`, the JSON shape
is in `json-shape.md` (*Library*). Phase 2 plan:
`plans/phase-2-tags-library.md`.

Status of this page: implemented (slice S3). Tests: `tests/library.rs`,
`tests/library_installed.rs` and the unit tests in `src/library/`.

## The copy rule

`LibraryCopy::open(source, &options)` **never opens the file it is given.** It
copies `source` (and any `-wal`, `-shm` or `-journal` beside it) into a
private temp folder (mode 0700, files 0600), and opens that copy read-only.
The reason: a read-only open of a database with a hot journal escalates to a
read-write recovery open, and that must never reach a file we were handed. The
source is only read as bytes; the temp folder is removed when the
`LibraryCopy` is dropped.

The **installed library is refused** (`refused`, `InstalledLibrary`): when
`source` is the same file (same canonical path, or on unix the same device and
inode, so a hard link counts) as the library upstream would use: the one
`rbl_db::locate::Sources::configured_master_db` names (rekordbox's
configuration, else the default folder, even when `options.json` is
malformed) or `rbl_db::detect()` finds. Pass a copy, never the live file. A live library on another machine is not
detected as installed; the copy may fail to open, but the source is never
written. As a second guard, `RBXPORT_TEST=1` makes `rbl-db` refuse a
read-write open of a detected real library.

Every open copies the whole `master.db`, decrypts it and loads the full
index. That is fine for a command-line call; a caller that makes many queries
keeps one `LibraryCopy`.

Both paths are canonicalised before they are compared, so a symlink or a
`./` spelling of the live file is refused too. The check runs before the
source is read. The temp folder (mode 0700) is removed when the
`LibraryCopy` is dropped and after any failed open; every copied file is 0600
whatever the source's mode, so a read-only source (0400) still opens.

Every upstream call that can panic is wrapped; a panic is `internal`.

The SDK reads no variable of its own. It honours upstream's `RBXPORT_OPTIONS`
through `rbl_db::detect`.

## Passphrase

`LibraryOptions.passphrase`: `None` is rekordbox's own
(`derive_password(REKORDBOX_DP)`). A library encrypted with another one (a
test fixture) names it. A wrong passphrase is `unreadable`.

## Path map

`LibraryOptions.path_map` turns a library path into a local one:
`;`-separated `from=to` pairs, each a library path prefix and the local prefix
it maps to (`<library prefix>=<local prefix>`). A pair matches on a folder
boundary (`/a/b` matches `/a/b/c`, not `/a/bc`); the longest match wins;
backslashes read as `/`; a path no pair matches is unchanged.

`PathMap::parse` returns a typed `PathMapError` (`NotAPair`, `EmptySide`; its
text reads `path map: ...`). Several maps merge with `PathMap::parse_many`
(one spec per `--path-map` flag, each itself `;`-separated, in order) or
`PathMap::extend`; of two pairs with equally long `from` that match a path,
the later one wins.

Each track reports two paths: `library_path`, the path the library resolves
on this machine (through upstream's drive mapping, Dropbox and cloud copies),
and `local_path`, that path through the map.

## Queries

`tracks(&TrackQuery)` returns one page and the `total` before paging.

| Part | Meaning |
|---|---|
| `source` | `Collection` (default), `Playlist(id)` (a playlist; a folder lists every descendant playlist's tracks once each; a smart playlist evaluates its rule now), `History(id)`. Ids are rekordbox's |
| `search`, `search_field` | a text search, in one field or `all` (default) |
| `sort`, `descending` | the column, ascending unless `descending` |
| `offset`, `limit` | paging; `limit` `None` is everything from `offset` |

**Sort keys** (snake_case, exact): `position` (default: the list's own order,
upstream's `TrackNo`), `title`, `artist`, `album`, `genre`, `label`,
`comment`, `key`, `key_camelot`, `bpm`, `duration`, `rating`, `play_count`,
`date_added`, `release_date`, `size`, `year`, `sample_rate`, `bitrate`,
`color`, `file_name`, `location`, `composer`, `album_artist`, `remixer`,
`original_artist`, `mix_name`, `disc_number`, `track_number`, `file_type`,
`bit_depth`, `lyricist`, `date_created`, `publish_track_info`, `message`.
These are upstream's `SortColumn::ALL`; its `FileCreated` reads the files and
is left out.

**Search fields**: `all` (default), `title`, `artist`, `album`, `genre`,
`year`, `bpm`, `composer`, `album_artist`, `remixer`, `label`, `comment`,
`original_artist`, `mix_name`.

`track(id)` gives one track's details: every Info-panel field, the cue summary
(hot cues and their letters, memory cues, loops, the active loop) and the
playlists it is in. `tracks_by_id` does it for many ids in input order and
never stops at an unknown one.

`playlists(with_tracks)` and `histories(with_tracks)` give the trees, depth
first, siblings by position; `track_ids` is only there when asked for.

## Analysis state

`analysis.analyzed`, `locked` and `has_analysis_file` follow upstream's
reading of `djmdContent.Analysed` (`rbl_index::Library::unanalysed_rows`'s
comment): 0 is not analysed, bit `0x80` is the analysis lock, any non-zero
value (a locked track included) counts as analysed; `has_analysis_file` is a
non-empty `AnalysisDataPath`. Upstream's index keeps only "non-zero", so the
SDK reads the raw column itself, once, at open, to see the lock bit. Other
bits of the value are not interpreted (upstream's own notes say they are not
all understood).

## Smart playlists

A smart playlist is evaluated at open time against today's date, so its
members and `track_count` depend on the day. A golden baseline therefore
records smart playlists' names and kinds only.

## Placeholders

Every example in these docs uses placeholders (`<library prefix>`, a
`/library-prefix/music/...` path). A real library's paths belong in the
caller's configuration, never in this repository.

## Details of the shape

- `LibraryInfo`: `playlists` counts plain playlists, `folders` playlist
  folders, `smart_playlists` smart ones, `histories` history sessions (not
  history folders).
- `position`: in a list, the list's `#` (a playlist row keeps its stored
  position through search and sort; any other list numbers the rows it
  shows, after sort and search, from 1). In `track(id)` it is the track's place
  in the collection.
- `color` is the library's name for the colour (its own, else rekordbox's
  stock one); `null` for none. `file_type`: 1 `mp3`, 4 and 6 `m4a`, 5
  `flac`, 11 `wav`, 12 `aiff`; any other code is `null`.
- Empty text columns are `null`; so are a year, track number or disc number
  of 0.
- Cues: `hot_cues` counts hot cues (A to P), `memory_cues` counts memory
  cues without an end, `loops` counts every cue with an end (hot or memory),
  `active_loop` is true when a cue is the active memory loop (kind 4).
- `playlists` on a track lists the plain and smart playlists that hold it,
  in tree order.
- The playlist and history trees (with their member ids and counts) are built
  on first use (`playlists()`, `histories()`), which is when a smart playlist
  is evaluated for them; `info()` and `tracks()` evaluate none. They return
  copies, with `track_ids` only on request. A track's `playlists` come from
  the same tree without member lists, plus upstream's own membership test.
- `hot_cues` counts distinct hot-cue slots, as many as `hot_letters` has
  letters.
- `Analysed` is read as upstream's loader reads a numeric column (NULL is 0,
  text and real values are parsed). A track whose id is not a number is read
  by upstream as id 0; the copy counts them (`unparsed_ids`, doc-hidden).
- `Debug` of a `LibraryCopy` shows the source, the track count and the temp
  folder, never the passphrase.
- A sort or search id that names no list is `UnknownPlaylist` (`not_found`),
  as is a playlist id given as a history id, and the other way round. A
  history folder opens empty.
