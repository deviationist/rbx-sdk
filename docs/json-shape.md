# JSON shape

What `rbx-sdk` returns, as serde types and as JSON. Each surface has its own
schema version and its own fixture:

| Surface | Version constant | Types | Fixture |
|---|---|---|---|
| Analysis (below) | `SCHEMA_VERSION` (1) | `src/model.rs` | `tests/fixtures/schema-v1.json` |
| Tags (feature `rekordbox`; the key writes need `write`) | `TAGS_SCHEMA_VERSION` (2) | `src/tags/model.rs` | `tests/fixtures/schema-tags-v2.json` |
| Library (feature `rekordbox`) | `LIBRARY_SCHEMA_VERSION` (1) | `src/library/model.rs` | `tests/fixtures/schema-library-v1.json` |
| Edits (feature `rekordbox`; the edits themselves need `write`) | `EDIT_SCHEMA_VERSION` (1) | `src/library/edit/model.rs`, `LibraryPathFor` in `src/path_map.rs`, `PlaylistRef` in `src/library/model.rs` (a deleted track's playlists, the library reads' shape) | `tests/fixtures/schema-edit-v1.json` |
| USB (feature `rekordbox`; the export itself needs `write`) | `USB_SCHEMA_VERSION` (1) | `src/usb/model.rs` | `tests/fixtures/schema-usb-v1.json` |

Field names are `snake_case`. No upstream type appears in the shape. Times are
milliseconds (analysis) or whole seconds (`duration_sec`, tags and library). A
key written `a | b` means one of the two.

The analysis surface comes first; *Tags*, *Library*, *Edits* and *USB*
follow *Versioning rule*.

## File outcome

One per file. The `status` field tells the two apart.

| `status` | Meaning | Fields |
|---|---|---|
| `analyzed` | The file decoded; each asked-for step has its own outcome | `FileAnalysis` below |
| `failed` | The file could not be analyzed at all | `schema_version`, `path`, `error` |

`error` is `{ "kind": "not_found" | "unreadable" | "unsupported" | "invalid_options" | "internal", "message": string }`.

The set of `kind` values may grow (the Rust enum is `#[non_exhaustive]`):
consumers must tolerate an unknown `kind`.

A file that cannot be decoded is a `failed` file outcome, never a failed step.

### `analyzed`

| Field | Type | Meaning |
|---|---|---|
| `schema_version` | integer | `1` |
| `path` | string | as given, lossy UTF-8; `""` for in-memory samples |
| `audio` | object | below |
| `provenance` | object | below |
| `bpm`, `key`, `waveform` | step outcome | **absent** unless the step was asked for |

`audio`:

| Field | Type | Meaning |
|---|---|---|
| `sample_rate` | integer | Hz |
| `source_channels` | integer | channels in the file |
| `duration_ms` | integer | the whole file, counted while decoding |
| `analyzed_ms` | integer | the head BPM and key were computed on |
| `truncated` | bool | `analyzed_ms < duration_ms` |

`provenance` holds everything that changes a result and nothing that does not
(no timings): `sdk_version`, `upstream_tag`, `preset` (`rekordbox` | `rbxport`),
`min_bpm`, `max_bpm`, `high_precision`, `max_analysis_secs`.

## Present, absent and null

- A **step key** (`bpm`, `key`, `waveform`) on an analyzed file is **absent**
  when the step was not requested.
- Fields inside a step result are **always present**. `bpm.beats` and
  `waveform.detail` are `null` when not asked for (`include_beats` false,
  `waveform_detail` false).

## Step outcome

Each step is an object tagged by `status`:

| `status` | Fields |
|---|---|
| `ok` | the step's result fields, inline |
| `not_found` | `reason` (string) |
| `failed` | `message` (string) |

When a step is `not_found` or `failed`:

| Step | `not_found` | `failed` |
|---|---|---|
| `bpm` | upstream's tempo result has no segments or its `bpm` is not above 0 (reason: "no beat found") | the upstream call panicked (caught) |
| `key` | upstream's detector returns nothing (reason: "too short or no pitch content") | the upstream call panicked (caught) |
| `waveform` | never: silence is an `ok` of zeros | the upstream call panicked (caught) |

Otherwise `ok`.

### `bpm` (`ok`)

| Field | Type | Meaning |
|---|---|---|
| `bpm` | number | tempo at the start, what a library shows |
| `bpm_x100` | integer | rounded, as Rekordbox stores it |
| `confidence` | number | 0 to 1, upstream's |
| `constant_tempo` | bool | one segment |
| `first_beat_ms` | number | |
| `segments` | array | `{ from_ms, to_ms, bpm, first_beat_ms }` |
| `beats` | array or `null` | `{ time_ms, number, bpm_x100 }`; `number` is 1 to 4, 1 is the downbeat; `null` when beats were not asked for |

```json
{ "status": "ok", "bpm": 128.0, "bpm_x100": 12800, "confidence": 0.97,
  "constant_tempo": true, "first_beat_ms": 12.5,
  "segments": [{ "from_ms": 0.0, "to_ms": 30000.0, "bpm": 128.0, "first_beat_ms": 12.5 }],
  "beats": [{ "time_ms": 12, "number": 1, "bpm_x100": 12800 }] }
```

### `key` (`ok`)

| Field | Type | Meaning |
|---|---|---|
| `name` | string | Rekordbox's `ScaleName` form: `Ebm`, `F#` |
| `tonic` | integer | 0 is C |
| `mode` | `major` or `minor` | |
| `camelot` | string | for example `2A` |

```json
{ "status": "ok", "name": "Am", "tonic": 9, "mode": "minor", "camelot": "8A" }
```

There is no confidence value: upstream has none.

### `waveform` (`ok`)

| Field | Type | Meaning |
|---|---|---|
| `overview` | array | 1,200 columns of `[low, mid, high]`, always; a silent or zero-length file gives 1,200 zero columns and `gain_percent` `[300, 300, 500]` |
| `gain_percent` | array | per-band gain, three values |
| `detail` | array or `null` | `[low, mid, high]` at a constant 150 columns per second (PWV7); `null` unless asked for |

```json
{ "status": "ok", "overview": [[1, 2, 3]], "gain_percent": [100, 110, 120],
  "detail": null }
```

(A real overview has 1,200 columns.)

## Versioning rule

Each surface has its own version constant and its own fixture, and a breaking
change bumps only that surface's. Adding an optional field, a new step key or
a new variant of a `#[non_exhaustive]` enum is additive and keeps the
version. Renaming, removing or retyping a field, or changing a unit, bumps it.
Consumers ignore unknown fields and tolerate an unknown `kind` or `reason`.
The fixture tests fail on any change, so every shape change is a deliberate
fixture edit in the same PR, and each fixture test asserts that every
`schema_version` in its fixture equals its surface's constant.

`error.kind` gained `refused` with the library surface (an additive value, so
the analysis version stays 1). `refused` means the call was understood and
declined on purpose: the installed library, or a lookup by local path it
will not guess (several tracks match, or the one that does has an id that
cannot be addressed). The tag surface gives no `refused` error: a key write
that is declined is the `refused` status, with a `reason` (*Key tag*).
The add outcome's `added` gained `analysed_key` (an optional field, so the
edit version stays 1; an outcome written before it reads with the field
`null`). The edit surface gained the edit outcome (`edit_track`) and the
delete outcome (`delete_tracks`): new types, so additive, and the edit
version stays 1. The library surface gained the library check
(`check_library`'s outcome and the in-use read's `InUse`): new types, so
additive, and the library version stays 1. It then gained the colour choice
(`LibraryCopy::colors`), a new type, so additive too: the version stays 1.
The write checks added to both surfaces, and narrowed one list. The library
surface gained `apps_running`, `apps_running_error`, `holders` and
`holders_error` on the library check (a check written before them reads
with `apps_running` empty and the others `null`) and the write checks'
`WriteChecks`, a new type (its `holders_error` likewise reads as `null`
when missing); and `in_use.files` now holds the database's own sidecar
files only, where it also held another database's sidecar files and
rekordbox's other library files. No field is renamed, removed or retyped,
so the library version stays 1. The edit
surface gained `overridden_checks` on `added`, `edited` and `deleted` (an
optional field: an outcome written before it reads with it `null`) and the
reason `app_running`; `not_at_rest` keeps its name and narrows with the
listing. The edit version stays 1. The library surface then gained
`color_id` on the track summary, and so on the track details: an additive
field that a summary written before it reads as 0. The library version
stays 1. It then gained the My Tag catalog (`LibraryCopy::my_tags`: the
My Tag category and the My Tag, new types) and `my_tags` on the track
details (an additive field that details written before it read as an empty
list). The library version stays 1. The edit surface then gained the field
`analysis_lock`, a new value of the `#[non_exhaustive]` `field`, with its
outcome (`before` and `after` as `1` or `0`, `stored_before` and
`stored_after` as `Analysed` is stored): additive, so the edit version
stays 1. `changed` keeps its meaning for every earlier field (upstream
wrote the row, with a different value); for `analysis_lock`, whose row
upstream writes either way, it says bit 7 changed. The edit surface then
gained the My Tag edit outcome (`edit_my_tags`, *My Tag edit outcome*) and
its `op`: new types, so additive, and the edit version stays 1. It then
gained the playlist outcome (`edit_playlist`, *Playlist outcome*): new
types, so additive, and the edit version stays 1. That outcome then gained
the member edits: the `op`s `add_tracks`, `remove_tracks` and `reorder`
(new values of the `#[non_exhaustive]` enum), `before` and `after` as
arrays of track ids for them, `already_in_playlist` (an add) and
`not_in_playlist` (a remove, a reorder), absent for the other operations:
additive, and the edit version stays 1. The library surface then gained
`artwork_path` on the track details (an additive field that details written
before it read as `null`) and the artwork image check's `ArtworkImage` and
`ArtworkImageRefusal` (new types): additive, and the library version stays 1.
The edit surface then gained the reload outcome (`reload_tags`, *Reload
outcome*) and the refusal reasons `file_unreachable`, `unsupported_format`
and `unreadable` (new values of the `#[non_exhaustive]` edit reason): new
types and values, so additive, and the edit version stays 1.
The USB surface (*USB*) came with version 1: an export is not a library
edit, so it has its own constant, `USB_SCHEMA_VERSION`, and its own
fixture (`tests/fixtures/schema-usb-v1.json`); the other surfaces'
versions stay. It then gained the export's outcome and progress
(`export_to_folder`, *Export outcome*, *Export progress*): new types, so
additive, and the USB version stays 1.

