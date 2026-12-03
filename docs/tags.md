# Tags

Reading and writing the tags of an audio file. Feature `rekordbox`; the code
is `crates/rbx-sdk/src/tags/`, the JSON shape is in `json-shape.md`
(*Tags*). Phase 2 plan: `plans/phase-2-tags-library.md`.

Status of this page: **reading is built; writing is not available in this
release.** `write_tags` and `write_tags_files` exist only with the cargo
feature `write`, and every call needs `AccessMode::ReadWrite` in its options
(`access.md`). Read-only (the default) is refused with `read_only_mode`; a
granted call keeps its signature but returns `Failed` for every file, with
kind `unsupported` and the message
"tag writing is not available in this release"; nothing is read or changed
(`TagChanges::require_non_empty` still checks a set of changes, for a caller
that validates before it calls). Writing is parked in
`plans/phase-2-tags-library.md` (*S2*) and waits for the operator's decisions
there. *Writing*, the rules after it, *Verification* and *Padding* describe
the intended contract, not behaviour you can use yet.

## Reading

`read_tags(path)` returns every field rekordbox import reads from the file,
the audio properties, a fingerprint of the artwork and whether the SDK would
write the file (`writable`). It calls upstream's own reader
(`rbl_db::import::read_tags` and `read_artwork`), so the SDK reads exactly
what rekordbox import reads.

Which tag each field comes from (an MP3's ID3v2 against its ID3v1 and APE
tags, a WAV's RIFF INFO, a FLAC's Vorbis comments, the label and key
sources) is upstream's `field_sources`, `tag_key` and `tag_label` in
`crates/rbl-db/src/import.rs`. This page does not restate it: it is
upstream's to change, and the SDK follows the pin.

Reading opens no file for writing and changes nothing, so a folder watcher
(inotify and the like) sees no `close_write`, `modify` or `attrib` event. The
`writable` answer uses `access(2)` for that reason.

`format` comes from the file's content where lofty can tell, else its
extension. `audio.rekordbox_file_type` comes from the extension (upstream's
behaviour, except that a confirmed M4A codec overrides it), so a file named
`.mp3` holding FLAC reads `format: flac` with file type 1. Both kinds of M4A
are `format: m4a`; AAC versus ALAC is told by `rekordbox_file_type` 4 versus
6. `aac` is a standalone ADTS file.

`read_artwork(path)` returns the picture itself (front cover first, else the
first picture) as bytes with a MIME type, for Rust callers. The JSON carries
only its type, size and a 64-bit FNV-1a fingerprint (change detection, not
security).

`read_tags_files` reads many files sequentially, in input order, and never
stops at a failed file.

## Writing

> Not available in this release: the calls below answer `unsupported` (or
> are refused when read-only). This section is the contract a later release
> implements. The feature and the access mode are in `access.md`.

`write_tags(path, &changes, &options)` applies a set of field changes with a
verified rewrite: a new file is built beside the original, its audio is
compared byte for byte with the original's, every other tag item is kept, and
only then is it renamed over the original. The SDK refuses rather than risk
losing a frame, and never touches a field it was not asked to change. Which
fields a caller may write is the caller's policy.

A refusal is a normal answer (`refused`, with a `reason`), not an error; so is
`unchanged`: a write whose every value already equals the file's rewrites
nothing and leaves the file and its mtime alone. Once writing exists, an empty set of changes will be a
`failed` with `invalid_options` (`TagChanges::require_non_empty` builds that
error). **In this release none of this runs: a read-only call is refused
(`read_only_mode`), any other write call, with or without changes, returns
`failed` with `unsupported` before anything is checked.**

`WriteOptions.dry_run` builds the candidate in a private temp folder (not
beside the original), runs every check, reports and deletes it; the original's
folder is not touched. `WriteOptions.expect` is compare-and-swap: the write
happens only while each named field still reads as given (`None` = absent),
checked under the write lock and again before the rename; otherwise
`expect_mismatch`.

### Writable formats

| Format | Write | Tag |
|---|---|---|
| MP3, AIFF | yes | ID3v2 |
| FLAC | yes | Vorbis comments |
| M4A, WAV | no, `unsupported_format` | rekordbox writes no tag into them and upstream has no MP4 or RIFF writer to follow |
| ogg, opus, aac | no | not written in this phase |

Artwork is not written.

### Fields

`TagChanges::set`, `clear` and `parse_set` check a value when it is added; a
bad one is a usage error (`invalid_options`). That check works in this release, but
`write_tags` itself answers `unsupported` first, whatever the changes hold.

| Field | Accepted | Written as |
|---|---|---|
| text fields | any non-empty string without NUL; an empty value is an error, `clear` removes | as given |
| `year` | 1 to 9999 | the year, zero-padded to 4 digits (`0999`); an existing full date keeps its `-MM-DD` |
| `release_date` | `YYYY-MM-DD`, a valid date | as given |
| `track_number`, `disc_number` | 1 to 65535 | the number; an existing `/total` in the same frame or field is kept |
| `bpm` | 20 to 400, at most 2 decimals | trailing zeros trimmed: `128`, `127.5` |
| `key` | any non-empty string (rekordbox keeps it as written) | as given |

`set` and `clear` of one field in one call is an error. A second `set` of a
field replaces the first. The text fields are `title`, `artist`, `album`,
`album_artist`, `original_artist`, `composer`, `remixer`, `lyricist`,
`subtitle`, `isrc`, `genre`, `label`, `comment`.

### Where each field is written

The native key is lofty's `ItemKey::map_key` for that tag type unless named
here, and a read-back test proves each row against upstream's reader. The
ID3v2.3 column applies only if the version rule (below) keeps v2.3.

