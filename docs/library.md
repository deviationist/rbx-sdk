# Library reads

Reading a `master.db`: list, search and sort tracks, list playlists, folders
and histories with their tracks, and give one track's details. Read only.
Feature `rekordbox`; the code is `crates/rbx-sdk/src/library/`, the JSON shape
is in `json-shape.md` (*Library*). Phase 2 plan:
`plans/phase-2-tags-library.md`.

Status of this page: the contract release. The behaviour below is the
contract; the implementation lands with the library slice.

## The copy rule

`LibraryCopy::open(source, &options)` **never opens the file it is given.** It
copies `source` (and any `-wal`, `-shm` or `-journal` beside it) into a
private temp folder (mode 0700, files 0600), and opens that copy read-only.
The reason: a read-only open of a database with a hot journal escalates to a
read-write recovery open, and that must never reach a file we were handed. The
source is only read as bytes; the temp folder is removed when the
`LibraryCopy` is dropped.

The **installed library is refused** (`refused`, `InstalledLibrary`): when
`source` is the same file as the one upstream's `rbl_db::detect()` finds,
pass a copy, never the live file. A live library on another machine is not
detected as installed; the copy may fail to open, but the source is never
written. As a second guard, `RBXPORT_TEST=1` makes `rbl-db` refuse a
read-write open of a detected real library.

Every open copies the whole `master.db`, decrypts it and loads the full
index. That is fine for a command-line call; a caller that makes many queries
keeps one `LibraryCopy`.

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
reading of `djmdContent.Analysed` (`rbl_index::Library::unanalysed_rows`): 0 is
not analysed, bit `0x80` is the analysis lock, any other non-zero value counts
as analysed; `has_analysis_file` is a non-empty `AnalysisDataPath`. The library
slice confirms the bit meanings from upstream's comments and records them
here.

## Smart playlists

A smart playlist is evaluated at open time against today's date, so its
members and `track_count` depend on the day. A golden baseline therefore
records smart playlists' names and kinds only.

## Placeholders

Every example in these docs uses placeholders (`<library prefix>`, a
`/library-prefix/music/...` path). A real library's paths belong in the
caller's configuration, never in this repository.