## Tags

Feature `rekordbox`. `schema_version` is `TAGS_SCHEMA_VERSION`. The rules
behind the fields (where each is read, what the key write does) are in
`tags.md`.

Version 2 removed `writable` from the read outcome, with the precheck
behind it: it answered for the retired general tag writer (`tags.md`, *Why
the general writer was retired*). That writer's outcome (`written`,
`unchanged`, `dry_run` with a list of changes), never produced, went with it,
and so did every refusal reason of the tag surface but the key writes'. The
key read and write outcomes below are new in version 2.

### Read outcome

One per file; `status` is `read` or `failed` (`failed` is the same
`schema_version`, `path`, `error` object as for analysis).

| Field | Type | Meaning |
|---|---|---|
| `schema_version` | integer | `2` |
| `path` | string | as given, lossy UTF-8 |
| `format` | string | `mp3` `aac` `m4a` `flac` `wav` `aiff` `ogg` `opus`, by content where lofty can tell |
| `audio` | object | `duration_sec`, `bitrate_kbps`, `sample_rate`, `bit_depth`, `file_size`, `rekordbox_file_type` (integer or `null`: 1 mp3, 4 m4a (aac), 6 alac, 5 flac, 11 wav, 12 aiff) |
| `fields` | object | below; every key always present, `null` when nothing is there |
| `artwork` | object or `null` | `{ mime, bytes, fnv1a64 }`: the picture's type, size and a 16-digit FNV-1a 64 fingerprint (change detection only, not security) |
| `provenance` | object | `sdk_version`, `upstream_tag` |

`fields`: `title` (never empty: upstream falls back to the file name),
`artist`, `album`, `album_artist`, `original_artist`, `composer`, `remixer`,
`lyricist`, `subtitle`, `isrc`, `genre`, `label`, `comment` (strings),
`year`, `track_number`, `disc_number` (integers), `release_date`
(`YYYY-MM-DD`), `bpm` (number) and `bpm_x100` (integer), `key` (as written in
the tag: `Am`, `8A`). An empty string and a zero are `null`.

```json
{ "status": "read", "schema_version": 2, "path": "a.mp3", "format": "mp3",
  "audio": { "duration_sec": 61, "bitrate_kbps": 320, "sample_rate": 44100,
             "bit_depth": 16, "file_size": 2457600, "rekordbox_file_type": 1 },
  "fields": { "title": "Title", "artist": "Artist", "year": 1999, "bpm": 127.5,
              "bpm_x100": 12750, "key": "8A", "album": null },
  "artwork": { "mime": "image/png", "bytes": 67, "fnv1a64": "0123456789abcdef" },
  "provenance": { "sdk_version": "0.2.0", "upstream_tag": "v1.11.0" } }
```

(The example shows a few of the `fields` keys; a real one has all of them.)

### Key tag

`read_key`, one per call: `status` `read` or `failed` (`failed` is the same
`schema_version`, `path`, `error` object as for analysis).

| Field | Type | Meaning |
|---|---|---|
| `schema_version` | integer | `2` |
| `path` | string | as given, lossy UTF-8 |
| `key` | string or `null` | `TKEY` (MP3, AIFF) or the first `INITIALKEY` (FLAC), as written; `null` for a file without one and for a format with no key tag. A key emptied with `write_key(path, "")` is `""` |

```json
{ "status": "read", "schema_version": 2, "path": "a.mp3", "key": "8A" }
```

`write_key` and `swap_key` (feature `write`), one per call: `status` is
`written`, `unsupported`, `read_only`, `refused` or `failed`. The file is
unchanged in every case but `written`.

| `status` | Fields |
|---|---|
| `written` | `schema_version`, `path`, `key` (the key the tag holds now: a string, `""` for an emptied key, `null` when a swap took it out), `before` (the key it held, as `read_key` reads it; `null`: none) |
| `unsupported` | `schema_version`, `path`, `message`: a format rekordbox writes no key into (M4A, WAV, anything but MP3, AIFF and FLAC) |
| `read_only` | `schema_version`, `path`, `message`: the file is not writable for this user; passed over |
| `refused` | `schema_version`, `path`, `reason`, `message`, `found` (for `key_changed`, the key the tag holds instead of the expected one, `null` for none; `null` for every other reason) |
| `failed` | `schema_version`, `path`, `error` (`{ kind, message }`): `not_found`, `unreadable`, `invalid_options` (the tag cannot hold the key as given: `tags.md`, *The key text*), `internal` (the new file did not check out) |

`reason` is one of `read_only_mode` (the caller's options say read-only;
nothing was looked at: `access.md`), `unreadable_tag`, `repeated_frame`,
`hard_links`, `foreign_owner`, `key_changed`. The set may grow (the Rust enum
is `#[non_exhaustive]`). What each means: `tags.md`, *Outcomes*.

```json
{ "status": "written", "schema_version": 2, "path": "a.mp3", "key": "8A", "before": "Am" }
{ "status": "refused", "schema_version": 2, "path": "a.mp3", "reason": "key_changed",
  "message": "the tag no longer holds the expected key; nothing was written", "found": "Fm" }
{ "status": "unsupported", "schema_version": 2, "path": "b.m4a",
  "message": "rekordbox writes a key only into MP3, AIFF and FLAC files; nothing was written" }
```

## Library

Feature `rekordbox`. `schema_version` is `LIBRARY_SCHEMA_VERSION`. The rules
(copy, queries, path map, lookup by local path, path check, library check)
are in `library.md`.

