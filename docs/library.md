# Library reads

Reading a `master.db`: list, search and sort tracks, list playlists, folders
and histories with their tracks, and give one track's details; with a path
map, also find a track from a local file and check which paths the map
covers; check a library: whether it is in use and whether its file is
intact (*Library check*), and what an edit would find before it writes
(*Write checks*) and finds in its share folder (*Share check*); and give
the lists an edit form and a file picker offer, which are what the edits
accept: the key names, the colours, and
whether a file's format is one an add imports, and the My Tag catalog,
which also names each track's My Tags (*Lists for an edit form*).
Read only.
Feature `rekordbox`; the code is `crates/rbx-sdk/src/library/`, the JSON shape
is in `json-shape.md` (*Library*). Phase 2 plan:
`plans/phase-2-tags-library.md`.

Status of this page: the reads are implemented (phase 2, slice S3). Tests:
`tests/library.rs`, `tests/library_installed.rs` and the unit tests in
`src/library/`. The path map in both directions, the mapped flag, the lookup
by local path and the path check are the path mapping round
(`plans/path-mapping.md`, SDK `0.3.0`). Tests: the map's in
`src/path_map.rs`; the flag's and the lookup's in `tests/library_mapped.rs`
and `tests/library_lookup.rs`; the path check's in `tests/library_paths.rs`,
`tests/library_paths_no_open.rs` and `src/library/paths.rs`. The library
check's are in `tests/library_check.rs`, `tests/library_check_no_open.rs`,
`tests/library_installed.rs` and `src/library/in_use.rs`, and the shared
listing's agreement with the edits' refusal in `src/library/edit/target.rs`.
The write checks' are in `src/library/in_use.rs`, `src/library/apps.rs`
and `src/library/check.rs`, with the real process check in
`tests/write_checks_apps.rs` and the edits under them in
`tests/write_checks.rs` (feature `write`).
The share check's are in `tests/library_share_check.rs` and
`src/library/share_check.rs`, and the add under it in `tests/edit_add.rs`
(feature `write`).
The lists' are in `tests/library_lists.rs` and `src/library/importable.rs`,
and their agreement with the edits in `tests/edit_track.rs` and
`tests/edit_add.rs` (feature `write`). The My Tag reads' are in
`tests/library_my_tags.rs` and `src/library/my_tags.rs`.

The library edits, adding a track to a library copy (`add_track`),
editing one field of a track (`edit_track`) or a track's My Tags
(`edit_my_tags`), Reload Tag (`reload_tags`), removing tracks from the
collection (`delete_tracks`)
and editing the playlist tree and a playlist's tracks (`edit_playlist`), each feature `write`, and their read-back
(`LibraryCopy::row_snapshot`, `summarize_analysis`) are in
`library-edits.md`.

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
it maps to (`<library prefix>=<local prefix>`). It is opt-in: with no map,
nothing in this section changes any output.

`PathMap::parse` returns a typed `PathMapError` (`NotAPair`, `EmptySide`; its
text reads `path map: ...`). Several maps merge with `PathMap::parse_many`
(one spec per `--path-map` flag, each itself `;`-separated, in order) or
`PathMap::extend`. The pairs are stored and printed as given, with
backslashes read as `/` (`Display`, `PathMap::pairs`); they are compared in
their normal form (below).

Each track reports two paths: `library_path`, the path the library resolves
on this machine, and `local_path`, that path through the map.

The code is `crates/rbx-sdk/src/path_map.rs` (it needs no feature); its tests
hold the tables and the two properties below.

### Where `library_path` comes from

`LibraryCopy::open` loads the index through upstream, which resolves every
row's stored path **on the machine that reads the copy**
(`rbl_db::Library::track_paths`, `TrackPaths::resolve`):

