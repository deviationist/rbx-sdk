# Library edits

The SDK's library edits, each on a library copy: **adding a track**
(`add_track`), with its analysis, **editing one field of a track**
(`edit_track`), **a track's My Tags** (`edit_my_tags`), **Reload Tag**
(`reload_tags`, a track's row read again from its own file), **removing
tracks from the collection** (`delete_tracks`), **editing the playlist
tree and a playlist's tracks** (`edit_playlist`) and **a track's cues**
(`edit_cue`), with the read-only read-back that checks them. The plans
are `docs/plans/add-track.md`, `docs/plans/edit-delete-tracks.md` and
`docs/plans/more-edits.md`; the JSON shape is `json-shape.md` (*Edits*).

Every edit is proved on test copies only; nothing here installs into a live
library. Whether rekordbox accepts a track added this way, on another
machine, at a mapped path, is for the operator's check on the rekordbox
machine to answer. An edit or a delete is not taken to rekordbox: it rests
on the write being upstream's own, on the write checks (*The target and
the write checks*), and on the copy reopening, passing `quick_check` and
reading back after every write (*Editing a field*, *Deleting tracks*,
*Playlists*, *Cues*).

## Access

`add_track`, `edit_track`, `edit_my_tags`, `reload_tags`, `delete_tracks`
and `edit_playlist` exist only with the cargo feature `write`, and their
options carry `access` (`AddTrackOptions.access`, `EditTrackOptions.access`
for both track edits and the reload, `DeleteTracksOptions.access`,
`EditPlaylistOptions.access`, default `ReadOnly`). Read-only is refused
first, before the target, the local path, the track, the ids or anything
else is looked at: `refused`, reason `read_only_mode`, the message of
`access.md`. The options, outcome and read-back types need `rekordbox`
only, as the tag write types do.

## The target and the write checks

`add_track(master_db, local_path, options)`,
`edit_track(master_db, id, edit, options)`,
`edit_my_tags(master_db, id, edit, options)`,
`reload_tags(master_db, id, options)`,
`delete_tracks(master_db, ids, options)` and
`edit_playlist(master_db, change, options)`. `master_db` is a **copy the
caller owns**, in a folder of its own. For an add, the library's share
folder is beside it: `<folder of master_db>/share`, which the caller makes.
The analysis and artwork files go there, at the share-relative paths the
library stores (`/PIONEER/USBANLZ/...`, `/PIONEER/Artwork/...`). An
artwork set (`edit_track` of `artwork` with an image, *Artwork*) files its
image there too, so it needs the share folder as an add does, and so does
a reload of a track with no artwork (upstream may file the file's picture,
*Reload Tag*). Any other edit, an artwork clear, a My Tag edit, a reload of
a track with artwork, a delete or a playlist edit writes no share folder
and needs none.

Refused before anything is written, by the guard the edits share
(`library/edit/target.rs`, which only lists, stats, compares paths and
reads the process list, and, when a tier finds something, looks for the
programs that have the file open), in this order, after read-only mode
(*Access*):

1. **Tier 1 of the write checks, the database's sidecar files**
   (`not_at_rest`). A listing of the folder, taken before any stat (a
   network file system can answer a stat from a stale cache), that holds
   the file name given plus `-wal`, `-shm` or `-journal`, of any size, the
   names compared in Unicode NFC and ignoring case. rekordbox's database is in WAL mode, and so
   is a copy of it, so while any connection has it open its `-wal` and
   `-shm` are beside it: rekordbox, rbxport, an SQL client, a script. A
   program that stopped without closing the file can leave them behind,
   orphaned: the same refusal, the same way past (the override).
   **Nothing else in the folder counts**: rekordbox's other library files
   (`masterPlaylists6.xml`, `automixPlaylist6.xml`, `networkAnalyze6.db`,
   `networkRecommend.db`, `master.backup*.db`) and another database's
   sidecar files refuse nothing. The listing is `library/in_use.rs`, built
   with `rekordbox`, the same code as the public reads `library_in_use` and
   `write_checks` (`library.md`, *Library check* and *Write checks*): an
   edit refuses exactly the folders those reads call in use, naming the
   same files in the same order.
2. **The target itself** (`target_unsafe`): `master_db` is not there, is a
   symlink, is not a regular file, has more than one hard link (a write
   would change the file under its other names), or is the installed
   library (by path, symlink or hard link, as the library reads refuse it).
3. **Tier 2 of the write checks, a program running** (`app_running`):
   rekordbox, its agent or rbxport running on this machine (`library.md`,
   *Write checks*). A running program does not say which library it has
   open, so while one runs every write is refused, whatever copy it is
   for. On a Mac with rekordbox installed its agent runs nearly all the
   time, so writes there need the override.

| Reason | When |
|---|---|
| `not_at_rest` | tier 1: the folder holds the database's own sidecar files. The message names them, and the programs that have the file open (*Holders in the messages*): "`<master_db>` looks in use: its folder holds master.db-shm, master.db-wal, the database's SQLite sidecar files, and it is open by sqlitebrowser (pid 4121): close the program that has it open, or override the write checks" |
| `target_unsafe` | the target is not a plain copy the caller owns (step 2) |
| `app_running` | tier 2: a program running. The message names each one found, and the programs that have the file open: "rekordbox is running on this machine and may have this library open, though no program of yours on this machine has it open now: quit it, or override the write checks" (`rekordbox's agent`, `rbxport` likewise; "rekordbox and rbxport are running ... quit them, ...") |

And for a write into the share folder (an add, an artwork set, a reload of
a track with no artwork), after the guard, **the share guard**: `share_check` (`library/share_check.rs`, built with
`rekordbox`, which only lists and stats), the same code as the public read
of that name (`library.md`, *Share check*), so a caller that checks first
and the write cannot disagree:

| Reason | When |
|---|---|
| `share_missing` | `<folder of master_db>/share` is not a folder (a symlink is not taken) |
| `target_unsafe` | `share/PIONEER`, `share/PIONEER/Artwork` or `share/PIONEER/USBANLZ` exists and is not a plain folder (a link, which the import's artwork would be written through, or a file). One that does not exist is made later, under the share |
| `target_unsafe` | an entry of `share/PIONEER/Artwork` or `share/PIONEER/USBANLZ` whose name is three hexadecimal characters, in any letter case (`3f2`, `ABC`), is not a plain folder (a link, to anything or to nothing, or a file); or such a folder cannot be listed. Upstream files an image (an add's embedded cover) in `PIONEER/Artwork/<b>/<uuid>/`, `<b>` the first three characters of a new UUID it picks inside its call, and makes the folders with a `create_dir_all` that follows a link: the SDK cannot know `<b>` first, so it checks every name upstream could pick. An add's analysis files go in `PIONEER/USBANLZ/<b>/<rest of the row's UUID>/`: the add makes those folders itself and never through a link, but would meet a link only after the import (`failed`, `library_changed: true`), so it is refused first. Any case, because on a case-insensitive file system `ABC` is the folder `abc`; a name is compared with the code points HFS+ ignores removed (as git does, CVE-2014-9390), then compatibility-normalised (NFKC) and lower-cased, so a name another file system may take for one of them is checked too. Other names (`misc`, `abcd`, an exported library's `P001`) are not looked at |

The last row is new in SDK `0.12.0`: an add refuses a copy it took
before when such an entry is a link or a file. The message names the first
in name order and how many more there are: "`<share>/PIONEER/Artwork/3f2`
is not a plain folder (a link or a file): upstream files artwork in a
folder of that name, and nothing is written through it" (for `USBANLZ`,
"analysis files").

**The add checks again** (steps 1 to 3 and the share guard, the same
rules) just before upstream's writer opens the copy (its step 7): its
analysis (step 6) can take seconds after the first check, and a program
can open the library or start, or a link appear in the share, in that time.
The add's read-back does not look where the import filed a cover, so the
second share guard is what keeps a link made during the analysis from
taking it. This follows upstream, which checks before every
transaction. An edit and a delete open the writer right after the guard
and check once; an artwork set runs the share guard again right before
upstream's call (*Artwork*), and so does a reload of a track with no
artwork, which runs it a first time through a private copy before
anything is opened for writing (*Reload Tag*).

Upstream's `Writer` is opened on the copy with automatic backups off (the
copy is the backup) and `is_real_install: false`; nothing renames over a
`master.db`. Upstream's location takes `<folder of master_db>/share` as
its share root for an edit or a delete too, which neither writes. When the
writer is dropped, no sidecar file of the database may remain, unless the
caller overrode the write checks (*Read-back*).

Besides the target and its share folder, an add writes only **private
temporary copies** of the library: the library reads open a copy of
`master.db` (with any companions) in a mode-0700 folder under the system's
temp directory, at step 5 and again for the read-back at step 11, and
remove it when they are done (`library.md`, *The copy rule*). Nothing else
is written; the local audio file is only read.

### Holders in the messages

When a tier finds something, the guard looks for the programs of this user
on this machine that have the database or one of its sidecar files open
(`library.md`, *Holders*), and both refusals say what it found. Each holder
is named with its pid; a holder refuses nothing by itself (the sidecar
files and the programs running are the checks), and a look that fails
neither refuses nor allows anything.

| Holders | `not_at_rest` says, after the sidecar files | `app_running` says, after "may have this library open" |
|---|---|---|
| found | ", and it is open by sqlite3 (pid 4121) and python3 (pid 77)", then "close the programs that have it open" when more than one is named | "; it is open by rbxport (pid 812)" |
| none found | ", and no program of yours on this machine has it open (the sidecar files may be orphaned, left by a program that stopped, or belong to a program on another machine)" | ", though no program of yours on this machine has it open now" |
| the look failed | " (something has it open, or stopped without closing it)" | nothing more |

No message says that nothing has the file open: only that no program of
this user on this machine does. With the override the same holders are in
the outcome's `overridden_checks.holders`.

### The override: `override_write_checks`

`AddTrackOptions`, `EditTrackOptions` and `DeleteTracksOptions` carry
`override_write_checks`, `false` by default and shown by their `Debug`.
With it, what the two tiers find does not refuse: the write goes on, and
the outcome's `overridden_checks` (`added`, `edited`, `deleted`) records
what was found, `{ sidecars, apps_running, holders, holders_error }`, the
findings of the first check, the add's second and the read-back's listing
merged, sorted, each once (each holder by its pid). The holders are those
the checks found; the read-back lists the folder but does not look for
them, so sidecar files that only the read-back found leave `holders` as
the checks left it (`null` when they found nothing). It is `null` without
the override, and when nothing was found. A refusal carries no such field:
the reason and the message say what refused it, and a caller that wants
the lists calls `write_checks` (`library.md`, *Write checks*).

**It lifts the two write checks and nothing else.** Read-only mode
refuses first, before the option is read (the option is not access:
`access.md`); `target_unsafe`, `share_missing` and every other refusal
stay as they are, and so does a failure. There is no standing override:
no environment variable or setting turns it on, so each call decides.
**The SDK never prompts or prints**: the caller decides, or asks its user
first (`write_checks` gives what to show).

### What a write with the override risks

- A program that has the library open may hold its own state and write
  over the change later, or fail on it.
- SQLite's locks still hold. A program in the middle of a write makes
  upstream's write fail with SQLite's "database is locked" (upstream sets
  no busy timeout). The outcome is `failed`; the SDK cannot tell whether
  upstream's transaction began, so it says `library_changed: true`, as it
  does for any unexpected error from upstream's call.
- Orphaned sidecar files are SQLite's own state, and the write opens the
  file as any program would: SQLite applies the changes a `-wal` holds and
  rolls back the transaction a hot `-journal` holds, then the write goes
  on. A program that closes the file last removes the `-wal` and `-shm`.
- **That happens when the writer opens, before the call's own later
  refusals.** With the override, opening upstream's writer can fold an
  orphaned `-wal` into `master.db` (when it closes as the last connection)
  or roll back a hot `-journal`, and the call may then still refuse
  (`already_in_library` at an add's step 7, `not_found` at an edit's step
  4). So "every refusal is made before anything is written" holds for the
  database's content, as SQLite reads it, not for the bytes of
  `master.db`. Without the override the sidecar files refuse the call
  before the writer opens, and nothing is opened for writing.
- The read-back's private copy includes the `-wal` (`library.md`, *The
  copy rule*), so it sees the committed change. A copy taken while the
  other program writes may be torn, which fails the read-back (`failed`,
  `library_changed: true`): discard the copy.

### What the checks cannot see

- An open on another machine, unless its sidecar files show here.
- An idle connection to a database in a rollback-journal mode: it leaves
  no sidecar file, so no refusal. (A copy of rekordbox's database is in WAL
  mode.)
- A program of another user, one the OS hides (on Linux, `/proc` mounted
  with `hidepid`), or one renamed.
- A program that starts after the last check: the SDK checks before it
  writes, and lists the folder again after.
- A holder the look cannot see (`library.md`, *Holders*): another user's
  program (unless the SDK runs as root, on Linux), one the OS hides, one
  outside the SDK's sandbox or container, a program on another machine
  (over a network share or through a sync), or every holder when the look
  fails (`holders: null`, `holders_error`) or macOS has no `lsof`. The holders only name; the sidecar files and the
  programs running refuse.
- A database renamed while another program has it open: that program's
  sidecar files keep the old name, and the checks count only the sidecar
  files of the name given. Do not rename a library file while it is open.
- A thread counts as a program: on Linux the process list also has each
  thread under its own name, so a thread named `rbxport` or `rekordbox`
  refuses a write (the safe direction).
- A link made in the share after the share guard's last listing and
  before upstream's call (for an add, after step 7's), and a mount point
  under the share: the guard is a listing of what the share holds when it
  runs, and does not look for mount points. Nothing else looks for such a
  link: the write checks look for the database's sidecar files and for
  rekordbox, its agent and rbxport running, not for what changes the share.

### A library synced from the machine rekordbox runs on

When rekordbox runs on another machine and the library reaches this one
through a sync:

- Tier 2 finds nothing here: it sees this machine's processes only.
- Tier 1 sees the other machine's sidecar files only if the sync carries
  them, and only as of the last sync. A sync that leaves them out, or a
  moment when rekordbox is closed there, shows the library at rest.
- **A synced library folder holding no sidecar file is not refused by
  these checks**: a write goes into it, and the sync carries the change to
  the machine where rekordbox may open it. rekordbox's library files
  beside it used to refuse that; they no longer do.
- What protects such a library is read-only mode (`access.md`, on the
  machine that should only read) and **writing only to copies**: copy
  `master.db` into a folder of its own, edit the copy, and install it by
  hand on the machine rekordbox runs on, with rekordbox closed. The SDK
  refuses the installed library of the machine that writes, which is not
  that one.
- The checks are a net for programs on the machine that writes. They do
  not replace the copy rule: pass a copy, never a live library folder.

### Which parts are upstream's

The write checks are SDK safety policy, not a mirrored feature
(`plans/write-checks.md`). Where upstream has the check, the SDK calls it:
rekordbox and its agent are `rbl_db::is_rekordbox_running` (the rule
upstream applies before it writes the installed library) and
`rbl_db::is_rekordbox_app_running` (the app alone, which tells the two
apart), through upstream's own `sysinfo`. The SDK's own, because upstream
has none: the sidecar-file listing, the rbxport check (the same `sysinfo`
call, the names `rbxport` and `rbxport.exe` exactly, compared lowercased),
the holders (`/proc` on Linux, `lsof` on macOS), the option and the outcome
field. Upstream's own override
(`RBX_DISABLE_READ_ONLY` with `enable_unsafe_writes`) is process-wide and
lifts nothing for a copy: the SDK neither reads nor sets it.

## The stored path

The path stored in `FolderPath` comes from the caller's optional map
(`AddTrackOptions.path_map`), through `PathMap::library_path_for`:

- the local path is taken in normal form (`library.md`, *The normal form*);
- **no map**, or an empty one: the local path itself (the same-machine
  case);
- with a map, the lookup rule backwards: of the pairs whose `to` covers the
  local path on a folder boundary, each gives a candidate (its `from` plus
  the rest), kept when the map sends it back to the local path through that
  same pair; the pair with the **longest `to` wins**, the later of equals;
- a path no pair covers is stored as it is.

Mapping correctly is the caller's job: the SDK assumes the file exists at
the stored path and checks nothing there. A pair maps folders, so the file
name never changes; a map that would rename the file (a pair whose `to` is
the file itself) fails before anything is written (`invalid_options`).

The row goes in through upstream's own import, which reads the file at the
local path and stores that path. Right after it, the imported `FolderPath`
is **read back by id** (`Library::stored_path`), never recomputed, and when
the stored path differs from it, one statement runs:

```sql
UPDATE djmdContent SET FolderPath = ?stored_path
 WHERE ID = ?id AND FolderPath = ?read_back AND rb_local_deleted = 0
```

It must change exactly one row. With no map, or when the map leaves the path
as it is, nothing runs (`path_rewritten: false`). `rb_file_id` stays as the
import computed it from the file it read; `FileNameL` is the same name;
`rb_local_usn` and `updated_at` stay as the import set them.

## Adding a track

The steps, in order. The library does not change before step 8; every
refusal is made before it. From step 8 on, a failure is `failed` with
`library_changed: true`: discard the copy.

1. `access` is read-only: refused (`read_only_mode`). Nothing is looked at.
2. The target and the write checks (*The target and the write checks*):
   `not_at_rest`, `target_unsafe`, `app_running`, then the share folder.
3. The stored path. The local path must be absolute (`not_absolute`; a head
   joins its working directory first), UTF-8, and, off Windows, free of `\`
   (the library and the path map read it as a folder separator, so the
   path would be stored as another than the file's): both `unreadable`.
4. The local file: a regular file of a format upstream imports
   (`unsupported_format`; the format is `is_importable`, upstream's rule by
   extension, the one function a file picker asks: `library.md`, *Lists for
   an edit form*), its tags readable (`unreadable`), and its key tag, if
   any, a key (`unreadable_tag_key`; *Keys*).
5. The library, through a private copy (`LibraryCopy`): drive substitution
   as stored (`BaseDBDrive` and `CurrentDBDrive` both set and different) is
   refused (`drive_substitution`); a live row at the stored path
   (*Duplicates and spelling*) is refused (`already_in_library`, with its
   ids); folders spelled another way are noted; the key rows are read.
6. Unless the row goes in alone (`analysis_files: false`, the control
   track): the analysis, from one decode of the whole file. The beat grid
   with every beat (carried to the file's end), the key, every waveform
   payload, with every step and `include_beats` forced on; the preset and
   tempo range are the caller's (`AddTrackOptions.analyze`). No grid, a
   failed step, or a decode failure is `failed` with nothing written.
7. The write checks again, by the same rules (`not_at_rest`,
   `target_unsafe`, `app_running`), then the share guard again
   (`share_missing`, `target_unsafe`): the analysis since step 2 can take
   seconds. Then upstream's `Writer` on the copy. Upstream's drive
   substitution, as it computes it from where the copy sits on this
   machine, must be none (`drive_substitution`); the stored path and the
   local path must not be in the library by upstream's own lookup
   (`already_in_library`). The
   `djmdKey` ids are noted.
8. The import (`Writer::import_file` of the local path): the row, its
   artist, album, genre, label and key rows, the embedded artwork into the
   share folder.
9. In one transaction: the stored path (*The stored path*) and the tag key's
   row (*Keys*).
10. With analysis: the analysis path (`analysis_data_path_for`: from the
    row's UUID), whose folder must not exist; the three files authored by
    upstream (`author_with_rekordbox_waves`, `PPTH` from
    `share_tree_ppth(stored path)`) and parsed back; the folders made (mode
    0700, never through a link) and the files written `.DAT`, `.EXT`,
    `.2EX`, each created new (never over a file), mode 0600, synced; the
    analysed key's row when the table was empty (`ensure_detected_key`);
    then `set_analysis` (BPM, key, analysis path, length, `Analysed` 105,
    `ContentLink`, `AnalysisUpdated`). The files come before the columns, as
    upstream's own app saves an analysis: a row never names files that are
    not there.
11. The writer is dropped. No sidecar file of the database (`-wal`,
    `-shm`, `-journal`) may remain; with the override, those left are
    recorded in `overridden_checks` instead (*Read-back*). The read-back,
    through a fresh private copy: `quick_check`, the track's details, its
    row (`row_snapshot`: stored path, file name, `Analysed`,
    analysis path, key) and the files (`summarize_analysis`: sections as
    authored, `PPTH`, beat count, each file's bytes as written).
12. `added`, with what was read back.

Every upstream call is guarded: a panic in one is `failed` (`internal`),
with `library_changed` as that step knows it. A panic anywhere else is
caught too, as `failed` with `library_changed: true`. Nothing unwinds out of
`add_track`.

## Keys

**The library's notation** is classic (`Am`, `F#`) or Camelot (`8A`): the one
whose `djmdKey` names more live tracks use (the rows count when no track
uses either), classic on a tie and for an empty table. In classic, the
library's own spelling of a pitch (`A#` or `Bb`, from its names in either
mode) is kept where it has one; otherwise rekordbox's (flats, except `F#`).
Key names are parsed in classic (sharps or flats), Camelot and Open Key
(`1m`, `1d`); Open Key is read, never written.

**The analysed key** goes to the row with the same tonic and mode, whatever
notation its name uses (the one most tracks use when there are several,
then the library's notation). The library has no such row: the analysed key
is not written, and `key_note` says so (`no_matching_row`; `not_detected`
when the analysis found no key). The note is worded against the key the
track ends on: "no key is written", or, when the tag gave the track a key,
that the track keeps it. No `djmdKey` row is made for an analysed key,
except in a library whose table is empty, which gets the analysis's own
name.

**The analysed key's own names** are in `analysed_key`: `{ classic, camelot }`,
the key the analysis found as upstream's analysis crate names it
(`rbl_analysis::key::MusicalKey`: its `name`, classic with flats except
`F#`, such as `Dbm`; its `camelot()`, such as `12A`). They are upstream's own
names, passed through, not the SDK's: the pair upstream's app names a found
key by, and writes into the file's key tag after an analysis (with
"Write the value to the ID3 tag" on), one or the other by the key display
format: the classic name under Classic, the default, and the Camelot code
under Alphanumeric. A consumer that writes the key tag after an add
(`write_key`, `tags.md`) takes the one its display format names, and so
writes what upstream writes. `analysed_key` is there whenever the analysis
found a key, whether a row took it or not (`no_matching_row` included), and
`null` when it found none (`not_detected`) and for the row alone.