| Type | Fields |
|---|---|
| library info | `schema_version`, `source` (the path given), `tracks`, `playlists`, `folders`, `smart_playlists`, `histories`, `provenance` |
| track page | `total` (before offset and limit), `tracks` (track summaries) |
| track summary | `schema_version`, `id`, `position` (the list's `#` column), `title`, `artist`, `album`, `genre`, `label`, `key`, `bpm`, `bpm_x100`, `duration_sec`, `rating`, `color` (name), `color_id` (an integer, 0 to 8: the id of the colour `color` names, the value an edit of `color` takes; 0 for none), `date_added`, `file_type` (a tag `format`), `file_size`, `file_name` (as stored), `library_path` (as the library resolves it on this machine), `local_path` (`library_path` through the path map), `mapped` (boolean, **absent** unless a path map is set: whether a pair matched `library_path`; also absent for a track whose library path is empty), `analysis` |
| `analysis` | `analyzed`, `locked`, `has_analysis_file` (booleans) |
| track details | every summary field, flattened in, then `album_artist`, `original_artist`, `composer`, `remixer`, `lyricist`, `mix_name`, `comment`, `message`, `year`, `release_date`, `track_number`, `disc_number`, `bitrate_kbps`, `sample_rate`, `bit_depth`, `play_count`, `date_created`, `cues`, `playlists`, `my_tags` (My Tag references, in the catalog's order; `[]` for none), `artwork_path` (`ImagePath` as stored, share-relative; `null` for none) |
| `cues` | `hot_cues`, `hot_letters` (`ABD`), `memory_cues`, `loops`, `active_loop` |
| playlist reference | `id`, `name`, `path` (names from the root) |
| My Tag reference | `id` (the tag's, as stored), `name` (the tag's), `category` (its category's name) |
| playlist node | `schema_version`, `id`, `parent_id` (`null` at the root), `name`, `kind` (`folder` \| `playlist` \| `smart`), `path` (names from the root, this one last), `position` (among its siblings), `track_count` (a folder: descendants, once each; a smart playlist: what its rule admits now), `track_ids` (**absent** unless asked for; in list order) |
| track outcome | `status` `found` (the track details) or `failed` (`schema_version`, `id`, `error`) |
| colour choice | `id` (an integer, 0 to 8: 0 is No Color), `name` (the colour's name as a track's `color` gives it; `null` for 0). `LibraryCopy::colors` gives a list of them, 0 first |
| My Tag category | `schema_version`, `id` (as stored), `name` (as stored; `""` for none), `tags` (My Tags, in their order; `[]` for none). `LibraryCopy::my_tags` gives a list of them, in their order |
| My Tag | `id` (as stored: what names the tag), `name` (as stored; `""` for none). Two tags can share a name, also in one category |
| artwork image | `schema_version`, `path` (as given), `format` (`jpeg` \| `png`), `size` (bytes), `mtime_ns` (the file's modification time when read, nanoseconds since the Unix epoch, negative before it), `sha256` (64 lowercase hex digits), `width`, `height` (pixels). `check_artwork_image` gives it for an image it takes |
| cue | `schema_version`, `id` (`djmdCue.ID`; `""` for one the index cannot read), `kind` (`memory` \| `hot`; the set may grow), `pad` (`"A"` to `"P"`; `null` for a memory cue and a `Kind` with no pad), `position_ms`, `end_ms` (a loop's end; `null` for a cue point), `active_loop` (boolean), `beats` (`"4"`, `"1/2"`, as stored; `null` for none), `color` (as stored: memory 0 to 7, hot `ColorTableIndex`; `null` for none), `color_name` (memory `Pink` … `Purple`, hot `Color 1` … `Color 16`; `null` for none or a hot colour the picker does not offer), `color_rgb` (a hot colour as upstream paints it, `#RRGGBB`; `null` for none and for a memory cue), `comment` (`""` for none). `LibraryCopy::cues` gives a list of them, in upstream's index order (`library.md`, *Cues*); `LibraryCopy::cue` gives one by its id, with its track's id |
| hot cue colour | `color` (the `ColorTableIndex` a hot cue's colour edit takes), `color_name` (`Color 1` … `Color 16`, the picker's label), `color_rgb` (as upstream paints it, `#RRGGBB`). `hot_cue_colors` gives the sixteen of upstream's app's picker, in its order (`library.md`, *Cues*) |
| artwork image refusal | `reason` (`not_absolute` \| `not_jpeg_or_png` \| `not_a_file` \| `too_large` \| `wrong_signature` \| `undecodable` \| `unreadable`; the set may grow), `message`. `check_artwork_image` gives it for an image it refuses (`library.md`, *Artwork*) |

Fields that can be empty (`artist`, `key`, `bpm`, ...) are `null`, never
absent, with two exceptions: `track_ids` (there only when asked for) and
`mapped` (there only when a path map is set, and the track has a path).
`mapped` is absent rather than `null` so that output without a path map
has the keys SDK `0.2.0` wrote, plus `color_id` and, on the details,
`my_tags` and `artwork_path` (added since). All are optional fields, so the
version stays 1. The cue and the hot cue colour are new types of the surface, additive too.
Smart-playlist members depend on today's date.

```json
{ "status": "found", "schema_version": 1, "id": "10000", "position": 1,
  "title": "Sunrise Groove", "artist": "Alpha", "key": "Am", "bpm": 128.0,
  "bpm_x100": 12800, "color": "Pink", "color_id": 1, "file_type": "mp3",
  "library_path": "/library-prefix/music/a.mp3", "local_path": "/music/a.mp3",
  "mapped": true,
  "analysis": { "analyzed": true, "locked": false, "has_analysis_file": true },
  "cues": { "hot_cues": 3, "hot_letters": "ABD", "memory_cues": 1, "loops": 1,
            "active_loop": true },
  "playlists": [{ "id": "900002", "name": "Warm-up", "path": ["Sets", "Warm-up"] }],
  "my_tags": [{ "id": "71", "name": "Peak", "category": "Situation" }],
  "artwork_path": "/PIONEER/Artwork/3f2/3f2a9c1e-8d4b-4c2a-9e1f-0b7d5a6c4e21/artwork.png" }
```

(Abridged: a real outcome carries every field in the table. Read without a
path map, the same track has no `mapped` key.)

The artwork image check, an image it takes and one it refuses:

```json
{ "schema_version": 1, "path": "/srv/covers/click.png", "format": "png",
  "size": 48213, "mtime_ns": 1796000000123456789, "sha256": "9f86d081…",
  "width": 300, "height": 100 }
{ "reason": "wrong_signature",
  "message": "/srv/covers/click.jpg is named as a JPEG but does not start as one" }
```

A track's cues: a hot cue with a picker colour and a comment, and the
Active Loop with its beats:

```json
[{ "schema_version": 1, "id": "4711", "kind": "hot", "pad": "C", "position_ms": 8000,
   "end_ms": null, "active_loop": false, "beats": null, "color": 22,
   "color_name": "Color 10", "color_rgb": "#28E214", "comment": "Drop" },
 { "schema_version": 1, "id": "4720", "kind": "memory", "pad": null, "position_ms": 40000,
   "end_ms": 41875, "active_loop": true, "beats": "4", "color": null,
   "color_name": null, "color_rgb": null, "comment": "" }]
```

The My Tag catalog, one category with two tags of one name:

```json
[{ "schema_version": 1, "id": "1", "name": "Situation",
   "tags": [{ "id": "71", "name": "Peak" }, { "id": "67", "name": "Warm-up" },
            { "id": "72", "name": "Peak" }] }]
```

### Lookup by local path

`tracks_by_local_path` gives one outcome per path, in input order. `status`
is `found` (the track details, the same object as a track outcome's `found`)
or `failed`:

| Field | Type | Meaning |
|---|---|---|
| `schema_version` | integer | `1` |
| `local_path` | string | as given, lossy UTF-8 |
| `error` | object | `kind` and `message`, below |
| `candidates` | array of strings | the library paths that were tried: the path map backwards (`PathMap::reverse`). Empty when there is none |
| `ids` | array of strings | the ids that matched: every one when the lookup is ambiguous, the one row's (as the index reads it) when it is unaddressable; empty otherwise |

| `error.kind` | When | `message` |
|---|---|---|
| `not_found` | no track is at that local path | ``no track at local path `<path>` ``, plus ` (no path-map pair covers it)` when a map is set and no pair's local prefix covers the path |
| `refused` | several tracks are at that local path | ``local path `<path>` matches N tracks (ids a, b): not guessed`` |
| `refused` | the one track there has an id that is not a number | ``the track at local path `<path>` has an id that is not a number, so it cannot be read`` |

```json
{ "status": "failed", "schema_version": 1, "local_path": "/m/same.mp3",
  "error": { "kind": "refused",
             "message": "local path `/m/same.mp3` matches 2 tracks (ids 10012, 10013): not guessed" },
  "candidates": ["/library-prefix/music/alpha/same.mp3",
                 "/library-prefix/music/bravo/same.mp3", "/m/same.mp3"],
  "ids": ["10012", "10013"] }
```

(The last candidate is the local path itself: no pair's `from` covers it, so
a library path written that way would have this local path too.)

### Path check

`check_paths` gives one path report. Every field is always present; one that
has nothing to say is `null` or an empty array.

| Field | Type | Meaning |
|---|---|---|
| `schema_version` | integer | `1` |
| `source` | string | the `master.db` given |
| `path_map` | string | the map's spec (`from=to;from=to`), `""` when empty |
| `complete` | bool | no unmapped track, and, when files were checked, no `missing`, `wrong_kind` or `error` file in any pair. Information only |
| `tracks` | integer | `without_path + mapped + unmapped` |
| `without_path` | integer | tracks whose library path is empty |
| `mapped`, `unmapped` | integer | tracks a pair covers, and tracks none does |
| `files_checked` | bool | `false` when the check was asked to stat nothing |
| `stat_calls` | integer | stat calls the check made |
| `pairs` | array | one per pair of the map, in map order, also those with 0 tracks; below |
| `unmapped_prefixes` | array | `{ prefix, tracks, examples: [{ id, library_path }] }`, most tracks first, then by prefix. `prefix` is the leading folders of the paths' parent folder, in normal form; `""` for a path with no folder |
| `shared_local_paths` | integer | local paths that two or more mapped tracks land on |
| `shared_examples` | array | `{ local_path, ids }`, by local path |
| `provenance` | object | `sdk_version`, `upstream_tag` |

A pair:

| Field | Type | Meaning |
|---|---|---|
| `from`, `to` | string | as stored in the map |
| `tracks` | integer | tracks this pair maps |
| `root` | path state or `null` | the pair's local folder; `null` when files were not checked |
| `root_error` | string or `null` | the stat's message when `root` is `error` |
| `mount_point` | bool or `null` | whether the root's device differs from its parent folder's; `null` unless the root is present |
| `files` | object or `null` | `{ present, missing, wrong_kind, error, examples }`; `null` when files were not checked |

A file example is `{ id, library_path, local_path, state, error }`: up to the
asked number per state, in collection order; `error` is the stat's message
(or `not checked: ...`) when `state` is `error`, else `null`.

A path state is `present`, `missing`, `wrong_kind` or `error`. For a file,
`wrong_kind` means it exists and is not a regular file. For a pair's root it
means it exists and is not a folder; its tracks then count `missing`.

```json
{ "schema_version": 1, "source": "master-copy.db",
  "path_map": "/library-prefix/music=/local/music", "complete": false,
  "tracks": 12, "without_path": 0, "mapped": 11, "unmapped": 1,
  "files_checked": true, "stat_calls": 22,
  "pairs": [{ "from": "/library-prefix/music", "to": "/local/music", "tracks": 11,
              "root": "present", "root_error": null, "mount_point": false,
              "files": { "present": 10, "missing": 1, "wrong_kind": 0, "error": 0,
                         "examples": [{ "id": "10002",
                                        "library_path": "/library-prefix/music/bravo/b.flac",
                                        "local_path": "/local/music/bravo/b.flac",
                                        "state": "missing", "error": null }] } }],
  "unmapped_prefixes": [{ "prefix": "C:/Music", "tracks": 1,
                          "examples": [{ "id": "10011",
                                         "library_path": "C:\\Music\\Juliet\\b.wav" }] }],
  "shared_local_paths": 0, "shared_examples": [],
  "provenance": { "sdk_version": "0.3.0", "upstream_tag": "v1.11.0" } }
```

(Abridged: only one example is shown for the pair.)

### Library check

`check_library` gives one library check; `library_in_use` gives its `in_use`
object alone. Every field of the check is always present; one that has
nothing to say is `null`. The rules behind each field are in `library.md`
(*Library check*).

| Field | Type | Meaning |
|---|---|---|
| `schema_version` | integer | `1` |
| `source` | string | the `master.db` given |
| `at_rest_and_intact` | bool | the verdict a head decides on: both listings of the folder ran and found nothing, and `quick_check` said `ok`. `false` for anything else |
| `in_use` | object or `null` | `{ in_use, files }`, the two listings (before and after the copy) together: `in_use` (bool) is whether `files` (array of strings, sorted, once each) is not empty, the database's own SQLite sidecar files (the file name given plus `-wal`, `-shm` or `-journal`; nothing else in the folder counts); `null` when not known (a listing failed and the other found nothing, or `master_db` is a link) |
| `in_use_error` | object or `null` | `{ kind, message }`: the first listing that failed (`not_found`, `unreadable`), or `refused` when `master_db` is a symlink or (on unix) has more than one hard link |
| `apps_running` | array of strings | the programs running on this machine that a write is refused for: `rekordbox`, `rekordbox_agent`, `rbxport` (sorted; the set may grow); `[]` for none. Not part of the verdict |
| `apps_running_error` | object or `null` | `{ kind, message }`: why the programs running are not known (`internal`: the process check panicked), `apps_running` then `[]`; `null` when it ran |
| `holders` | array of objects or `null` | `{ pid, name }` per program of this user on this machine that has the database or a sidecar file open, sorted by pid, each pid once; looked for only when `in_use` found sidecar files; `[]` when none was found; `null` when not looked for or the look failed. Not part of the verdict |
| `holders_error` | object or `null` | `{ kind, message }`: why `holders` is `null` though `in_use` found sidecar files: the look failed (`unreadable`; `not_found` when macOS's `lsof` is missing; `unsupported` off Linux and macOS; `internal` when it panicked); `null` otherwise |
| `opened` | bool | the private copy was made, decrypted and loaded |
| `error` | object or `null` | `{ kind, message }`. With `opened` false, why the copy did not open: `not_found`, `unreadable` (a wrong passphrase, a file too damaged to decrypt or load, a source that cannot be read or is not a file, or a temp copy that fails), `refused` (the installed library), `internal` (a failure inside the SDK or upstream). With `opened` true, why `quick_check` could not run |
| `tracks` | integer or `null` | the live tracks; `null` when the copy did not open |
| `unaddressable_tracks` | integer or `null` | live tracks whose id is not a number; `null` when the copy did not open |
| `quick_check` | array of strings or `null` | SQLite's `quick_check`, one line per entry: `["ok"]` when it finds nothing wrong; `null` when it did not run or an error stopped it |
| `intact` | bool or `null` | `true` when `quick_check` said `ok`; `false` when it found problems or any SQLite error on the opened copy stopped it; `null` when it did not run, or failed inside the SDK |
| `provenance` | object | `sdk_version`, `upstream_tag` |

```json
{ "schema_version": 1, "source": "master-copy.db", "at_rest_and_intact": false,
  "in_use": { "in_use": true, "files": ["master.db-shm", "master.db-wal"] },
  "in_use_error": null, "apps_running": ["rekordbox_agent"],
  "apps_running_error": null,
  "holders": [{ "pid": 4121, "name": "sqlitebrowser" }], "holders_error": null,
  "opened": true, "error": null,
  "tracks": 12, "unaddressable_tracks": 1,
  "quick_check": ["*** in database main ***", "Page 42: never used",
                  "Page 43: never used"],
  "intact": false,
  "provenance": { "sdk_version": "<version>", "upstream_tag": "v1.11.0" } }
{ "schema_version": 1, "source": "gone/master.db", "at_rest_and_intact": false,
  "in_use": null,
  "in_use_error": { "kind": "not_found",
                    "message": "not found: cannot list the folder of gone/master.db: No such file or directory (os error 2)" },
  "apps_running": [], "apps_running_error": null, "holders": null,
  "holders_error": null, "opened": false,
  "error": { "kind": "not_found", "message": "not found: gone/master.db" },
  "tracks": null, "unaddressable_tracks": null, "quick_check": null,
  "intact": null,
  "provenance": { "sdk_version": "<version>", "upstream_tag": "v1.11.0" } }
```

### Write checks

`write_checks` gives what the write checks find (`library.md`, *Write
checks*); the edit outcomes carry the same object as `overridden_checks`.
Every field is always present.

| Field | Type | Meaning |
|---|---|---|
| `sidecars` | array of strings | tier 1: the database's own `-wal`, `-shm`, `-journal` in its folder, sorted (the in-use read's `files`) |
| `apps_running` | array of strings | tier 2: `rekordbox`, `rekordbox_agent`, `rbxport` running on this machine, sorted; `[]` for none |
| `holders` | array of objects or `null` | `{ pid, name }` per program of this user on this machine that has the database or a sidecar file open, sorted by pid, each pid once (`name` as the system gives it: on Linux the kernel's 15 bytes; control characters shown as `?`); looked for only when a tier found something; `[]` when none was found; `null` when not looked for (nothing found) or the look failed |
| `holders_error` | object or `null` | `{ kind, message }`: why `holders` is `null` though a tier found something (the kinds as in the library check's `holders_error`); `null` otherwise. Missing from an object written before it: read as `null` |

```json
{ "sidecars": ["master.db-shm", "master.db-wal"],
  "apps_running": ["rekordbox_agent"],
  "holders": [{ "pid": 4121, "name": "sqlitebrowser" }], "holders_error": null }
{ "sidecars": [], "apps_running": ["rekordbox_agent"], "holders": [],
  "holders_error": null }
{ "sidecars": ["master.db-wal"], "apps_running": [], "holders": null,
  "holders_error": { "kind": "not_found",
                     "message": "not found: cannot run /usr/sbin/lsof: No such file or directory (os error 2)" } }
```

### Share check

`share_check`'s problem, `ShareProblem` (`library.md`, *Share check*).
Both fields are always present.

| Field | Type | Meaning |
|---|---|---|
| `reason` | string | `share_missing` or `target_unsafe`, the edits' refusal names; more may come (`ShareReason` is `#[non_exhaustive]`) |
| `message` | string | what was found, naming the path |

```json
{ "reason": "target_unsafe",
  "message": "/srv/copy/share/PIONEER/Artwork/3f2 is not a plain folder (a link or a file): upstream files artwork in a folder of that name, and nothing is written through it" }
```

## Edits

Feature `rekordbox` for the types; `add_track`, `edit_track`,
`edit_my_tags`, `reload_tags`, `delete_tracks`, `edit_playlist` and
`edit_cue` themselves need `write`. `schema_version` is `EDIT_SCHEMA_VERSION`. The rules are in
`library-edits.md`.

### Add outcome

One per `add_track` call; `status` is `added`, `refused` or `failed`.

| `status` | Fields |
|---|---|
| `added` | below |
| `refused` | `schema_version`, `local_path` (as given, lossy UTF-8), `reason`, `message`, `ids` (the rows behind the refusal: the ones already at the path; usually empty) |
| `failed` | `schema_version`, `local_path`, `error` (`{ kind, message }`), `library_changed` (true once the import has started: discard the copy) |

`reason` is one of `read_only_mode`, `target_unsafe`, `not_at_rest`,
`app_running`, `share_missing`, `not_absolute`, `unsupported_format`,
`unreadable`, `unreadable_tag_key`, `drive_substitution`,
`already_in_library`. The set may grow (the Rust enum is
`#[non_exhaustive]`). `not_at_rest` is tier 1 of the write checks (the
database's own sidecar files), `app_running` tier 2 (a program running);
neither refuses with the override.

`added`:

| Field | Type | Meaning |
|---|---|---|
| `schema_version` | integer | `1` |
| `local_path` | string | as given |
| `stored_path` | string | `FolderPath` as stored and read back |
| `pair` | object or `null` | `{ index, from, to }`: the map's pair that maps `stored_path` to the local path (index in map order, sides as stored); `null` when the local path is stored as it is |
| `path_rewritten` | bool | the reviewed `UPDATE` of `FolderPath` ran (the map changed the path the import stored) |
| `id`, `uuid` | string | the new row's |
| `row_only` | bool | the row alone: no analysis, no files |
| `analysis_path` | string or `null` | the `.DAT`'s share-relative path |
| `files` | array | `{ path, size, sha256 }` per file written (`.DAT`, `.EXT`, `.2EX`, in that order; share-relative path; SHA-256 in lowercase hex of the bytes read back); empty for the row alone |
| `bpm`, `bpm_x100` | number, integer or `null` | the analysed tempo |
| `key` | string or `null` | the name of the track's `djmdKey` row, read back, in the row's own notation |
| `analysed_key` | object or `null` | `{ classic, camelot }`: the key the analysis found, in upstream's own names for it (`Dbm`, `12A`), the names upstream's app writes into the file's key tag; there whenever the analysis found a key, a row or not; `null` when it found none and for the row alone (`library-edits.md`, *Keys*) |
| `key_note` | object or `null` | why the analysed key is not on the track: `{ reason: "no_matching_row" \| "not_detected", detected, message }` (`detected` is the analysed classic name, or `null`) |
| `spelling_note` | object or `null` | `{ message, folders }`; each folder `{ folder, library, letter_case, unicode_form }`: the folder as stored, the library's spellings of it, and how they differ |
| `length_sec` | integer | `djmdContent.Length`, read back |
| `beats`, `first_beat_ms` | integer or `null` | the grid written; `null` for the row alone |
| `artwork_path` | string or `null` | `ImagePath`: the local file's embedded artwork as the import filed it |
| `overridden_checks` | object or `null` | what the write checks found and the caller's override let through: `{ sidecars, apps_running, holders, holders_error }` (*Write checks*; the holders are those the checks found, the read-back does not look for them), the first check's, the add's second check's and the read-back's listing merged, each once; `null` without the override, and when nothing was found (`library-edits.md`, *The target and the write checks*) |

```json
{ "status": "added", "schema_version": 1,
  "local_path": "/local/music/set/click 120.wav",
  "stored_path": "/Volumes/Music/set/click 120.wav",
  "pair": { "index": 0, "from": "/Volumes/Music", "to": "/local/music" },
  "path_rewritten": true, "id": "123456789",
  "uuid": "1a2b3c4d5-e6f7-4a8b-9c0d-1e2f3a4b5c6d", "row_only": false,
  "analysis_path": "/PIONEER/USBANLZ/1a2/b3c4d5-e6f7-4a8b-9c0d-1e2f3a4b5c6d/ANLZ0000.DAT",
  "files": [{ "path": "/PIONEER/USBANLZ/1a2/b3c4d5-e6f7-4a8b-9c0d-1e2f3a4b5c6d/ANLZ0000.DAT",
              "size": 1932, "sha256": "<64 hex digits>" }],
  "bpm": 120.0, "bpm_x100": 12000, "key": "8A",
  "analysed_key": { "classic": "Am", "camelot": "8A" }, "key_note": null,
  "spelling_note": null, "length_sec": 90, "beats": 180, "first_beat_ms": 3,
  "artwork_path": null, "overridden_checks": null }
```

(Abridged: `files` has all three.)

### Edit outcome

One per `edit_track` call; `status` is `edited`, `refused` or `failed`.

| `status` | Fields |
|---|---|
| `edited` | below |
| `refused` | `schema_version`, `id`, `field`, `value` (both as given), `reason`, `message` |
| `failed` | `schema_version`, `id`, `field`, `value`, `error` (`{ kind, message }`), `library_changed` (true once upstream's call has started: discard the copy); for an `artwork` set only, `share_changed` and `share_files` (below). Any `failed` stops a run of edits on the copy (`library-edits.md`, *Several edits on one copy*) |

`reason` is one of `read_only_mode`, `target_unsafe`, `not_at_rest`,
`app_running`, `not_found`, `invalid_value`, `share_missing` (an artwork
set: the copy has no share folder; new in `0.12.0`), and for a reload only
`file_unreachable`, `unsupported_format`, `unreadable` (*Reload outcome*;
new in `0.12.0`). The set may grow (the Rust enum is `#[non_exhaustive]`). `field` is one of `title`, `artist`,
`album`, `genre`, `label`, `original_artist`, `composer`, `remixer`,
`lyricist`, `year`, `track_number`, `disc_number`, `play_count`, `key`,
`rating`, `color`, `comment`, `analysis_lock`, `artwork` (also
`#[non_exhaustive]`; `artwork` new in `0.12.0`). Each `field` name but
`analysis_lock` and `artwork` is also a key of the track details
(*Library*), and that key holds what `before` shows, and after the edit
what `after` shows; for `analysis_lock` it is `analysis.locked`, a boolean
that `before` and `after` give as `1` or `0` (`tests/edit_track.rs`); for
`artwork` it is `artwork_path` (`tests/edit_artwork.rs`).

A failed `artwork` set adds (`library-edits.md`, *Artwork*):

| Field | Type | Meaning |
|---|---|---|
| `share_changed` | bool | `share/PIONEER/Artwork`, listed again, holds an entry it did not hold before upstream's call, lacks one, or could not be listed; `false` when the failure came before the call |
| `share_files` | array of strings, absent | the files the new entries hold (upstream's, which no row may name), share-relative, in name order; reported, never removed. Absent when the listing could not be taken |

Both are absent for a clear (which writes no file) and for every other
field, so an outcome written before them reads as before.

`edited`:

| Field | Type | Meaning |
|---|---|---|
| `schema_version` | integer | `1` |
| `id` | string | the track, as given |
| `title` | string | the track's title before the edit (a title edit's new one is `after`) |
| `field`, `value` | string | as given |
| `column` | string | the `djmdContent` column written (`GenreID`, `Rating`, ...) |
| `changed` | bool | upstream wrote a different value into the column; for `analysis_lock`, bit 7 changed. `false` when the track already showed the value: then, for every field but `analysis_lock`, its row, `rb_local_usn` and `updated_at` are as they were; upstream writes the analysis lock's row either way (`library-edits.md`, *Editing a field*). An artwork set is always `true` (a new folder and path); a clear of a track without artwork is `false`, nothing written |
| `before`, `after` | string, integer or `null` | the field as the track details show it: a name, a number, the colour's name in this library, text, the analysis lock as `1` or `0`; `null` for none (an empty reference, a year or track number of 0, no key, no colour) |
| `stored_before`, `stored_after` | string, integer or `null` | the column as stored: a reference's or the key's row id and the colour id as text, numbers as integers, `null` for NULL |
| `stored_path` | string | `FolderPath` as stored |
| `local_path` | string | the library path through the path map, as the library reads give it |
| `mapped` | bool, absent | whether a pair of the map matched; absent when no map is set, as in the library reads |
| `artwork_files` | array, absent | for `artwork` only: each file the call wrote into the share, read back, `{ path, size, sha256 }` (as an add's `files`), the path share-relative, in name order (`artwork.<ext>`, `artwork_m.jpg`, `artwork_s.jpg`); `[]` for a clear. Absent for every other field |
| `artwork_files_kept` | array of strings, absent | for `artwork` only, a set or a clear of a track that had artwork: the old artwork's files, which stay in the share, share-relative, in name order (the file `ImagePath` named, and its `<stem>_m.jpg` and `<stem>_s.jpg` where they are); `[]` when none is there. Absent for a track without artwork and every other field (`library-edits.md`, *Artwork*) |
| `overridden_checks` | object or `null` | what the write checks found and the caller's override let through: `{ sidecars, apps_running, holders, holders_error }` (*Write checks*; the holders are those the check found, the read-back does not look for them), the check's and the read-back's listing merged, each once; `null` without the override, and when nothing was found (`library-edits.md`, *The target and the write checks*) |

```json
{ "status": "edited", "schema_version": 1, "id": "123456789",
  "title": "click 120", "field": "genre", "value": "Techno",
  "column": "GenreID", "changed": true, "before": "House", "after": "Techno",
  "stored_before": "41", "stored_after": "987654321",
  "stored_path": "/Volumes/Music/set/click 120.aiff",
  "local_path": "/local/music/set/click 120.aiff", "mapped": true,
  "overridden_checks": { "sidecars": ["master.db-shm", "master.db-wal"],
                         "apps_running": [],
                         "holders": [{ "pid": 4121, "name": "sqlitebrowser" }],
                         "holders_error": null } }
```

An artwork set (abridged `sha256`):

```json
{ "status": "edited", "schema_version": 1, "id": "123456789", "title": "click 120",
  "field": "artwork", "value": "/srv/covers/click.png", "column": "ImagePath",
  "changed": true, "before": null,
  "after": "/PIONEER/Artwork/3f2/3f2a9c1e-8d4b-4c2a-9e1f-0b7d5a6c4e21/artwork.png",
  "stored_before": "",
  "stored_after": "/PIONEER/Artwork/3f2/3f2a9c1e-8d4b-4c2a-9e1f-0b7d5a6c4e21/artwork.png",
  "stored_path": "/Volumes/Music/set/click 120.aiff",
  "local_path": "/local/music/set/click 120.aiff", "mapped": true,
  "artwork_files": [
    { "path": "/PIONEER/Artwork/3f2/3f2a9c1e-8d4b-4c2a-9e1f-0b7d5a6c4e21/artwork.png", "size": 48213, "sha256": "…" },
    { "path": "/PIONEER/Artwork/3f2/3f2a9c1e-8d4b-4c2a-9e1f-0b7d5a6c4e21/artwork_m.jpg", "size": 9120, "sha256": "…" },
    { "path": "/PIONEER/Artwork/3f2/3f2a9c1e-8d4b-4c2a-9e1f-0b7d5a6c4e21/artwork_s.jpg", "size": 2311, "sha256": "…" } ],
  "overridden_checks": null }
```

### My Tag edit outcome

One per `edit_my_tags` call; `status` is `edited`, `refused` or `failed`.

| `status` | Fields |
|---|---|
| `edited` | below |
| `refused` | `schema_version`, `id`, `field` (`my_tags`), `op`, `tags` (both as given), `reason`, `message` |
| `failed` | `schema_version`, `id`, `field`, `op`, `tags`, `error` (`{ kind, message }`), `library_changed` (true once upstream's call has started: discard the copy). Any `failed` stops a run of edits on the copy (`library-edits.md`, *Several edits on one copy*) |

`reason` is one of the edit outcome's: `read_only_mode`, `target_unsafe`,
`not_at_rest`, `app_running`, `not_found`, `invalid_value` (upstream
refuses a tag: `no My Tag <id>`). `op` is one of `replace`, `add`,
`remove` (the Rust enum is `#[non_exhaustive]`).

`edited`:

| Field | Type | Meaning |
|---|---|---|
| `schema_version` | integer | `1` |
| `id` | string | the track, as given |
| `title` | string | the track's title |
| `field` | string | always `my_tags` |
| `op` | string | as given |
| `tags` | array of strings | the tag ids, as given |
| `changed` | bool | the track's set of tags changed. `false` when it already was as asked: then upstream wrote nothing (no row, the update counter as it was) |
| `before`, `after` | array | the track's tags, each once, `{ id, name, category }`: the catalog's in its order, named as the track details' `my_tags` names them, then any id the catalog does not list (a hand-edited library's), in id order (the ids' text order: `10` before `9`), with `name` and `category` empty |
| `rows` | integer | the `djmdSongMyTag` rows upstream wrote: one per membership taken off (tombstoned) and one per tag put on; `0` when nothing changed |
| `stored_path` | string | `FolderPath` as stored |
| `local_path` | string | the library path through the path map, as the library reads give it |
| `mapped` | bool, absent | whether a pair of the map matched; absent when no map is set, as in the library reads |
| `overridden_checks` | object or `null` | as in the edit outcome |

```json
{ "status": "edited", "schema_version": 1, "id": "123456789",
  "title": "click 120", "field": "my_tags", "op": "add", "tags": ["67"],
  "changed": true,
  "before": [{ "id": "71", "name": "Peak", "category": "Situation" }],
  "after": [{ "id": "71", "name": "Peak", "category": "Situation" },
            { "id": "67", "name": "Warm-up", "category": "Situation" }],
  "rows": 1, "stored_path": "/Volumes/Music/set/click 120.aiff",
  "local_path": "/local/music/set/click 120.aiff", "mapped": true,
  "overridden_checks": null }
```

### Reload outcome

One per `reload_tags` call; `status` is `reloaded`, `refused` or `failed`
(`library-edits.md`, *Reload Tag*).

| `status` | Fields |
|---|---|
| `reloaded` | below |
| `refused` | `schema_version`, `id` (as given), `reason`, `message`, `file` (the path upstream would read, once the track is found and its stored path resolved; absent before) |
| `failed` | `schema_version`, `id`, `error` (`{ kind, message }`), `library_changed` (true once upstream's call has started: discard the copy), `share_changed`, `share_files` (below). Any `failed` stops a run of reloads on the copy (`library-edits.md`, *Several edits on one copy*) |

`reason` is one of the edit outcome's: `read_only_mode`, `target_unsafe`
(the target, or the share guard of a track with no artwork),
`not_at_rest`, `app_running`, `not_found`, `share_missing` (a track with no
artwork, and the copy has no share folder), `file_unreachable` (the file
upstream reads, the track's stored path as the library resolves it on this
machine, is not a regular file here, or the track has no stored path, or
it is not absolute; the message names the path map's local path when the
map covers it, which is not read), `unsupported_format`, `unreadable`.

| Field of `failed` | Type | Meaning |
|---|---|---|
| `share_changed` | bool | `share/PIONEER/Artwork`, listed again after the failure, holds an entry it did not hold before upstream's call, lacks one, or could not be listed: upstream files a track's cover while its transaction is open, so a failure after it leaves the files. `false` when the failure came before the call, and for a track that had artwork |
| `share_files` | array of strings, absent | the files the new entries hold, share-relative, in name order: files no row names; reported, never removed. `[]` with `share_changed: false`; absent when the listing could not be taken |

`reloaded`:

| Field | Type | Meaning |
|---|---|---|
| `schema_version` | integer | `1` |
| `id` | string | the track, as given |
| `title` | string | the track's title before the reload |
| `stored_path` | string | `FolderPath` as stored |
| `file` | string | the file upstream read: the stored path as the library resolves it on this machine, never the path map's |
| `local_path` | string | the library path through the path map, as the library reads give it |
| `mapped` | bool, absent | whether a pair of the map matched; absent when no map is set, as in the library reads |
| `changed` | bool | a value of the row changed. `false` when the file's tags hold what the row holds: the row is written all the same, its `rb_local_usn` and `updated_at` moved |
| `columns_written` | integer | how many columns upstream wrote, each with an update number of its own: every column the file's tags fill, also when its value stays. Never `0` |
| `changes` | array | each column whose value changed, in upstream's order: `{ column, before, after }` as stored (text, an integer, or `null`), with `before_name` and `after_name` (the row's `Name`, a key's `ScaleName`) for `ArtistID`, `AlbumID`, `GenreID`, `LabelID`, `OrgArtistID`, `ComposerID`, `RemixerID` and `KeyID`, each absent when the id names no row |
| `new_rows` | array | the lookup rows the reload made, `{ table, id, name }`, by table (`djmdArtist`, `djmdAlbum`, `djmdGenre`, `djmdLabel`, `djmdKey`) then id; a key the library holds under another name gets its own `djmdKey` row, named as the tag spells it |
| `cover` | string | `written` (a track with no artwork: the file's picture filed), `kept` (the track had artwork), `none` (the file holds no picture), `passed_over` (it holds one upstream did not take: not a JPEG or PNG that decodes, or one it could not file). The set may grow (`#[non_exhaustive]`) |
| `artwork_files` | array | for `written`: the cover's three files, read back, `{ path, size, sha256 }` (as an artwork set's), share-relative, in name order; `[]` otherwise |
| `overridden_checks` | object or `null` | as in the edit outcome |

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

A refusal of a track whose file is another machine's, through a map:

```json
{ "status": "refused", "schema_version": 1, "id": "10001", "reason": "file_unreachable",
  "message": "Reload Tag reads /Volumes/Music/set/a.aiff (the path the library resolves on this machine), and it is not a file here; the path map gives /srv/music/set/a.aiff for it, which is not read: Reload Tag reads the path the library resolves on this machine; the path map is not used",
  "file": "/Volumes/Music/set/a.aiff" }
```

### Delete outcome

One per `delete_tracks` call; `status` is `deleted`, `refused` or `failed`.

| `status` | Fields |
|---|---|
| `deleted` | below |
| `refused` | `schema_version`, `ids` (as given), `reason`, `message` |
| `failed` | `schema_version`, `ids` (as given), `error` (`{ kind, message }`), `library_changed` (true once upstream's removal has been called: discard the copy). No ids is `failed` with `error.kind` `invalid_options` and `library_changed: false` |

`reason` is one of `read_only_mode`, `target_unsafe`, `not_at_rest`,
`app_running`. The set may grow (the Rust enum is `#[non_exhaustive]`).

`deleted`:

| Field | Type | Meaning |
|---|---|---|
| `schema_version` | integer | `1` |
| `tracks` | array | the tracks removed, in input order, each once; empty when none of the ids was a live track |
| `not_found` | array of strings | the ids given that are not live tracks (and those that are not a number in their own decimal spelling), in input order, each once: passed over, as upstream passes them over |
| `rows` | integer | the rows upstream's removal changed: the tracks and their playlist entries (the renumbered entries are not counted) |
| `overridden_checks` | object or `null` | what the write checks found and the caller's override let through: `{ sidecars, apps_running, holders, holders_error }` (*Write checks*; the holders are those the check found, the read-back does not look for them), the check's and the read-back's listing merged, each once; `null` without the override, and when nothing was found (`library-edits.md`, *The target and the write checks*) |

Each track:

| Field | Type | Meaning |
|---|---|---|
| `id`, `title` | string | the track |
| `stored_path` | string | `FolderPath` as stored |
| `local_path` | string | the library path through the path map, as the library reads give it: the file stays there |
| `mapped` | bool, absent | whether a pair of the map matched; absent when no map is set, as in the library reads |
| `analysis_path` | string or `null` | `AnalysisDataPath` as stored (share-relative): the `.DAT` the share folder still holds, `.EXT` and `.2EX` beside it |
| `artwork_path` | string or `null` | `ImagePath` as stored (share-relative): the artwork file the share folder still holds |
| `playlists` | array | `{ id, name, path }` per playlist the track was removed from, as the library reads name them (`path` from the root), in the order of the playlist tree |

```json
{ "status": "deleted", "schema_version": 1,
  "tracks": [{ "id": "123456789", "title": "click 120",
               "stored_path": "/Volumes/Music/set/click 120.aiff",
               "local_path": "/local/music/set/click 120.aiff", "mapped": true,
               "analysis_path": "/PIONEER/USBANLZ/1a2/b3c4d5-e6f7-4a8b-9c0d-1e2f3a4b5c6d/ANLZ0000.DAT",
               "artwork_path": null,
               "playlists": [{ "id": "55", "name": "Warm-up", "path": ["Sets", "Warm-up"] }] }],
  "not_found": [], "rows": 2, "overridden_checks": null }
```

### Playlist outcome

One per `edit_playlist` call; `status` is `edited`, `refused` or `failed`,
and `op` is the change: `create`, `rename`, `delete`, `add_tracks`,
`remove_tracks` or `reorder` (the set may grow: the Rust enum is
`#[non_exhaustive]`).

| `status` | Fields |
|---|---|
| `edited` | below |
| `refused` | `schema_version`, `op`, `id` (a rename's or a delete's node, or a member edit's playlist, as given) or `parent` (a create's, as given; absent for the top of the tree), `reason`, `message` |
| `failed` | `schema_version`, `op`, `id` (a rename's or a delete's node, or a member edit's playlist, as given; for a create, the node it made when the copy holds one), `parent` (a create's, as given; absent for the top), `error` (`{ kind, message }`; `kind` `invalid_options` for a member edit with no track, with `library_changed` false), `library_changed` (true once upstream's call has started: discard the copy; a create at an index may have left its node, last). Any `failed` stops a run of edits on the copy |

`reason` is one of `read_only_mode`, `target_unsafe`, `not_at_rest`,
`app_running`, `not_found`, `wrong_kind`, `invalid_value`. The set may grow
(the Rust enum is `#[non_exhaustive]`).

`edited`:

| Field | Type | Meaning |
|---|---|---|
| `schema_version` | integer | `1` |
| `op` | string | `create`, `rename`, `delete`, `add_tracks`, `remove_tracks` or `reorder` |
| `playlist` | object | `{ id, name, kind, path }`, as the library reads give it (`kind` `folder`, `playlist` or `smart`; `path` the names from the top, this one last): the node made, the node renamed (its new name), the node deleted (as it was), a member edit's playlist |
| `changed` | bool | what the change changed: for a create and a delete, the tree (always); for a rename, whether the name differs. A rename to the name the node has is not called, as upstream's app does not call it: nothing is written (`library-edits.md`, *Playlists*). For a member edit, whether the playlist's tracks in their order differ: an add with nothing new and a remove with nothing found write nothing; a reorder writes every entry either way, and the order a playlist not numbered 1 to n has numbers it 1 to n with `changed` false (`rows` shows the writes) |
| `rows` | integer | the rows written: a create's node, and with an index each of its parent's other children; a rename's node (0 for the name it has); a delete's nodes and their track entries; an add's new entries; a remove's entries taken out and those numbered again; a reorder's every entry |
| `index` | integer, absent | a create: where the node is among its parent's children, from 0 |
| `before`, `after` | string or array, absent | a rename: the name before and after (a string). A member edit: the playlist's tracks before and after, as track ids in its order (an array; a track held twice twice) |
| `removed` | array, absent | a delete: `{ id, name, kind, path, track_count }` for the node and every node under it, in the order of the tree, the node first. `track_count` is the track entries it held, each taken out with it (a track in it twice counts twice; a folder and an intelligent playlist hold none). The tracks stay in the collection |
| `already_in_playlist` | array, absent | an add: the track ids given that the playlist held already, passed over, in the order given; `[]` when it held none, and with `allow_duplicates` (they are added again) |
| `not_in_playlist` | array, absent | a remove or a reorder: the track ids given that the playlist did not hold, in the order given (upstream passes them over); `[]` when it held each |
| `overridden_checks` | object or `null` | what the write checks found and the caller's override let through: `{ sidecars, apps_running, holders, holders_error }` (*Write checks*), the check's and the read-back's listing merged, each once; `null` without the override, and when nothing was found (`library-edits.md`, *The target and the write checks*) |

```json
{ "status": "edited", "schema_version": 1, "op": "create",
  "playlist": { "id": "88", "name": "Warm-up", "kind": "playlist", "path": ["Sets", "Warm-up"] },
  "changed": true, "rows": 3, "index": 1, "overridden_checks": null }
{ "status": "edited", "schema_version": 1, "op": "delete",
  "playlist": { "id": "12", "name": "Sets", "kind": "folder", "path": ["Sets"] },
  "changed": true, "rows": 5,
  "removed": [{ "id": "12", "name": "Sets", "kind": "folder", "path": ["Sets"], "track_count": 0 },
              { "id": "55", "name": "Warm-up", "kind": "playlist", "path": ["Sets", "Warm-up"], "track_count": 2 },
              { "id": "57", "name": "Fast", "kind": "smart", "path": ["Sets", "Fast"], "track_count": 0 }],
  "overridden_checks": null }
{ "status": "edited", "schema_version": 1, "op": "add_tracks",
  "playlist": { "id": "55", "name": "Warm-up", "kind": "playlist", "path": ["Sets", "Warm-up"] },
  "changed": true, "rows": 2, "before": ["101", "102"], "after": ["101", "102", "103", "104"],
  "already_in_playlist": ["101"], "overridden_checks": null }
{ "status": "edited", "schema_version": 1, "op": "remove_tracks",
  "playlist": { "id": "55", "name": "Warm-up", "kind": "playlist", "path": ["Sets", "Warm-up"] },
  "changed": true, "rows": 2, "before": ["101", "102"], "after": ["102"],
  "not_in_playlist": ["999"], "overridden_checks": null }
{ "status": "failed", "schema_version": 1, "op": "create", "id": "88", "parent": "12",
  "error": { "kind": "internal", "message": "creating the playlist: upstream refused: local update counter overflow; the copy holds the new node `88`, last under `12`, not at index 0: upstream made it, then failed to move it there (the create is partial)" },
  "library_changed": true }
```

### Cue outcome

One per `edit_cue` call; `status` is `edited`, `refused` or `failed`, and
`op` is the change: `add`, `add_loop`, `pad`, `color`, `comment`,
`active_loop` or `delete` (the set may grow: the Rust enum is
`#[non_exhaustive]`).

| `status` | Fields |
|---|---|
| `edited` | below |
| `refused` | `schema_version`, `op`, `track` (an add's, as given) or `cue` (an edit's, as given), `reason`, `message` |
| `failed` | `schema_version`, `op`, `track` or `cue` (as for `refused`), `error` (`{ kind, message }`), `library_changed` (true once upstream's call has started: discard the copy; never for a change not called, a match or a pad move to the cue's own pad), `partial_cue` (string, absent: a loop add whose start was written and whose end was not, the id of the cue it left with no end, as the same session read it after the failure: a new row shaped as upstream's start, with the update number the edit foresaw; another new row is never named, only listed in the message; the message says so too). Any `failed` stops a run of edits on the copy |

`reason` is one of `read_only_mode`, `not_at_rest`, `target_unsafe`,
`app_running`, `not_found`, `invalid_value`, `wrong_kind`, `pad_taken`,
`memory_full`. The set may grow (the Rust enum is `#[non_exhaustive]`).

`edited`:

| Field | Type | Meaning |
|---|---|---|
| `schema_version` | integer | `1` |
| `op` | string | `add`, `add_loop`, `pad`, `color`, `comment`, `active_loop` or `delete` |
| `track` | object | `{ id, title }`: the track whose cues the change touched, as the library reads give it |
| `cue` | string | the cue: the one an add (or a loop add) made, the MEMORY entry a memory add matched, or the one edited (`djmdCue.ID`, as `LibraryCopy::cues` gives it) |
| `changed` | bool | whether the track's cues changed: an add (not a match), a pad move to another pad, an Active Loop turned on or off and a delete do; a colour or a comment the cue holds already does not, though it is written again (`rows` 1), as upstream's app writes it (an empty comment on a NULL `Comment`, or no colour on a NULL one, is a change); a pad move to the cue's own pad and an Active Loop in the state it has write nothing |
| `matched` | bool, absent | a memory add, a cue point or a loop: `true` when a MEMORY entry within 20 ms was taken for it (a loop: a memory loop within 20 ms at both ends) and nothing was written (`cue` names it), `false` when the cue was added. Absent for every other change |
| `rows` | integer | the `djmdCue` rows upstream wrote: 1 for an add (a loop add's one row, written twice: its start, then its end), a colour, a comment and a delete; the cue and each hot cue shifted for a pad move; the cue and the Active Loop it cleared for an Active Loop turned on; 0 for a match, a pad move to the cue's own pad and an Active Loop in the state it has |
| `before`, `after` | object or `null` | the cue before and after, each a cue as `LibraryCopy::cues` gives it (*Library*, with that surface's `schema_version`); `before` is `null` for an add (a match included), `after` `null` for a delete |
| `shifted` | array, absent | a pad move: each other hot cue it moved, `{ cue, from, to }` (pads `"A"` to `"P"`), in pad order; `[]` for none and for a move to the cue's own pad. Absent for every other change |
| `active_loop_cleared` | string or `null`, absent | an Active Loop change: the cue that was the track's Active Loop and went back to a plain memory loop when this one was turned on, or `null` when none did (and for a turn off). Absent for every other change. Rekordbox keeps one Active Loop a track; should a track hold several, upstream clears each and `rows` counts them all, but this names the first by id only |
| `overridden_checks` | object or `null` | as for a playlist edit (*Playlist outcome*) |

```json
{ "status": "edited", "schema_version": 1, "op": "pad",
  "track": { "id": "123456789", "title": "click 120" },
  "cue": "4711", "changed": true, "rows": 3,
  "before": { "schema_version": 1, "id": "4711", "kind": "hot", "pad": "C", "position_ms": 8000,
              "end_ms": null, "active_loop": false, "beats": null, "color": 22,
              "color_name": "Color 10", "color_rgb": "#28E214", "comment": "Drop" },
  "after":  { "schema_version": 1, "id": "4711", "kind": "hot", "pad": "A", "position_ms": 8000,
              "end_ms": null, "active_loop": false, "beats": null, "color": 22,
              "color_name": "Color 10", "color_rgb": "#28E214", "comment": "Drop" },
  "shifted": [{ "cue": "4702", "from": "A", "to": "B" }, { "cue": "4705", "from": "B", "to": "C" }],
  "overridden_checks": null }
{ "status": "edited", "schema_version": 1, "op": "add",
  "track": { "id": "123456789", "title": "click 120" },
  "cue": "4720", "changed": false, "matched": true, "rows": 0, "before": null,
  "after": { "schema_version": 1, "id": "4720", "kind": "memory", "pad": null, "position_ms": 40000,
             "end_ms": null, "active_loop": false, "beats": null, "color": 4,
             "color_name": "Green", "color_rgb": null, "comment": "" },
  "overridden_checks": null }
{ "status": "refused", "schema_version": 1, "op": "add", "track": "123456789",
  "reason": "pad_taken",
  "message": "hot cue B is set (cue 4711): upstream's app adds no cue to a pad that holds one" }
{ "status": "failed", "schema_version": 1, "op": "add_loop", "track": "123456789",
  "error": { "kind": "internal", "message": "adding the loop: the end refused; the loop's start was written as cue 4711 on pad C, with no end: the add is partial" },
  "library_changed": true, "partial_cue": "4711" }
```

### The stored path

`LibraryPathFor` (`PathMap::library_path_for`): `{ path, pair_index }`, the
library path in normal form and the pair's index in map order, or `null`
when the local path is stored as it is.

### Read-back

| Type | Fields |
|---|---|
| row snapshot | `schema_version`, `id`, `folder_path`, `file_name_l`, `rb_file_id` (decimal text), `uuid`, `analysed`, `analysis_data_path`, `content_link`, `analysis_updated`, `track_info_updated`, `key_id`, `key_name`, `image_path`. Text as stored; numbers as integers; `null` for NULL (and for a number column holding something that is not a number) |
| analysis files summary | `schema_version`, `analysis_path` (as given), `files` (`.DAT`, `.EXT`, `.2EX`, each `{ extension, path, present, size, sections, ppth }`), `beats`, `first_beat_ms`, `grid_bpm_x100`, `waveforms` (an object: section tag to its entries), `has_3ex` |

The table dump behind `LibraryCopy::tables` (`{ name, columns, rows }`) is
doc-hidden tooling, not part of the versioned shape.

## USB

Feature `rekordbox`: USB export to a folder (`usb-export.md`). Its own
surface, with its own version: `schema_version` is `USB_SCHEMA_VERSION`,
`1`. The rules are in `usb-export.md`.

### Export request

`ExportRequest`: `{ playlists, tracks, mode }`. `playlists` and `tracks`
are arrays of ids as strings (`djmdPlaylist.ID`, a folder's included, and
`djmdContent.ID`), each in its own decimal spelling; `mode` is `add` (the
set may grow: the Rust enum is `#[non_exhaustive]`, and so is the struct).

```json
{ "playlists": ["900002", "900001"], "tracks": ["10009"], "mode": "add" }
```

### Export preview

One per `LibraryCopy::preview_export` call.

| Field | Type | Meaning |
|---|---|---|
| `schema_version` | integer | `1` |
| `folder` | object | `{ path, state, writer, this_library }`: the folder as given (lossy UTF-8); `state` `busy`, `recovery_pending`, `empty` or `export`, `null` when the folder was not looked into (refused before: not there, not a folder, unsafe); `writer` `rbxport`, `rekordbox` or `unknown`, `null` with no export; `this_library` a bool by the app's rule, `null` when the folder holds no record that names a library |
| `selection` | object | `{ playlists, loose, tracks }` below; empty (`[]`, `[]`, `0`) when refused before the selection is built |
| `verdict` | string | `would_export`, `up_to_date`, `would_recover_first` or `would_refuse` (the set may grow) |
| `refusal` | object or `null` | with `would_refuse` only: `{ reason, message }` |
| `counts` | object or `null` | upstream's estimate: `{ tracks_new, tracks_changed, tracks_kept, tracks_removed, tracks_missing, tracks_adopted }` (integers; `tracks_adopted` is part of `tracks_kept`). Given with `would_export`, `up_to_date` and a `no_space` refusal; `null` otherwise |
| `space` | object or `null` | with `counts`: `{ copy_bytes, reuse_bytes, freed_bytes, peak_bytes, net_additional_bytes, available_bytes, enough_space, approximate, unknown_size }`. Bytes as integers (`net_additional_bytes` may be negative); `available_bytes` and `enough_space` `null` when unknown |
| `missing` | array | each track of the whole built selection whose audio is not a file here, in selection order (information: never a refusal; the export skips such tracks and reports them): `{ id, title, path, local_path, playlists }`. `path` is the path the export would read (the stored one); `local_path` the path map's for it, `null` when no pair covers it; `playlists` the selected playlists that hold it, each `{ id, path }` with its breadcrumb (`Sets / Warm-up`), `[]` for a track in no playlist |

`selection.playlists`: each `{ id, name, path, folder, entries, origin }`
in the selection's order (the library tree's), then the folder's own that
the export leaves as they are. `id` is a string, `null` for a kept
playlist that is not the library's; `path` the breadcrumb; `entries` the
entries (repeats counted, 0 for a folder); `origin` `asked`, `held` or
`kept` (the set may grow). `selection.loose`: the tracks in no playlist,
each `{ id, title, origin }` (`asked` or `held`). `selection.tracks`: the
selection's tracks, each counted once.

`refusal.reason` is one of `read_only_mode`, `app_running`, `not_found`,
`target_unsafe`, `folder_busy`, `nothing_to_export`,
`no_space`, `conflict`; the preview gives `not_found`, `target_unsafe`,
`nothing_to_export`, `folder_busy`, `no_space` and `conflict`. The set may
grow (the Rust enum is `#[non_exhaustive]`). A `conflict`'s message is
upstream's own.

```json
{ "schema_version": 1,
  "folder": { "path": "/work/usb", "state": "export", "writer": "rbxport", "this_library": true },
  "selection": {
    "playlists": [
      { "id": "900001", "name": "Sets", "path": "Sets", "folder": true, "entries": 0, "origin": "asked" },
      { "id": "900002", "name": "Warm-up", "path": "Sets / Warm-up", "folder": false, "entries": 3, "origin": "asked" },
      { "id": "900005", "name": "Peak", "path": "Peak", "folder": false, "entries": 4, "origin": "held" },
      { "id": null, "name": "Player set", "path": "Player set", "folder": false, "entries": 2, "origin": "kept" } ],
    "loose": [ { "id": "10009", "title": "Mid Tempo", "origin": "asked" } ],
    "tracks": 9 },
  "verdict": "would_export", "refusal": null,
  "counts": { "tracks_new": 4, "tracks_changed": 1, "tracks_kept": 3, "tracks_removed": 2,
              "tracks_missing": 1, "tracks_adopted": 1 },
  "space": { "copy_bytes": 41000000, "reuse_bytes": 30500000, "freed_bytes": 12000000,
             "peak_bytes": 44200000, "net_additional_bytes": 29700000,
             "available_bytes": 58000000000, "enough_space": true,
             "approximate": true, "unknown_size": false },
  "missing": [ { "id": "10011", "title": "Windows Track", "path": "C:\\Music\\Juliet\\windows-track.wav",
                 "local_path": "/srv/music/Juliet/windows-track.wav",
                 "playlists": [ { "id": "900002", "path": "Sets / Warm-up" } ] } ] }
{ "schema_version": 1,
  "folder": { "path": "/work/usb", "state": "recovery_pending", "writer": "rbxport", "this_library": true },
  "selection": { "playlists": [], "loose": [], "tracks": 0 },
  "verdict": "would_recover_first", "refusal": null, "counts": null, "space": null, "missing": [] }
{ "schema_version": 1,
  "folder": { "path": "/work/usb", "state": "export", "writer": "rbxport", "this_library": false },
  "selection": { "playlists": [], "loose": [], "tracks": 0 },
  "verdict": "would_refuse",
  "refusal": { "reason": "conflict",
               "message": "This USB belongs to a different or older unverified master library. Import its contents in rekordbox before changing its ownership." },
  "counts": null, "space": null, "missing": [] }
```

(The second and third are shortened: a `would_recover_first` gives the
selection and the missing tracks, and a `conflict` the selection.)

### Export outcome

One per `export_to_folder` call (feature `write`; the types need
`rekordbox` only). The `status` field tells the four apart.

| `status` | Fields |
|---|---|
| `exported` | `schema_version`, `folder` (as given), `mode` (`add`), `recovered` (an interrupted export's journal was finished or rolled back first), `up_to_date` (nothing written: upstream's own check), `tracks`, `playlists` (what the folder's libraries hold now), `tracks_added`, `tracks_updated`, `reused`, `in_place` (of `reused`: library files already on the folder), `removed`, `playlists_added`, `playlists_removed`, `bytes_copied`, `analysis_files`, `artwork_files` (integers), `skipped`, `failed_tracks`, `warnings`, `read_back`, `elapsed_ms` |
| `refused` | `schema_version`, `folder`, `reason`, `message`, `recovered` |
| `cancelled` | `schema_version`, `folder`, `recovered`, `recovery_pending` (the folder holds an interrupted export's journal), `folder_changed` (`{ added, changed, removed }`: paths relative to the folder, `/`-separated, of what differs from how the call found it) |
| `failed` | `schema_version`, `folder`, `error` (`{ kind, message }`), `folder_changed` (a bool: the folder may differ from how the call found it), `recovery_pending`, `previous_restored` (upstream's check failed after publication and the previous generation is back), `read_back` (the read-back's findings when it is the read-back that failed, else `null`) |

`skipped`: each `{ id, title, path, local_path }`: a selected track whose
audio was not there to read, left out of the folder and its playlists;
`id` and `path` (the stored path) `null` when upstream skipped a track the
selection did not list as missing; `local_path` the path map's for `path`,
`null` without a pair. `failed_tracks`: upstream's `"title: reason"`
strings. `warnings`: each `{ track_id, title, reason, detail }`, upstream's
(`reason` as upstream spells it: `source-unavailable`, `update-failed`, ...;
`detail` a string or `null`).

`read_back`: `{ databases, selection, kept_playlists, other_files,
leftovers, source, problems }`. `databases` and `selection` are `ok` or
`mismatch`; `other_files` and `source` are `unchanged` or `changed`;
`leftovers` is `none` or `found`; `kept_playlists` an integer; `problems`
each `{ check, detail }`, `check` one of `databases`, `selection`,
`kept_playlists`, `other_files`, `leftovers`, `source` (the set may grow),
empty when every check passed. A `kept_playlists` problem makes
`selection` `mismatch`.

`refused.reason` is one of the preview's reasons (*Export preview*):
`read_only_mode`, `app_running`, `not_found`, `target_unsafe`,
`folder_busy`, `nothing_to_export`, `no_space`, `conflict`. `failed.error.kind`:
`not_found` (the folder went away, or could not be found again), `unreadable`
(an I/O error: a full folder, a drive that failed a read or write, a file
that could not be read), `refused` (a conflict upstream's export raised that
the preview did not show, its message upstream's), `internal` (not
verified, a panic, the read-back, any other upstream failure).

```json
{ "status": "exported", "schema_version": 1, "folder": "/work/usb", "mode": "add",
  "recovered": false, "up_to_date": false, "tracks": 37, "playlists": 3,
  "tracks_added": 12, "tracks_updated": 0, "reused": 25, "in_place": 0, "removed": 2,
  "playlists_added": 1, "playlists_removed": 0, "bytes_copied": 1203391744,
  "analysis_files": 36, "artwork_files": 8,
  "skipped": [ { "id": "10011", "title": "Windows Track", "path": "C:\\Music\\Juliet\\windows-track.wav",
                 "local_path": "/srv/music/Juliet/windows-track.wav" } ],
  "failed_tracks": [], "warnings": [],
  "read_back": { "databases": "ok", "selection": "ok", "kept_playlists": 1, "other_files": "unchanged",
                 "leftovers": "none", "source": "unchanged", "problems": [] },
  "elapsed_ms": 161250 }
{ "status": "refused", "schema_version": 1, "folder": "/work/usb", "reason": "app_running",
  "message": "Quit rekordbox before syncing this USB.", "recovered": false }
{ "status": "cancelled", "schema_version": 1, "folder": "/work/usb", "recovered": false,
  "recovery_pending": false,
  "folder_changed": { "added": [".rbxport-write.lock", "Contents", "PIONEER", "PIONEER/USBANLZ", "PIONEER/rekordbox"],
                      "changed": [], "removed": [] } }
{ "status": "failed", "schema_version": 1, "folder": "/work/usb",
  "error": { "kind": "not_found", "message": "The USB was disconnected during the sync. Plug it back in and sync again; the sync picks up from there. (No such file or directory (os error 2))" },
  "folder_changed": true, "recovery_pending": true, "previous_restored": false, "read_back": null }
```

### Export progress

`ExportProgress`, given to the export's progress callback (not part of an
outcome; serialisable for a caller that streams it): `{ stage, can_cancel,
done, total, unit, bytes_done, bytes_total, tracks_done, tracks_total,
copied, reused, title }`. `stage` is a string: the SDK's `recovering`,
`selecting`, `previewing` and `reading_back`, and upstream's as it names
them (`planning`, `checking`, `copying`, `database`, `verifying`,
`publishing`, `finalizing`; the set may grow with upstream). `can_cancel`
is the app's rule (`usb-export.md`, *Progress and cancel*). `unit` is
`tracks` or `bytes` (empty for the SDK's stages); the counts are integers,
`title` the track just dealt with or empty.

### Folder info

One per `read_folder` call (`usb-export.md`, *Reads*).

| Field | Type | Meaning |
|---|---|---|
| `schema_version` | integer | `1` |
| `folder` | string | the folder as given (lossy UTF-8) |
| `state` | string | `busy`, `recovery_pending`, `empty` or `export` (the set may grow). With `busy` and `recovery_pending` the folder is not read further: every field below is `null`, `false` or empty |
| `root` | string or `null` | `PIONEER` or `.PIONEER`, the export root upstream reads; `null` with neither, and with both |
| `both_roots` | bool | both roots hold a library (upstream refuses such a folder) |
| `libraries` | object or `null` | `{ device_library, my_tags, one_library, xdj_r1 }`, bools: `export.pdb`, `exportExt.pdb`, `exportLibrary.db`, `DBH/` under the root (under both without one) |
| `writer` | string or `null` | `rbxport`, `rekordbox` or `unknown`; `null` with no export |
| `db_id` | string or `null` | the `DBID` the manifest names, else rekordbox's record, as a decimal string |
| `this_library` | bool or `null` | with a library given, whether the export is that library's (the app's rule); `null` without one, or when nothing on the folder names a library |
| `written` | string or `null` | the manifest's time, as it spells it |
| `tracks` | integer or `null` | the export library's tracks; `null` when it was not read |
| `loose` | array | the manifest's tracks in no playlist, ids as strings |
| `playlists` | array | each `{ name, path, folder, entries, library_id }`, in tree order: `path` the breadcrumb, `entries` an integer (0 for a folder), `library_id` the library's id the manifest records for it, a string or `null` |
| `selected` | array or `null` | with a library given, the playlists the app ticks again for it, each `{ library_id, name }`; `null` without one |
| `automatic` | bool or `null` | with a library given, rekordbox's record is that library's and asks for automatic sync; `null` without one |
| `libraries_agree` | bool or `null` | both libraries read and agree by upstream's rule for a first sync; `null` unless both were read |
| `unreadable` | string or `null` | upstream's reader's message when the libraries could not be read |

```json
{ "schema_version": 1, "folder": "/work/usb", "state": "export", "root": "PIONEER",
  "both_roots": false,
  "libraries": { "device_library": true, "my_tags": true, "one_library": true, "xdj_r1": false },
  "writer": "rbxport", "db_id": "1000000001", "this_library": true,
  "written": "2026-12-10 21:04:00.000 +00:00", "tracks": 9, "loose": ["10009"],
  "playlists": [
    { "name": "Sets", "path": "Sets", "folder": true, "entries": 0, "library_id": "900001" },
    { "name": "Warm-up", "path": "Sets / Warm-up", "folder": false, "entries": 3, "library_id": "900002" },
    { "name": "Player set", "path": "Player set", "folder": false, "entries": 2, "library_id": null } ],
  "selected": [ { "library_id": "900002", "name": "Warm-up" } ], "automatic": false,
  "libraries_agree": true, "unreadable": null }
{ "schema_version": 1, "folder": "/work/usb", "state": "recovery_pending", "root": null,
  "both_roots": false, "libraries": null, "writer": null, "db_id": null, "this_library": null,
  "written": null, "tracks": null, "loose": [], "playlists": [], "selected": null,
  "automatic": null, "libraries_agree": null, "unreadable": null }
```

### Folder verify

One per `verify_folder` call: upstream's `verify_databases` report, and
the SDK's audio check (`usb-export.md`, *Reads*).

| Field | Type | Meaning |
|---|---|---|
| `schema_version` | integer | `1` |
| `folder` | string | the folder as given (lossy UTF-8) |
| `state` | string | as in *Folder info*; `busy` and `recovery_pending` are not verified |
| `parsed` | bool | both libraries were read |
| `tracks`, `playlists`, `playlist_entries` | integer | upstream's counts (`export.pdb`'s) |
| `audio_present` | integer | the tracks whose audio is a file on the folder |
| `analysis_present`, `hot_cues`, `memory_cues` | `null` | not read (upstream's databases-only pass reads no analysis file); kept for a later version that reads them |
| `missing_audio` | array | each track's audio path, as the library names it, that is not a file on the folder |
| `errors` | array | upstream's findings, as strings, and its reader's error when it could not read |
| `ok` | bool | the folder holds an export, `parsed`, nothing missing and no errors |

```json
{ "schema_version": 1, "folder": "/work/usb", "state": "export", "parsed": true,
  "tracks": 9, "playlists": 4, "playlist_entries": 9, "audio_present": 8,
  "analysis_present": null, "hot_cues": null, "memory_cues": null,
  "missing_audio": ["/Contents/Juliet/Sets/night-drive.flac"],
  "errors": ["Device Library and OneLibrary disagree on the title of track 'Night Drive'"],
  "ok": false }
```