- the library's drive substitution;
- for a cloud-library path (`/contents_<id>/...`), this machine's Dropbox
  folder (rekordbox's setting, else `~/.dropbox/info.json`), when it has one;
- for the library's own cloud-shared tracks, a look at which copy of the file
  is on this machine (`Path::is_file`). This is the one place where opening a
  copy touches the file system outside the copy.

So the same copy can report different `library_path`s on the machine that
built the library and on another one. The map is written for the machine
that runs it, against the paths **that** machine reports: the path check
(*Path check*, below) lists them by prefix.

### The normal form

Every comparison of two paths goes through one function,
`path_map::normalize`. It works on the text alone: no file system access, no
symlink resolution.

- Backslashes read as `/`.
- Runs of `/` become one.
- `.` segments are dropped.
- `..` removes the segment before it. At the root it is dropped; at the
  start of a relative path it is kept.
- A trailing `/` is dropped, except the root `/` itself.

| Path | Normal form |
|---|---|
| `/library-prefix/music//a/./b/../x.mp3` | `/library-prefix/music/a/x.mp3` |
| `/library-prefix/music/` | `/library-prefix/music` |
| `C:\Music\..\x.wav` | `C:/x.wav` |
| `/..` | `/` |
| `../a` | `../a` |
| the empty path | the empty path |

A drive letter is an ordinary first segment. Windows rules beyond the
backslash (the drive letter's case, UNC paths) are not applied. Letter case
and Unicode form are never changed: two names that differ only that way are
two names.

### Library path to local path

A folder **covers** a path when the path's normal form is the folder's
normal form or lies under it on a folder boundary: `/a/b` covers `/a/b` and
`/a/b/c`, not `/a/bc`. The root `/` covers every absolute path.

`PathMap::map_path(library_path)` takes the pairs whose `from` covers the
path and picks the one with the longest normalised `from`; of equals, the
later pair. It gives that pair's index (in map order) and the local path:
the pair's normalised `to` plus the rest of the path. No pair covers the
path: `None`.

`PathMap::apply(library_path)` is what `local_path` holds: `map_path`'s path
when a pair covers the library path; otherwise the path as it is, with
backslashes read as `/` and nothing else changed.

For an ordinary path through an ordinary map (both already in normal form)
this is what SDK `0.2.0` gave. What differs:

- **A mapped path comes out in normal form.** A `//`, `.`, `..` or trailing
  `/` in the stored path is cleaned (`/a//b/x.mp3` through `/a=/x` is
  `/x/b/x.mp3`, it was `/x//b/x.mp3`). A path no pair covers is left as it
  was.
- **The match is made on the normal form.** `..` or a doubled slash no
  longer hides a path from a pair (`//a/x.mp3`) or leads it into one
  (`/a/../b/x.mp3` is under `/b`, not `/a`). A pair stored untidily
  (`/a//b=/x`) matches as its normal form.
- **The tie rule.** Pairs are compared by their normalised `from`, so a
  trailing `/` no longer counts. In `/a/=/x;/a=/y`, `0.2.0` sent `/a/1` to
  `/x/1` (the longer text won); the two are now equal, the later pair wins,
  and `/a/1` goes to `/y/1`. The path check shows the loser with
  `tracks: 0`.
- **The root.** A `to` of `/` maps the prefix itself to `/` (it was the empty
  text). A `from` of `/` covers absolute paths only (it also matched the
  empty path).
- **A side that names no folder.** A pair whose `from` or `to` normalises to
  nothing (`.`, `a/..`) matches no path, in either direction.
- **The empty path is never mapped**, and neither is one that normalises to
  nothing.

A relative prefix covers relative paths only (`music` covers `music/a.mp3`,
not `/music/a.mp3`). A path that climbs out of a prefix is not under it
(`../../x` is not under `..`).

### Local path to library path

`PathMap::reverse(local_path)` gives every library path, in normal form, that
`apply` sends to `normalize(local_path)`: the **preimage** of `apply`.

1. One candidate per pair whose normalised `to` covers the local path: the
   pair's normalised `from` plus the rest. It is kept only when `map_path`
   really sends it there (a longer or later pair may claim that library path
   instead).
2. Then the local path itself, when no pair's `from` covers it: a library
   path that no pair covers is its own local path.

Candidates come in pair order, the path itself last, with no duplicates.

Why the preimage: it is the only definition under which every `local_path`
the SDK prints can be looked up again, whether a pair matched it or not, and
it needs no tie rule of its own.

Two properties hold. Both are tested over an enumerated set of maps (up to
three pairs, in every order) and paths, in `src/path_map.rs`.

- **Soundness**: for every `q` in `reverse(p)`, `apply(q) == normalize(p)`.
- **Completeness**: for every library path `q` that is not empty,
  `normalize(q)` is in `reverse(apply(q))`.

| Map | Local path | `reverse` gives | Why |
|---|---|---|---|
| `/lib=/local` | `/local/a.mp3` | `/lib/a.mp3`, `/local/a.mp3` | through the pair; and a library path `/local/a.mp3` would be its own local path |
| `/lib=/local` | `/elsewhere/a.mp3` | `/elsewhere/a.mp3` | no pair maps there; no `from` covers it |
| `/lib=/local` | `/lib/a.mp3` | nothing | as a library path it maps to `/local/a.mp3`, never to itself |
| `/A=/m;/B=/m` | `/m/a.mp3` | `/A/a.mp3`, `/B/a.mp3`, `/m/a.mp3` | many-to-one |
| `/a=/x;/a/b=/y` | `/x/b/a.mp3` | `/x/b/a.mp3` | `/a/b/a.mp3` belongs to the longer pair, which sends it to `/y/a.mp3` |
| `/a=/x;/a=/y` | `/x/a.mp3` | `/x/a.mp3` | the first pair is shadowed: nothing maps through it |
| `C:\Music=/w` | `/w/a.wav` | `C:/Music/a.wav`, `/w/a.wav` | a drive path comes back with `/` |
| no map | `/a//b/./x.mp3` | `/a/b/x.mp3` | the path's normal form |

- **Many-to-one.** Two pairs that send different library prefixes to one
  local prefix, or to nested ones, give several candidates. The lookup tries
  each against the library and refuses to guess (below); the path check
  counts the local paths that really collide (`shared_local_paths`).
- **Shadowed pairs.** Of two pairs with an equal normalised `from` the later
  wins, so nothing maps through the earlier one and its `to` yields no
  candidate.

`PathMap::covers_local(local_path)` says whether the path lies under some
pair's `to`. It is about where the path lies, not whether a library path
maps onto it; a failed lookup uses it to say that no pair covers the path.

`PathMap::library_path_for(local_path)` picks the one library path a write
stores: the candidate of the pair with the longest `to`, or the local path
itself when no pair gives one (`library-edits.md`, *The stored path*).

### The mapped flag

`TrackSummary.mapped` (so also every track's details) says whether a pair
matched the track's `library_path`:

| | `mapped` |
|---|---|
| No path map is set | absent |
| A map is set; the track's library path is empty | absent: it has no file to map (the path check counts it `without_path`, neither mapped nor unmapped) |
| A map is set and a pair covers the path | `true` |
| A map is set and no pair covers it | `false` |

Absent means the JSON has no `mapped` key at all, so output without a map is
what `0.2.0` wrote. The same rule holds in `tracks`, `track` and the path
check. `local_path` alone cannot tell the cases apart: an unmapped path
passes through unchanged, which is why an incomplete map used to look like
success.

### Lookup by local path

`LibraryCopy::track_by_local_path(&Path)` finds the track whose file is at a
local path: `PathMap::reverse`, then the library. `tracks_by_local_path` does
it for many paths, in input order, never stopping at a failure.

**The input is taken as given.** The path is only normalised by its text.
The SDK never joins a working directory to it, resolves no symlink and
touches no file: a local path that does not exist on disk is still found. A
path that is not UTF-8 is `not_found` (a library path is text).

A head that accepts relative paths joins its own working directory first,
and only for a path that `path_map::is_cwd_relative` says is one: it contains
a `/`, does not start with one, has no `\`, and does not start with a drive
(`C:/`) or a URL scheme (`file://`, `https://`). A scheme counts only when
`//` follows its colon, so a first folder whose name contains a colon
(`Artist: Live/x.mp3`, `Live:/x.mp3`) is relative; only a drive `X:/` or a
`scheme://` is not. A bare name (`a.mp3`) is passed as it is, and is matched
as a library path written that way; `./a.mp3` names a file in the working
directory.

**Which library paths can be looked up.** The lookup normalises the query
and compares it with the normal form of each track's `library_path`:

| The library path | Looked up by |
|---|---|
| POSIX-absolute (`/Volumes/<DRIVE>/...`, a cloud row as this machine resolves it) | its local path, or itself when no pair covers it |
| A drive path (`C:\Music\...`) | its local path, or `C:/Music/...` (either slash) when no pair covers it |
| A bare name or URL-like text (`scheme://…`) | itself, as stored |
| Relative with a `/` (`Music/a.mp3`) | itself, through the SDK. A head that joins its working directory to such an argument cannot reach it, and says so |
| Stored with `//`, `.`, `..` or a trailing `/` | any spelling with the same normal form |
| Empty (or one that normalises to nothing) | never: it is not in the index |

**The answer** is exactly one track, or a failure:

| Candidates match | Result |
|---|---|
| no track | `UnknownLocalPath` (`not_found`). The message adds `(no path-map pair covers it)` when a map is set and no pair's `to` covers the path |
| one track | its details, the same object `track(id)` gives |
| more than one track | `AmbiguousLocalPath` (`refused`), naming every id in collection order. Never guessed |
| one track whose id is not a number | `UnaddressableTrack` (`refused`) |

**Ids that are not numbers.** Upstream's index reads such an id as 0
(`unaddressable_tracks`), so that row's details cannot be fetched by id. A lookup
that matches such a row is refused rather than answered with another row.
After fetching details the SDK also checks that their normalised
`library_path` is the key that matched; a difference is `internal`.

A failed outcome of `tracks_by_local_path` carries the path as given, the
error, the `candidates` (`reverse`'s answer: the library paths that were
tried) and the `ids` that matched (every one when ambiguous, the one row's
when unaddressable).

## Path check

`LibraryCopy::check_paths(&PathCheckOptions)` reports, for the whole
collection against this copy's path map: which library prefixes the map
covers and which it does not, and for the mapped tracks how many local files
are there and how many are not, with examples. It is the way to find out
whether a map is complete, and the first thing to run on a new machine: with
no map every track is unmapped and the report lists the prefixes to map.

**Stat only.** The check calls `std::fs::metadata` and nothing else: no file
or folder is opened, read, listed or written. `metadata` follows symlinks, so
a link to a file is `present`, a link to a folder is `wrong_kind` and a
dangling link is `missing`. Unmapped tracks and tracks without a path are
never stat'ed. `tests/library_paths_no_open.rs` proves it: with an inotify
watch on every folder of a music tree, for every open, read, close, change,
creation, removal and move, the check raises no event at all, while a read, a
listing and a write-mode open each show on the same watch.

The code is `crates/rbx-sdk/src/library/paths.rs`. Its unit tests drive the
rules below with a fake stat; `tests/library_paths.rs` runs them against a
real tree.

### Options

`PathCheckOptions` (start from `default()`; `validate()` rejects bad values
as `invalid_options` before anything is opened):

| Field | Default | Meaning |
|---|---|---|
| `stat_files` | `true` | `false` stats no mapped file or folder: the report holds the prefixes and counts only. (Opening the copy may still look for cloud-shared tracks' copies, as *Where `library_path` comes from* says.) |
| `prefix_depth` | 2 | folders kept when grouping unmapped paths; 0 is invalid |
| `examples` | 3 | examples kept per pair and state, per unmapped prefix, and of shared local paths; 0 keeps none |

### The report

`PathReport`, field by field. The JSON types are in `json-shape.md` (*Path
check*); the rules behind each field are in the parts that follow.

| Field | What it says |
|---|---|
| `schema_version` | the library schema's version |
| `source` | the `master.db` given to `open` |
| `path_map` | the map as it prints (`from=to;from=to`); empty with no map |
| `complete` | *Completeness* |
| `tracks`, `without_path`, `mapped`, `unmapped` | *What is counted* |
| `files_checked` | `options.stat_files`: whether the check was asked to stat |
| `stat_calls` | how many stat calls the check made (*Cost*) |
| `pairs` | one entry per pair of the map, in map order |
| `unmapped_prefixes` | the unmapped tracks by prefix (*What is counted*) |
| `shared_local_paths`, `shared_examples` | local paths that several mapped tracks land on (*What is counted*) |
| `provenance` | the SDK version and the upstream tag |

A pair (`PairReport`):

| Field | What it says |
|---|---|
| `from`, `to` | the pair as the map stores it |
| `tracks` | how many tracks this pair maps; 0 for a pair no track uses, as a shadowed pair is |
| `root` | the state of the pair's local folder: its `to`, in normal form (*States*). `null` when files were not checked |
| `root_error` | the stat's message when `root` is `error`, else `null` |
| `mount_point` | *Mount points* |
| `files` | the pair's tracks by the state of their local file: `present`, `missing`, `wrong_kind` and `error` add up to `tracks`. `null` when files were not checked |
| `files.examples` | up to `examples` tracks per state, in collection order: `id`, `library_path` (as the library gives it), `local_path` (through the map, in normal form), `state`, and `error`, the message, when the state is `error` |

### What is counted

One pass over the collection, in row order:

- a track with an empty library path counts `without_path`;
- a track a pair covers (`map_path`) counts `mapped`, under that pair;
- any other track counts `unmapped`, under its prefix.

`tracks` is the sum of the three. This is the same rule as the mapped flag
(*The mapped flag*): absent, `true`, `false`.

**Unmapped prefixes.** An unmapped path is grouped, in its normal form, by
the first `prefix_depth` folders of its parent folder: with the default 2,
`/Volumes/<DRIVE>/Music/a.mp3` is under `/Volumes/<DRIVE>` and
`C:\Music\Juliet\a.wav` under `C:/Music`. A parent with fewer folders is its
own prefix (`/a.mp3` is under `/`). A path with no `/` has no folder: its
prefix is `""`, which heads show as "no folder". Prefixes come with the most
tracks first, then by prefix; each names up to `examples` of its tracks, in
collection order, with the path as the library gives it.

**Shared local paths.** `shared_local_paths` counts the local paths that two
or more mapped tracks land on (a many-to-one map, or two rows for one file);
`shared_examples` names up to `examples` of them, by local path, each with
its tracks' ids in collection order.

**Pairs.** Every pair is listed, in map order, also one no track uses
(`tracks: 0`, as a shadowed pair has). Its root is stat'ed all the same.

### States

`PathState` is what a stat said:

| State | A file | A pair's root (its `to`) |
|---|---|---|
| `present` | a regular file | a folder |
| `missing` | not there | not there; every track under it counts `missing` |
| `wrong_kind` | exists, not a regular file | exists, not a folder; every track under it counts `missing` (no file can exist under it) |
| `error` | the stat failed another way; the message is beside it | the same; every track under it counts `error` with the root's message |

A track's file gets its state in three steps, each stat settling as much as
it can:

1. **The root.** The pair's `to`, in normal form, is stat'ed first. A root
   that is not `present` settles every track of the pair as the table says,
   with that one stat. A root that is a folder has its parent stat'ed next
   (*Mount points*).
2. **The folder.** Under a root that is a folder, the tracks are taken in
   path order, folder by folder, and each folder is stat'ed once. A folder
   that is not there, or is not a folder, settles its files as `missing`. A
   folder whose stat is denied settles them as `error` with its message.
3. **The file.** In a folder that is there, each file is stat'ed: a regular
   file is `present`, anything else that exists is `wrong_kind`, not there is
   `missing`.

A file that cannot be stat'ed is `error`, with the system's message:

- **About that one path**: permission denied, or a name the system refuses
  (too long for the file system, or with a NUL in it). The file (or the
  folder's files) is `error` and the check goes on.
- **Anything else** (a timeout, an I/O error, a stale handle): *The stop
  rule*, below.

A name on disk that differs from the library's only by letter case or Unicode
form is another name to a file system that tells them apart, so the track
shows as `missing` (*The normal form*).

A relative `to` gives relative local paths, which the system resolves from
the process's working directory; the SDK joins nothing. A `to` that names no
folder (`.`) maps no track and is not stat'ed: its root reads `missing`.

**Mount points.** Each pair's root carries `mount_point`: whether the root's
device differs from its parent folder's. The root is what the stat finds
there (a link is followed); the parent is the folder that holds it by the
path's text (`/local/music` is held by `/local`). It is `null` when files
were not checked, when the root is not `present`, where the platform has no
device id, and when the parent's stat gives none: the parent is not there, is
not a folder, or its stat failed. An empty folder where a mount should be
shows `mount_point: false` beside every track `missing`: that is what an
unmounted share looks like. The file system's root (`/`) is its own parent,
so it reads `false`.

The parent's stat is under *The stop rule* like any other. Not there or
permission denied leaves `mount_point` `null` and the pair goes on. Any other
failure stops the pair before a file is stat'ed: every track is `error` with
`not checked: <the parent's message>`. That differs from a root in error in
two fields: `root` stays `present`, because the root's own stat worked, and
`root_error` stays `null`, because it holds only the root's own message. The
message is on the tracks.

### Cost

The check is serial, in path order, with no threads. Per pair:

- one stat for the root;
- when the root is a folder, one for its parent (for `mount_point`); when
  that one stops the pair, nothing more;
- then one per distinct folder of the pair's tracks;
- then one per file in a folder that is there.

A root or a folder that is not there settles its tracks with no further
stat. Within a pair no path is stat'ed twice: the root is also the folder of
the tracks directly in it, and two tracks on one local path share one stat.
Nothing is remembered from one pair to the next or between calls.
`stat_calls` in the report is the total.

**The stop rule.** A stat error that is not about the one path (a timeout, an
I/O error, a stale handle, a loop of links) stops the check **for that
pair**, whichever stat it was:

- **the root's**: every track is `error` with the root's message (*States*);
- **the root's parent's**: every track is `error` with `not checked: <that
  message>` (*Mount points*);
- **a folder's or a file's**: that file is `error` with the message (every
  file of the folder, when it was the folder's stat), and every track of the
  pair after it, in path order, is `error` with `not checked: <that
  message>`.

A track that is `not checked` is never stat'ed, and the next pair starts
afresh. So a dead mount costs one timeout per pair, not one per track. A
hard mount that hangs still hangs the call.

On a network file system every stat is a round trip to the server unless it
is cached, so the time on a local disk is a floor, not the cost on a mount.
The scale test (`tests/library_paths.rs`: 3,000 tracks in 300 folders, every
file there, 3,302 stat calls) prints its time and asserts none: about 50 ms
in a debug build, on a local temp folder. That is the floor only; the cost on
a mount is about that mount's round trip times `stat_calls`.

### Completeness

`PathReport.complete` is true when no track is unmapped and, when files were
checked, no pair has a `missing`, `wrong_kind` or `error` file. Tracks
without a path, shared local paths and a pair no track uses (whatever its
root) do not count against it. It is information only: no exit code follows
from it.

## Library check

Is a library intact, and is it in use? Each half is a read of its own, and
`check_library` runs both, with the open between two listings, into one
outcome with one verdict (`at_rest_and_intact`) a head can print or
serialise, and reports beside it the programs running that a write would
be refused for (`apps_running`, *Write checks*). All of it is read only:
no `write` feature and no `AccessMode` is involved, and nothing is written
but the private copy's temp folder (*The copy rule*).

### Intact: `quick_check`

`LibraryCopy::quick_check()` runs SQLite's `PRAGMA quick_check` on the
private copy, decrypted. `["ok"]` means SQLite finds nothing wrong;
otherwise the lines are SQLite's own words, one per entry. SQLite gives the
problems of its b-tree pass as one text under a `*** in database main ***`
heading, and each problem in a row (a `NULL` in a `NOT NULL` column) as a
text of its own; the SDK splits them into lines, in order, so the heading
is a line of its own. SQLite stops after 100 problems.

| Checks | Does not check |
|---|---|
| Every table and index b-tree is well formed; the rows of each rowid table are in key order | The order of an index's entries; that each index's entries match its table's rows; `UNIQUE` constraints (SQLite's slower `integrity_check` checks those) |
| Every page is used once: a page no tree reaches is `Page N: never used` | `CHECK` constraints: SQLite does not load them on a read-only open, which the copy is |
| The free list is sound; every record is well formed | Anything of rekordbox's own rules: a playlist entry for a track that is gone, a track id that is not a number (below) |
| No row breaks a `NOT NULL` constraint (`NULL value in <table>.<column>`), or holds a value its column's type rules out | |

Damage that never reaches it: a file too damaged to decrypt or to load (a
page of a table the open reads that no longer decrypts, a file cut short)
fails `LibraryCopy::open`, `unreadable`. So does a wrong passphrase: the two
read alike. A page that fails to decrypt during the check itself (one the
open did not need, such as an index page) stops the check: `unreadable`,
not a line.

The check speaks of the file **as it was copied**. A library that something
was writing while it was copied may give problems the library at rest does
not have: check again at rest before reading them as damage.

`tests/library_check.rs` proves each row on fixture copies: `["ok"]` on the
fixtures; lost pages (a table's schema row removed, so its pages are never
used) and a `NULL` in a `NOT NULL` column give SQLite's lines; a broken
`CHECK` constraint and a track id that is not a number leave `["ok"]`; a
page that no longer decrypts stops the check or the open, and a file cut
short stops the open.

### Unaddressable tracks

`LibraryCopy::unaddressable_tracks()` counts the live tracks whose id is not
a number, once, at open. Upstream's index reads each as id 0, so the reads
cannot address it: `track(id)` cannot fetch it, and a lookup by local path
that lands on one is refused (`UnaddressableTrack`, *Lookup by local path*).
It still counts in `info()`. SQLite does not mind such an id, so
`quick_check` does not see it. Normally 0. Its old name, `unparsed_ids`,
still works (doc-hidden and deprecated).

### In use: `library_in_use`

`library_in_use(master_db)` lists the folder `master_db` is in (`.` for a
bare name) and gives `InUse { in_use, files }`: the database's own SQLite
sidecar files in it, sorted, and whether there are any. They are the file
name given plus `-wal`, `-shm` or `-journal`, of any size, compared in
Unicode NFC and ignoring case (so a name a file system gives in NFD
matches). Something has the database open, or a program stopped
without closing it and left them, orphaned: rekordbox's database is in WAL
mode, and so is a copy of it, so while any connection has it open (rekordbox,
rbxport, an SQL client, a script) its `-wal` and `-shm` are beside it. A
database in a rollback-journal mode shows a `-journal` only while a write is
under way.

**Nothing else in the folder counts**: not rekordbox's other library files
(`masterPlaylists6.xml`, `automixPlaylist6.xml`, `networkAnalyze6.db`,
`networkRecommend.db`, `master.backup*.db`), not another database's sidecar
files. So a rekordbox library folder holding no sidecar file reads at rest,
rekordbox's own included. What protects such a library is read-only mode
and writing only to copies (`library-edits.md`, *A library synced from the
machine rekordbox runs on*); the installed library of the machine that
writes is refused as a target all the same.

**One implementation.** This is the listing behind the edits' `not_at_rest`
refusal (`library-edits.md`, *The target and the write checks*), and the
`sidecars` of `write_checks` (*Write checks*), the same code
(`src/library/in_use.rs`, built with `rekordbox`): an edit refuses exactly
the folders this read calls in use, with the same names in the same order,
unless its caller overrides the write checks.

**A listing only.** The folder is opened for reading and listed once;
nothing in it is opened, read or stat'ed, `master_db` included, and nothing
is written. So it says nothing of whether `master_db` is there or is a
library, and it does not refuse the installed library: it opens no
database. The answer is the folder at the moment of the listing; a writer
that starts after it is not seen. A folder that cannot be listed is
`not_found` when it is not there, else `unreadable`.
`tests/library_check_no_open.rs` proves it with an inotify watch on the
library's folder: the read raises events on the folder itself only, none on
any file in it.

**The folder of the path as given.** For a symlink that is the link's own
folder, not the folder of the file it points at; a file with other hard
links has other folders too. The read answers for the path as given;
`check_library` refuses both for its in-use answer (below).

### The whole check: `check_library`

`check_library(master_db, &LibraryOptions)` gives a `LibraryCheck`. It never
fails as a call: every failure is in the outcome. The options' passphrase
opens the copy; the path map plays no part. It runs in this order:

1. **In use**: `library_in_use`. First, so that the listing is taken before
   the open copies anything and before any stat, as the edits' guard takes
   it. A folder that cannot be listed is reported (`in_use_error`) and the
   check goes on.
2. **Not a link**: `master_db` is stat'ed without following it. A symlink,
   or on unix a regular file with more than one hard link, is refused for
   the in-use answer as the edits' guard refuses it as a target: `in_use`
   is `null` and `in_use_error` is `refused` ("a link: pass the file itself
   (the check would list the link's folder, not the file's)"). Without this,
   a symlink in an empty folder to a library in use would read at rest. The
   check goes on, so the copy's integrity is still reported.
3. **Open**: `LibraryCopy::open`, the private copy, decrypted and loaded,
   which gives `tracks` and `unaddressable_tracks`. The installed library is
   refused here, as every read refuses it (`refused`).
4. **In use, again**: the folder is listed a second time, after the copy,
   whether or not it opened (not for a link). `in_use` is the two listings
   together: in use when either found a name, with the names of both,
   sorted, once each. This narrows the window to the copy itself: a writer
   at work before the copy or after it is seen; only one that comes and
   goes within the copy is not.
5. **Programs running**: `apps_running()` (*Write checks*): rekordbox, its
   agent or rbxport running on this machine. Reported only: the verdict
   does not look at it, but a write is refused while it is not empty,
   unless the caller overrides the write checks. A panic in it is caught
   (`apps_running_error`), and the check goes on.
6. **Holders**: when `in_use` found sidecar files, the programs of this
   user on this machine that have the database or one of them open
   (*Holders*). Not looked for otherwise: a program running alone does not
   look. Reported only; a look that fails is `holders: null` with
   `holders_error`, and the check goes on.
7. **Intact**: `quick_check` on that copy, when it opened.

The open goes ahead for a library in use. Reading one is safe (the source
is only ever read as bytes), but a copy taken while something writes may be
torn. So a library in use is reported **beside** the integrity result, never
instead of it: a failed open, or `quick_check` problems, on a library in use
may be the copy's, not the library's; a head says so and checks again at
rest.
`tests/library_check_no_open.rs` also proves the order: the folder's open
for the first listing comes before `master.db`'s, the second comes after
`master.db` is closed, and `master.db` is opened for reading only. The
second listing's catch is proved in `src/library/check.rs`'s tests, by an
open that adds and removes files between the two listings.

The outcome, field by field (the JSON types are in `json-shape.md`,
*Library check*):

| Field | What it says |
|---|---|
| `schema_version`, `source`, `provenance` | as in the other library outcomes |
| `at_rest_and_intact` | **the field a head decides on**: true only when both listings ran and found nothing (`in_use.in_use` false, no `in_use_error`) and `quick_check` said `ok` (`intact` true); false for anything else |
| `in_use` | the two listings together (steps 1 and 4); `null` when the answer is not known: a listing failed and the other found nothing, or `master_db` is a link |
| `in_use_error` | the first listing that failed (`not_found`, `unreadable`), or `refused` for a link; else `null` |
| `apps_running` | step 5: the programs running, sorted (`rekordbox`, `rekordbox_agent`, `rbxport`); `[]` for none. Not part of the verdict |
| `apps_running_error` | why step 5 could not run (`internal`: the process check panicked); `apps_running` is then `[]`. `null` when it ran |
| `holders` | step 6: the programs of this user on this machine that hold the database or a sidecar file (`pid`, `name`), sorted by pid, as in `write_checks`; `[]` when none was found; `null` when not looked for (not in use) or the look failed. Not part of the verdict |
| `holders_error` | why step 6 found no answer though the library is in use (*Holders*: `unreadable`, `not_found`, `unsupported`, `internal`); `null` otherwise |
| `opened` | step 3 made, decrypted and loaded the copy |
| `error` | `opened` false: why the copy did not open (`not_found`; `unreadable` for a wrong passphrase, a file too damaged to decrypt or load, a source that cannot be read or is not a file, or a temp copy that fails; `refused` for the installed library; `internal` for a failure inside the SDK or upstream). `opened` true: why `quick_check` could not run. `null` when both ran |
| `tracks`, `unaddressable_tracks` | from the open; `null` when it did not open |
| `quick_check` | step 6's lines; `null` when it did not run or an error stopped it |
| `intact` | `true`: `quick_check` said `ok`. `false`: it found problems, or any SQLite error on the opened copy stopped it (a page that no longer decrypts is the usual cause). `null`: it did not run (the copy did not open), or it failed inside the SDK (`internal`) |

A head decides on `at_rest_and_intact` and reports the rest: which files
showed the library in use, the programs running, why a listing failed, why
the copy did not open, SQLite's lines. No exit code follows from the
outcome in the SDK.
`tests/library_check.rs` proves the verdict false for a library in use, a
link, a folder that can be passed through but not listed (mode 0311), a copy
that did not open and a copy with problems; and true for a folder with
rekordbox's other library files and no sidecar file, with programs running
or not. It also proves the holders: a library in use that nothing holds is
`holders: []`; the test process holding its sidecar file is named with its
pid; at rest they are not looked for, even with the file held open.

## Write checks

What `add_track`, `edit_track`, `edit_my_tags`, `reload_tags`,
`delete_tracks` and `edit_playlist` look at before they write (`library-edits.md`, *The target
and the write checks*), as reads a caller can make first, to show its user
what was found before it asks whether to write anyway. Feature `rekordbox`;
read only.

`write_checks(master_db)` gives `WriteChecks { sidecars, apps_running,
holders, holders_error }`: one listing of the folder and the process check,
as a write call would find them now, and, when either found something, the
programs that have the file open (*Holders*).

| Field | What it says |
|---|---|
| `sidecars` | **Tier 1**: the database's own `-wal`, `-shm` and `-journal` in its folder, sorted: the in-use read's `files` (*Library check*, *In use*) |
| `apps_running` | **Tier 2**: rekordbox, its agent or rbxport running on this machine, sorted: `apps_running()` |
| `holders` | the programs of this user on this machine that have the database or one of its sidecar files open (`pid`, `name`), sorted by pid, each once (*Holders*). Looked for only when a tier found something; `[]` when none was found, `null` when they were not looked for (nothing found) or the look failed |
| `holders_error` | why `holders` is `null` although a tier found something: the look failed (*Holders*); `null` otherwise |

`WriteChecks::is_clear()` is true when neither tier found anything; holders
refuse nothing by themselves. A folder that cannot be listed is `not_found`
when it is not there, else `unreadable`, as for `library_in_use`; a process
check that panics is `internal`. In a write call such a panic fails it
closed (`failed`, `internal`, `library_changed: false`), with or without
the override. The answer
is the moment of the call: a write checks again (an add twice), and its
outcome's `overridden_checks` says what it found.

`apps_running()` gives the programs running on this machine, the second
tier on its own, and every OS runs the same code:

- **rekordbox and its agent** are upstream's own rule, called as it is:
  `rbl_db::is_rekordbox_running` (a process named `rekordbox` or
  `rekordboxAgent`, or their `.exe` names, compared lowercased: the rule
  upstream applies before it writes the installed library) and, only when
  that is true, `rbl_db::is_rekordbox_app_running` (the app alone). The app
  running is `rekordbox`, also when the agent runs beside it; the rule true
  while the app is not is `rekordbox_agent`.
- **rbxport** is the SDK's own check, since upstream has none: the same
  `sysinfo` process list, and a process named exactly `rbxport` or
  `rbxport.exe`, compared lowercased (`rbxport-helper` is not rbxport).
- It sees this machine's processes only, and says nothing of which library
  a program has open. On Linux the process list (upstream's `sysinfo`
  call) also has each thread under its own name, so a thread named
  `rbxport` or `rekordbox` counts as that program: the safe direction.
- `apps_running()` itself does not catch a panic in the process list;
  `write_checks`, `check_library` and the write calls do. Neither rekordbox program runs on Linux, so there it
  finds nothing unless a process has one of those names
  (`tests/write_checks_apps.rs` starts one under each name).
- One call reads the process list twice on Linux (upstream's rule, then
  rbxport's) and up to three times where rekordbox runs. Its cost grows with
  the number of processes on the machine, and every write call pays it (an
  add twice), so a run of many edits pays it per call.

Each program has two names. `RunningApp::as_str()` (and `Display`) gives
the JSON's `snake_case` name; `RunningApp::label()` gives it in words, as
the SDK's messages name it: `rekordbox`, `rekordbox's agent`, `rbxport`. A
consumer that names a program in its own messages uses `label()`, so its
words stay those of the SDK.

The `testing` module (feature `test-support`) has
`testing::with_apps_running(apps, f)`: within `f`, on that thread only, the
process check answers `apps` instead of reading the process list, so a
consumer's tests name the programs they want and pass on a machine where
rekordbox runs. Nothing else changes.

### Holders

Which programs have the database, or one of its sidecar files, open: the
SDK's own (upstream has nothing like it), on Linux and macOS. They are
looked for only when a write check found something (sidecar files, or a
program running): by `write_checks`, by each write call's checks (the
add's second check included), and by `check_library` when `in_use` found
sidecar files. A clear check pays nothing for them. **A holder refuses
nothing by itself**: the sidecar files and the programs running are the
checks; the holders name who has the file open, in `holders`, in the
`not_at_rest` and `app_running` messages (`library-edits.md`, *Holders in
the messages*) and in `overridden_checks`. The files looked for are
`master_db` and the sidecar files found, those that are a regular file at
the moment of the look.

- **Linux: `/proc`**, with the standard library. For each process whose
  `/proc/<pid>/fd` this user may read, each open file's link is read and
  only its last component is compared with the files' names (NFC, ignoring
  case); a link that names one is stat'ed and counts when its device and
  inode are the file's. So a file of the same name elsewhere does not
  count; the file reached through a bind mount, or a hard link of the same
  file name in another folder, does; a hard link under another file name
  does not. The paths of a process's other open files are compared and
  dropped, never stat'ed, kept or shown. The name is `/proc/<pid>/comm`
  (the kernel keeps 15 bytes). One look reads the open-file links of every
  process it may see, once, on a thread of its own that the call waits for
  up to 5 s: past that (a stat on a file system that does not answer) the
  holders are not known, and the thread is left to end by itself. The stat
  is kept rather than `fdinfo`'s `ino:` and `mnt_id:`: a mount id gives a
  device only for mounts this process sees, and not the device a stat
  gives on btrfs subvolumes or overlayfs.
- **macOS: `lsof`.** `/usr/sbin/lsof +c 0 -w -n -P -F pc -- <files>`: the
  absolute path, no shell, fixed arguments, the environment cleared but
  `LC_ALL=C`. It is killed when the look has not finished within 5 s (a
  killed `lsof` that does not end at once is reaped in the background, so
  the call returns about a second later at most). Its `-F` output's
  `p<pid>` and `c<name>` lines are read and every other field is passed
  over. lsof exits 1 both when a file named is not open and when it meets
  an error, so **exit 1 with no output and no error** (nothing on stderr,
  which `-w` keeps free of warnings) is no holder, once the files are seen
  unchanged (the same device and inode) after the run. An error on stderr
  is not known, unless the files changed during the run; a file that
  vanished or was replaced meanwhile makes lsof run once more, on the
  files there now, within the same 5 s. The text of stderr is never shown.
  Output the parser cannot read (a line cut short, a pid that is not a
  number) is an error, never a guess. `lsof` looks at every process, so it
  is slower than the Linux look; it is paid only when something was found.
  **Why `lsof`
  and not the `libproc` crate**: that crate builds its bindings with
  `bindgen` at build time (libclang on every Mac that builds the SDK), and
  the workspace denies `unsafe`, which rules out calling `proc_pidinfo`
  directly; `lsof` ships with macOS and its `-F` output is meant for
  programs.
- **Other OSes**: not looked up (`unsupported`). The SDK writes on Linux
  and macOS only.

What the holders cannot see:

- **Another user's programs.** On Linux another user's `/proc/<pid>/fd`
  cannot be read, so only this user's programs are seen (every user's when
  the SDK runs as root); on macOS `lsof` likewise sees this user's
  programs. A process the OS hides (`/proc` mounted with `hidepid`) or one
  that keeps its open files private (not dumpable) is not seen either.
- **A program on another machine**, reaching the file over a network share
  or through a sync: never seen. "No program of yours on this machine has
  it open" says no more than that.
- **A process that opens the file after the look**, or that ends during
  it. A pid named may in principle be reused by another process before
  anyone acts on it; over the moment between the look and a message, that
  is negligible.
- **Outside the SDK's own namespace.** In a sandbox or a container the
  look sees only the processes of its own namespace (on Linux, its pid
  namespace's `/proc`): a program outside it, on the same machine, is not
  seen.
- **A thread with its own table of open files** (on Linux, one made
  without sharing it): `/proc/<pid>/fd` is the process's main table, so a
  file only such a thread holds is not seen.

A look that fails gives `holders: null` and says why in `holders_error`
(`{ kind, message }`): `unreadable` when `/proc` cannot be listed or its
scan did not finish within 5 s, or when `lsof` did not answer within 5 s,
reported an error with the files unchanged, saw them change twice, exited
otherwise than 0 or 1, or gave output the parser cannot read; `not_found`
when `/usr/sbin/lsof` is not there; `unsupported` on another OS;
`internal` when the look panicked (caught). It never fails the call, and
never refuses or allows a write.

**The cost on a Mac with rekordbox installed.** Its agent runs nearly all
the time, so tier 2 finds something on most writes there, and each such
write runs `lsof`: once per check, so an add twice (its two checks), and
three times when the caller asks `write_checks` first (as rb's preview
does). Elsewhere the look runs only when sidecar files or a program are
found.

The `lsof` half is tested in the Linux gate as far as it can be: the parser
on recorded `-F` output (`src/library/holders/lsof.rs`), and the run, its
exit codes, its stderr, a file that changes during the run, and its time
limit with stand-in programs. The call itself runs
on a Mac only: the on-demand macOS run checks it (`releasing.md`, *The
on-demand macOS run*).

## Share check

What a write into a copy's share folder checks there before it writes
(`library-edits.md`, *The target and the write checks*: the share guard),
as a read a caller can make first: `share_check(master_db)` gives the share
folder, `<folder of master_db>/share`, or a `ShareProblem { reason,
message }`. Feature `rekordbox`; read only. The write calls run the same
function (an add, an artwork set, and a reload of a track with no
artwork), so a caller's preview and the write cannot disagree.

| Checked | `reason` |
|---|---|
| `<folder of master_db>/share` is a folder, not a link | `share_missing` |
| `share/PIONEER`, `share/PIONEER/Artwork` and `share/PIONEER/USBANLZ`, where they exist, are plain folders (not a link, not a file) | `target_unsafe` |
| every entry of `share/PIONEER/Artwork` and of `share/PIONEER/USBANLZ` whose name is three hexadecimal characters, in any letter case, is a plain folder (not a link, to anything or to nothing, and not a file); such a folder that cannot be listed is refused too | `target_unsafe` |

- **Why the three-character names**: upstream files an image in
  `PIONEER/Artwork/<b>/<uuid>/`, `<b>` the first three characters of a new
  UUID it picks inside its call (lower-case hex), and makes the folders
  with a `create_dir_all` that follows a link. The name is not known before
  the call, so every name upstream could pick is checked. An add's analysis
  files go in `PIONEER/USBANLZ/<b>/<rest of the row's UUID>/`, so a link
  there is refused before the import rather than met after it. A name is
  compared with the code points HFS+ ignores removed (U+200C to U+200F,
  U+202A to U+202E, U+206A to U+206F, U+FEFF, the list git uses since
  CVE-2014-9390), then compatibility-normalised (NFKC) and lower-cased: on
  a case-insensitive file system `ABC` is the folder `abc`. Other names
  (`misc`, `abcd`, an exported library's `P001`) are not looked at.
- `ShareReason::as_str()` (and `Display`) gives the edits' refusal names,
  `share_missing` and `target_unsafe`; `ShareProblem`'s `Display` is its
  message, which names the path (for the three-character entries the first
  in name order, and how many more there are). Both have serde: the JSON
  is `json-shape.md` (*Share check*).
- **Lists and stats only.** The share's folders are stat'ed and `Artwork`
  and `USBANLZ` are listed, nothing followed, opened or made; a folder
  that is not there is made later by the write. It says nothing of the
  target (the write calls' target guard does) and opens no database:
  `master_db` need not exist.
- The answer is the share at the moment of the call. A link made after it,
  by another program on the same copy, is not seen, and a mount point under
  the share is not looked for.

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

## Lists for an edit form

Three reads give a head the choices its edit form and file picker offer,
each agreeing with the edit it feeds, so a choice offered is never refused
for being one the edit does not know: the key names and the format rule are
the edits' own code, and every colour id is one the colour edit accepts
(`tests/edit_track.rs` and `tests/edit_add.rs` pin all three). A fourth,
the My Tag catalog, gives a form its My Tags, and a track's artwork path and
the artwork image check give it the artwork (*Artwork*, below). A track's
cue list, one cue by its id, the hot cue picker's colours and the cue check
give a head its cues (*Cues*, below). None needs
the feature `write` or an `AccessMode`; the reads on a `LibraryCopy` read
the private copy (*The copy rule*), so they refuse the installed library as
every read does.

**Key names: `LibraryCopy::key_names()`**, a list of names
(`Result<Vec<String>, LibraryError>`). They are the names an edit of the
field `key` accepts (`library-edits.md`, *Editing a field*), each once, and
no other: the edit's own read, the list a refused key edit names. Upstream's
writer takes the live `djmdKey` row whose `ScaleName` is exactly the name
given, trimmed, and reads that row's `ID` as text. So a NULL, empty, padded
(spaces around it) or BLOB name can never be named and is left out, as is a
deleted row's name and that of a row whose `ID` is NULL or not text (only a
hand-edited library has those). The list has no "none" entry: an empty
value clears the key, so a form offers the clear itself. The order is
upstream's app's key list: by each name's lowercase (`str::to_lowercase`),
a tie (`Am` and `am`) by the name itself. Upstream's own list also holds
deleted rows' names and repeats a name held by two rows; this one does
neither. The names are as the library spells them, in whatever notation
(classic, Camelot, Open Key): no name is made, and a key the library has no
row for is not there. A library with no name an edit can use gives an empty
list, and a refused key edit says so.

**Colours: `LibraryCopy::colors()`**, a list of colour choices
(`Vec<ColorChoice>`, `{ id, name }`, `json-shape.md`, *Library*): No Color
(id 0, `name` `null`) first, then the eight colours in id order, 1 to 8,
the ids upstream's app's colour picker offers, in its order. An edit of the
field `color` takes each id as its decimal text (`"5"`). Each name is the
one the reads give a track of that colour (`color` in a track summary,
through the same function): upstream's index's name
(`rbl_index::Library::color_name`), read by upstream from the library's
`djmdColor` at open (`rbl_index::read_color_names`). So it is the library's
own name for the colour where it has one, and rekordbox's stock one
(upstream's `rbl_db::COLOR_NAMES`, `Pink` for 1) where its row is missing,
deleted, empty or NULL, or the table is not there. Nothing is read when it
is called. A track's `color_id` is the id of its entry (0 for none).

**My Tags: `LibraryCopy::my_tags()`**, the catalog, a list of categories
(`Result<Vec<MyTagCategory>, LibraryError>`, each `{ schema_version, id,
name, tags }`, each tag `{ id, name }`, `json-shape.md`, *Library*): the
categories in their order, each with its tags in theirs, every id and name
as stored. It is upstream's read (`rbl_db::export_info::my_tags`, every live
`djmdMyTag` row), grouped as upstream's app groups it for its Info tab
(`track_lookups`): a row of `Attribute` 1 is a category, a row of
`Attribute` 0 a tag of the category its `ParentID` names. Categories go by
`Seq`, a tie by `ID`; so do the tags within a category. A deleted row is
left out, and so are a tag whose category is not listed (deleted, or none
at all) and a row of any other `Attribute`. A NULL name is empty. A library
with no live My Tag, or without the table, gives an empty list; a read
upstream fails is `unreadable`. The catalog is read once per copy, on first
use, and a track's tags are named from that read.

Names are not unique, and nothing is merged. Two tags of one name, also in
one category, are two entries with their own ids, as upstream keeps them
and tells them apart by id; two categories can share a name too (rekordbox
names each unused one `Empty Category`). An id names one tag. So a head that
takes a tag by `<category>/<name>` resolves it through the catalog, every
entry whose category name and tag name match, and refuses the name when it
matches none or more than one; the id always works. The ids are the ones
upstream's My Tag writer takes, which refuses any id that is not a live tag
(a category's included).

**A track's My Tags: `TrackDetails::my_tags`**, on every read of a track's
details (`track`, `tracks_by_id`, the lookups by local path): a list of
`{ id, name, category }`, `category` being the category's name. The ids are
those of upstream's details read (`rbl_db::Library::track_details`, its
`my_tags`: the `MyTagID` of each live `djmdSongMyTag` row of the track),
the read upstream's app gives its Info tab, named through the catalog. Each
tag is listed once, in the catalog's order (by category, then by tag), not
in the order of the membership rows. A membership whose tag the catalog does
not list (a deleted tag, say) is left out, so every tag a track shows is in
the catalog under its category. A track with none has an empty list. When
the catalog cannot be read, the track's details still come, with no My Tag,
as upstream's details read leaves out the My Tags it cannot read;
`my_tags()` reports the error. So an empty `my_tags` alone does not prove
that a track has no My Tag: `my_tags()` and `track_my_tag_ids` (below) say
so, each with its own error. No write's read-back takes this list as its
evidence (`library-edits.md`, *My Tags*, step 9).

**A track's live My Tag ids: `LibraryCopy::track_my_tag_ids(id)`**, a list
of ids (`Result<Vec<String>, LibraryError>`; in JSON an array of strings):
the `MyTagID` of each live `djmdSongMyTag` row of the track, each once, as
stored (read as text, NULL as empty), in the ids' text order (`10` before
`9`). It gives **every live membership**, also the ones `my_tags` leaves
out: of a tag whose category is deleted or missing, of a deleted tag, of a
category's id, of an id `djmdMyTag` does not hold. They are the tags a My
Tag edit starts from (the `before` of its outcome) and the rows upstream's
writer reads. An id here that the catalog does not list is either a live
tag without a listed category, which `edit_my_tags` takes, or not a live
tag, which it refuses (`no My Tag <id>`) when given and which `replace`
tombstones when not (`library-edits.md`, *My Tags*). It is the SDK's own
read of the private copy, as the key names are, because upstream's details
read (`my_tags_of`) gives the same ids but passes over what it cannot
read: here a read that fails is `unreadable`, never "no tags". No live
track with that id (in its own decimal spelling) is `unknown_track`; a
track with none has an empty list.

**Importable files: `is_importable(path)`**, a `bool`, on no library.
Whether `add_track` imports a file of this format: upstream's own rule
(`rbl_db::import::is_audio`, over its list
`rbl_db::import::AUDIO_EXTENSIONS`, the formats rekordbox plays; the SDK
keeps no list of its own). The add's step 4 calls the same function and
refuses a file it says no to as `unsupported_format` (`library-edits.md`,
*Adding a track*). It reads the path's extension only, ASCII case ignored
(`a.MP3` is importable; a name with no extension is not, nor a hidden file
named only by one, `.mp3`), and opens, reads and stats nothing, so it
answers for a path that does not exist too. A yes says the add will not
refuse the file for its format; the add can still refuse it for anything
else, each with its own reason: a path that is not a regular file (also
`unsupported_format`, so a picker offers regular files only), a path that is
not absolute or not UTF-8, unreadable tags, a key tag that is not a key, a
track already in the library.

### Artwork

**A track's artwork: `TrackDetails::artwork_path`**, on every read of a
track's details: the track's `ImagePath` as the library stores it,
share-relative (`/PIONEER/Artwork/3f2/<uuid>/artwork.png`), or `None` for a
track without artwork (`NULL` or `""`). It is upstream's index's read
(`rbl_index::Library::artwork_path_of`), the one upstream's app makes for
its Artwork tab (`src-tauri/src/details.rs`, `track_details`, which takes an
empty path as no artwork). The file it names is not looked at: on a copy
whose share lacks it, the path is still given. `tests/library_artwork.rs`
compares it with upstream's index on the same library.

**The image check: `check_artwork_image(path)`**, on no library
(`Result<ArtworkImage, ArtworkImageRefusal>`, `json-shape.md`, *Library*):
the checks an artwork edit makes on its image before anything is written,
as a read, so a form, a dry run and the write ask the same code. It reads
the file once, at most 32 MiB and one byte (`MAX_ARTWORK_BYTES` is 32 MiB),
follows a link, and writes nothing. An image it takes gives its `format`
(`jpeg` or `png`, by the extension), `size`, `mtime_ns` (its modification
time as the opened file gave it, nanoseconds since the Unix epoch), `sha256`,
`width` and `height`: what a write's read-back compares the image with
afterwards. The checks run in the table's order, and the first that fails is
the refusal's `reason`, but for `unreadable`, which is not a last step: it
is the reason wherever the file cannot be looked at. A metadata read that
fails for another cause than nothing being there is `unreadable` before
`not_a_file`'s type check and `too_large`; an open or a read that fails,
before `wrong_signature`.

| Reason | Refused when |
|---|---|
| `not_absolute` | the path is relative: the SDK has no working directory to join it to (a head joins it) |
| `not_jpeg_or_png` | the extension is not `jpg`, `jpeg` or `png`, in any case: upstream's own rule and message (`<path> is not a JPEG or PNG`, `rbl_db::write::Writer::set_artwork`), before the file is looked at |
| `not_a_file` | nothing is there, or it is not a regular file once links are followed (a folder, a FIFO, a socket, a device): from the metadata, then again from the opened file, which is opened without blocking (`O_NONBLOCK` on unix): the check never blocks on a FIFO, also one put in the file's place after the metadata was read |
| `too_large` | over 32 MiB by its size; the read stops at 32 MiB and one byte, so a file that grows past it is refused too |
| `wrong_signature` | the first bytes are not the extension's format: JPEG's `FF D8 FF` for `jpg` and `jpeg`, PNG's `89 50 4E 47 0D 0A 1A 0A` for `png` |
| `undecodable` | upstream's `image` crate does not decode it (`image::load_from_memory`, the JPEG and PNG decoders upstream builds, within the crate's default memory limit, 512 MiB for the decoded image, which upstream's decode has too: an image whose header claims more is refused before it is decoded, and an image under it is taken, as upstream takes it) |
| `unreadable` | the metadata, the open or the read fails (a file this user may not read, a folder it may not search) |

**Stricter than upstream's app, by the operator's choice**: the app's Add
Artwork passes the chosen file straight to upstream's
`set_artwork_with_undo`, which checks the extension only and files bytes
that do not decode as given, without the two small sizes. The check also
decodes as upstream checks an embedded cover before it files one
(`save_embedded_cover`). The SDK resizes nothing: upstream's call keeps the
image's bytes and makes the 240 and 80 squares itself. The `image` crate is
upstream's own line in `rbl-db`'s manifest, under `rekordbox`, so the build
gains no package and the default build none of it.

### Cues

**A track's cues: `LibraryCopy::cues(track)`**, a list of cues
(`Result<Vec<CueInfo>, LibraryError>`, `json-shape.md`, *Library*): its hot
cues, memory cues and loops, as upstream's app lists them in its cue panels
(`track_cues`, `src-tauri/src/commands.rs:3548` at `v1.11.0`), in upstream's
index order (by position, then by `Kind`). `TrackDetails::cues` stays the
counts. Each cue is upstream's index's (`rbl_index::Library::cues_of`: its
id, position, end, kind, colours) with its comment
(`rbl_db::details::cue_comments`) and its loop length in beats, read by the
SDK from `BeatLoopSize` (no read of upstream's gives it), shown as stored:
`(4 << 16) | 1` is `"4"`, `(1 << 16) | 2` is `"1/2"`, any other pair
`"n/d"`, 0 or NULL none.

| Field | From |
|---|---|
| `id` | `djmdCue.ID`, the address a cue edit takes; `""` for an id the index cannot read (not a number below 2^32), which the app lists with no controls (`dto.rs:312`) |
| `kind`, `pad` | `memory` for `Kind` 0 and 4 (the MEMORY list), `hot` for any other; a hot cue's pad `A` to `P` (`Kind` 1 to 3, 5 to 17), none for a `Kind` that names no pad. A `Kind` stored as a real is truncated, as the index reads it |
| `position_ms`, `end_ms` | `InMsec`; `OutMsec` when above 0 (a cue point stores -1 or NULL: no end) |
| `active_loop` | `Kind` 4 |
| `color`, `color_name`, `color_rgb` | a memory cue: `Color` 0 to 7, named `Pink`, `Red`, `Orange`, `Yellow`, `Green`, `Aqua`, `Blue`, `Purple` (the app's MEMORY menu, `src/lib/memoryCueColours.ts:31`), anything else none. A hot cue: `ColorTableIndex`, 0 none; its label `Color 1` to `Color 16` by its place in the app's picker (`src/views/player/CueColorMenu.tsx:10`), none for a value the picker does not offer; its `#RRGGBB` as upstream paints it (`rbl_anlz::cue_colour_drawn`), none for one it does not |
| `comment` | `Comment`, `""` for none |

The memory colour is the index's reading of `Color`, the same as the app's
`memory_cue_colours` gives for every row that read takes; that read fails
the whole list on a NULL or a non-integer `Color`, the index does not. No
live track with that id (in its own decimal spelling) is `unknown_track`; a
track with none has an empty list; a read that fails is `unreadable`.

**One cue: `LibraryCopy::cue(id)`** (`Result<Option<(String, CueInfo)>,
LibraryError>`): the cue with that id, as `cues` lists it for its track,
and the id of that track, found as a cue edit finds it (upstream's
`Writer::cue_owner`: the live `djmdCue` row with the id, its `ContentID`).
For a head that takes a cue id and needs its track, without listing every
track's cues. `None` when no cue the reads list has the id: an id the
index cannot address (not a number from 1 below 2^32 in its own decimal
spelling, `0` included), no live row with it, or a cue of a track that is
not live; a cue edit refuses each (`not_found`). A read that fails is
`unreadable`. Reads only, on the private copy.

**The hot cue colours: `hot_cue_colors()`** (`Vec<HotCueColor>`,
`json-shape.md`, *Library*; needs no library): the sixteen colours of
upstream's app's hot cue picker, in its order, each a `color` (the
`ColorTableIndex` a hot cue's colour edit takes), its label `color_name`
(`Color 1` to `Color 16`) and its `color_rgb` as upstream paints it: what
`CueInfo` gives a hot cue of that colour. The values are a copy of `HOT`
in `src/views/player/CueColorMenu.tsx:10` at `v1.11.0` (decision 14),
re-read at each upstream bump; upstream's crate takes any
index up to 64. A memory cue takes `0` to `7`, named as above.

**The cue check: `LibraryCopy::check_cue_change(change)`**
(`Result<CueCheck, LibraryError>`): what a cue edit would do with a
`CueChange` on this copy, by the checks it makes before it writes, as a
read, the same code, so a dry run and the edit cannot disagree. A change is
`Add { track, pad, position_ms }`, `AddLoop { track, pad, in_ms, out_ms,
beats }`, `Pad { cue, pad }`, `Color { cue, color }`, `Comment { cue,
comment }`, `ActiveLoop { cue, on }` or `Delete { cue }`; `pad` is
`CuePad::Memory` or `CuePad::Hot(letter)`, `beats` a `BeatLoop {
numerator, denominator }`. There is no move of a cue's position: the app's
interface never sends upstream's `move_cue` (decision 13). The answer is
`WouldWrite` (the track, the cue for an edit by cue, the hot cues a pad
move shifts, the Active Loop a new one clears, and `written_again` for a
colour or comment the cue already stores as upstream writes it, which it
writes again; a colour of none is written as 255 on a memory cue and 0 on a
hot cue, so a NULL, -1 or out-of-range value with none asked is a change,
as is an empty comment on a NULL `Comment`, which upstream writes as `''`),
`Unchanged` (a pad move to the cue's own pad, which is not called; an
Active Loop set to the state it has, which upstream writes nothing for),
`Matches { cue }` (a memory add within 20 ms of an entry: that entry,
nothing written), or `WouldRefuse { reason, message }`. A refusal is never
an error; a read that fails is `unreadable`.
The cue edit (`edit_cue`, feature `write`; `library-edits.md`, *Cues*)
runs the same check, whole, in its writer's session on the writer's own
connection before it calls upstream, so what the check says of a copy is
what the edit does to it.

The rules are upstream's app's, which live in its command layer
(`src-tauri/src/cues.rs`) and interface (`src/views/player/`), not in
upstream's crates, so the SDK restates each with its source; upstream's
crate would write what each refuses. They run in this order: the arguments,
then what must exist, then the app's rules in the app's order (the pad,
then the 20 ms match, then the ten).

| Rule | Reason | Source |
|---|---|---|
| A track id not in its own decimal spelling; a cue id not in its own decimal spelling, 0, or 2^32 and above (an id the index cannot read) | `not_found` | `rbl_index::Cue::id`; `dto.rs:312` |
| A letter past `P` (any case is taken, upper-cased as `kind_of_letter` does) | `invalid_value` | `CueKind::number`, `cues.rs:44` |
| A loop that does not end after it starts | `invalid_value` | upstream's `add_beat_loop` |
| Beats other than `(n, 1)` (`n` from 1) or `(1, n)` (`n` from 2, and only where `1 / (1 / n)` in `f64` comes back whole, as the app computes it from the number its interface sends: every power of two, not 49, the first that does not) | `invalid_value` | `beat_fraction`, `cues.rs:384` |
| A colour in neither list (memory 0 to 7, hot the picker's sixteen), then against the cue's kind: a memory cue 0 to 7, a hot cue one of `49, 56, 60, 62, 1, 3, 9, 15, 18, 22, 26, 30, 32, 38, 41, 46` (0 included: none is `None`) | `invalid_value` | `CueColorMenu.tsx:10`, `:71`, `:85` (decision 14) |
| A comment with a line break (CR, LF), which the app's one-line `<input>` drops, or white space its JavaScript `trim` takes off at either end. A tab or another control character inside is taken, as the field keeps it; empty clears | `invalid_value` | `Player.tsx:850`, `:870` |
| No live track for an add, or one whose `UUID` is NULL or not text | `not_found` | upstream's `add_cue` (`no track`, `write.rs:3232-3241`) |
| No live cue | `not_found` | `owner_of`, `cues.rs:283` |
| A cue whose track is not live | `not_found` | the app's views show only a live track's cues (its index reads only those, `rbl-index/src/load.rs`, `read_cues`); `owner_of` itself does not look at the track |
| A position (a loop: its start) past the track's `Length` (whole seconds) and one second, for rounding; no bound when `Length` is 0. A loop's end has no bound: the app does not clamp it (`beatLoopRange`, `src/lib/player.ts:1089`) and sends such a loop from a pad or MEMORY (`useHotCues.ts:186`, `useMemoryCues.ts:98-107`) | `invalid_value` | the app's deck sends a playhead inside the track |
| A hot cue add on a pad that holds a live hot cue | `pad_taken` | `apply_recorded`, `cues.rs:241-258` |
| A memory add within 20 ms of a live memory entry (a point a point, a loop a loop at both ends; the nearest, a tie by id) | `Matches` | `memory_addition`, `cues.rs:197`, `:260-276` (decision 12) |
| A memory add with ten memory entries (`Kind` 0 and 4) | `memory_full` | the same |
| A pad move of a memory cue, the Active Loop, a `Kind` with no pad | `wrong_kind` | upstream's `move_hot_cue` |
| A pad move, a colour or an Active Loop of a cue whose `Kind` (an Active Loop: also `InMsec`, `OutMsec`) upstream reads as an integer and is not stored as one; a pad move on a track with such a hot cue | `invalid_value` | upstream's read would fail |
| A pad move, a colour or an Active Loop of a cue whose `Kind` is an integer outside 0 to 255 (256, -1): the index reads it as 0 and the reads list a memory cue, while upstream's call reads the integer (to `set_cue_colour`, a hot cue, whose colour goes to `ColorTableIndex`). Named in the message. A delete reads no kind and is taken. **For a colour, a marked departure from upstream's app** (decision 15), which would write it: the dry run and the write would otherwise disagree with what the reads show | `invalid_value` | the index's `read_cue` (`u8`) against upstream's `i64` reads; decision 15 |
| An Active Loop of a hot cue, or of a memory cue point (no end after its start) | `wrong_kind` | upstream's `set_active_loop` |
| A change upstream's call would write (`WouldWrite`) on a library whose update counter row is missing or doubled, or whose counter, or highest `rb_local_usn` of one of the tables upstream's update number counts (`USN_TABLES`), is not stored as an integer, or whose counter is at its highest. Named in the message | `invalid_value` | upstream's `next_usn` (`write.rs:7027`) and `set_counter`, which fail there before the call writes |
| A loop add whose first update number is the highest an `i64` holds: it takes two, and its second transaction (the end) would fail after the first wrote the start | `invalid_value` | upstream's `add_beat_loop` (`write.rs:3351`), which runs `next_usn` again for the end |

A pad move on a track where two live hot cues share a pad (a library the
app keeps as it is, `cue_hot_slots_tests.rs:283`) is taken, as the app's
HOT CUE drag sends it (`useHotCues.ts:211`): `shifted` names every cue
upstream's `move_hot_cue` shifts, both cues of a shared pad between the two.
Turning an Active Loop on names in `active_loop_cleared` the track's cue
whose `Kind` is stored as 4 (upstream clears with `Kind = 4`), the first by
id.

The rows are read as the app reads them: the SDK's own read of the track's
`djmdCue` rows, decoded as upstream's `CueRow::hot_kind` and
`CueRow::memory_entry` decode them (upstream gives those rows only inside
its writer, `Writer::cue_rows`; a unit test compares the two on rows stored
oddly). The cue's track is read as `Writer::cue_owner` reads it.
`tests/library_cues.rs` runs every rule on both sides of its limit, with
the app's own cases (`cues.rs:600`, `:633`, `cue_hot_slots_tests.rs`).

## Analysis state

`analysis.analyzed`, `locked` and `has_analysis_file` follow upstream's
reading of `djmdContent.Analysed` (`rbl_index::Library::unanalysed_rows`'s
comment): 0 is not analysed, bit `0x80` is the analysis lock, any non-zero
value (a locked track included) counts as analysed; `has_analysis_file` is a
non-empty `AnalysisDataPath`. Upstream's index keeps only "non-zero", so the
SDK reads the raw column itself, once, at open, to see the lock bit.

**A locked track that was never analysed shows as analysed.** Locking a
track whose `Analysed` is 0 makes it 128, the lock bit alone, which is not
0: `analyzed: true`, `locked: true`. That is upstream's rule, mirrored and
pinned against its source: its index's loader keeps `Analysed != 0`
(`crates/rbl-index/src/load.rs:321`), which is what its app's track list
marks as analysed, and `unanalysed_rows` asks for exactly 0 and says "a
track with the analysis lock has bit 0x80 set there, so it never counts as
unanalysed" (`crates/rbl-index/src/lib.rs:821-828`). The SDK does not mask
the lock bit, so that it shows what upstream shows. `has_analysis_file`
tells the two apart: such a track has no analysis file. Other
bits of the value are not interpreted (upstream's own notes say they are not
all understood). The edit field `analysis_lock` sets and clears the lock bit
through upstream's own call, keeping the others (`library-edits.md`,
*Editing a field*).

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
  stock one), as `colors()` names its id; `null` for none. `color_id` is
  that id, 1 to 8, from the same stored `ColorID` as upstream's index reads
  it (a real number as its whole part: `"3.7"` is 3): the entry of
  `colors()` with that id, and the value an edit of the field `color` takes
  (`library-edits.md`). It is 0 when the track shows no colour: NULL,
  `"0"`, empty or text that is not a number, and an id outside 1 to 8 (only
  a hand-edited library stores one; upstream's index clamps it to 0 to 255,
  and no colour names it). So in a fresh read `color_id` is 0 exactly when
  `color` is `null`. JSON written before `color_id` existed reads with it 0
  whatever its `color` (`"color": "Pink", "color_id": 0`), as
  `json-shape.md` says. Two colours can share a name, so a head picks a
  track's colour in a form by `color_id`, not by `color`. `file_type`: 1
  `mp3`, 4 and 6 `m4a`, 5 `flac`, 11 `wav`, 12 `aiff`; any other code is
  `null`.
- Empty text columns are `null`; so are a year, track number or disc number
  of 0.
- Cues: `hot_cues` counts hot cues (A to P), `memory_cues` counts memory
  cues without an end, `loops` counts every cue with an end (hot or memory),
  `active_loop` is true when a cue is the active memory loop (kind 4).
- `playlists` on a track lists the plain and smart playlists that hold it,
  in tree order.
- `my_tags` on a track lists its My Tags, in the catalog's order (*Lists
  for an edit form*). JSON written before the field existed reads with it
  empty.
- The playlist and history trees (with their member ids and counts) are built
  on first use (`playlists()`, `histories()`), which is when a smart playlist
  is evaluated for them; `info()` and `tracks()` evaluate none. They return
  copies, with `track_ids` only on request. A track's `playlists` come from
  the same tree without member lists, plus upstream's own membership test.
- `hot_cues` counts distinct hot-cue slots, as many as `hot_letters` has
  letters.
- `Analysed` is read as upstream's loader reads a numeric column (NULL is 0,
  text and real values are parsed). A track whose id is not a number is read
  by upstream as id 0; the copy counts them (`unaddressable_tracks`, *Library
  check*).
- `Debug` of a `LibraryCopy` shows the source, the track count and the temp
  folder, never the passphrase.
- `mapped` is absent unless a path map is set (*The mapped flag*).
- A sort or search id that names no list is `UnknownPlaylist` (`not_found`),
  as is a playlist id given as a history id, and the other way round. A
  history folder opens empty.