`key` is another thing: the name of the track's row as read back, in
whatever notation the library names it, so not necessarily what upstream
writes under either display format. For an A minor track `analysed_key` is
`{ classic: "Am", camelot: "8A" }` in every library, while `key` is `Am`,
`8A`, `1m` (Open Key) or whatever the row is called; for B flat minor a
library's `A#m` row gives `key` `A#m` where upstream's classic name is
`Bbm`. When the tag's key stays on the track (*A key tag* below), `key` is
the tag's and `analysed_key` still the analysis's.

**A key tag** whose key the library has in no notation gets one row, as
rekordbox's own import does, named in the library's notation (`N`). A key
the library has, in any notation, gets no new row. Upstream's import uses
the row named exactly as the tag writes it, or makes one. After it, with
`K` the track's `KeyID` read back by id and `R` the live row that held the
tag's key before the import, in any notation (the one named in the
library's notation first, then the one most tracks use):

- `R` is `K`: nothing to do;
- `R` is another row: the track is pointed at it
  (`UPDATE djmdContent SET KeyID ... WHERE ID = ?id AND KeyID = ?K`), and
  `K`, if the import made it, is deleted (`DELETE FROM djmdKey WHERE ID = ?K`,
  only when no row refers to it);
- there is no `R`: `K`, made by the import, is the new row, renamed when its
  name is not `N` (`UPDATE djmdKey SET ScaleName = ?N WHERE ID = ?K`). This
  is the only case in which a row is made.

So a tag `Am` in a library whose `8A` most tracks use, beside an `Am` on
one track, ends on `8A` (Camelot being the library's notation), and both
rows stay.

Each statement names its rows by id and must change exactly one row; no
other `djmdKey` row is touched. A tag that does not parse is refused before
anything is written. With analysis, `set_analysis` then points the track at
the analysed key's row when there is one.

## Duplicates and spelling

Paths are compared the way macOS and Windows file systems usually compare
names: in normal form, then **NFC, then each character's lowercase mapping**
(`char::to_lowercase`). Characters whose full case folding differs (`ß` and
`ss`) are not equated.

- **Duplicates**: a live row whose `FolderPath` compares equal to the stored
  path is refused (`already_in_library`, with the ids).
- **Spelling**: a folder of the stored path that the library knows only by
  another spelling (letter case, Unicode form) is reported in
  `spelling_note`, the shallowest differing folder of each branch, with the
  library's spellings. The path is stored as the map gives it, never
  respelled: the file is assumed to be at the stored path as spelled.

## Editing a field

`edit_track(master_db, id, edit, options)`: **one field of one track** per
call, the unit upstream writes, through the call upstream's app makes for
that field, read back. `edit` is a `FieldEdit { field, value }`; the value
is text, as upstream's information panel hands it over, and its rules are
upstream's:

| `field` | Upstream call | Column | Value |
|---|---|---|---|
| `title`, `lyricist` | `set_field_with_undo` | `Title`, `Lyricist` | stored as given |
| `artist`, `original_artist`, `composer`, `remixer` | `set_field_with_undo` | `ArtistID`, `OrgArtistID`, `ComposerID`, `RemixerID` | a name, trimmed: the `djmdArtist` row of that name, made when there is none; empty points the track at `""` |
| `album`, `genre`, `label` | `set_field_with_undo` | `AlbumID`, `GenreID`, `LabelID` | the same, in `djmdAlbum`, `djmdGenre`, `djmdLabel` |
| `year`, `track_number` | `set_field_with_undo` | `ReleaseYear`, `TrackNo` | a whole number 0 to 9999; empty is 0 |
| `disc_number` | `set_field_with_undo` | `DiscNo` | 0 to 999; empty is 0 |
| `play_count` | `set_field_with_undo` | `DJPlayCount` | 0 to 999,999; empty is 0 (rekordbox's Reset DJ Play Count is `0`) |
| `key` | `set_field_with_undo` | `KeyID` | the exact name of a `djmdKey` row the library has, trimmed; empty clears to NULL. No row is made. `LibraryCopy::key_names` lists the names it accepts |
| `rating` | `set_rating_with_undo` | `Rating` | 0 to 5 stars |
| `color` | `set_color_with_undo` | `ColorID` | `1` to `8`, the ids upstream's app offers (named in the library's `djmdColor`); `0` or empty is No Color, sent as `"0"`, as upstream's app sends it (never NULL). A track whose colour is NULL already shows none, so it is not written. `LibraryCopy::colors` lists the ids, 0 first, with their names. A track's `color_id` in the reads is its id here: `--set color=<color_id>` (its decimal text) leaves the track as it is (`changed: false`). Two stored values are not that decimal text. An id outside 0 to 8 (only a hand-edited library stores one) reads as 0, so it is then written as `"0"` (`changed: true`; the track shows no colour before and after). A real number reads as its whole part, as upstream's index reads it (`"3.7"` is 3), in the reads and in the edit alike, so an edit to that id leaves it as stored (`changed: false`, `"3.7"` kept); a whole part outside 0 to 8 (`"9.5"`, `"-1.5"`) is the case before |
| `comment` | `set_comment_with_undo` | `Commnt` | stored as given |
| `artwork` | `set_artwork_with_undo` | `ImagePath` | an image's absolute path (a JPEG or PNG the image check takes, *Artwork*): a copy of it filed in the share, `ImagePath` upstream's path to it; empty clears to `""` (the files stay). Never mapped: the image is a file on this machine |
| `analysis_lock` | `set_analysis_lock` | `Analysed`, bit 7 | `1` locks, `0` or empty unlocks (trimmed); every other bit is kept. `Analysed` as stored must be NULL (read as 0) or a whole number 0 to 255: upstream's call keeps only bits 0 to 6 of the stored value (`& 127`) and sets or clears bit 7, so any other value (above 255, negative, a real, text, a blob) would lose bits, a fraction or its type, and is refused `invalid_value`, naming the stored value, before the call. The reads show the lock as `analysis.locked` (`library.md`, *Analysis state*), and `before` and `after` are that, as `1` or `0`. Upstream writes the row whether or not the lock changes (below) |

`EditField::column` names the column, `EditField::parse` and `as_str` the
`snake_case` names, `EditField::ALL` lists them.

The SDK checks only what it needs to pick the call: `rating` must be a whole
number that fits upstream's argument (spaces around it are trimmed),
`color` must be empty, `0` or `1` to `8` (trimmed), which upstream's crate
does not check (it stores any text) but its app never sends otherwise (its
colour picker offers `"0"` and `1` to `8`), and `analysis_lock` must be
`1`, `0` or empty (trimmed), since upstream's call takes a flag. The lock's
value needs no library, so it is checked with the id, before upstream's
writer opens the copy. Every other rule is upstream's,
and its refusal of a value is passed through with its message
(`"abc" is not a whole number`, `10000 is outside 0 to 9999`,
`6 is not a rating between 0 and 5`). A key name the library does not have,
in any spelling (`gm` for `Gm`, `9A`, `A minor`), is refused as upstream
refuses it, and the message lists the library's key names: those
`LibraryCopy::key_names` gives, in its order (`library.md`, *Lists for an
edit form*), or says the library has no key name an edit can use.

Upstream gives one error for every refusal (`WriteRefused`), so the SDK
tells a refusal of the value from any other by its message: only these, and
only from the fields whose call gives them, are `invalid_value`. Each is
pinned against upstream's source, so an upstream that rewords one fails the
SDK's tests instead of passing it on as another refusal:

| Fields | Upstream's message (`crates/rbl-db/src/write.rs`) |
|---|---|
| `year`, `track_number`, `disc_number`, `play_count` | `<value> is not a whole number`, `<n> is outside 0 to <max>` (`parse_number`) |
| `rating` | `<stars> is not a rating between 0 and 5` (`set_rating`) |
| `key` | `<name> is not a key the library knows; ...` (`touch_key`) |

Any other refusal, on any field (the title, lyricist, reference, colour,
comment and analysis lock calls refuse no value), is `failed`, `internal`,
with upstream's message and `library_changed: true`: it may come from inside
upstream's transaction (its update counter's check is one), so the SDK does
not take it for a refusal before any write. The analysis lock's own refusal,
`Track no longer exists`, is one of them: upstream makes it inside its
transaction, and after step 4's lookup only another writer could cause it.

The `*_with_undo` calls are used because they are what upstream's app calls,
and they carry rekordbox's rule that **a track already showing the value is
not written**: its row, `rb_local_usn` and `updated_at` stay as they were,
and the edit comes back with `changed: false`. "Showing" is upstream's
comparison: a reference by its name, trimmed; a number as parsed; NULL as
empty or zero. The edit each returns is read for whether it is empty, then
dropped: no Undo is kept (rekordbox has no library Undo, and upstream's is
its app's session history).

**The analysis lock is written every time.** Upstream's `set_analysis_lock`
has no `*_with_undo` form (its app records no Undo for the lock) and writes
the row whether or not bit 7 already holds the value: a new `rb_local_usn`
and `updated_at` on the track's row, and the update counter moved. The SDK
calls it as upstream's app does, every time: skipping the call when the
track already shows the lock would be a rule upstream does not have. So for
`analysis_lock`, `changed` says whether the lock changed (bit 7 before and
after), and the read-back expects the row written also when `changed` is
false; the rule above (unchanged means not written) does not apply to it. A
caller that wants nothing written for a lock the track already has compares
with `analysis.locked` first. Upstream's app also clears its own legacy
lock list when its GRID panel locks a track; that list is the app's, not
the library's, so it is not here.

Not editable upstream, so not here: the album artist (it lives on the
shared album row), the mix name, the "Message" and "Publish track
information" fields. A typed BPM is upstream's app's alone (its grid editor
retimes the grid), so not here either. A track's My Tags are a set, not a
value: they have their own call (*My Tags*). The artwork is a field, the
one whose call writes files (*Artwork*); Reload Tag is an action with no
value, an upstream crate call of its own: `reload_tags` (*Reload Tag*).

Refused before anything is written:

| Reason | When |
|---|---|
| `read_only_mode` | `access` is `ReadOnly`; checked first, nothing is looked at |
| `not_at_rest` | tier 1 of the write checks: the database's own sidecar files beside it (*The target and the write checks*); not with the override |
| `target_unsafe` | *The target and the write checks*; for an artwork set also the share guard's (*Artwork*) |
| `app_running` | tier 2 of the write checks: rekordbox, its agent or rbxport running on this machine; not with the override |
| `share_missing` | an artwork set: `<folder of master_db>/share` is not a folder (the share guard, *Artwork*). New in `0.12.0` |
| `not_found` | the id is not a number in its own decimal spelling (checked with the target, before upstream's writer opens the copy: the library reads address a track by its id as a number, so such an edit could not be read back); or no live track has the id (looked up as given, after the writer opens the copy and before any write) |
| `file_unreachable`, `unsupported_format`, `unreadable` | `reload_tags` only (*Reload Tag*). New in `0.12.0` |
| `invalid_value` | upstream refuses the value (its pinned messages, above), or `rating` is not a number, or `color` is not empty, `0` or `1` to `8`, or `analysis_lock` is not `1`, `0` or empty (all three checked with the id, before the writer opens the copy, so before the track is looked up), or the track's `Analysed` is not NULL or a whole number 0 to 255 for an `analysis_lock` edit (read in the writer's session, step 5), or the image check refuses an artwork set's image (its reason's message, with the id, before the writer opens the copy, *Artwork*) |

The steps, in order. The library does not change before step 6; every
refusal comes before it. From step 6 on, a failure is `failed` with
`library_changed: true`: discard the copy.

1. `access` is read-only: `refused`, `read_only_mode`. Nothing is looked at.
2. The target and the write checks (*The target and the write checks*).
   Then the id: one that is not a number in its own decimal spelling
   (`10001`, not `010001`, ` 10001` or `x-1`) is `refused`, `not_found`,
   before anything is opened for writing. Then a value the SDK parses for
   its call, which needs no library: a `rating` that is not a whole number
   of stars, a `color` that is not empty, `0` or `1` to `8`, an
   `analysis_lock` that is not `1`, `0` or empty. Each is `refused`,
   `invalid_value`, also before anything is opened, so before the track
   is looked up. What was parsed is given on to the call. For an artwork
   set the share guard runs after the target's (`share_missing`,
   `target_unsafe`), and the image check after the id (*Artwork*).
3. Upstream's `Writer` on the copy, automatic backups off.
4. The id is not a live track (`Writer::has_track`, the id as given):
   `refused`, `not_found`. This is after the writer opens the copy and
   before any write. Upstream's app passes such an id over; the SDK says so.
5. Before, in the writer's own session: the track's title and stored path,
   the field as the track details show it (from upstream's details, the
   colour's stored id read and named as upstream's index reads and names
   it: `"3.7"` is 3, `rbl_index::Library::color_name`; the analysis lock
   from `Analysed` as the library reads read it), and the column as stored
   with the row's `rb_local_usn` and `updated_at`. For the analysis lock,
   `Analysed` as stored that is not NULL or a whole number 0 to 255 is
   `refused`, `invalid_value` here, before any write. And a mark of every
   table the field's call does not write (*Read-back*, *Other tables*).
   For the artwork, its own reads before the call, the clear that is not
   called, and for a set the share guard again, the listing of the share
   and the private copy of the image (*Artwork*).
6. The upstream call (the table above). Its refusal of the value (the pinned
   messages, above) is `refused`, `invalid_value`, with upstream's message;
   upstream makes those before it writes anything. Any other refusal is
   `failed`, `internal`, with upstream's message, and any other error is
   `failed`; both with `library_changed: true`.
7. After, in the same session: `changed` (the edit upstream returned is not
   empty; for the analysis lock, bit 7 before and after), the field as
   shown, the column as stored.
8. The writer is dropped. No sidecar file of the database may remain; with
   the override, those left are recorded in `overridden_checks` instead
   (*Read-back*).
9. **The library still opens**: the copy is reopened and decrypted through a
   fresh private copy (`library.md`, *The copy rule*), and `quick_check`
   passes. Then the read-back: the track's details (`LibraryCopy::track`)
   show `after`; the column holds `stored_after`; when `changed` is false,
   the row's `rb_local_usn` and `updated_at` are what they were. For the
   analysis lock instead: bit 7 of `Analysed` as asked, every other bit as
   it was, and the row written (its `rb_local_usn` above the one before), also
   when `changed` is false. Then no table but the ones the field's call
   writes moved: `djmdContent`, the update counter's `agentRegistry`, and
   for a name field its lookup table (`djmdArtist` for `artist`,
   `original_artist`, `composer` and `remixer`; `djmdAlbum`, `djmdGenre`,
   `djmdLabel`). For the artwork, its own read-back of the row and the
   files (*Artwork*). A mismatch is `failed`, `internal`,
   `library_changed: true`.
10. `edited`.

Every upstream call is guarded: a panic in one is `failed` (`internal`),
with `library_changed` as that step knows it. A panic anywhere else is
caught too, as `failed` with `library_changed: true`. Nothing unwinds out of
`edit_track`.

### Several edits on one copy

Each call opens, writes and reads back the copy on its own, so a caller
applies several edits as several calls, in order (rb applies a selection
field by field and track by track). Between them:

- a `refused` outcome left the copy as it was. One about a track or a value
  (`not_found`, `invalid_value`, and a reload's `file_unreachable`,
  `unsupported_format` and `unreadable`) lets the next edit be tried; one
  about the copy (`not_at_rest`, `target_unsafe`, `app_running`,
  `share_missing`, or a reason added later) stops the run;
- **any `failed` outcome stops the run**: what failed is not known to be a
  track's or a value's alone. With `library_changed: true` the copy may hold
  a partial edit and is to be discarded too; with `false` it is as it was.

The outcome (`json-shape.md`, *Edit outcome*) gives the field before and
after as the track details show it (a name, a number, the colour's name in
this library, text, or `null`), the column as stored before and after
(text, an integer, or `null`), the stored path, and the local path through
`EditTrackOptions.path_map` (the map is only for that: an edit opens no
audio file). `title` is the track's title before the edit.

### What an edit may change

| May change | Must not change |
|---|---|
| the track's `djmdContent` row: the field's column (for `analysis_lock`, bit 7 of `Analysed` only), `rb_local_usn`, `updated_at`; a new `djmdArtist`, `djmdAlbum`, `djmdGenre` or `djmdLabel` row for a new name (it stays, as upstream leaves it, if the track is edited again); `agentRegistry.localUpdateCount`; for an artwork set, one new folder `share/PIONEER/Artwork/<b>/<uuid>/` (and `<b>` when new) with its three files | every other row and table; the share folder (but an artwork set's new folder), the old artwork's files included; the image given; every audio file |

Besides the target, an edit writes only the library reads' private
temporary copies (the read-back's), under the system's temp directory, and
removes them when it is done; an artwork set also writes the private copy
of its image there (*Artwork*), removed when upstream's call returns.

### Artwork

`artwork` sets a track's artwork from an image file, as upstream's app's
Add Artwork does, or clears it, as its Delete Artwork does
(`src-tauri/src/details.rs:542`, `:573`), through the call they make:
`Writer::set_artwork_with_undo` (`crates/rbl-db/src/write.rs:5032`). It
reads the row's `ImagePath` (a track that is not live fails there, before
any file), then `set_artwork` (`:5013`): for an image, the extension
(`jpg`, `jpeg` or `png` in any case, else `<path> is not a JPEG or PNG`),
the whole file read, a new UUID, and `write_artwork_sizes` (`:6903`):
`artwork.<ext>` (the extension in lower case) with the bytes as given and,
when they decode, `artwork_m.jpg` (240×240) and `artwork_s.jpg` (80×80)
cut to the middle square, each written through `rbl_core::durable::write`
into `share/PIONEER/Artwork/<b>/<uuid>/`, `<b>` the UUID's first three
characters; **then** the row: `ImagePath` `/PIONEER/Artwork/<b>/<uuid>/artwork.<ext>`,
a new `rb_local_usn`, `updated_at`, the counter, in one transaction. A
clear writes `ImagePath` `""` and no file.

**The value** is an image's absolute path (a set) or empty (a clear). It
is never mapped: the image is a file on this machine, not a library path.
A relative path is refused (`invalid_value`, `not_absolute`); rb joins it
to its working directory first.

**A set, before anything is written** (each `refused`, nothing written,
in the database or the share):

1. Read-only mode, the target and the write checks, as for every field.
2. **The share guard** (`share_check`, *The target and the write checks*):
   `share_missing`, `target_unsafe`. Upstream picks `<b>` inside its call
   and makes the folders with a `create_dir_all` that follows a link, so
   every three-character entry of `share/PIONEER/Artwork` must be a plain
   folder.
3. The id, then **the image check** (`check_artwork_image`, `library.md`,
   *Artwork*): not absolute, not `jpg`, `jpeg` or `png`, not a regular file
   (a FIFO is never opened), over 32 MiB, bytes that are not the
   extension's format, or an image upstream's `image` crate does not
   decode. Any refusal is `invalid_value` with the check's message.
   **Knowingly stricter than rbxport, by the operator's choice**
   (`plans/more-edits.md`, decision 7): the app passes the chosen file
   straight to the call, which checks only the extension and files bytes
   that do not decode as given, without the small sizes.
4. In the writer's session: the track is live (`not_found`); its row,
   every column, and `djmdContent`'s highest `rb_local_usn`; for a track
   with artwork, the old artwork's files (below).
5. The private copy of the image (below); then a listing of
   `share/PIONEER/Artwork`: every entry, and every entry of each plain
   three-character folder, with its type (never followed), and the
   folder's own identity (device and inode). A folder that cannot be
   listed is `target_unsafe`. Then, last, right before the call, **the
   share guard again**, so the window between the guard and upstream's
   call is as short as it can be.

**The private copy (decision 10).** The image check keeps the exact bytes
it read; the SDK writes them to a new file, `image.<ext>` (the image's
extension in lower case, as upstream lowers it: `UPPER.JPEG` is filed as
`artwork.jpeg`), in a mode-0700 folder of its own under the system's temp
directory, and gives that file to `set_artwork_with_undo`. So upstream
files exactly the bytes that were checked: a file changed or replaced
after the check (other bytes, a FIFO, a device) is never read by
upstream, and cannot hang its `std::fs::read`. The copy and its folder are
removed when the call returns, in every outcome the process lives through
(an error, a refusal after the copy is made, a panic). A process killed
outright (`SIGKILL`, an abort) leaves them in the temp directory, for the
system's temp cleaning; a removal that fails is not reported (the SDK has
no log, and the library is not affected), and leaves them there too. **A
small departure from rbxport, by the operator's choice**: the app gives
the call the chosen file itself. What upstream files is the same bytes
either way; only the moment they are read differs. Upstream's own
extension refusal would name the private copy, so the SDK names the image
given in its place; it cannot follow the image check, and stays pinned.

**The call.** From here on a failure is `failed`, `library_changed: true`.

**The read-back** (after the field's own, on the reopened copy):

- `quick_check`; the details' `artwork_path` and `ImagePath` as stored are
  `after`;
- every other column of the row as it was, `rb_local_usn` above the one
  before, the update counter the row's `rb_local_usn`, no other track
  written, no other table moved;
- `ImagePath` is `/PIONEER/Artwork/<b>/<uuid>/artwork.<ext>`: a plain
  share-relative path, `<uuid>` in upstream's shape (8-4-4-4-12 lower-case
  hex), `<b>` its first three characters, `<ext>` the extension given in
  lower case;