| Field | ID3v2.4 | ID3v2.3 | FLAC (Vorbis) |
|---|---|---|---|
| title, artist, album | TIT2, TPE1, TALB | same | TITLE, ARTIST, ALBUM |
| album_artist, original_artist, composer, remixer, lyricist, subtitle | TPE2, TOPE, TCOM, TPE4, TEXT, TIT3 | same | lofty's mapping; **`original_artist` has none: unsupported in FLAC** |
| isrc, genre, label | TSRC, TCON, TPUB | same | ISRC, GENRE, LABEL |
| comment | COMM, language and description of the existing frame lofty maps to `Comment`; a new one `eng`, description empty | same | COMMENT |
| year | TDRC (date part kept) | TYER | DATE (rest kept) |
| release_date | TDRL | TXXX `RELEASEDATE` (upstream reads it) | RELEASEDATE |
| track_number, disc_number | TRCK, TPOS | same | TRACKNUMBER, DISCNUMBER |
| bpm | TBPM | same | BPM |
| key | TKEY | same | INITIALKEY |

**FLAC `original_artist` is unsupported.** lofty has no Vorbis mapping for it
(it refuses to write one) and upstream's reader could not read such a comment
back, so a write of that field to a FLAC file is refused (`unsupported_format`).
The other fields in the table are written and read back in FLAC.

A text frame keeps the encoding of the frame it replaces; a new frame is
UTF-8 in v2.4 and UTF-16 in v2.3, as lofty writes them. In FLAC, a field
written replaces its first value; a field that holds more than one value is
refused `repeated_frame`.

## Who may write: the owner rule and the xattr rule

Both are checked up front by `write_precheck`, and again after the
replacement is made.

**Owner rule.** The replacement may end up owned by the writing user (not the
original owner) only when the file's folder hands its group on (the setgid
bit, or a default POSIX ACL, `system.posix_acl_default`) **and** the
replacement keeps the original's group, group-write bit and whole mode.
Otherwise a file owned by another user is refused `foreign_owner`. `foreign_owner` therefore means
"the folder does not hand its group on": no setgid bit and no POSIX default
ACL. A folder on an NFSv4 mount carries `system.nfs4_acl` instead, which this
rule does not count as handing the group on; whether NFSv4 inheritance should
count is decided by the numbers the read-only probe finds on the real music
mount. On a shared
music folder files belong to different writers; group membership, not
ownership, is what keeps them writable for all of them. As a pure function:
`owner_ok(file_uid, file_gid, file_mode, runner_uid, runner_groups,
folder_setgid, folder_default_acl)` is true when `file_uid == runner_uid`;
otherwise only when the folder is setgid or has a default ACL, `file_gid` is
one of the runner's groups and the group-write bit is set.

**Extended attributes.** A file carrying any `user.*` or `com.apple.*`
attribute is refused `extended_attributes`: the replacement would lose it.
`system.*` names (for example `system.nfs4_acl`, present on every file of an
NFS mount) never cause a refusal; the replacement gets the folder's inherited
ACL. Names are read with `rustix::fs::listxattr` (no `unsafe`). A filesystem that
answers `ENOTSUP` or `ENODATA` has no extended attributes: that means "none",
not a refusal. Any other failure to list them (`EACCES`, `EIO`, a stale handle;
for the folder's default ACL as well) refuses as `read_only`, since the
replacement could not be shown to keep them.

## Refusals

`write_precheck` runs the cheap checks in this order, and the first failing
one decides: not an MP3, AIFF or FLAC by content, or an ID3v2 version
other than 3 or 4 (`unsupported_format`); the file cannot be opened for
reading, or it or its folder is not writable for this user (`read_only`,
checked with `access(W_OK)`; nothing is opened for writing); more than one link
(`hard_links`); the owner rule (`foreign_owner`); a `user.*` or `com.apple.*`
attribute (`extended_attributes`). Otherwise it answers `Yes` with the tag
kind (no tag counts as `id3v2.4` for MP3 and AIFF). It depends on who runs
and where, so it is never part of a golden baseline.

Checks made at write time, on the file itself:

| `reason` | Meaning |
|---|---|
| `read_only_mode` | the caller's options say read-only (`AccessMode::ReadOnly`); nothing was looked at. Not `read_only`, which is about the file (`access.md`) |
| `unreadable_tag` | the tag does not parse strictly |
| `repeated_frame` | a frame that must be single occurs more than once |
| `expect_mismatch` | an `expect` value no longer holds |
| `changed_during_write` | the original's size, mtime or inode changed before the rename |
| `verify_failed` | the candidate failed its audio, tag or read-back comparison |
| `shadowed` | rekordbox would not read the written value (another tag wins) |

The set of reasons may grow.

## Temp files

A write builds its candidate in a hidden file beside the original, named
`.rbx-tagwrite-<file name>-<pid>-<nanos>.tmp`. Stale ones (older than an hour)
are swept at the start of every write run, in every folder the run touches.
A folder synced by another tool (Resilio, for one) should ignore
`.rbx-tagwrite-*`: add it to that tool's ignore list on every peer before the
first real write, or it may sync a candidate before it is renamed.

## Verification

Filled in with the writer: what is compared (audio bytes, every untouched tag
item, the read-back through upstream's reader), how a failure leaves the
original alone, and the byte-identity rule for untouched ID3 frames.

## Padding

Filled in with the writer: the existing padding is reused so the audio offset
does not move when the new tag fits; when it does not, the tag grows, fresh
padding is added and the report says so (`tag_grew`).