- `share/PIONEER/Artwork` is the folder listed before (the same device
  and inode), so a share or an artwork folder put in its place shows;
- the listing is the one before plus `<b>/<uuid>` (and `<b>` when it was
  not there): nothing gone, nothing else new, and `<b>/<uuid>` was not
  there before (a write into a folder that existed is not a new one).
  Which first-level folder `<b>` is, is decided from the disk after the
  call: `<b>` itself when the listing after holds `<b>/<uuid>`, or holds a
  `<b>` that was not there. Only when it holds neither is another
  spelling taken, the one folder whose name compares equal to `<b>` (as
  the share guard compares names) and that holds `<uuid>`: on a
  case-insensitive file system upstream's `3f2` is a `3F2` that was there.
  On a case-sensitive one an existing `3F2` never stands in for the `3f2`
  upstream makes;
- `<b>/<uuid>` resolves to a folder two levels under the share's canonical
  `PIONEER/Artwork` (no link on the way), and holds exactly
  `artwork.<ext>`, `artwork_m.jpg` and `artwork_s.jpg`, each a regular file
  with one link (an unusual FUSE or network mount that reports a link
  count of 0 would fail this check after a correct write: `failed`,
  `library_changed: true`);
- `artwork.<ext>` holds the bytes the image check read (size and
  SHA-256); `artwork_m.jpg` and `artwork_s.jpg` decode as JPEG at 240×240
  and 80×80;
- the image given has the size, SHA-256 and modification time the check
  saw (read again without blocking; a FIFO in its place fails here).

The outcome's `artwork_files` names the three files, share-relative, in
name order, with their size and SHA-256 as read back.

**The old artwork's files** (decision 8: rb names them): for a set or a
clear of a track that has artwork, the outcome's `artwork_files_kept`
names them, share-relative, in name order: the file `ImagePath` named
before the call and, beside it, its `<stem>_m.jpg` and `<stem>_s.jpg`
(the sizes upstream and rekordbox keep), each where it is a regular file.
Only those names are stat'ed, never opened and never the whole folder (an
old folder may hold other tracks' artwork). The read-back checks each is
still there. Empty when none is there (a copy without the share's files,
or without a share folder: a clear needs none); absent for a track that
had no artwork.

**A clear** needs no share folder and no share guard, and writes no file.
A clear of a track that shows no artwork (`ImagePath` NULL or `""`) **is
not called**: `changed: false`, nothing written (upstream's app offers no
Delete Artwork for one track without artwork, and its call would write
the row for nothing). A clear of a track with artwork writes `""`; its
read-back is the row's (every other column as it was, the row written,
the counter, no other track) and `ImagePath` `""`. `artwork_files` is
empty.

| Edit | Called | `changed` | The row |
|---|---|---|---|
| A set, also of the image the track shows | yes | `true`: a new folder and a new path every time | written |
| A clear of a track with artwork | yes | `true` | written (`""`) |
| A clear of a track without (NULL or `""`) | no | `false` | not written; no file |

**The old artwork's files stay** where they are, on a set and on a clear,
as upstream leaves them; `before` names the old path. The SDK never
removes a file of the share: another track may name it, and the share is
the library's.

**A failure** from the call on (upstream writes the files before the
row, so a failure in between leaves files no row names): `failed`,
`library_changed: true`; discard the copy. For a set the SDK lists
`share/PIONEER/Artwork` again and compares it with the listing before:
`share_changed` is `true` when an entry is new, gone or of another type,
or the listing cannot be taken; `share_files` names every file the new
entries hold, share-relative (absent when the listing or a walk of a new
folder failed). They are reported, never removed (decision 6). A failed
set before the call has `share_changed: false` and `share_files: []`; a
clear and every other field have neither.

**What an artwork edit cannot see**: a link made in the share after the
second share guard and before upstream's call, by another program on the
same copy. The read-back then finds the new folder outside the share's
canonical artwork folder, the listing not as expected, or another artwork
folder, and fails, naming it.

### The key tag on a key edit

The SDK adds no call for it, as upstream's crate has none: the pairing of a
key edit with the file's tag (rekordbox's "Write the value to the ID3 tag")
is its app's. The pieces are here: an `edited` outcome of `key` with
`changed: true`, its `local_path`, and `write_key` (`tags.md`, *The key
tag*), which is upstream's `key_tag::swap_key` with nothing expected, the
call upstream's app makes. A consumer writes the value as edited, trimmed,
into the file at `local_path`, after the library edit and only for a track
the edit changed; an emptied key empties the tag's key. No key display
format applies: a key is written as edited.

## My Tags

`edit_my_tags(master_db, id, edit, options)`: **the My Tags of one track**
per call, through `Writer::update_my_tags_with_undo`, read back. It is the
call upstream's automation makes for `add my tags` and `remove my tags`,
and the one under its app's own: the Info tab's `set_my_tags_with_undo` is
it with `Replace`, and a tick in the My Tag panel (`put_my_tag_with_undo`)
reads the track's set and replaces it. `edit` is a `MyTagEdit { op, tags }`:
upstream's three operations and the tags, **by id**, as the catalog gives
them (`LibraryCopy::my_tags`, `library.md`, *Lists for an edit form*).
Naming a tag (`<category>/<name>`) is the caller's: two tags may share a
name, and the id tells them apart. `options` is `EditTrackOptions`; its
`path_map` is only for the outcome's `local_path`.

| `op` | The track's tags after |
|---|---|
| `replace` | exactly the tags given; none clears them (the Info tab's edit) |
| `add` | its tags and the tags given (`add my tags`; what a tick in the My Tag panel does) |
| `remove` | its tags but the tags given (`remove my tags`; what an untick does) |

Upstream takes each tag once (a repeated id counts once). In one
transaction it tombstones each live `djmdSongMyTag` row of a tag the track
loses (`rb_local_deleted = 1`), and gives each tag the track gains one new
row, at the end of that tag's list (`TrackNo` one past the highest live
one, a new `ID` and `UUID`). The rows it writes share one update number,
which the update counter then holds. **A set the track already has writes
nothing**: no row, and the counter as it was (`changed: false`, `rows: 0`);
so do `add` and `remove` with no tags. `replace` with no tags clears the
track's tags. Rows are tombstoned, never removed.

The tags are given to upstream as they are, and upstream checks each,
before it writes anything, on every operation (`remove` too): an id that
is not a live tag's (an unknown id, a deleted tag, a category's id, an
empty or padded id) is refused `no My Tag <id>`, the first such id in
sorted order. That refusal is pinned against upstream's source and is
`invalid_value` with upstream's message; any other refusal (its `no track
<id>`, which can follow step 4's lookup only through another writer, and
its update counter's) is `failed`, `internal`, `library_changed: true`, as
for `edit_track`. Upstream checks the tag's own row only, so a live tag
whose category is gone is taken, though the catalog does not list it. Only
a hand-edited library has one: rekordbox's `deleteMyTag` refuses a
category, as upstream's `delete_my_tag` does (`a My Tag category cannot be
deleted`), and upstream's `create_my_tag` makes a tag only under a live
category (`no My Tag category <id>`).

A track can hold a live membership of a tag that is deleted (again a
hand-edited library's: rekordbox's `deleteMyTag` and upstream's
`delete_my_tag` take a deleted tag's memberships with it). `add` and
`remove` leave it: a tag not given is not touched, and giving it is
refused, `no My Tag <id>`. **`replace` tombstones it**, like every other
membership not in the set given. `LibraryCopy::track_my_tag_ids` shows
such memberships before an edit (`library.md`, *Lists for an edit form*).

Not taken: upstream's app's "Add My Tag to the Comments" preference, which
rewrites the comment after the edit. Upstream's automation leaves the
comment, and so does the SDK: the read-back checks the track's row is as
it was. There is no Undo (upstream's is its app's session history).

Refused before anything is written: `read_only_mode`, `not_at_rest`,
`target_unsafe`, `app_running` (as for `edit_track`), `not_found` (the id
is not a number in its own decimal spelling, or no live track has it, as
for `edit_track`) and `invalid_value` (upstream refuses a tag, above).

The steps, in order. The library does not change before step 6; every
refusal comes before it. From step 6 on, a failure is `failed` with
`library_changed: true`: discard the copy.

1. `access` is read-only: `refused`, `read_only_mode`. Nothing is looked at.
2. The target and the write checks (*The target and the write checks*).
   Then the id: one that is not a number in its own decimal spelling is
   `refused`, `not_found`, before anything is opened for writing.
3. Upstream's `Writer` on the copy, automatic backups off.
4. The id is not a live track (`Writer::has_track`): `refused`,
   `not_found`.
5. Before, in the writer's own session: the track's title and stored path;
   the catalog; every `djmdSongMyTag` row of the track, live and
   tombstoned; its comment as stored, with its row's `rb_local_usn` and
   `updated_at`; the update counter; for each tag given, the highest
   number of its live rows, any track's; the other tracks' rows in four
   values (their count, their live count, their highest `rb_local_usn` and
   `updated_at`); a mark of every table the call does not write
   (*Read-back*, *Other tables*). Every read here and in step 9 reports
   its errors: a read that fails is a failure, never "no tags".
6. `update_my_tags_with_undo(id, tags, op)`. Its refusal of a tag is
   `refused`, `invalid_value`; any other refusal or error is `failed`,
   `library_changed: true`.
7. After, in the same session: the track's rows again. `changed` is
   whether its set of live tags changed; `rows` is upstream's count.
8. The writer is dropped. No sidecar file of the database may remain; with
   the override, those left are recorded in `overridden_checks` instead
   (*Read-back*).
9. **The library still opens**: the copy is reopened and decrypted through
   a fresh private copy, and `quick_check` passes. Then the read-back, each
   read with its errors surfaced:
   - the catalog is the one before;
   - the track's `djmdSongMyTag` rows, read directly, are those the
     writer's session left, and are as upstream writes them: the live
     tags are the set the operation makes from the tags before and the
     tags given; a row of a tag the track keeps, and every row that was
     not live, is as it was; a live row of a tag the track loses is
     tombstoned with the update number upstream gave, its tag and number
     kept and its `updated_at` moved; each tag the track gains has one new
     live row with that update number, numbered one past the highest
     number that tag's live rows had before the call, and there is no
     other new row; `rows` counts the rows tombstoned and added;
   - the other tracks' `djmdSongMyTag` rows are as they were (the four
     values of step 5);
   - the update counter holds that number when rows were written, and is
     as it was when none were;
   - the track's comment, `rb_local_usn` and `updated_at` are as they
     were;
   - the track's live tag ids (`LibraryCopy::track_my_tag_ids`) are those
     of its live rows, and its details (`LibraryCopy::track`) name them as
     the catalog names them. The details' `my_tags` alone is not the
     evidence (it is empty too when the catalog cannot be read): the
     catalog and the rows were read first, with their errors;
   - no table but `djmdSongMyTag` and the update counter's `agentRegistry`
     moved.

   A mismatch is `failed`, `internal`, `library_changed: true`.
10. `edited`.

Every upstream call is guarded, as for `edit_track`; nothing unwinds out of
`edit_my_tags`. Several edits on one copy follow *Several edits on one
copy*: a refused tag or track lets the next edit be tried.

The outcome (`json-shape.md`, *My Tag edit outcome*) gives `field`
`my_tags` (so every line of a run of edits has a `field`), `op`, `tags` as
given, `changed`, the track's tags `before` and `after` (each once, the
catalog's in its order as `{ id, name, category }`, named as
`TrackDetails::my_tags` names them, then any id the catalog does not list,
in id order, with an empty name and category; the id order is the ids'
text order, so `10` comes before `9`), upstream's `rows`, the
stored and local path, and `overridden_checks`.

### What a My Tag edit may change

| May change | Must not change |
|---|---|
| the track's `djmdSongMyTag` rows: new rows, and `rb_local_deleted`, `rb_local_usn` and `updated_at` of the rows it tombstones; `agentRegistry.localUpdateCount` | `djmdMyTag` (the catalog); `djmdContent` (the comment included); other tracks' memberships; every other row and table; the share folder; every audio file |

Besides the target, a My Tag edit writes only the library reads' private
temporary copies (the read-back's), under the system's temp directory, and
removes them when it is done.

## Reload Tag

`reload_tags(master_db, id, options)`: rekordbox's **Reload Tag** on one
track per call: the track's row read again from its own file's tags,
through the call upstream's app's Reload Tag makes,
`Writer::reload_tags_with_undo` (`crates/rbl-db/src/write.rs:5119`; the
app, `src-tauri/src/commands.rs:4362`, calls it once per selected track and
asks nothing first). `options` is `EditTrackOptions`; its `path_map` is
only for the outcome's `local_path` and the refusal's message. The plan is
`plans/more-edits.md` (*Reload Tag*, decisions 5, 6 and 9).

**The file is the stored path as the library resolves it on this
machine**, the one upstream reads (`Library::track_paths`, `lib.rs:590`;
`TrackPaths::resolve`, `track_path.rs:163`: rekordbox's drive
substitution, a cloud track's copy here), the reads' `library_path`
(`library.md`), **never the path map's `local_path`**. Upstream's crate has
no call that reads the tags from a path the caller gives, and the SDK does
not work around it (decision 5): it does not read the tags from the mapped
path and write them itself (that would port upstream's reload), and it
does not point `FolderPath` at the local file for the call. So on a
machine where the library's paths are another machine's, every reload is
refused; it works on the machine whose paths the library stores, and
elsewhere for the tracks added without a map, whose stored path is their
local path.

**The file is only read, never written**: upstream's own tag read
(`rbl_db::import::read_tags`, the tags without the picture, as its reload
reads them; it opens the file read-only), for a track with no artwork the
file's picture (`tags::read_artwork`), and its size, modification time and
SHA-256 before and after the call (a read-only open, read in pieces).
No tag writer is called. The read-back compares them, and the tests watch
the file and its folder with inotify through every reload (no modify,
close-write, attribute, create, delete or move event).

**What upstream writes**, in one immediate transaction, for each tag the
file fills: `Title`, `Commnt`, `Subtitle`, `Lyricist`, `ISRC`; `ArtistID`,
`GenreID`, `LabelID`, `OrgArtistID`, `ComposerID`, `RemixerID` (by name,
trimmed; a new lookup row for a name the library lacks, `intern`, `:6383`);
`AlbumID` (`tagged_album`, `:6357`, with its album artist; the album the
track has is kept when the tag's album and album artist are its own);
`KeyID` (`tag_key_id`, `:6861`); `ReleaseYear`, `ReleaseDate`, `TrackNo`,
`DiscNo`; `FileType` for an MP4; `BPM` only for a track with no analysis
(`can_reload_tempo`, `:6340`: `Analysed` 0 or NULL and no analysis path);
and, for a track with no artwork (`ImagePath` NULL or `""`), the file's
picture filed in the share **while the transaction is open**
(`save_embedded_cover`, `:6317`: a JPEG or PNG that decodes, as
`artwork.jpg` or `artwork.png` with the two small sizes in a new
`/PIONEER/Artwork/<b>/<uuid>/`; anything else, or a picture it cannot file,
is passed over) and `ImagePath`. **Each column is written with an update
number of its own, also when its value stays**, so every reload writes the
row (the title at least: a file with no title tag gives its file name). An
empty tag leaves its column. These are the **reload set**, with
`rb_local_usn` and `updated_at`.

**The key** (decision 9, as rbxport's app): upstream looks the tag's key up
by its exact name and makes a `djmdKey` row named as the tag spells it for
any other name, so a key the library holds under another name (`8A` in a
library that names it `Am`) gets a second row, and rekordbox's key list
shows the key twice. The app's Reload Tag has no key check of its own, and
neither has the SDK: no refusal. The row is in the outcome's `new_rows`
and the read-back checks it. This differs from `add_track`, which never
leaves a row for a key the library holds under another name (*Keys*).

**Refused before anything is written** (each `refused`, nothing written,
in the database or the share): `read_only_mode`, `not_at_rest`,
`target_unsafe`, `app_running` (as for `edit_track`); `not_found` (the id
is not a number in its own decimal spelling, or no live track has it);
`file_unreachable` (the track has no stored path, it resolves to a path
that is not absolute, or the file is not a regular file here once links
are followed; the message names the path upstream reads and, when the
path map covers it, the map's `local_path`, which is not read);
`unsupported_format` (not a format upstream reads, `is_importable`);
`unreadable` (its tags cannot be read; the picture is not read for this
check, as upstream's reload never reads it for a track with artwork and
passes a picture it cannot read over for one without: a picture that
cannot be read is taken as no picture); and, for a track with no artwork,
the share guard's `share_missing` and `target_unsafe` (*The target and the
write checks*). The file checks and the share guard run **twice**: through
a private copy of the library, before anything is opened for writing
(decision 5), and again in upstream's writer's session, with the handle
upstream's call resolves the path with, so the file checked is the file
read. A refusal about the track (`not_found`, `file_unreachable`,
`unsupported_format`, `unreadable`) lets the next reload on the copy be
tried; one about the copy stops the run (*Several edits on one copy*).

**A path that is not absolute here** is refused `file_unreachable`, with
the same message (the map's `local_path` named when the map covers it) and
a clause saying the path is not absolute here. Upstream would read it from
the process's working directory, which is not where the library keeps the
file. **A marked departure from rbxport, by the operator's choice**
(`plans/more-edits.md`, decision 11). It also fires for every track of a
library made on Windows and read on Linux or macOS: `C:/Music/a.mp3` is
not an absolute path there.

The steps, in order. The library does not change before step 7; every
refusal comes before it. From step 7 on, a failure is `failed` with
`library_changed: true`: discard the copy.

1. `access` is read-only: `refused`, `read_only_mode`. Nothing is looked at.
2. The target and the write checks (*The target and the write checks*).
3. The id: one that is not a number in its own decimal spelling is
   `not_found`. Then, through a private copy: the track is live
   (`not_found`); its file (`file_unreachable`, `unsupported_format`,
   `unreadable`); for a track with no artwork, the share guard. Nothing is
   opened for writing before this step ends.
4. Upstream's `Writer` on the copy, automatic backups off.
5. In the writer's session, step 3's checks again: `Writer::has_track`,
   the stored path resolved with the writer's own `track_paths()`, the
   file, its tags, and the share guard for a track with no artwork.
6. Before, in the session: the track's row, every column; every row of
   `djmdArtist`, `djmdAlbum`, `djmdGenre`, `djmdLabel` and `djmdKey`; a mark
   of every other table (*Read-back*, *Other tables*) and of every table;
   the update counter; `djmdContent`'s highest `rb_local_usn`; the audio
   file's size, modification time and SHA-256. For a track with no
   artwork: the file's picture (`tags::read_artwork`), a listing of
   `share/PIONEER/Artwork` (as an artwork set lists it, *Artwork*; a folder
   that cannot be listed is `target_unsafe`), then **the share guard
   again**, last, right before the call.
7. `reload_tags_with_undo(id)`, guarded. Its refusals before its
   transaction, told apart by their messages (pinned against upstream's
   source): `no track <id>` (`not_found`) and its tag read's errors
   (`<path> is not a file`: `file_unreachable`; `"<ext>" is not a format
   rekordbox plays`: `unsupported_format`; `could not read <path>: ...`:
   `unreadable`), each `refused` only when a reread in the session shows
   the track's row, every table's mark, the counter and the listing as
   they were. Any other refusal or error is `failed`, `library_changed:
   true`. Steps 3 and 5 refuse each of these first, so upstream refuses
   only when the track or its file changes between step 5 and its own
   read (another program, a race): the path is reachable by a race only,
   and its message matching is what the unit tests pin.
8. After, in the same session: the track's row. Upstream returns how many
   columns it wrote (`columns_written`) and an edit per column whose value
   changed; they are counted, then dropped (no Undo is kept).
9. The writer is dropped. No sidecar file of the database may remain; with
   the override, those left are recorded instead (*Read-back*).
10. **The library still opens**: reopened and decrypted through a fresh
    private copy, `quick_check` passes. Then the read-back:
    - the track's row is the one the session left; the columns that
      differ from before are among the reload set and `rb_local_usn`,
      `updated_at`;
    - **checked against the file's tags** (upstream's read of step 5, the
      one its reload writes from): a column moved only when the tags fill
      it, as upstream tests them: `Title` always; `Commnt`, `Subtitle`,
      `Lyricist`, `ISRC`, `ReleaseYear`, `ReleaseDate`, `TrackNo`, `DiscNo`
      when their tag is filled (a number not 0); each artist, genre and
      label column when its tag is not empty (untrimmed); `AlbumID` when
      the album or the album artist tag is filled; `KeyID` when the key
      tag is; `FileType` only for an `.m4a` whose codec the read
      confirmed; `BPM` when the tag has one and the track had no analysis;
      `ImagePath` only for a track with no artwork. And each column the
      tags fill holds what upstream writes from them: a text column the
      tag's text exactly, a number column the tag's number, `ReleaseDate`
      the tag's date, `FileType` the codec's type; `ArtistID`, `GenreID`,
      `LabelID`, `OrgArtistID`, `ComposerID` and `RemixerID` a live row
      named the trimmed tag, or NULL for a tag of spaces only (upstream
      interns no name then); `KeyID` a live `djmdKey` row whose
      `ScaleName` is the tag exactly; `AlbumID`, when it moved, a live
      album of a name the tags give (below);
    - as many values changed as upstream returned edits;
      `columns_written` is above 0; `rb_local_usn` is above the one before
      and is the update counter; no other track was written; the BPM
      changed only for a track with no analysis;
    - every lookup row there before is as it was; rows were added only to
      the five lookup tables, each live, named by a value of the file's
      tags (trimmed as upstream takes them; a key exactly as the tag spells
      it; an album also by the track's live album before, as upstream reads
      it), and named by the
      track's row (or, an artist, as the album artist of a new album, which
      must name a live artist of the tag's album artist); each is in
      `new_rows`;
    - no other table moved;
    - the audio file's size, modification time and SHA-256 are as before;
    - the cover: a track that had artwork keeps its `ImagePath` (`kept`);
      for one that had none, when `ImagePath` stays none the listing of
      `share/PIONEER/Artwork` is as before (`none`, or `passed_over` when
      the file holds a picture), and when it names a path the file held a
      JPEG or PNG and the files get the artwork set's read-back
      (*Artwork*): the listing before plus the new folder, its three
      regular files, `artwork.<ext>` the picture's bytes (size and
      SHA-256), the small sizes JPEGs at 240×240 and 80×80 (`written`).

    A mismatch is `failed`, `internal`, `library_changed: true`.
11. `reloaded`.

Every upstream call is guarded, as for `edit_track`; nothing unwinds out of
`reload_tags`. The tests make the read-back catch a write that is not
upstream's (`tests/edit_reload.rs`: triggers inside upstream's transaction
that set another column, add a lookup row no tag names, rename a lookup
row, write another track, set a key the file has none of, or overwrite a
column with another value than the tag's).

**What one call costs**: two private copies of the library (step 3's and
the read-back's), about six reads of the audio file's tags (steps 3 and 5,
upstream's own, and for a track with no artwork the picture read in step
6 and upstream's), and two SHA-256 passes over the whole audio file. A
caller that reloads many tracks (rb's batch) pays that per track.

**What "unchanged" means**: a reload always writes the row with new update
numbers, also when no value changes: `changed: false`, `changes` empty,
`columns_written` above 0, and rekordbox takes the row as changed. The SDK
calls it anyway, as upstream's app does.

**A failure** from the call on: `failed`, `library_changed: true`; discard
the copy. For a track with no artwork the SDK lists `share/PIONEER/Artwork`
again and compares it with the listing before, as for an artwork set: a
failure inside upstream's transaction after its cover was filed leaves the
cover's files with no row naming them (`share_changed: true`, the files in
`share_files`). They are reported, never removed (decision 6). A failure
before the call, and any failure for a track that had artwork (upstream's
reload files no picture for it), has `share_changed: false` and
`share_files: []`; `share_files` is absent when the listing could not be
taken again.

The outcome (`json-shape.md`, *Reload outcome*) gives the track's title
before, the stored path, `file` (the path upstream read), the local path
through the map and `mapped`, `changed`, `columns_written`, `changes`
(each column whose value changed, as stored before and after, in
upstream's order, with the lookup rows' names for the lookup columns),
`new_rows` (`{ table, id, name }`), `cover` (`written`, `kept`, `none`,
`passed_over`), `artwork_files` (the cover's three files, or `[]`) and
`overridden_checks`. A refusal names `file` once the track's path is
resolved.

Not taken: the app's selection loop with its one Undo and its roll back of
the tracks already reloaded when one fails (`commands.rs:4362`): one track
per call, and the copy is the way back.

### What a reload may change

| May change | Must not change |
|---|---|
| the reload set of the track's row; new rows in `djmdArtist`, `djmdAlbum`, `djmdGenre`, `djmdLabel`, `djmdKey`; `agentRegistry.localUpdateCount`; for a track with no artwork, one new folder `share/PIONEER/Artwork/<b>/<uuid>/` (and `<b>` when new) with its three files | the audio file (its bytes, size and modification time); every other column, row and table; every lookup row already there; every other file of the share |

Besides the target, a reload writes only the library reads' private
temporary copies (step 3's and the read-back's), under the system's temp
directory, and removes them when it is done.

## Deleting tracks

`delete_tracks(master_db, ids, options)`: rekordbox's **Remove from
Collection**, through upstream's own removal (`Writer::delete_tracks`,
`crates/rbl-db/src/write.rs`), read back. Every live track given goes in one
transaction: its `djmdContent` row gets `rb_local_deleted = 1`, every live
playlist entry of it (`djmdSongPlaylist`) is tombstoned the same way, and
each playlist it was in is numbered 1 to n again in its order (only the
entries whose number moves are written). Each row written gets a USN of its
own, and the update counter ends at the last. Upstream's app runs the same
call from the Collection's Delete key and menu, after asking, and says:
"This can't be undone. The files stay where they are." **There is no Undo**
(upstream records none for a removal, and rekordbox has no library Undo):
the way back is the copy the caller keeps. Asking first is left to the
consumer.

The checked removal upstream offers its companion apps
(`delete_tracks_checked`, with the library's id and each track's path) is
not wrapped; Missing File Manager's one-track removal (`delete_track`)
writes the same rows one transaction per track, and is not wrapped either.

An id is a track's id as the library reads spell it. One that is not a live
track is **passed over and reported** in `not_found`, as upstream passes it
over: no refusal. An id that is not a number in its own decimal spelling
(`10001`, not `010001`, ` 10001` or `x-1`) goes to `not_found` too, before
upstream's writer opens the copy: the library reads address a track by its
id as a number, so such a removal could not be read back (`edit_track`
refuses the same ids `not_found`). A repeated id is taken once. Upstream is
given the live tracks only, each once: it takes a USN for every id it is
given, live or not, so an id it passes over would still move the update
counter.

Upstream refuses nothing it is given (its only refusals are its update
counter's, inside its transaction), so no refusal of upstream's is told
apart: any error from the removal is `failed`, with `library_changed:
true`.

Refused before anything is written:

| Reason | When |
|---|---|
| `read_only_mode` | `access` is `ReadOnly`; checked first, nothing is looked at |
| `not_at_rest` | tier 1 of the write checks: the database's own sidecar files beside it (*The target and the write checks*), checked before upstream's writer opens the copy, so nothing is opened for writing; not with the override |
| `target_unsafe` | *The target and the write checks* |
| `app_running` | tier 2 of the write checks: rekordbox, its agent or rbxport running on this machine, checked before upstream's writer opens the copy; not with the override |

No ids is `failed`, `invalid_options`, `library_changed: false`, before the
target is looked at.

The steps, in order. The library does not change before step 7; every
refusal comes before it. From step 7 on, a failure is `failed` with
`library_changed: true`: discard the copy.

1. `access` is read-only: `refused`, `read_only_mode`. Nothing is looked at.
2. No ids: `failed`, `invalid_options`, `library_changed: false`. A
   repeated id is taken once.
3. The target and the write checks (*The target and the write checks*).
   Then the ids: one that is not a number in its own decimal spelling goes
   to `not_found`. When none is left, nothing is opened for writing:
   `deleted` with no tracks.
4. Upstream's `Writer` on the copy, automatic backups off.
5. Before, in the writer's own session: for each id, whether it is a live
   track (`Writer::has_track`); those that are not go to `not_found`. For
   each live one, its title (upstream's details), stored path (and the
   library path the library reads resolve it to, upstream's
   `TrackPaths::resolve`), `AnalysisDataPath` and `ImagePath` as stored,
   and its live playlist entries; every live entry of each playlist it is
   in, by number; the live track count (upstream's `live_track_count`); a
   mark of every table the removal does not write (*Read-back*, *Other
   tables*).
6. No live track: `deleted` with no tracks, and nothing is called.
7. `Writer::delete_tracks(<the live tracks>)`. Any error is `failed`,
   `library_changed: true`.
8. The writer is dropped. No sidecar file of the database may remain; with
   the override, those left are recorded in `overridden_checks` instead
   (*Read-back*).
9. **The library still opens**: the copy is reopened and decrypted through a
   fresh private copy, and `quick_check` passes. Then the read-back: no
   removed id is a live track (`LibraryCopy::track` does not find it) and
   no live playlist entry points at one; each playlist one was in holds its
   entries before, less the removed tracks', in the same order (entries
   that shared a number may come in either order), numbered 1 to n; the
   live track count is the count before less the tracks removed; upstream's
   `rows` is the tracks plus their entries; no table but `djmdContent`,
   `djmdSongPlaylist` and the update counter's `agentRegistry` moved. A
   mismatch is `failed`, `internal`, `library_changed: true`.
10. `deleted`.

Every upstream call is guarded: a panic in one is `failed` (`internal`),
with `library_changed` as that step knows it. A panic anywhere else is
caught too, as `failed` with `library_changed: true`. Nothing unwinds out of
`delete_tracks`.

The outcome (`json-shape.md`, *Delete outcome*) names each track removed:
its title, stored path, local path (through `DeleteTracksOptions.path_map`,
as the library reads give it; the map is only for that), the analysis and
artwork paths the share folder still holds, and the playlists it was
removed from (`{ id, name, path }`, named as the library reads name them,
in the order of the playlist tree). A smart playlist that showed the track
is not among them: it holds no entry, and the track leaves it with the
collection. `rows` is upstream's count: the tracks and their entries, not
the renumbered ones.

### What a delete leaves

Upstream's removal changes `djmdContent` and `djmdSongPlaylist` (and the
update counter) only. It leaves the audio file, the analysis files (`.DAT`,
`.EXT`, `.2EX`, `.3EX`), the artwork file, and the track's rows in every
other table that names it, live (for example its cues in `djmdCue`, its
plays in `djmdSongHistory`, its Tag List and My Tag entries in
`djmdSongTagList` and `djmdSongMyTag`, its hot cue bank list entries in
`djmdSongHotCueBanklist`). Upstream does not say whether rekordbox
tombstones any of those; it offers no choice, so neither does the SDK. The
SDK removes nothing either: the outcome names the files, so a caller
knows.

### What a delete may change

| May change | Must not change |
|---|---|
| the removed tracks' `djmdContent` rows (`rb_local_deleted`, `rb_local_usn`, `updated_at`); their `djmdSongPlaylist` entries (the same); `TrackNo`, `rb_local_usn` and `updated_at` of the other entries of their playlists whose number moves; `agentRegistry.localUpdateCount` | every other row and table (cues, plays in histories, Tag List, My Tags, ...); the share folder; every audio file |

Besides the target, a delete writes only the library reads' private
temporary copy (the read-back's), under the system's temp directory, and
removes it when it is done. Several deletes on one copy follow *Several
edits on one copy*: a `failed` outcome stops the run.

## Playlists

`edit_playlist(master_db, change, options)`: one change to the playlist
tree of a library copy, or to a playlist's tracks, through the call
upstream's app makes for it (`crates/rbl-db/src/write.rs`), read back. The
change (`PlaylistChange`, `#[non_exhaustive]`) names nodes and tracks by the
ids the library reads give (`LibraryCopy::playlists`,
`LibraryCopy::tracks`):

| Change | Upstream call | What upstream writes |
|---|---|---|
| `Create { name, parent, kind, index }` | `Writer::create_with_undo(name, parent, attribute, index)`, as upstream's app's Create Playlist and Create Folder | a new `djmdPlaylist` row: a new decimal id, a new `UUID`, `Seq` one past the parent's highest (0 under a parent with none), `Attribute` 0 (`kind` `Playlist`) or 1 (`Folder`), no artwork, no rule. **With an index, a second transaction**, upstream's move (`move_to`): every live child of the parent numbered 0 to n in the new order, each row written, also one whose `Seq` stays, each with a USN of its own |
| `Rename { id, name }` | `rename_with_undo(id, name)`, as the app's Rename | the node's `Name`, `rb_local_usn`, `updated_at`. Upstream's crate writes the row also when the name stays (pinned); its app does not call it then, and **neither does the SDK**: a rename to the name the node has writes nothing (`changed: false`, `rows: 0`) |
| `Delete { id }` | `delete_playlist_with_undo(id)`, as the app's Delete | the node, every live node under it and every live track entry (`djmdSongPlaylist`) of each tombstoned (`rb_local_deleted = 1`, `rb_local_usn`, `updated_at`): per node, its entries share one USN, then the node the next. The siblings keep their `Seq`; the tracks stay in the collection |
| `AddTracks { id, tracks, allow_duplicates }` | `add_tracks_with_undo(id, tracks, allow_duplicates)`, as the app's drop on a playlist and Add To Playlist | a new `djmdSongPlaylist` row per track, in the order given, at the end: `TrackNo` on from the playlist's highest (a gap kept), a new `ID` and `UUID`, one USN each, counted up. A track the playlist holds is passed over unless `allow_duplicates`, which adds it again; with nothing new nothing is written |
| `RemoveTracks { id, tracks }` | `remove_tracks_with_undo(id, tracks)`, as the app's Remove from Playlist | every live entry of each track tombstoned (both of a track held twice; `rb_local_deleted`, `rb_local_usn`, `updated_at`, its `TrackNo` kept), a USN per track; then, when it took any out, the rest numbered 1 to n in their order, **only an entry whose number moves written** (`TrackNo`, `rb_local_usn`, `updated_at`), each its own USN. A track the playlist does not hold is passed over; with nothing found nothing is written, a playlist not numbered 1 to n included |
| `Reorder { id, order }` | `reorder_with_undo(id, order)`, as the app's drag in a playlist and Renumber Track Order | the tracks of `order` the playlist holds first, in that order, then the rest in their order, numbered 1 to n: **every live entry written** (`TrackNo`, `rb_local_usn`, `updated_at`), also one whose number stays and when the order stays (pinned), each its own USN. A track the playlist does not hold is passed over. The order it has, on a playlist not numbered 1 to n (a gap, a tie, from 0), numbers it 1 to n: `changed: false`, the entries' `TrackNo` rewritten (`rows` shows the writes) |

`parent: None` is the top of the tree (upstream's `root`). `index` counts
from 0 among the parent's live children in upstream's order (by `Seq`, then
by `ID` compared as text); at the top that is the nodes whose parent is
`root`, though the reads also show at the top a node whose parent is
missing or deleted. `None`, or an index past the last, puts the node last.
A name is stored as given, but only one upstream's app sends: not empty
(its rename takes an empty name as a cancel; its creates use fixed names),
no control character (C0, NUL to U+001F, or DEL: its name field is one line
of text), and nothing at either end that its trim takes off (JavaScript's
white space and line terminators). A sibling's name and a long name are
taken, as the app takes them. What each returns for Undo is dropped:
**there is no Undo**, the way back is the copy the caller keeps. Upstream's
app deletes without asking, since it has Undo; asking first is left to the
consumer (rb's `--yes`). Upstream's app asks before a track leaves a
playlist, as rekordbox does; that too is the consumer's.

A member edit's playlist is a playlist (not a folder, not an intelligent
playlist); its tracks are given by track id, at least one, each once. An
add takes live tracks only, all or none, as upstream refuses the whole add
for one. A track the playlist holds is one of its live entries' tracks
(`ContentID`, compared as text, as upstream compares it); its order is its
entries' `TrackNo` order (then `ID`). Entries that shared a number before a
remove or a reorder come out in the order upstream's `ORDER BY TrackNo`
gives them, which the read-back takes either way.

Every change upstream's crate would write and its app never sends is
refused first, and pinned by a test that shows the crate would write it
(`tests/edit_upstream_pins.rs`), so an upstream that adds its own check
shows up: **a child under a playlist or an intelligent playlist**
(`create_with_undo` checks only that the parent is a live node; the app's
tree puts a new node inside a folder or beside a playlist, never in one),
**a name the app never sends** (the crate stores any text), and **tracks
added to a folder** (`add_tracks_with_undo` checks only that the target is
a live node and not an intelligent playlist; the remove and the reorder
check no kind; the app's tree takes dropped tracks only on a playlist).
So is what the crate writes wrongly, whoever sends it (pinned the same
way): **a track named twice** in one member edit (an add with duplicates
allowed writes it twice, a reorder numbers it twice and leaves a gap, a
remove looks for the second in vain), and **a reorder of a playlist that
holds a track twice** (upstream's reorder numbers a track's entries by the
track, so both get one number). Upstream's app does send both: its drag in
a playlist and its Renumber Track Order send every track in view, so a
track held twice goes twice. And a
change upstream's call does not survive in a damaged tree, which rekordbox
does not make: a delete whose walk of the nodes under it would never end
(read from upstream's `tombstone_subtree`, which keeps no list of the nodes
it has seen; a test cannot run a walk that does not end), a create at an
index whose parents upstream's move cannot walk to the top, a rename of a
node whose name is not stored as text, and a member edit of a playlist
whose `Attribute` or entries upstream cannot read (all pinned).

Refused before anything is written:

| Reason | When |
|---|---|
| `read_only_mode` | `access` is `ReadOnly`; checked first, nothing is looked at |
| `not_at_rest`, `target_unsafe`, `app_running` | *The target and the write checks*; the first and the last not with the override |
| `not_found` | the id (a rename's or a delete's node, a create's parent, a member edit's playlist) is not a number in its own decimal spelling (checked with the target, before upstream's writer opens the copy); or no live node has it; or the library reads do not show it as one node of the tree (its parents loop away from the top), so the change could not be read back (both read in the writer's session, before any write). A member edit's track id not in its own decimal spelling (with the target, naming each), and an add's track that is not live (in the writer's session, `Writer::has_track`, naming each: nothing is added). Upstream's own refusal of a node that is not live (`no playlist or folder <id>`, an add's `no playlist <id>`) and of an add's track no longer live (`track <id> is no longer in the collection`), each pinned against its source and made inside its transaction before it writes, is this refusal too, with upstream's message, should a race let it through: only when the same session reads that nothing was written (for a create, no new node under the parent) |
| `wrong_kind` | a create's parent is a playlist or an intelligent playlist, or a member edit's playlist is a folder or an intelligent playlist, as the library reads show its kind. Upstream's own refusal of an intelligent playlist (pinned) is this refusal too, on the same terms as `not_found`'s |
| `invalid_value` | a create's or a rename's name the app never sends (above; checked with the id, before upstream's writer opens the copy); or the tree is damaged where upstream's call would not survive it: a delete of a node whose walk of the nodes under it comes back to one (a folder that is its own parent: upstream's walk would never end); a create at an index under a parent whose parents, walked as upstream's move walks them (through every row, deleted ones too), loop, reach a row whose `ParentID` is not text (NULL or a blob, which it reads as text), or number 256 rows or more with the parent (it walks at most 255; the bound pinned): the move would fail after the node is made; a rename of a node whose name is not stored as text (NULL, or a blob: upstream reads the name it replaces as text first and fails). For a member edit: a track named twice (with the target); a reorder of a playlist that holds a track twice; a playlist whose `Attribute` is not stored as an integer, or that holds an entry whose `ID` is not text, or a live one whose `ContentID` is not text or whose `TrackNo` is not an integer (upstream reads them so and fails, before it writes; each named) |

A member edit with no track is `failed`, `invalid_options`,
`library_changed: false`, checked right after the access, as a delete with
no ids.

The steps, in order. The library does not change before step 7; every
refusal comes before it. From step 7 on, a failure is `failed` with
`library_changed: true`: discard the copy.

1. `access` is read-only: `refused`, `read_only_mode`. Nothing is looked at.
2. The target and the write checks (*The target and the write checks*).
3. The id (or the parent): one that is not a number in its own decimal
   spelling (`900001`, not `0900001`, ` 900001` or `root`) is `refused`,
   `not_found`. Then a create's or a rename's name the app never sends:
   `refused`, `invalid_value`; a member edit's track ids not in their own
   decimal spelling, `not_found`, and a track named twice,
   `invalid_value`. All before anything is opened for writing.
4. Upstream's `Writer` on the copy, automatic backups off.
5. In the writer's own session: every `djmdPlaylist` row as stored, the
   tree as the library reads would show it (upstream's index reads the
   tree, the reads' own code builds it), the live track count and
   `djmdSongPlaylist`'s row count, live count and highest `rb_local_usn`.
   Then the change's own checks (the refusals above): the node live and
   shown once; a create's parent a folder, and for an index its parents
   walkable to the top; a rename's name stored as text; a delete's nodes
   under it, each once; a member edit's playlist a playlist with its
   `Attribute` an integer, and its entries readable by upstream; an add's
   tracks live; a reorder's playlist holding no track twice.
6. Before, in the same session: a create's parent's live children in
   upstream's order; a rename's name (the name the node has already: no
   call, nothing written); a delete's live track entry rows of each node;
   a member edit's playlist's every entry row (live or not), the update
   counter and `djmdContent`'s counts and highest `rb_local_usn`.
7. The upstream call (the table above). Upstream's refusal of the node
   (pinned) is `refused`, `not_found` (for a create, only when the table
   holds no new row); for a member edit, its refusals of the playlist, of
   an intelligent playlist and of an add's track (pinned) are `refused`
   only when the same session reads the playlist's entry rows, every
   entry's counts and highest USN and the update counter as before. Any
   other refusal is `failed`, `internal`, with upstream's message, and any
   other error is `failed`; both with `library_changed: true`.
8. The writer is dropped. No sidecar file of the database may remain; with
   the override, those left are recorded in `overridden_checks` instead
   (*Read-back*).
9. **The library still opens**: the copy is reopened and decrypted through
   a fresh private copy, `quick_check` passes, and the live track count is
   as it was. Then the change's read-back, against what the writer's
   session read before:
   - **create**: one row more, the id upstream gave, live, named as given,
     under the parent, of the kind asked, with no artwork and no rule; the
     parent's live children are the ones before with the new node at its
     index (or last); with an index, each numbered 0 to n and each sibling
     written (its `rb_local_usn` above the one before) with nothing else
     changed; every other `djmdPlaylist` row as it was; no track entry
     written (`djmdSongPlaylist`'s counts and highest USN as they were); the
     reads show the tree before with the node added, its path the
     parent's and its name;
   - **rename**: the node's `Name` as given, its row written with nothing
     else changed (for the name it had, not called: its row as it was);
     every other row as it was; no track entry written; the reads show the
     tree before with the name, and the paths under the node, changed;
   - **delete**: each node and each of its live track entries tombstoned,
     written, nothing else on their rows changed (the nodes' `Seq`; the
     entries' `PlaylistID`, `ContentID` and `TrackNo`, each entry row read
     again by its `ID`); every other `djmdPlaylist` row as it was; the
     track entries written are exactly those, and the live entries fewer by
     as many; upstream's own account (`PlaylistDeletion`, `rows`) names the
     same nodes and entries; the reads show the tree before less the node
     and what was under it;
   - **every member edit**: every `djmdPlaylist` row and the tree the reads
     show as they were; `djmdContent`'s counts and highest USN as they
     were; the playlist's every entry row read again, none of them one
     upstream cannot read, as the change leaves it (below); the entries
     written (their `rb_local_usn` above step 5's highest) exactly the
     ones it writes, each at most the USN upstream gave the counter, no
     other entry anywhere; `djmdSongPlaylist`'s row and live counts moved
     by what was added and taken out; the update counter at upstream's USN
     when it wrote, as it was when not;
   - **add**: every entry row before as it was; as many new rows as the
     add asked (each track given, less those the playlist held unless
     duplicates are allowed), exactly those upstream's Undo record names,
     live, in the playlist, after the entries before, numbered on from the
     highest before, in the order given;
   - **remove**: every live entry of the tracks given tombstoned, nothing
     else on it changed (its `TrackNo` included), as many as upstream
     counts; when it took something out, the rest numbered 1 to n in
     their order (entries that shared a number in either order), an entry
     written only when its number moved, and then only its number and
     bookkeeping; when it took nothing out, every entry row as it was and
     none written, however the playlist was numbered (upstream numbers
     again only after taking something out); every row not live before as
     it was;
   - **reorder**: every live entry written, nothing changed but its number
     and bookkeeping, as many as upstream counts; numbered 1 to n, the
     tracks named first in the order given, then the rest in their order;
     every row not live before as it was.

   A mismatch is `failed`, `internal`, `library_changed: true`.
10. `edited`.

**A create at an index is two upstream transactions**, the node and then
upstream's move to its place. When the second fails (another program takes
the library between the two, with the override; the update counter
overflowing between them), the node is in the copy, last under its parent.
On any error of upstream's call, and on a panic in it, the SDK looks in the
same session (the whole `djmdPlaylist` table read again, every row, live or
not, against step 5's) and answers `failed`, `library_changed: true`, with
the node in the outcome's `id` and the message saying so: "..., the copy
holds the new node `<id>`, last under `<parent>`, not at index 2: upstream
made it, then failed to move it there (the create is partial)". A row made
and no longer live under the parent (another program deleted the parent
meanwhile) is named too. Discard the copy. When no new row is found, the
message says the copy holds none; a create without an index is one
transaction.

Every upstream call is guarded: a panic in one is `failed` (`internal`),
with `library_changed` as that step knows it. A panic anywhere else is
caught too, as `failed` with `library_changed: true`. Nothing unwinds out of
`edit_playlist`. Several changes on one copy follow *Several edits on one
copy*: a refusal about a node (`not_found`, `wrong_kind`, `invalid_value`)
lets the next be tried.

The outcome (`json-shape.md`, *Playlist outcome*) gives the node as the
library reads give it (`{ id, name, kind, path }`: the node made, the node
renamed, the node deleted as it was, a member edit's playlist), `changed`
(always for a create and a delete; for a rename, whether the name differs;
for a member edit, whether the playlist's tracks in their order differ:
a reorder to the order a playlist not numbered 1 to n has numbers it again
with `changed` false) and `rows` (0 for a rename to the name the node has,
an add with nothing new and a remove with nothing found; a remove's
entries taken out and those numbered again; a reorder's every entry, also
when nothing moved); a create's `index`; a rename's names `before` and
`after`; a delete's `removed`, the node and every node under it in the
order of the tree, each with the track entries it held (`track_count`); a
member edit's `before` and `after`, the playlist's tracks in its order (a
track held twice twice); an add's `already_in_playlist`, the tracks given
it passed over because the playlist held them (none with duplicates
allowed), and a remove's and a reorder's `not_in_playlist`, the tracks
given it did not hold, each in the order given.

### What a playlist edit may change

| Change | May change | Must not change |
|---|---|---|
| create | one new `djmdPlaylist` row; with an index, `Seq`, `rb_local_usn` and `updated_at` of the parent's other children; `agentRegistry.localUpdateCount` | every other row and table; the share folder; every audio file |
| rename | the node's `Name`, `rb_local_usn`, `updated_at`; the counter (nothing for the name the node has) | every other row and table; the share folder; every audio file |
| delete | `rb_local_deleted`, `rb_local_usn`, `updated_at` of the node, the nodes under it and their live `djmdSongPlaylist` rows; the counter | `djmdContent`; every other node and its entries; every other table; the share folder; every audio file |
| add tracks | new `djmdSongPlaylist` rows of the playlist; the counter (nothing with nothing new) | the playlist's other entries; `djmdPlaylist`; `djmdContent`; every other playlist's entries; every other table; the share folder; every audio file |
| remove tracks | `rb_local_deleted`, `rb_local_usn`, `updated_at` of the tracks' live entries in the playlist; `TrackNo`, `rb_local_usn`, `updated_at` of its other entries whose number moves; the counter (nothing with nothing found) | as above |
| reorder | `TrackNo`, `rb_local_usn`, `updated_at` of every live entry of the playlist; the counter | as above |

Besides the target, a playlist edit writes only the library reads' private
temporary copy (the read-back's), under the system's temp directory, and
removes it when it is done.

## Cues

`edit_cue(master_db, change, options)` (`EditCueOptions`: `access`,
`passphrase`, `override_write_checks`): one change to one track's cues,
through the call upstream's app makes for it (`src-tauri/src/cues.rs`'s
`apply`, at `v1.11.0`; the calls are `crates/rbl-db/src/write.rs`'s), read
back. An add names its track by id, every other change its cue by the id
`LibraryCopy::cues` gives (`library.md`, *Cues*). Each call is one upstream
transaction (`prepare`, then one immediate transaction that stamps each row
it writes with the update number and moves the counter), but a loop add,
which is two (*A loop is two transactions*, below). No file is
written: neither upstream's crate nor its app's cue commands write the
analysis files' cue sections, so a copy edited here holds cues in
`djmdCue` that its analysis files do not.

| Change | Upstream call | What upstream writes |
|---|---|---|
| `Add { track, pad, position_ms }` | `Writer::add_cue(track, kind, position_ms)` (`:3212`), `kind` 0 for `CuePad::Memory`, a hot cue's by its letter (`A` to `C` are 1 to 3, `D` to `P` 5 to 17) | one new row: a decimal `ID` from 1 below 2^32, a new version 4 `UUID`, `ContentID` and `ContentUUID` (the track's `UUID`), `InMsec`, the three `In*` frames 0, the four `Out*` NULL, `Kind`, `Color` 255 (memory) or -1 (hot), `ColorTableIndex` 0, `ActiveLoop` 0, `Comment` `''`, `BeatLoopSize` and `CueMicrosec` NULL, a live row's bookkeeping, `created_at` = `updated_at` |
| `AddLoop { track, pad, in_ms, out_ms, beats }` | `add_beat_loop(track, kind, in_ms, out_ms, beats)` (`:3351`), `kind` as for `Add`, `beats` as `(numerator, denominator)`, as the app's pad or MEMORY pressed while a loop plays | `Add`'s row, committed (first transaction, first update number); then `OutMsec` the end and `BeatLoopSize` `(numerator << 16) \| denominator` (0 for none), with a second update number, one above the first, and a new `updated_at` (second transaction). `created_at` is the first's stamp |
| `Pad { cue, pad }` | `move_hot_cue(cue, kind)` (`:3410`), as the app's drag in its HOT CUE list | `Kind` of the cue and of every live hot cue of the track whose pad lies between the two, each one pad toward the pad the cue left (two cues on one pad both); one update number |
| `Color { cue, color }` | `set_cue_colour(cue, color)` (`:3283`), as the app's colour menu | a memory cue's (`Kind` 0 or 4) `Color` (none: 255); a hot cue's `ColorTableIndex` (none, the menu's Reset: 0). Written also when the value stays |
| `Comment { cue, comment }` | `set_cue_comment(cue, comment)` (`:3310`), as the app's name field | `Comment` (`""` unnames it). Written also when the text stays |
| `ActiveLoop { cue, on }` | `set_active_loop(cue, on)` (`:3523`), as the app's loop button of a MEMORY row | `Kind` 4 (on) or 0 (off); turning one on puts every other `Kind` 4 cue of the track back to 0 in the same transaction; the `ActiveLoop` column is left. The state it has: nothing written |
| `Delete { cue }` | `delete_cue(cue)` (`:3492`), as the app's ✕, Clear Hot Cue and Delete Memory Cue | `rb_local_deleted` 1 |

Every row written gets `rb_local_usn` and `updated_at`; the counter is set
to the update number (the counter's next, or past every table upstream
counts, `USN_TABLES`; `djmdCue` is not one). There is no move of a cue's
position:
upstream's app never sends `move_cue` (decision 13). There is no Undo: the
way back is the copy the caller keeps.

**The checks before the call are the cue check's** (`library.md`, *Cues*):
upstream's app's rules, which live in its command layer and interface, not
in its crates, restated with their sources and run by
`LibraryCopy::check_cue_change` on a copy, and by the edit in its writer's
session, on the writer's own connection, so a dry run and the edit answer
the same: a hot cue add on a pad that holds a live hot cue is `pad_taken`
(the crate would put a second cue on the pad); a memory add within 20 ms
of a MEMORY entry is that entry, not called (`matched: true`); a memory add
on a track with ten entries is `memory_full` (decision 12); a memory loop
within 20 ms of a memory loop at both ends is that loop, as a cue point a
point; a loop that does not end after it starts, and a beat length other
than the app's `(n, 1)` and `(1, n)` (`beat_fraction`), are
`invalid_value`; a colour
outside the cue's list (memory 0 to 7; hot the app's picker's sixteen,
decision 14), a comment its one-line field cannot send (a line break, white
space its trim takes off at either end) and a start past the track's end
are `invalid_value`; a pad move of a cue that is not a hot cue and an Active
Loop of a cue that is not a memory loop are `wrong_kind`; a cue or a track
that is not live, and an id the reads cannot address, are `not_found`. A pad
move to the cue's own pad is not called (the app never sends it). Each rule
the crate would write past is pinned (`tests/edit_upstream_pins.rs`).

**A cue is found live before any call.** Four of upstream's calls write the
update counter even when their `UPDATE … WHERE ID = ? AND rb_local_deleted =
0` matches no row (`set_cue_comment`, `delete_cue`, the update of
`set_cue_colour`, and `move_cue`, which is not taken; pinned). The cue
check finds the cue by upstream's own predicate first (`cue_owner`'s
`WHERE ID = ?1 AND rb_local_deleted = 0`), then its track live, then the
cue among the track's live rows: a cue that is not there is `not_found`
with nothing written, the counter included.

Refused before anything is written:

| Reason | When |
|---|---|
| `read_only_mode` | `access` is `ReadOnly`; checked first, nothing is looked at |
| `not_at_rest`, `target_unsafe`, `app_running` | *The target and the write checks*; the first and the last not with the override |
| `not_found` | a track or cue id the reads cannot address (step 3); no live track for an add, or one whose `UUID` is not text (upstream's add refuses it); no live cue; a cue whose track is not live (step 5). Upstream's own `no track <id>` and `no cue <id>` (pinned), should a race let one through, on the terms below |
| `invalid_value` | a letter past `P`, a loop that does not end after it starts, a beat length the app does not make, a colour in neither list, a comment the app never sends (step 3); a colour outside the cue's own list, a start past the track's `Length` and one second, a `Kind` (an Active Loop: also `InMsec`, `OutMsec`) upstream reads as an integer and that is not stored as one, and for a colour, a pad move or an Active Loop a `Kind` stored as an integer outside 0 to 255, which the reads list as a memory cue and upstream's call reads as another kind (step 5; for a colour **a marked departure from upstream's app**, decision 15: the app would write it into `ColorTableIndex`); for a change upstream's call would write, an update number upstream could not take (step 5): no update counter row, or two, a counter or a highest `rb_local_usn` of its `USN_TABLES` (pinned) not stored as an integer, a counter at its highest; for a loop add, a first update number at the highest an `i64` holds (its second transaction could not number the end, after the first wrote the start). Upstream's own `next_usn` would fail there, inside its transaction, before it writes; the check names the column. Upstream's `<kind> is not a cue kind rekordbox uses`, `a loop has to end after it starts`, `a beat loop needs a length`, `<kind> is not a hot cue slot rekordbox has` and `cue colour is outside rekordbox's palette` (pinned) |
| `wrong_kind` | a pad move of a memory cue, the Active Loop or a `Kind` with no pad; an Active Loop of a hot cue or a memory cue point (step 5). Upstream's `a memory cue has no hot cue slot`, `cue <id> is not in a hot cue slot` and `only a memory loop can be the Active Loop` (pinned) |
| `pad_taken` | a hot cue add, a cue point or a loop, on a pad that holds a live hot cue (step 5) |
| `memory_full` | a memory add, a cue point or a loop, no entry within 20 ms, on a track with ten MEMORY entries (step 5) |

The steps, in order. The library does not change before step 7; every
refusal comes before it. From step 7 on, a failure is `failed` with
`library_changed: true`: discard the copy.

1. `access` is read-only: `refused`, `read_only_mode`. Nothing is looked at.
2. The target and the write checks (*The target and the write checks*). No
   share guard: no file is written.
3. What needs no library, the cue check's first part: the track or cue id
   in its own decimal spelling (a cue id also from 1 below 2^32), the
   letter, a loop's ends and beat length, the colour, the comment. Before
   anything is opened for writing.
4. Upstream's `Writer` on the copy, automatic backups off.
5. The cue check, whole, in the writer's session on its own connection:
   what must exist and upstream's app's rules, in the app's order (the pad,
   then the 20 ms match, then the ten). Its answer is the call: a refusal;
   a match (not called); a pad move to the cue's own pad (not called); an
   Active Loop in the state it has (called, as the app calls it); a write,
   with the cues a pad move shifts and the Active Loop a new one clears,
   and the update number upstream will take, which must be one it can
   (else `invalid_value`).
   The track's title, from upstream's details.
6. Before, in the same session: the track's `djmdCue` rows, every column as
   stored, deleted ones too; its live cues as the reads give them (the rows
   read as upstream's index reads them); the track's `UUID`; the update
   counter and the update number upstream's next write takes (its
   `next_usn`, restated as a read); a mark of the other tracks' cue rows
   (their count, live count, highest `rb_local_usn`, and a digest of every
   column of every row); a mark of every other table but `djmdCue` and
   `agentRegistry` (*Read-back*, *Other tables*).
7. The upstream call (the table above). Upstream's refusals told apart by
   their pinned messages, for exactly the track, cue or kind given, are
   `refused` only when the same session reads the track's cue rows and the
   counter as they were; any other refusal is `failed`, `internal`, with
   upstream's message, and any other error is `failed`; both with
   `library_changed: true`. A loop add that fails also names the cue it
   left (*A loop is two transactions*).
8. After, in the same session: the track's rows again.
9. The writer is dropped. No sidecar file of the database may remain; with
   the override, those left are recorded in `overridden_checks` instead.
10. **The read-back**, on a fresh private copy: `quick_check` passes; the
    track's rows read as the session left them, and differ from before
    exactly as upstream's call changes them: each row it writes with only
    the columns it sets changed, its `rb_local_usn` the update number and
    its `updated_at` the call's one new stamp; an add's one new row as
    above, column for column (its id the one upstream gave, its `UUID` new;
    a loop's end, beat length, second update number and second stamp);
    every other row, deleted ones included, as it was; upstream's count of
    the rows it wrote the same. The update counter at the update number
    when a row was written (above the one before; a loop add's the second
    of its two), as it was when none was
    (a match, a pad move to the cue's own pad, an Active Loop in its
    state). The other tracks' cue rows and every other table as they were.
    The track's cues as the reads list them (`LibraryCopy::cues`) are its
    rows read as the index reads them; the cue's entry there is `after`.
    A mismatch is `failed`, `internal`, `library_changed: true`; with no
    call made (a match, a pad move to the cue's own pad) nothing was
    written, and a failure says `library_changed: false`.
11. `edited`.

**A loop is two transactions.** Upstream's `add_beat_loop` commits the
new row (its `add_cue`), then, in a second transaction, the loop's end and
beat length. A failure in the second (an error, or a panic in the call)
leaves a live cue with no end: on a hot pad a hot cue point, in the MEMORY
list a memory cue point. The edit then reads the track's cue rows and the
update counter again in the same session and compares the rows with step
6's. A new row is taken for the loop's start only when it has the shape of
the row upstream's first transaction writes and its second did not finish:
the track's `ContentID`, the `Kind` and `InMsec` asked, `OutMsec` and
`BeatLoopSize` NULL, live, `created_at` equal to `updated_at`, and the
update number step 6 foresaw as its `rb_local_usn`, with the counter at
it. The outcome is then `failed`, `library_changed: true`, with
`partial_cue` naming that cue's id and the message saying so ("the loop's
start was written as cue 4711 on pad C, with no end: the add is partial"),
as a create at an index names the node it left (*Playlists*). Any other
new row (another program's, written while the write checks were
overridden) is listed in the message as a new row not known to be the
loop's start, and gives no `partial_cue`; so do no new row (the first
transaction failed: "holds no new cue") and a read that fails, each said
in the message. Discard the copy. Upstream's own refusals of a loop add (an end at or before the
start, a beat length with a zero half; then `add_cue`'s) come before its
first transaction; the edit refuses each first anyway.

Every upstream call is guarded: a panic in one is `failed` (`internal`),
with `library_changed` as that step knows it. A panic anywhere else is
caught too, as `failed` with `library_changed: true`. Nothing unwinds out of
`edit_cue`. Several changes on one copy follow *Several edits on one copy*:
a refusal about a cue or a track (`not_found`, `invalid_value`,
`wrong_kind`, `pad_taken`, `memory_full`) lets the next be tried.

The outcome (`json-shape.md`, *Cue outcome*) gives the track (`{ id, title
}`), the cue (the one added, the entry a memory add matched, the one
edited), `changed`, `matched` (a memory add, a cue point or a loop), `rows`, the cue `before` and
`after` as the reads give it (`null` before an add and after a delete),
`shifted` (a pad move: each other hot cue moved, `{ cue, from, to }`) and
`active_loop_cleared` (an Active Loop change: the cue cleared, or `null`;
should a track hold several Active Loops, which rekordbox never makes,
upstream clears each and `rows` counts them, but this names the first by
id). An empty comment on a cue whose `Comment` is NULL writes `''`: a
change. A comment may hold any character the app's field keeps, a NUL
included; the read-back compares it byte for byte.

| Change | Called | `changed` | The rows |
|---|---|---|---|
| A memory add within 20 ms of an entry | no | `false`, `matched: true` | nothing written |
| Any other add | yes | `true` | one new row |
| A pad move to its own pad | no | `false` | nothing written |
| A colour or a comment the cue holds already | yes, as the app calls it | `false` | written again |
| An Active Loop set to the state it has | yes, as the app calls it | `false` | nothing written (upstream) |
| A delete | yes | `true` | tombstoned |

### What a cue edit may change

| Change | May change | Must not change |
|---|---|---|
| `Add`, `AddLoop` | one new `djmdCue` row of the track (a loop's written twice: its start, then its end); `agentRegistry.localUpdateCount` (a loop's twice) | the track's other cue rows; other tracks' cues; every other table (the hot cue banks included); the share folder, the analysis files, every audio file |
| `Pad` | `Kind`, `rb_local_usn`, `updated_at` of the cue and of the hot cues between the two pads; the counter (nothing for its own pad) | as above |
| `Color` | the cue's `Color` (memory) or `ColorTableIndex` (hot), `rb_local_usn`, `updated_at`; the counter | as above |
| `Comment` | the cue's `Comment`, `rb_local_usn`, `updated_at`; the counter | as above |
| `ActiveLoop` | `Kind`, `rb_local_usn`, `updated_at` of the cue and, turning one on, of the track's previous Active Loop; the counter (nothing for the state it has) | as above |
| `Delete` | the cue's `rb_local_deleted`, `rb_local_usn`, `updated_at`; the counter | as above |

Besides the target, a cue edit writes only the library reads' private
temporary copy (the read-back's), under the system's temp directory, and
removes it when it is done.

## Read-back

Each write's read-back first lists the library's folder through the same
narrowed listing as the write checks (*The target and the write checks*):
it asks whether this database's writer closed cleanly, so only the
database's own sidecar files count. Without the override a sidecar file
there is a failure (`failed`, `library_changed: true`). With it the files
are recorded in `overridden_checks`, not a failure: a program that holds
the file keeps its `-wal` and `-shm` after the SDK's writer closes.
`quick_check` and the read-back of the rows run as they do without it, on
a private copy that includes the `-wal`.

### Other tables

`edit_track`, `edit_my_tags`, `reload_tags`, `delete_tracks` and
`edit_cue` also check that **no other table moved**. Before upstream's call, in the writer's session, the SDK
takes a mark of every table of the library but SQLite's own and the tables
that call is expected to change (named at each write's step 9): the
table's row count and, where it has the column, its highest
`rb_local_usn`. The read-back takes the marks again on the reopened copy
and compares them. Upstream stamps every row it writes with an update
number above the counter's, so a row added to, removed from or written in
another table shows; a table that is new or gone shows too. A table that
moved is `failed`, `internal`, `library_changed: true`, and the message
names it.

The check is one pass over each table, not a comparison of its rows: a row
rewritten with the update number it had, in a table whose count stays, is
not seen. What each write changes in its own tables is checked row by row,
above. `edit_playlist` checks its own tables its own way (*Playlists*).

### The reads

Read-only, always through private copies:

- `LibraryCopy::row_snapshot(id)`: the raw columns the details do not show
  (`FolderPath`, `FileNameL`, `rb_file_id`, `UUID`, `Analysed`,
  `AnalysisDataPath`, `ContentLink`, `AnalysisUpdated`, `TrackInfoUpdated`,
  `KeyID` and the key's name, `ImagePath`).
- `summarize_analysis(share, analysis_data_path)`: each of `.DAT`, `.EXT`,
  `.2EX` (present, size, sections in order, `PPTH`), the grid (beats, first
  beat, its tempo), the entries of each waveform section, and whether
  rekordbox's `.3EX` is there. An analysis path with `..`, `.` or a
  backslash is refused.
- `LibraryCopy::track(id)`: the details, as for any track.
- `LibraryCopy::track_my_tag_ids(id)`: the ids of the track's live My Tag
  memberships, the ones the details do not name included (`library.md`,
  *Lists for an edit form*).
- `LibraryCopy::quick_check()`: SQLite's `quick_check` on the fresh copy,
  `["ok"]` when it finds nothing wrong; public, with what it does and does
  not check, in `library.md` (*Library check*).
- Doc-hidden, for the acceptance tooling: `LibraryCopy::tables()` (every
  table's columns and rows as text, in key order).

## Write sites

Every write of the edit surface to the target is in these files, built
only with `write`: `library/edit/add.rs` (upstream's `Writer` and the
reviewed statements above), `library/edit/anlz_write.rs` (the analysis
folders and files), `library/edit/track_edit.rs` (upstream's `Writer` and
its field edit calls; no SQL of its own), `library/edit/my_tags.rs`
(upstream's `Writer` and its My Tag call; no SQL of its own),
`library/edit/reload.rs` (upstream's `Writer` and its Reload Tag call; no
SQL of its own), `library/edit/delete.rs` (upstream's `Writer` and its
removal; no SQL of its own), `library/edit/playlist.rs` (upstream's
`Writer` and its playlist calls; no SQL of its own) and
`library/edit/cue.rs` (upstream's `Writer` and its cue calls; no SQL of its
own, no file). `track_edit.rs`'s artwork call writes
files into the copy's share folder, inside upstream's
`set_artwork_with_undo` (as an add's import files a cover), after the
share guard; `library/edit/artwork.rs` writes the private copy of the
checked image (a new file in a mode-0700 temp folder of its own, removed
when the call returns) and otherwise only lists, stats and reads the
share. `reload.rs`'s call may file a track's cover in the share, inside
upstream's `reload_tags_with_undo`, after the share guard; it reads the
audio file and never writes it. The shared target guard
(`library/edit/target.rs`) is built only with `write` and writes nothing;
the folder listing it shares with the in-use read (`library/in_use.rs`) is
built with `rekordbox` and only lists, and the process check
(`library/apps.rs`, `rekordbox`) only reads the process list.
The private temporary copies are the library reads' own (`library/open.rs`,
allowlisted with them). Each site is a `[write]` entry of
`scripts/write-surface-allowlist.txt`; the check fails if any of them
could be built without the feature (README, *Merge gate*). Upstream's `durable` helpers are not used for the files, so
the guard sees each write.

## Test copies

Whether rekordbox accepts a track added this way is proved on test copies
only, and the edits, My Tag and playlist changes, artwork edits, reloads,
cue edits and deletes are proved on them too. **Nothing here reads or writes the live library or its share
folder.** The only library read is the golden tests' frozen copy (the file
`RBX_GOLDEN_MASTER_DB` names), and only to take a base; every add, edit,
playlist change, artwork edit, reload, cue edit and delete writes a working copy,
the images an artwork edit is given are the working copy's own, and a
reload reads only the audio files `reload.sh` writes into the working copy. The fixture bases (below)
read no library at all. The plans are `plans/add-track.md`,
`plans/edit-delete-tracks.md` and `plans/more-edits.md`.

### The dev tool: `tools/rbx-addtrack`

Never published; the one workspace tool built with `write`
(`scripts/check-write-api.sh` checks it). Its own code reads no
environment variable: every input is a flag. Rust's standard library reads
`TMPDIR` (the private copies), and upstream's installed-library detection
reads `HOME`, `RBXPORT_OPTIONS` and `RBXPORT_TEST`; under the scripts'
`env -i` on Linux those checks cannot fire, so the live library is guarded
by the protected list and Landlock, not by them. JSON on stdout; exit 0
yes, 1 no (a refusal, a check that failed), 2 an error, 30 usage.

| Command | Does | Writes |
|---|---|---|
| `source-check --db <file> --settle-secs N --partial-suffixes <a:b or none>` | whether a file may be a base's source: the folder listed before any stat; a `-journal` or a non-empty `-wal` refused, an empty `-wal` and a `-shm` reported; rekordbox's other library files, a `share` folder, another database's companions and partial files (by suffix) refused; the file's and the folder's ctime older than the settle time; the installed library refused; a stat snapshot (size, mtime, ctime, inode, device, links) of the file, the folder and the companions; the SHA-256 | nothing |
| `quick-check --db <file>` | `LibraryCopy::quick_check` and the track count | its private temp copy |
| `add --db <file> [--path-map <pairs>] [--row-only] [--preset ...] <local path>...` | `add_track` per path, with `AccessMode::ReadWrite`; stops at a failure that changed the library | the target |
| `edit --db <file> --id <id> --set <field=value>... [--path-map <pairs>]` | `edit_track` per `--set`, in order, on the track `--id`, with `AccessMode::ReadWrite`. A `--set` names a field by its `snake_case` name (any other name is a usage error; `analysis_lock` and `artwork` are two) and its value is everything after the first `=`, which may be empty (`artwork=<absolute image path>` sets the artwork, `artwork=` clears it; the image path is never mapped). As *Several edits on one copy* says: a refusal about the track or the value (`not_found`, `invalid_value`) lets the next be tried; a refusal about the copy and any failure stop it. Exit 0 every edit done (changed or not), 1 one refused, 2 one failed | the target |
| `my-tags --db <file> --id <id> --op replace\|add\|remove [--path-map <pairs>] <tag id>...` | one `edit_my_tags` call on the track `--id`, with `AccessMode::ReadWrite`: the operation and the tag ids as given (none is a call too: a replace with none clears the track's tags, an add or a remove with none writes nothing). Exit 0 edited (changed or not), 1 refused, 2 failed | the target |
| `my-tags --db <file> --list` | the My Tag catalog (`LibraryCopy::my_tags`): each category with its tags, in their order | its private temp copy |
| `playlist --db <file> create --name <name> [--parent <id>] [--folder] [--at <index>]`, `rename --id <id> --name <name>`, `delete --id <id>`, `add --id <id> [--allow-duplicates] <track id>...`, `remove --id <id> <track id>...`, `reorder --id <id> <track id>...` | one `edit_playlist` call, with `AccessMode::ReadWrite`: the `PlaylistChange` the operation names (`--at` counts from 0 among the parent's children, as the SDK counts it; no `--parent` is the top of the tree). A flag another operation takes is a usage error. Exit 0 edited (changed or not), 1 refused, 2 failed | the target |
| `playlist --db <file> list` | the playlist tree (`LibraryCopy::playlists`), each playlist with its tracks in order | its private temp copy |
| `delete --db <file> [--path-map <pairs>] <id>...` | one `delete_tracks` call with every id, with `AccessMode::ReadWrite`. Exit 0 every id removed, 1 an id not found or a refusal, 2 a failure | the target |
| `write-key --work <dir> --file <audio> --key <key>`, `read-key --file <audio>` | the SDK's `write_key` (with `AccessMode::ReadWrite`; `--key` may be empty) and `read_key`, so `edit.sh` writes the key tag as rb does. `write-key` writes only a file under a working copy's `audio/`: unless `<dir>` holds a `.rbx-work` file and the file's canonical path (every symlink resolved) is under `<dir>/audio/` (a plain folder), it refuses (exit 1) before the SDK is called. Then exit 0 written or passed over (`unsupported`, `read_only`), 1 refused, 2 failed. `read-key` reads any file | the audio file given (`write-key` only; upstream's new file renamed over it) |
| `keys --db <file>` | the `djmdKey` rows, the live tracks on each, the library's notation, and for each of the 24 keys the name it gets in this library and the row that holds it | its private temp copy |
| `readback --db <file> <id>...` | the track's details, `row_snapshot`, `summarize_analysis`, its cues (`cues`, as `LibraryCopy::cues` lists them; `cues_error` when that read fails); for a track whose details give an `artwork_path`, `artwork`: the folder that holds the file and, when it is a plain folder in the copy's share (`present`), each entry of it in name order, a regular file with its size and SHA-256 and, for a JPEG or PNG name, the width and height `check_artwork_image` reads. Nothing is followed | its private temp copy |
| `diff --db <a> --against <b>` | every table, rows matched by `ID` (or the first column) and compared over the columns both sides have (a column only one side has is listed, not compared; a changed row is listed with the columns that differ and the whole row as `--db` holds it), the analysis files (`.DAT`, `.EXT`, `.2EX`, `.3EX`, byte for byte and parsed) of every live track whose `.DAT` is in either share folder, and (`artwork`) the tree of each share's `PIONEER/Artwork`: every entry but folders by share-relative path, a file by its size and SHA-256, a link by its target (never followed), as `added` (in `<a>` only), `removed` and `changed` | its private temp copies |
| `reload-tags --db <file> --id <id> [--path-map <pairs>]` | one `reload_tags` call on the track `--id`, with `AccessMode::ReadWrite` (*Reload Tag*): the file read is the stored path as the library resolves it here, never the map's; `--path-map` only names the local path in the outcome and in a `file_unreachable` refusal. Exit 0 reloaded (changed or not), 1 refused, 2 failed | the target (and, for a track with no artwork, its share folder); the audio file is only read |
| `cues --db <file> --id <id>`, `cues --db <file> --cue <id>` | the track's cues (`LibraryCopy::cues`), with their ids: exit 0 read, 1 no live track has the id, 2 a read that failed; or one cue with its track's id (`LibraryCopy::cue`): exit 0 read, 1 no live cue of a live track has the id (`track` and `info` null) | its private temp copy |
| `cue --db <file> add --id <track> --pad memory\|<A-P> --at <ms>`, `loop --id <track> --pad memory\|<A-P> --in <ms> --out <ms> [--beats <n\|a/b>]`, `pad --cue <id> --pad <A-P>`, `color --cue <id> --color <value>\|none`, `comment --cue <id> --comment <text>`, `active-loop --cue <id> --state on\|off`, `delete --cue <id>` | one `edit_cue` call, with `AccessMode::ReadWrite`: the `CueChange` the operation names (*Cues*). Every input is a flag; a value the SDK refuses (a letter past `P`, a colour outside the cue's list, a comment with a line break) is passed to it as given, so the refusal is the SDK's (a beat length `n` is `(n, 1)`, `a/b` is `(a, b)`, a pair other than `(n, 1)` and `(1, n)` included). A flag another operation takes is a usage error. Exit 0 edited (changed or not, a memory add matched), 1 refused, 2 failed | the target |
| `cue-survey --db <file>` | every live track with live `djmdCue` rows: its cues read (`LibraryCopy::cues`) and compared with its rows as stored (`Kind` as the kind, pad and Active Loop, `InMsec`, `OutMsec` above 0 as the end, `Color` 0 to 7 for a memory cue and `ColorTableIndex` but 0 for a hot one, `Comment`), each difference listed; the counts (tracks, cues, hot, memory, loops, cues the index cannot address); the tracks whose live hot cues share a pad; and `unknown_cue_id`, the first id from 2^32 - 1 down that no `djmdCue` row has, live or not; and `hot_cue_colors`, the app's hot cue picker (`hot_cue_colors()`). Exit 0 once read, whatever it found | its private temp copy |
| `artwork-check --image <file>` | the SDK's image check, `check_artwork_image` (*Artwork*): exit 0 taken, with its facts (format, size, SHA-256, width, height), 1 refused, with its reason and message. The path is given to the SDK as it is (a relative one is refused) | nothing |
| `share-check --db <file>` | the SDK's share guard, `share_check` (*The target and the write checks*): exit 0 a share an artwork set may write into, 1 `share_missing` or `target_unsafe`, with its message. Opens no database | nothing |
| `fixture --dir <empty folder> [--shape empty\|default]` | a fixture library (*The fixture bases*): upstream's fixture builder with no tracks (`empty`, the default) or its default shape (`default`), then `quick_check`, the counts and the track ids through a private copy; the folder must exist, be a plain folder (not a link) and be empty | in that folder only: `master.db`, `share/PIONEER/USBANLZ/` (empty), `fixture.passphrase`, `fixture.json`, each new; and its private temp copy |

`--passphrase-file <file>` (the commands that open a library) gives a
passphrase other than rekordbox's own: the fixture libraries' in the tests,
and a fixture base's `fixture.passphrase`.

### The scripts: `scripts/testcopy/`

Bash, with Python's standard library for the generated audio and the JSON
(`lib/tc.py`). Each script validates its inputs, then re-runs itself inside
the sandbox (`lib/sandbox.sh`):

1. It fails closed (exit 30) when `setpriv` has no `--landlock-access`, when
   Landlock is not available, when the test-copy root does not exist (make
   it once), when `RBX_TESTCOPY_PROTECTED` is unset or empty, holds a
   newline, or has an entry that is empty, not absolute or missing, when
   the root is `/` or inside a
   protected folder or one is inside the root, or when the root's parent is
   not writable by this user (the self-test below would prove nothing).
2. The root and every protected entry are canonicalised (`realpath -e`).
3. It re-runs under `env -i` with only `PATH`, `LANG`, `TMPDIR` (a new
   folder under `<root>/tmp/`), `XDG_CONFIG_HOME` (an empty folder there),
   the root, the protected list, the sandbox flag and the values the script
   needs, through
   `setpriv --landlock-access fs:W --landlock-rule path-beneath:W:<root> --landlock-rule path-beneath:write-file:/dev/null`,
   where `W` is every write right (`write-file`, `remove-file`, `remove-dir`,
   `make-reg`, `make-dir`, `make-sym`, `make-char`, `make-block`,
   `make-sock`, `make-fifo`, `refer`, `truncate`). Writes anywhere else fail
   in the kernel, whatever the code does. The run's temp folder is removed
   when it ends.
4. Inside, the sandbox flag alone proves nothing, so everything is checked
   again (exit 30): the root (canonical, not `/`), the protected list (no
   newline; each entry absolute and canonical), `TMPDIR` (this run's own
   folder under `<root>/tmp/`), `no_new_privs` (set by `setpriv` before
   Landlock), and that this user can write the root's parent (`access(2)`,
   which Landlock does not mediate). Then the self-test: a file written in
   the root's temp folder works; a file or a folder made in the root's
   parent must be denied, or the script removes it and exits 30. So a script
   started with the sandbox flag set by hand, or under a `setpriv` that
   ignores Landlock, stops.
5. Every target goes through `tc_inside_root`: `realpath`, then a walk up
   the parents comparing (device, inode) with the root's, so a symlink out
   of the root fails; then the protected list, the same way. A working
   copy's parts (`library/`, its `master.db` and `share/`, `audio/`,
   `images/`, `reports/`, `returned/`, `outbox/`, `snapshots/`, `trap/`,
   `usb/`) must also resolve to
   themselves, so none of them can be a link to another library, even
   inside the root.
6. A folder a script makes is one that did not exist; on failure it removes
   only what it made, newest first. Only `discard-work.sh` removes a folder
   it did not make in the same run.

Landlock confines what is created, written, renamed and removed, not
metadata: `chmod`, `chown`, utimes and extended attributes are not mediated
by the kernel here. The scripts change modes only on paths that passed
`tc_inside_root` and that they made (a base's files after the one-link
check; `discard-work.sh` only folders), and the end-to-end test's mode and
ctime snapshots would catch a change outside the root.

The tool is always called with `env -i` and only `PATH`, `LANG`, `TMPDIR`
and the empty `XDG_CONFIG_HOME`: no `RB_*` or `RBX_*` variable reaches it,
and every path is a flag. Its `usb-*` commands (`usb.sh`) also get `HOME`,
with `XDG_CONFIG_HOME` under it, an empty folder of the run's own
(`<root>/tmp/<run>/tmp/home`, `tc_tool_home`): upstream's export copies the
DJ's settings from the rekordbox settings folder under them, and the SDK
refuses the home folder and every folder above it as an export's target.
The folder must still be empty after each call; one that cannot be listed
stops the run, never counted as empty.

```
<root>/                          RBX_TESTCOPY_DIR
  bases/<name>/                  read-only (chmod a-w), never written after it is taken
    master.db                    no -wal, -shm or -journal, ever
    base.json                    the source as given, its stat snapshot, SHA-256, time (UTC), commit, track count
                                 (a fixture base: "fixture": true, its shape, no source, the tool's record as made_by)
    SHA256SUMS
    fixture.json, fixture.passphrase, share/PIONEER/USBANLZ/   a fixture base only
  work/<base>-<UTC stamp>[-<label>]/
    .rbx-work                    the marker: base, base digest, fixture (0 | 1), state (ready | adding | editing |
                                 playlisting | artworking | reloading | cueing | exporting | deleting), master.db
                                 SHA-256, adds, edits, deletes, playlists, artworks, reloads, cues, usb_exports
    fixture.passphrase           a fixture base's working copy only
    library/master.db            a copy of the base
    library/share/               new analysis and artwork files only
    snapshots/edit-<step>/, snapshots/playlist-<step>/, snapshots/artwork-<step>/, snapshots/reload-<step>/,
    snapshots/cue-<step>/,
    snapshots/delete-<step>/     library/ (master.db and share/) before each edit.sh, playlist.sh, artwork.sh,
                                 reload.sh, cues.sh or delete.sh step
    audio/reload/                reload.sh's two AIFF files, added with no path map; only read after that
    audio/usb/                   usb.sh's click tracks, added with no path map (one moved away and back in its
                                 missing-audio step)
    usb/                         a plain folder (new-work.sh): what usb.sh exports to, empty until then
    images/                      the artwork set's images (new-work.sh), only ever read after that
    trap/                        the empty folder artwork.sh's link in the share points at
    audio/  outbox/  returned/  reports/
  sticks/<name>/                 read-only (chmod a-w), never written after it is taken (take-stick.sh)
    folder/                      a copy of a stick's folder, hidden files and times kept
    stick.json                   the folder as given, its listing (each file's size, time, SHA-256), time (UTC), commit
    SHA256SUMS
  tmp/<run>/                     each run's private TMPDIR, empty config folder and, for the usb-* commands, empty home
```

Names and labels match `[A-Za-z0-9._-]+` and are not `.` or `..`. Folders
are 0700 and files 0600 (bases read-only): bases and working copies hold the
whole library, personal data (a fixture base holds none). Discard them when
done.

| Script | Does |
|---|---|
| `take-base.sh --db <copy> --name <name> --tool <path> [--settle-secs N]` | From the frozen copy only, on purpose. The source must not be inside a protected folder; `source-check` before, `cp --reflink=auto` of `master.db` alone (plain `cp` where GNU cp lacks it; an empty `-wal` and a `-shm` beside the source are reported and never copied), `source-check` after: the stat snapshots and SHA-256 equal, and the copy's SHA-256 the source's. `quick-check` of the copy alone. One hard link per file (before the `chmod`), then `base.json`, `SHA256SUMS`, `chmod -R a-w`. Prints the base's path. Needs `RBX_TESTCOPY_PARTIAL_SUFFIXES`. |
| `make-fixture-base.sh --name <name> --tool <path> [--shape empty\|default]` | A fixture base (below), of the shape given (`empty` by default): the tool's `fixture` in a staging folder in the run's temp folder; the folder must hold exactly the tool's files, and its record the shape asked for; they are copied into the new base, `quick-check` of the copy (the track count the record gives; none for `empty`), then frozen as `take-base.sh` freezes. Refuses a name that exists. Prints the base's path. |
| `new-work.sh --base <name> [--label <label>]` | Verifies the base (`sha256sum -c`, read-only, one link per file), makes the working copy, copies `master.db`, makes `library/share/PIONEER/USBANLZ`, fills `images/` (the artwork set's images, below), makes an empty `usb/`, writes `.rbx-work` (`ready`, no adds, edits, deletes, playlist changes, artwork edits, reloads, cue edits or exports). From a fixture base (its `base.json` says so, and its `SHA256SUMS` must cover `fixture.passphrase`) it also copies `fixture.passphrase` and marks `fixture=1`. Prints only the working copy's path. |
| `add.sh --work <dir> --tool <path> --library-prefix <prefix> [--audio <file>]...` | Once per working copy, which must be `ready` with its recorded SHA-256. Generates the audio into `audio/` (below); maps `<prefix>=<work>/audio`, so each stored path is under a test folder on the rekordbox machine, never the music folders; marks `adding` before each add and `ready` after it (a refusal must leave the SHA-256 unchanged; anything else leaves `adding`, and the next run refuses: discard and start again); checks every outcome; reads every added track back; writes `reports/accept-report.json` and `reports/accept-summary.txt`. Exit 1 on any mismatch. |
| `edit.sh --work <dir> --tool <path>` | Once per working copy, after a passing `add.sh`; it must be `ready` with its recorded SHA-256. The edit set (below), one step at a time: before each, `library/` is copied to `snapshots/edit-<step>/`; the step's `edit` (or, for a My Tag step, `my-tags`) runs with the copy marked `editing`, then `ready` with the new SHA-256 (a refusal must leave the SHA-256 unchanged; anything else leaves `editing`, and the next run of any script refuses); then the tool's `quick-check` (the copy reopened and decrypted), its `diff` against the snapshot, which must show only what *What an edit may change* (or *What a My Tag edit may change*) allows and every change the outcomes report, the SHA-256 of every file under `library/share/` before and after (unchanged), and the `readback` of the track, which must show each edited field (the lock as `analysis.locked`, the My Tags as `my_tags`) as the outcome's `after`. The id it takes as unknown is read back first and must be no track; the My Tag steps take their tag ids from `my-tags --list`. The in-use case's `master.db-journal` is removed however the run ends. Writes `reports/edit-report.json` and `reports/edit-report.txt`. Exit 1 on any mismatch. |
| `playlist.sh --work <dir> --tool <path> <track id> <track id>...` | Once per working copy; it must be `ready` with its recorded SHA-256. The track ids (two or more, each a live track, read back first; the id it takes as unknown must be no track) are the tracks the set adds. The playlist set (below), one step at a time: before each, `library/` is copied to `snapshots/playlist-<step>/` and the tree is read (`playlist list`); the step's `playlist` call runs with the copy marked `playlisting`, then `ready` (with the new SHA-256 when the outcome's `rows` is above 0; a refusal or a change that writes no row must leave the SHA-256 unchanged; anything else leaves `playlisting`, and the next run of any script refuses); then `quick-check`, the `diff` against the snapshot, which must show only what *What a playlist edit may change* allows and exactly the rows the outcome reports (`rows`; each new or renumbered entry at its place; a delete's nodes and entries tombstoned), the tree read again, which must show the change, the share folder by SHA-256 (unchanged), and the `readback` of the tracks given, which stay in the collection. The steps after the creates name the nodes those made, from their outcomes. The in-use case's `master.db-journal` is removed however the run ends. The audio under `audio/` must not change. Writes `reports/playlist-report.json` and `reports/playlist-report.txt`. Exit 1 on any mismatch. |
| `artwork.sh --work <dir> --tool <path> [--base-track <id>]` | Once per working copy, after a passing `add.sh`; it must be `ready` with its recorded SHA-256. First `artwork-check` on each image of `images/` (and on a relative and a missing path): each taken with the facts it was made with, or refused for the reason the set expects; and `share-check`, which must pass. The tracks it edits are read back first: an analysed added WAV, which must show no artwork, and the base track (`--base-track`; a fixture base's first track by default; on a copy base without it, the key track). The artwork set (below), one step at a time: before each, `library/` is copied to `snapshots/artwork-<step>/` and the track read back; the step's `edit --set artwork=...` runs with the copy marked `artworking`, then `ready` (with the new SHA-256 when an edit changed the track; a refusal, or a clear of a track without artwork, must leave the SHA-256 unchanged; anything else leaves `artworking`, and the next run of any script refuses); then `quick-check`, the `diff` against the snapshot, which must show only what *What an edit may change* allows for `artwork` (the row's `ImagePath`, `rb_local_usn` and `updated_at`, the counter, and for a set exactly the three files of the outcome's `artwork_files` in the artwork tree), the `readback` of the track (its `artwork_path` the outcome's `after`; for a set the folder holds `artwork.<ext>` at the image's size and SHA-256 and width and height, `artwork_m.jpg` at 240×240 and `artwork_s.jpg` at 80×80), and the SHA-256 of every file under `library/share/` (every one as it was, and for a set the three new ones) and under `images/` (unchanged; a link and the FIFO by their kind, never opened). The in-use case's `master.db-journal` and the trap's link in the share are removed however the run ends. `images/` is made here for a working copy made before `new-work.sh` made it. The audio under `audio/` must not change. Writes `reports/artwork-report.json` and `reports/artwork-report.txt`. Exit 1 on any mismatch. |
| `reload.sh --work <dir> --tool <path> <track id>...` | Once per working copy; it must be `ready` with its recorded SHA-256. The track ids (one or more, each a live track, read back first; the id it takes as unknown must be no track) are tracks whose files are not here: an `add.sh` track (stored under its library prefix) or a base track. Reload Tag reads the stored path only, so the script makes its own two tracks: from the library's keys (`keys`), `lib/tc.py` writes two AIFF files into `audio/reload/` (the reload track and the key track, below), and the tool's `add` adds each with `--row-only` and no path map (marked `adding`, then `ready`; `adds` counts them), so each stored path is its local path, which the set checks. From before the first reload to after the last, an inotify watch on `audio/reload/` (`tc.py watch`, through the C library with `ctypes`) must see no write; it is stopped however the run ends. The reload set (below), one step at a time: a step's edits first (with the tool's `edit`, each changing the track; `edits` counts them); then `library/` is copied to `snapshots/reload-<step>/`; the step's `reload-tags` runs with the copy marked `reloading`, with `add.sh`'s library prefix as the path map when `add.sh` ran, then `ready` (with the new SHA-256 for a reload, which always writes the row: `reloads` counts it; a refusal must leave the SHA-256 unchanged; anything else leaves `reloading`, and the next run of any script refuses); then `quick-check`, the `diff` against the snapshot, which must show only what *What a reload may change* allows: the track's row (the reload set, `rb_local_usn` and `updated_at`, and exactly the columns of the outcome's `changes`, as stored before and after), the counter, new lookup rows exactly the outcome's `new_rows`, and for a cover filed (`written`) exactly its three files in the artwork tree; the `readback` of the track, whose title, artist, album, genre, comment and key are its file's tags; the share folder by SHA-256 (unchanged but for a cover filed); and each reload file's size, modification and change times, inode and SHA-256 (unchanged). The in-use case's `master.db-journal` is removed however the run ends. The audio under `audio/` must not change. Writes `reports/reload-report.json` and `reports/reload-report.txt` (with the watch's events). Exit 1 on any mismatch. |
| `cues.sh --work <dir> --tool <path> [<track id>]` | Once per working copy; it must be `ready` with its recorded SHA-256. The track is the one given, or the analysed WAV `add.sh` added (as `edit.sh` picks it); it is read back first and must be a live track with five free hot cue pads and room in its MEMORY list. First `cue-survey` (`reports/cue-survey-before.json`): on a copy of a real library, the rows rekordbox wrote, where they read otherwise than stored, and the tracks whose live hot cues share a pad (which says how often a pad move shifts two cues of one pad); reported, not checked, and a read only; it also gives the cue id the set takes as unknown and the hot cue picker the set takes its colours from. The cue set (below), one step at a time: before each, `library/` is copied to `snapshots/cue-<step>/` and the track's cues are read (`cues`); the step's `cue` call runs with the copy marked `cueing`, then `ready` (with the new SHA-256 when the outcome's `rows` is above 0, `cues` counting it; a refusal, a match or a change that writes no row must leave the SHA-256 unchanged; anything else leaves `cueing`, and the next run of any script refuses); then `quick-check`, the `diff` against the snapshot, which must show only what *What a cue edit may change* allows: only the track's `djmdCue` rows, an add's one new row with the columns upstream's `add_cue` writes (a loop's also its end and `BeatLoopSize`), a pad move's cue and the cues it shifted in `Kind` alone, a colour's or a comment's one column (none when it stayed), an Active Loop's `Kind`s, a delete's tombstone, each with its bookkeeping, `rows` rows in all, and the counter; the cues read again, which must be the cues before as the change leaves them (computed from the cues before, so a track with cues of its own meets the same check: an add's new cue, a pad move's shifts, which must be the outcome's `shifted`, the Active Loop cleared, which must be its `active_loop_cleared`), the outcome's `before` and `after` as read; the share folder by SHA-256 (unchanged); the `readback` of the track, whose cues are the ones read, and the cue the outcome names read on its own (`cues --cue`), which must be the list's (none for a cue deleted or never there); a hot colour reads as the picker names and paints it. The steps after an add name the cue it made, from its outcome. The in-use case's `master.db-journal` is removed however the run ends. After the set, `cue-survey` again (`reports/cue-survey-after.json`): the track must read as its rows say. The audio under `audio/` must not change. Writes `reports/cue-report.json` and `reports/cue-report.txt` (with the survey's counts). Exit 1 on any mismatch. |
| `usb.sh --work <dir> --tool <path> [--stick <name>]` | Once per working copy; it must be `ready` with its recorded SHA-256, and its `usb/` empty. An export reads each track's audio from its stored path, which no base track and no `add.sh` track has here, so the script makes its own: `lib/tc.py` writes eight 10-second click tracks into `audio/usb/`, and the tool's `add` adds each, analysed, with no path map (marked `adding`, then `ready`; `adds` counts them), so each stored path is its local path; then its `playlist` makes `rbx-usb Folder` with `rbx-usb First` (tracks 1, 2, 3) and `rbx-usb Second` (2, 4) in it, and `rbx-usb Third` (6) and `rbx-usb Fourth` (7, 8) at the top (marked `playlisting`; `playlists` counts them). The USB set (below), one step at a time: before and after each, `usb/` is listed (`usb-list`: every entry, nothing followed, a file by its size, time and SHA-256), and after each the copy's `master.db` SHA-256 must be the recorded one: an export only reads the library. Each export runs with the copy marked `exporting`, then `ready` (`usb_exports` counts it; an export that changes `master.db` leaves `exporting`, and the next run of any script refuses); every `usb-*` call has an empty `HOME` of the run's own (above). Each step's answers are checked against what the step must do (`lib/tc.py check-usb`): the outcomes, the read-back of each export (no problem, the source unchanged, no leftover), `usb-show`, `usb-verify` and the dry run where the step runs them, the audio files on the folder, and `usb/` as it was for an export with nothing to do, a cancel and a refusal (a folder by its presence, as an export makes and removes its stage in it; anything else by type, size, time and SHA-256). The audio under `audio/` and the files under `library/share/` must not change during the steps. With `--stick <name>`, `usb/` starts as a copy of `<root>/sticks/<name>/folder/` (verified against its `SHA256SUMS` first, made writable in `usb/`) and steps 1 to 5 run on it, each export allowed to be refused only as upstream refuses a folder as it is (`conflict`). Writes `reports/usb-report.json` (with the `djmdKey` rows the adds made) and `reports/usb-report.txt`. Exit 1 on any mismatch. |
| `take-stick.sh --from <folder> --name <name>` | The operator's tool, run on a stick they chose (its mount point, or a folder copied from it); never run by a test against a real device. Mount the stick read-only first (`mount -o ro`, or `udisksctl mount -b <device> -o ro`): a stick mounted read-write, vfat above all, gets its access times written as it is read. The folder is listed (nothing followed: each file's size, time and SHA-256; a link, a FIFO or a device in it is refused before anything is copied), copied whole into `<root>/sticks/<name>/folder/` (`cp --reflink=auto`, hidden files and times kept: `PIONEER` may be `.PIONEER`), listed again and the copy listed: the three must be equal, or the stick changed while it was copied. Then `stick.json`, `SHA256SUMS` of every file, one hard link per file, and `chmod -R a-w`. Refuses, before anything is listed: a name that exists, a folder in a protected one or holding one, a folder holding the root, a folder with no `PIONEER` or `.PIONEER` folder at its top (not a stick's export), and a folder larger than the free space under the root. The folder given is only read. Prints the copy's path. A stick's copy holds the DJ's library as exported (personal data): remove it when done (`chmod -R u+w`, then `rm -rf`). |
| `delete.sh --work <dir> --tool <path> <id>...` | Once per working copy; it must be `ready` with its recorded SHA-256. Three steps, each with `library/` copied to `snapshots/delete-<step>/` first and the copy marked `deleting` during the call: the in-use case (below); the delete of the ids given, which must remove each, tombstone every playlist entry of it and renumber only the other entries of its playlists, each one number up for every removed entry before it (the diff against the snapshot shows only what *What a delete may change* allows; `rows` is the tracks plus their entries; no id reads back; the share folder is unchanged byte for byte); then the same ids again, every one `not_found` with the SHA-256 unchanged. After each, `quick-check`, the diff and the read-back. The audio under `audio/` must not change. Writes `reports/delete-report.json` and `reports/delete-report.txt`. Exit 1 on any mismatch. |
| `pack.sh --work <dir>` | Builds `outbox/` from an accepted working copy (never from a base, and never from a fixture base's working copy: `fixture=1` in `.rbx-work`, a base whose `base.json` says `fixture`, or a `fixture.passphrase` in the working copy is refused, exit 1): `library/master.db`, `library/share/`, `audio/` laid out by each added track's stored path (refused files left out), `usb/` when the working copy's `usb/` holds anything (copied whole, hidden files and times kept: an export for *The player check*; a `usb/` holding anything but files and folders is refused, and so is one holding an interrupted export: `.rbxport-publication*`, `.rbxport-staging-*` or `.rbxport-retired-*` at its top), `CHECKLIST.txt` (the steps below, where each file goes, the base's track count, and each added track's title, stored path, BPM, key, beat count and first beat, or "row only"; with `usb/`, what it is for) and `SHA256SUMS`. Nothing renames over a `master.db`. An edited or deleted working copy, or one whose playlists, artwork or cues were changed, whose tracks were reloaded or that `usb.sh` exported, is refused too (exit 1): `edits`, `deletes`, `playlists`, `artworks`, `reloads`, `cues` or `usb_exports` in `.rbx-work` above 0 (a marker without them counts 0), or `snapshots/` (`snapshots/cue-*` among them), `reports/edit-plan.json`, `reports/delete-ids.txt`, `reports/playlist-ids.txt`, `reports/artwork-plan.json`, `reports/reload-ids.txt`, `reports/cue-ids.txt` or `reports/usb-manifest.json` in it. |
| `compare-returned.sh --work <dir> --tool <path>` | Diffs `returned/` (the library folder copied back) against the working copy: what rekordbox kept (the grid `PQTZ`, `BPM`, `KeyID`, `Analysed`), what it changed or added (expected: `.EXT` rewritten, `.2EX`, `.3EX`, `AnalysisUpdated`, `TrackInfoUpdated`; to learn: the control track), the `djmdKey` diff (the add's key row kept, none added by rekordbox), and everything else, table by table. "Kept" is said only of what was compared: a track the returned library lacks is "missing from the returned library", a column only one side has "not compared (columns differ)". Writes `reports/returned-<UTC stamp>.json` and `.txt`. |
| `discard-work.sh --work <dir>` or `--older-than <days>` | Removes working copies: only folders directly under `<root>/work/` that hold `.rbx-work` and have no mount point under them. Only folders are made writable first, never files. |

The scripts that open a library take `--passphrase-file` too, passed to the
tool. In a working copy of a fixture base, `add.sh`, `edit.sh`,
`playlist.sh`, `artwork.sh`, `reload.sh`, `cues.sh`, `usb.sh`, `delete.sh`
and `compare-returned.sh` use its `fixture.passphrase` when none is given.
`pack.sh` and `compare-returned.sh` are for adds: `pack.sh` refuses an
edited or deleted working copy, or one whose playlists, artwork or cues were
changed, whose tracks were reloaded or that `usb.sh` exported (exit 1), as
edits, playlist changes, artwork edits, reloads, cue edits, deletes and the
USB set's library changes are not packed for the rekordbox machine in this
round. It packs a `usb/` that holds an export made otherwise (the tool's
`usb-export` or `rb usb export` run by hand on the working copy), for *The
player check*.

**The acceptance set** (`add.sh`): click tracks of 90 s at 44.1 kHz (120
and 128.5 BPM among them); a folder whose name has an accent, in NFC and
in NFD (the second add gets a `spelling_note`, Unicode form); a folder in two
letter cases (the second gets one, letter case); a file name that differs
only in case from one already added, and a second add of the same file
(both refused, `already_in_library`, naming the first add's id); a row-only
control track; and an AIFF click track over a triad of its key, whose ID3
`TKEY` names a key the base has no row for, spelled in the other notation
(one row is made, named in the library's notation, and the track ends on
it). When the base has a row for every key, the tag spells a key it has in
the other notation, and the track ends on the existing row with no row made.
Each `--audio` file is copied in, read only, to see real tags and artwork.

**The edit set** (`edit.sh`), on the tracks `add.sh` added and, in a working
copy of a fixture base, the base's first track (its record lists the track
ids). Each value is chosen so its outcome is known in advance:

1. **In use**: an empty `master.db-journal` the script makes beside the copy;
   an edit must be refused `not_at_rest` with the SHA-256 unchanged. The
   script removes the file whatever the answer, and however the run ends
   (a signal too); any other answer stops the run, leaving `editing`.
2. **Every field** on an analysed added track, each read back: four new
   artist names (artist, original artist, composer, remixer) and one album,
   genre and label name, each one new row of its table; a key the library
   has (another row than the track's).
3. **Every field** on the base's first track, with the same names: no new
   row.
4. **The same values again**: `changed: false`, and the library identical.
5. **Each empty value** upstream defines: a reference to `""`, a number to 0,
   no key (NULL), No Color (`"0"`).
6. **A new artist name** on the row-only track: one `djmdArtist` row more.
7. **Refusals** that change nothing: `year=abc`, `year=10000`, `rating=6`,
   `color=9`, a key name the library has no row for; then an id no live
   track has (`not_found`), read back first to make sure.
8. **The key tag**: the key track's key edited to another row; then, as rb
   writes it, `write-key` of the edited name into its AIFF under `audio/`
   and `read-key` back: the tag holds the name, and the AIFF's chunks but
   its ID3 tag are unchanged. The file is the edit's `local_path`; the
   script refuses (exit 1) one whose canonical path is outside the root or
   not under the working copy's `audio/` before the tool is called, and the
   tool's `write-key --work` checks the same again.
9. **A WAV's key tag**: a key edit on the analysed WAV track; `write-key`
   passes the file over (`unsupported`), and it is unchanged.
10. **The analysis lock** on the analysed WAV track: `analysis_lock=1`
    (bit 7 of `Analysed` set, every other bit kept); the same again
    (`changed: false`, and the row written all the same: its
    `rb_local_usn` and `updated_at` and the counter move, nothing else);
    `analysis_lock=` (cleared); then `2` and `yes`, refused
    `invalid_value` with nothing written.
11. **My Tags**, by the ids the catalog gives (`my-tags --list`), on the
    same track: one tag added; the same again (`changed: false`, nothing
    written); a replace with the second tag; both added (only the first is
    new); the second removed; a replace with none; the same again; in a
    working copy of a fixture base, both on the base's first track. Each
    tag put on is one new `djmdSongMyTag` row of the track, each taken off
    its row tombstoned, and nothing else changes but the counter. Then the
    refusals, nothing written: an id no live track has (`not_found`), a tag
    the catalog lacks and a category's id (`invalid_value`). A library
    with fewer than two tags gets only the refusals of an unknown tag and
    a category's id.

No file under `audio/` but the key track's AIFF may change.

**The playlist set** (`playlist.sh`), on the track ids given; the names
start with `rbx-playlist`:

1. **In use**, as for the edit set: a create must be refused `not_at_rest`
   with the SHA-256 unchanged; the script removes the file however the run
   ends.
2. **A folder** at the top of the tree, last: one new `djmdPlaylist` row.
3. **A playlist in it**, then **a second one at the first place** (`--at
   0`): the first moves down, its `Seq` the only other column written.
4. **The tracks added** to the first playlist, in the order given, each
   one new entry numbered at its place; **the same again**: each passed
   over (`already_in_playlist`), nothing written.
5. **Reordered**, the opposite way: every entry renumbered; **the same
   order again**: `changed: false`, and every entry written all the same.
6. **The first track removed**: its entry tombstoned, the rest numbered
   again; **the same again**: `not_in_playlist`, nothing written.
7. **Renamed**; **the name it has**: `changed: false`, nothing written.
8. **Refusals** that change nothing: tracks added to the folder and a
   playlist made under a playlist (`wrong_kind`), an add naming a track id
   no live track has and a rename of a node id the tree lacks
   (`not_found`), a name with white space at its ends (`invalid_value`).
9. **The folder deleted**: it, both playlists and their entries
   tombstoned, the tracks still in the collection; **the same again**:
   `not_found`.

No file under `audio/` may change.

**The images** (`images/`, made by `new-work.sh` with `lib/tc.py`, Python's
standard library only; a second fill writes nothing and refuses an image
that is not what it should be): `wide.png`, a 300×100 PNG (`zlib`);
`small.jpg`, a 48×32 JPEG whose bytes are in the script; `UPPER.JPEG`, the
same bytes; `link.jpg`, a link to `small.jpg`; `png-bytes.jpg`, the PNG's
bytes under a JPEG name; `text.png`, text; `broken.png`, a PNG signature
that does not decode; `huge.png`, a sparse file of 32 MiB and one byte; the
FIFO `fifo.jpg`; and `cover.gif`. They are only read after that: the
end-to-end test watches `images/` through `artwork.sh`.

**The artwork set** (`artwork.sh`), each value chosen so its outcome is
known in advance:

1. **The image check** on every image: `wide.png`, `small.jpg`,
   `UPPER.JPEG` and `link.jpg` taken, with the format, size, SHA-256, width
   and height they were made with; `png-bytes.jpg` and `text.png` refused
   `wrong_signature`, `broken.png` `undecodable`, `huge.png` `too_large`,
   `fifo.jpg` `not_a_file` (never opened), `cover.gif` `not_jpeg_or_png`;
   a relative path `not_absolute`, a missing file `not_a_file`.
2. **In use**, as for the edit set: a set must be refused `not_at_rest`
   with the SHA-256 unchanged; the script removes the file however the run
   ends.
3. **A set** of `wide.png` on the added WAV track, which shows no artwork:
   a new folder `PIONEER/Artwork/<b>/<uuid>/` with three files,
   `artwork.png` the image byte for byte.
4. **The same image again**: a second folder; the first stays byte for
   byte, and the outcome names its files as kept.
5. **`UPPER.JPEG`** on the base track: filed as `artwork.jpeg`.
6. **A clear** of that track: `""`, its files stay (named as kept); **the
   same again**: the track shows no artwork, so nothing is called and
   nothing written (`changed: false`).
7. **Refusals** that change nothing, in one `edit` call: each image the
   check refuses, the relative path and the missing file, each
   `invalid_value` with the check's own message.
8. **The trap**: a link at `library/share/PIONEER/Artwork/<a
   three-character name no entry has>` to the empty `trap/`; `share-check`
   must refuse it `target_unsafe`, and so must a set, with `trap/` still
   empty. The link is removed however the run ends.

No file under `audio/` or `images/` may change. On a copy of a real
library the share starts with `PIONEER/USBANLZ` only, so a base track's old
artwork names a file the copy lacks: a set and a clear leave it alone, and
name no old file as kept.

**The reload files** (`audio/reload/`, made by `reload.sh` with `lib/tc.py`,
standard library only): two 20-second AIFF click tracks with an ID3 tag. The
key is one the library holds by a row's name whose spelling in the other
notation no row has (`Am` where no row is named `8A`; none is a stop, before
any step). `rbx reload.aiff`, the reload track: a title, an artist, an
album, a genre, a comment, the key as the row names it, and the 48×32 JPEG
as its front cover (so its add files the cover: it has artwork). `rbx
key.aiff`, the key track: the same tags but the key spelled in the other
notation, and no picture.

**The reload set** (`reload.sh`), each step's outcome known in advance:

1. **In use**, as for the edit set: a reload must be refused `not_at_rest`
   with the SHA-256 unchanged; the script removes the file however the run
   ends.
2. **A reload with nothing to change** of the reload track as added:
   `changed: false`, the row written all the same, `cover: kept`.
3. **After edits** of its title, its artist (to a new name) and its genre:
   the reload puts the tags' values back (`changes` exactly `Title`,
   `ArtistID`, `GenreID`), and the edit's new artist row stays.
4. **After a clear** of its artwork: the reload files the cover
   (`cover: written`, `changes` exactly `ImagePath`) in a new folder whose
   `artwork.jpg` is the file's picture byte for byte, with the small sizes
   at 240×240 and 80×80.
5. **The key track**: one new `djmdKey` row named as its tag spells the key
   (`new_rows`), the track's `KeyID` on it (decision 9), `cover: none`.
6. **Refusals** that change nothing: each id given (`file_unreachable`, the
   message naming the file it would read and, for an `add.sh` track, the
   local path the path map gives, which is not read), and an id no live
   track has (`not_found`).

Through all of it each reload file keeps its size, times, inode and
SHA-256, and the watch on `audio/reload/` sees no write.

**The cue set** (`cues.sh`), on its track, each step's outcome known in
advance. The set's pads are the track's first five free ones (`A` to `E`
on a track with no hot cue), called 1 to 5 here; its positions are from
2 s, a second apart, none within 100 ms of a cue the track holds; a loop
ends 500 ms after it starts; its names start with `rbx-cue`; its hot
colour is the picker's tenth (`Color 10`), as the survey gives it:

1. **In use**, as for the edit set: a hot cue add must be refused
   `not_at_rest` with the SHA-256 unchanged; the script removes the file
   however the run ends.
2. **Hot cues** on pads 1, 2 and 4 (pad 3 left free), each one new row;
   **a taken pad** (1): `pad_taken`, nothing written.
3. **Memory**: a cue; **the same 15 ms later**: that entry
   (`matched: true`, `changed: false`, the first cue's id), nothing
   written; a loop of 4 beats (`(4, 1)`) and one of half a beat
   (`(1, 2)`), each one new row with its end and `BeatLoopSize`; **the
   first loop 15 ms later at both ends**: that entry, nothing written;
   then memory cues up to the list's ten entries, and **an eleventh**:
   `memory_full`, nothing written.
4. **A hot loop** on pad 3, with no beats.
5. **Pad moves**: the cue on pad 4 to pad 1 (the hot cues from pad 1 on,
   the hot loop among them, shift one pad: `shifted`, each only its `Kind`
   written); **back** to pad 4 (they shift back); **to the pad it is on**:
   not called, nothing written; **a memory cue to a pad**: `wrong_kind`.
6. **Colors and comments**: the hot cue on pad 1 to the picker's colour,
   **the same again** (`changed: false`, the row written all the same: its
   `rb_local_usn` and `updated_at` and the counter move), then none; the
   memory cue to `3` (Yellow) and the same again; a comment on the hot cue,
   the same again, a comment with a tab inside on the memory cue, and the
   hot cue's comment cleared.
7. **The Active Loop**: on at the 4-beat loop (a track's own Active Loop,
   if it has one, back to a memory loop), on at the half-beat loop (the
   first back: `active_loop_cleared`, two rows), off, **off again**
   (nothing written); on a memory cue point, a hot cue and the hot loop:
   `wrong_kind`.
8. **Deletes**: the hot cue on pad 2 and the 4-beat loop; **the hot cue
   again**: `not_found`.
9. **Refusals** that change nothing: a hot cue on `Q`, a hot loop on pad 5
   of `(3, 2)` beats and one that ends where it starts, a hot cue colour
   outside the picker (the first from 1 up it lacks), a comment with a line
   break (`invalid_value`); a hot cue on pad 5 past the track's end (its
   length and one second; no step when the track's length is 0); a
   comment on the cue id the survey gives (`not_found`).

No file under `audio/` may change, and no file is written into the share
folder: a cue edit writes `djmdCue` only.

**The USB set** (`usb.sh`), on its own tracks and playlists (tracks 1 to
8, `rbx-usb First` and the rest, as the table says), each step's outcome
known in advance; every export reads back with no problem, the source
unchanged and no leftover, and the copy's `master.db` SHA-256 stays the
recorded one:

1. **An empty folder**: `usb-show` (`empty`), the dry run of
   `rbx-usb First` (`would_export`, three tracks new), its export (three
   tracks added, nothing skipped), `usb-verify` (`ok`, three tracks, their
   audio there), `usb-show` again (an `rbxport` export, this library's).
2. **The same again**: `up_to_date`, nothing added; `usb/` as it was.
3. **A second playlist**: the dry run of `rbx-usb Second` holds the first
   as `held` and the second as `asked`; the export adds one track;
   `usb-show` lists the folder and both playlists.
4. **Export Track**: track 5 in no playlist, added; `usb-show` lists it in
   `loose`.
5. **A track taken out**: track 3 out of `rbx-usb First` (the tool's
   `playlist remove`, the last entry, so no other renumbered; the library
   change counted), then the playlist's export: `removed: 1`, its audio
   gone from the folder.
6. **Cancel**: an export of `rbx-usb Third` cancelled once three progress
   events have passed (`--cancel-after 3`): `cancelled`, no change
   reported, `usb/` as it was.
7. **Interrupted**: the export of `rbx-usb Third` ended at `publishing`
   (`--abort-at`: its stage is left; upstream's journal does not exist yet
   then, so `usb-show` says `export`), then at `finalizing` (its journal is
   left: `usb-show` says `recovery_pending`, the dry run
   `would_recover_first`), then the export again: `recovered`, read back,
   no stage or journal left, `usb-verify` `ok`.
8. **Refusals** that change nothing: a link to `usb/` beside it
   (`target_unsafe`; the link is removed however the run ends), the copy's
   own `library/` (`target_unsafe`; `library/` listed before and after, as
   it was), a playlist id no node has (`not_found`); `usb/` as it was.
9. **Missing audio**: track 7's file moved to `audio/usb-moved/`; the dry
   run of `rbx-usb Fourth` lists it as `missing`; the export skips it
   (`skipped` names it) and adds track 8; `usb-verify` `ok`; the file is
   moved back.

On a stick's copy (`--stick`), steps 1 to 5, each export allowed to be
`exported` or refused as a `conflict`, never `failed`; an export that
writes nothing leaves `usb/` as it was, and step 2 is up to date when
step 1 exported.

**The end-to-end test**, `tools/rbx-addtrack/tests/acceptance.rs`, runs
every script on fixture libraries: a live stand-in (with rekordbox's other
files and a share folder) and a music folder stand-in as the protected list,
a frozen-copy stand-in (with an empty `-wal` and a `-shm`) as the source,
and `RB_MASTER_DB`, `RB_CONFIG`, `RB_PATH_MAP` and `RB_SHARE` pointing at
the live stand-in. Before and after, every entry of the three stand-ins is
stat'ed (size, mtime, `ctime_ns`, inode, link count) and read, and an
inotify watch must see no write; no output names the live stand-in or the
music folder. With the same watch, it runs the local loop on an empty fixture
base (make-fixture-base, new-work, the tool's `add` of one analysed click
track and one row-only track, `readback`, `diff` against the base, each tool
run confined as the scripts confine it, `env -i`, `umask 077` and Landlock
write access to the root only; then discard-work), and `add.sh` and
`compare-returned.sh` on a fixture base with no `--passphrase-file`, and the
end-to-end fixture flow (below). It needs Landlock and fails without it.

### Running it

On the writing machine, with the root made once
(`mkdir -m 700 -p "$RBX_STATE_DIR/testcopy"`, or `RBX_TESTCOPY_DIR`) and the
tool built (`cargo build --locked --release -p rbx-addtrack`):

```
export RBX_TESTCOPY_PROTECTED=<live library folder>:<its share folder>:<music folder>
RBX_TESTCOPY_PARTIAL_SUFFIXES=<suffixes or none> scripts/testcopy/take-base.sh \
  --db "$RBX_GOLDEN_MASTER_DB" --name <name> --tool target/release/rbx-addtrack
work=$(scripts/testcopy/new-work.sh --base <name> --label <label>)
scripts/testcopy/add.sh --work "$work" --tool target/release/rbx-addtrack \
  --library-prefix <test folder on the rekordbox machine>
scripts/testcopy/pack.sh --work "$work"
```

Then the check below, with `outbox/`; then
`scripts/testcopy/compare-returned.sh --work "$work" --tool target/release/rbx-addtrack`
and, once compared, `scripts/testcopy/discard-work.sh --work "$work"`.

### The fixture bases

`make-fixture-base.sh` makes a base with no personal data: the fixed
reference point for local end-to-end and integration tests, and for the
edit, playlist and delete rounds. Two shapes (`--shape`):

- **`empty`** (the default): no tracks, playlists or history sessions.
- **`default`** (the populated base): upstream's fixture builder's own
  default shape, `rbl_db::fixture::Shape::default()`: 40 tracks (ids from
  `10000`), 3 playlists of 5 tracks under the root (each track in one
  playlist at most), and 2 history sessions of 5 plays each, so the first
  ten tracks are each in a playlist and a session. The tracks name files
  that do not exist, have no key, artist or genre, and no cues (the
  default shape makes none). It gives an edit tracks it did not add, and a
  delete what an empty base cannot: a track in a playlist, with plays.
  Folders are made by the playlist set.

The tool's `fixture` command builds it with upstream's fixture builder
(`rbl_db::fixture::build`) in a staging folder in the run's temp folder;
the script then freezes it as `bases/<name>/` the way `take-base.sh`
freezes a copy, and refuses a name that exists. There is no source, so no
protected-folder, settle or source check applies (and
`RBX_TESTCOPY_PARTIAL_SUFFIXES` is not needed); the sandbox does.

Besides its tracks, it holds the real schema and only the rows the builder
always writes: `djmdProperty`, the `agentRegistry` update counter, the eight
stock colours, and one My Tag category with two tags. Its `djmdKey` is
empty, so the first analysed add that finds a key makes that key's row,
named as the analysis names it (*Keys*); `add.sh` expects that row.
`fixture.json`, kept in `base.json` as `made_by`, records how it was made:
the tool's and the SDK's version, the upstream tag, the builder and its
shape (by name and by number), the passphrase by name
(`rbl_db::fixture::FIXTURE_PASSPHRASE`), the counts (tracks, playlists,
histories, the rows of every table) and the track ids, in order.

It is encrypted with that fixture passphrase, upstream's fixed one, which is
not a secret. The base keeps it in `fixture.passphrase`; `new-work.sh` copies
it into the working copy, where `add.sh`, `edit.sh`, `playlist.sh`,
`artwork.sh`, `reload.sh`, `cues.sh`, `delete.sh` and `compare-returned.sh`
find it. The tool reads only what it is given: pass `--passphrase-file` for
`readback`, `diff`, `keys`, `my-tags`, `playlist`, `cues`, `cue`,
`cue-survey` or `add` run by hand.

**Its limit**: rekordbox cannot open it, because its passphrase is not
rekordbox's. It proves the edit and the tooling locally; the operator's
check on the rekordbox machine still needs a base taken from a
rekordbox-readable library with `take-base.sh`. So `pack.sh` refuses a
fixture base's working copy (exit 1) and builds no outbox.

The loop, with the root made and the tool built as above, and no real
library anywhere (the protected list is still required by the sandbox):

```
export RBX_TESTCOPY_PROTECTED=<folders never to write>
scripts/testcopy/make-fixture-base.sh --name empty --tool target/release/rbx-addtrack
work=$(scripts/testcopy/new-work.sh --base empty --label <label>)
scripts/testcopy/add.sh --work "$work" --tool target/release/rbx-addtrack \
  --library-prefix /Volumes/Test
target/release/rbx-addtrack readback --db "$work/library/master.db" \
  --passphrase-file "$work/fixture.passphrase" <id>...
target/release/rbx-addtrack diff --db "$work/library/master.db" \
  --against <root>/bases/empty/master.db --passphrase-file "$work/fixture.passphrase"
scripts/testcopy/discard-work.sh --work "$work"
```

The ids are in `reports/accept-report.json`. Instead of `add.sh`, the tool's
`add` takes any file (`--path-map`, `--row-only`, `--passphrase-file`); the
working copy's recorded SHA-256 then no longer matches, so `add.sh`,
`edit.sh`, `playlist.sh`, `artwork.sh`, `reload.sh`, `cues.sh`, `usb.sh`,
`delete.sh` and `pack.sh` refuse it afterwards. Run by hand, the tool is outside the sandbox: `readback`,
`diff`, `my-tags --list`, `playlist list`, `cues` and `cue-survey` only read (through private
copies), `artwork-check` and `share-check` only read, `add`, `edit`,
`my-tags`, `playlist`, `reload-tags`, `cue` and `delete` write only the `--db` they
are given (and, for `add`, an artwork set and a reload of a track with no
artwork, its share folder; an artwork set also its private copy of the
image; `reload-tags` only reads the track's audio file) and their private copies, and `write-key`
only a file under the `audio/` of the working copy `--work` names. `usb-show`, `usb-verify`,
`usb-preview` and `usb-list` only read (`usb-preview` through a private copy); `usb-export` writes
only the `--folder` it is given (and its private copies), and reads the `--db` and the share
folder beside it. Run `usb-export` by hand with `HOME` and `XDG_CONFIG_HOME` an empty folder
(`env HOME="$(mktemp -d)" XDG_CONFIG_HOME=... target/release/rbx-addtrack usb-export ...`): upstream's export
copies the DJ's settings from the rekordbox settings folder under them, and the SDK refuses the home
folder and every folder above it. Its `--cancel-after <events>` answers the cancel with true once that
many progress events have passed; `--abort-at <stage>` ends the process at the first event of that
stage, at once (nothing after it runs, as a kill leaves it; exit 2, `aborted_at` in the JSON).

### The end-to-end fixture flow: add, analyse, edit, playlists, artwork, Reload Tag, cues, USB export, delete

On the populated base, all inside the sandbox, no real library anywhere:

```
export RBX_TESTCOPY_PROTECTED=<folders never to write>
scripts/testcopy/make-fixture-base.sh --name populated --shape default \
  --tool target/release/rbx-addtrack
work=$(scripts/testcopy/new-work.sh --base populated --label flow)
scripts/testcopy/add.sh --work "$work" --tool target/release/rbx-addtrack \
  --library-prefix /Volumes/Test
scripts/testcopy/edit.sh --work "$work" --tool target/release/rbx-addtrack
scripts/testcopy/playlist.sh --work "$work" --tool target/release/rbx-addtrack \
  <two added tracks' ids> 10000
scripts/testcopy/artwork.sh --work "$work" --tool target/release/rbx-addtrack
scripts/testcopy/reload.sh --work "$work" --tool target/release/rbx-addtrack \
  <the key track's id> 10000
scripts/testcopy/cues.sh --work "$work" --tool target/release/rbx-addtrack
scripts/testcopy/usb.sh --work "$work" --tool target/release/rbx-addtrack
scripts/testcopy/delete.sh --work "$work" --tool target/release/rbx-addtrack \
  <an added track's id> 10001
scripts/testcopy/discard-work.sh --work "$work"
```

`add.sh` adds and analyses the click tracks (their analysis files and the
key rows the analysis makes), the AIFF whose `TKEY` names a key the base
lacks, and the row-only control; `edit.sh` runs the edit set (the
fields, the key tag, the analysis lock, My Tags) and its in-use case;
`playlist.sh` runs the playlist set on two added tracks (the analysed WAV
and the key track, both edited) and the base's first track (`10000`), with
its in-use case, and leaves no `rbx-playlist` node in the tree;
`artwork.sh` runs the artwork set on the analysed WAV and the base's first
track (`10000`), with its in-use case and its trap, while the end-to-end
test watches `audio/` and `images/` for any write, and leaves the WAV
showing the second folder's PNG and `10000` none; `reload.sh` adds its two
tracks and runs the reload set, with `add.sh`'s key track and `10000`
refused `file_unreachable`, while the end-to-end test watches every folder
of `audio/` there before and `images/` (and the script watches
`audio/reload/`); `cues.sh` runs the survey and the cue set on the analysed
WAV, with its in-use case, while the end-to-end test watches `audio/`,
`images/` and the share folder for any write, and leaves the WAV with its
hot cues on `A` and `D`, its hot loop on `C` and nine MEMORY entries (the
half-beat loop among them); `usb.sh` adds its eight tracks and makes its
playlists, then runs the USB set to the working copy's `usb/`, while the
end-to-end test watches `images/` and every folder of `audio/` there
before for any write, and leaves `usb/` holding six tracks (`usb-verify`
`ok`); `delete.sh` removes an
added track (with analysis files) and a base track (`10001`, in a playlist
and a history session, which `edit.sh`, `playlist.sh`, `artwork.sh`,
`reload.sh`, `cues.sh` and `usb.sh` do not touch), then the same ids again, with its in-use case.
After each of the eight, the tool's `quick-check` and `readback` of the tracks the step
touched; at the end `readback` of every live track and `diff` against the
base: the base's tracks and the added ones, less the two removed, and every
other row as the base had it but for the rows the steps may change (the
added tracks and their key rows, the reload set's two tracks and its
`djmdKey` row in the other notation, the edited base track, the new artist,
album, genre and label rows (`edit.sh`'s and the reload set's), the added track's My Tag rows (tombstoned) and
the base track's two, the folder and the two playlists with their entries
(tombstoned), the WAV's cue rows (three of them loops, two tombstoned), `usb.sh`'s eight tracks,
the `djmdKey` rows their analysis made, its folder and four playlists with their entries (the one
its fifth step took out tombstoned), the removed base track,
its playlist's entries, the update counter: nothing an export writes), and in the share's artwork tree the three folders the sets made
and the reload track's cover as its add filed it and as its reload filed it
again, three files each, and nothing else. The end-to-end test runs this flow
under its watch.

The USB export on its own, on the empty fixture base, under the same
watch: `usb.sh` on one working copy; its `usb/`, standing in for a stick,
taken with `take-stick.sh` (the folder only read; the copy read-only and
summed); `usb.sh --stick` on a second working copy (steps 1 to 5 on what
another working copy of the library exported); `discard-work.sh` of both.

## The operator's check on the rekordbox machine

Mandatory. On the writing machine: `new-work.sh`, `add.sh`, `pack.sh`; copy
`outbox/` to the rekordbox machine. Then:

1. **Use a separate user account** on the rekordbox machine, never the
   everyday one.
2. **In that account, launch rekordbox once online with an empty library**;
   confirm that cloud library sync is off and that the account is not set up
   to sync a library. Quit rekordbox and its agent.
3. **Go offline, and unmount the music volume** (the drive the library's
   paths point at), so nothing in the test can reach the real music files.
4. **Copy the outbox in**: `library/master.db` and `library/share/` into that
   account's rekordbox library folder, each `audio/` file at its stored path
   as the checklist names it. Launch rekordbox and check: it opens without a
   repair or restore prompt; the collection has the base's count plus the
   added tracks; each added track is there with the listed title. Note the
   rekordbox version.
5. **Relaunch rekordbox twice**: nothing changes, and no duplicate track
   appears.
6. **Before loading any added track, note its analysis state** in the
   browser (BPM, key, waveform preview; the control track is expected
   unanalysed).
7. **Open the missing-files list**: the base's tracks are expected there (the
   music volume is unmounted); the new tracks must not be.
8. Load each added track on a deck: its waveform and beat grid show without
   analysing, and on the click tracks the grid lines fall on the clicks. Note
   what happens with the control track.
9. **The key track**: rekordbox shows the key the checklist lists for it, and
   its key list shows no duplicate of that key (`compare-returned.sh` also
   checks that rekordbox added no `djmdKey` row).
10. Quit rekordbox and its agent; copy that account's rekordbox library
    folder (`master.db` and `share/`) back to `<work>/returned/`.
11. **Clean up**: delete the test library, the test audio and the outbox
    from the rekordbox machine (the test library is personal data), and,
    once compared, the working copy (`discard-work.sh`).

Back on the writing machine: `compare-returned.sh`. Steps 4 to 9 and the
report together are the answer. No later round starts without it.

## The player check

No stick written by upstream's export pipeline has been loaded on a player
(`plans/usb-export.md`, *Risks (cycle 4)*): the scripts prove the folder
reads back, not that a player takes it. After the cycle's release, the
operator's check, on hardware they own:

1. **A stick set aside for testing**, never one that holds sets; formatted
   FAT32 or exFAT.
2. **An export on it**, either way: `rb usb export` straight to it
   (`plans/usb-export.md`, decision 4); or a working copy's export packed: on a working copy of a
   base taken from a rekordbox library (`take-base.sh`), on the writing
   machine where its music is, the tool's `usb-export` run by hand (with an
   empty `HOME`, above) to the copy's `usb/`, which reads the stored paths
   and writes only `usb/`; then `pack.sh`, and `outbox/usb/` copied whole,
   hidden files included, to the top of the stick.
3. **On a player**: the stick mounts; the playlists show as the library has
   them; each track loads without analysing, plays, and shows its waveform,
   beat grid and cues; the tracks in no playlist are there. Note the
   player's model and firmware and what differs.
4. **Clean up**: delete the export from the stick, and the outbox (the
   export of a real library is personal data).

## Not in this round

Playlists, cues (no first-beat memory cue) and My Tags on an add (colour,
rating and the other plain fields are set afterwards with `edit_track`);
libraries with drive substitution; re-analysing or relocating a track
already in the library; creating a `djmdKey` row for an analysed key in a
library that has any; checking that the stored path is reachable on the
rekordbox machine; installing into a live library.
