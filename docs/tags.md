# Tags

Reading the tags of an audio file, and the one tag the SDK writes: the
musical key. Feature `rekordbox`; writing the key needs `write` as well
(`access.md`). The code is `crates/rbx-sdk/src/tags/`, the JSON shape is in
`json-shape.md` (*Tags*, *Key tag*). Phase 2 plan:
`plans/phase-2-tags-library.md` (its writer slice, S2, is retired: *Why the
general writer was retired*, below).

## Reading

`read_tags(path)` returns every field rekordbox import reads from the file,
the audio properties, a fingerprint of the artwork and the `writable`
precheck's answer (*The `writable` precheck*, below). It calls upstream's
own reader (`rbl_db::import::read_tags` and `read_artwork`), so the SDK
reads exactly what rekordbox import reads.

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

Tag writing mirrors upstream: [rbxport](https://github.com/chrisle/rbxport)
writes exactly one tag into audio files, the musical key, as rekordbox does
with Preferences > Analysis > Key Analysis > "Write the value to the ID3
tag". So does the SDK, through upstream's own writer (`rbl_db::key_tag`),
never a copy of it. The API is `read_key`, `write_key` and `swap_key`, below
(*The key tag*); no other field is written.

### Why the general writer was retired

The SDK wraps upstream's code and offers what upstream does, no more.
rekordbox writes no tag but the key into a file, and upstream follows it. The
general writer designed here (every field, with the SDK's own verified
rewrite, dry runs and a compare-and-swap per field) would have been the SDK's
own code rewriting people's audio files, with rules of its own to prove and
keep up, for writes rekordbox never makes. It never got past a stub that
answered `unsupported`, so nothing that wrote is lost: `write_tags`,
`write_tags_files`, `TagChanges`, `TagValue`, `WriteOptions` and
`WriteOutcome` (with its report, change and refusal types) are gone, and so
are the refusal reasons only that writer gave. `TagField` stays: it names
the fields for the test helpers that tag a generated file.

## The key tag

- `read_key(path)` (feature `rekordbox`): the key the file's tag holds, or
  `null` for a file without one and for a format with no key tag. Upstream's
  `read_key`; it opens the file for reading only.
- `write_key(path, key, &options)` (feature `write`): writes `key`. Upstream's
  `write_key` is its `swap_key` with nothing expected; the SDK calls that, so
  the answer also says what the tag held (`before`).
- `swap_key(path, expected, key, &options)` (feature `write`): `key` `Some`
  sets the key, `None` takes it out (the `TKEY` frame, or the first
  `INITIALKEY` comment, goes; an ID3v2 tag left with nothing else goes too,
  so a file that had no tag before has none again). With `expected` `Some`,
  the file is written only while its key still reads as that (`Some(None)`:
  no key), checked under upstream's write lock: an undo cannot put an old key
  back over one written since. `expected` is compared as text, so it may be
  anything a file holds.
- `validate_key(key)`: the check both write calls make, for a caller that
  reports a bad key before it calls.

Both write calls take `KeyWriteOptions { access }`: read-only (the default)
is refused (`read_only_mode`) before the path or the key is looked at
(`access.md`).

### Where the key goes

| File | Where | Notes |
|---|---|---|
| MP3 | ID3v2 `TKEY`, the tag saved as ID3v2.4 | the first `TKEY` is replaced and keeps its encoding; a new one is UTF-8 |
| AIFF | `TKEY` in the file's `ID3 ` chunk | as MP3; a file without the chunk gets one |
| FLAC | Vorbis comment `INITIALKEY` | the first value is replaced (others stay); a comment without one gets it at the end; a file without a comment block gets one after `STREAMINFO`. A change in size comes out of the padding when there is enough, so the audio does not move |
| M4A, WAV, others | nothing: `unsupported` | rekordbox writes no key into them either |

### Keys accepted

The names rekordbox, and upstream's app, write after an analysis, in the
classic or the Camelot notation (the `name` and `camelot` of an analysis
`key` result are always accepted), the names rekordbox itself gives a key:

- a classic name in rekordbox's spelling, flats except `F#`: `C` `Db` `D`
  `Eb` `E` `F` `F#` `G` `Ab` `A` `Bb` `B`, and each with `m` for minor
  (`Am`, `F#m`, `Dbm`);
- a Camelot code, `1A` to `12A` and `1B` to `12B` (no leading zero, capital
  letter);
- the empty string, which empties the tag's key, as clearing the key in
  rekordbox's information panel does.

Anything else (`G#m`, `8a`, Open Key `1m`, `Am ` with a space) is `failed`
with `invalid_options`; a caller trims its input first. Upstream's writer
itself takes any text, and its app writes an edited key as edited (one of the
library's key names, which a file's tag may have brought in another
spelling); the SDK holds a write to these names.

### How a file is written

These are upstream's guarantees; the SDK adds none and removes none.

- **Never in place.** A new file is built beside the original (same folder,
  so the rename is a rename), the key is written into it, and it is read back
  and compared with the original: the audio byte for byte (an MP3's frames
  after its ID3v2 tag, every AIFF chunk but `ID3 `, a FLAC's frames and every
  metadata block but the comment and the padding), every other tag item as it
  was (ID3 frames, Vorbis comments), the key as written. Only then is it
  renamed over the original, with the original's owner, group and creation
  date (the group where this user belongs to it; otherwise upstream logs it
  and still replaces the file, which its owner keeps). A failure at any step
  removes the new file and leaves the original unchanged.
- **One write at a time** in a process (upstream's lock), so two writes of
  one file cannot both build from the same original.
- **A symlink is followed**: its target gets the key, the link stays a link.
- **Leftovers.** The new file is named `.<name>.rbx-key-<pid>-<nanos>.tmp`. A
  crash between building it and the rename leaves it behind; the next write
  of the same file removes such files older than an hour. A folder that
  another program syncs should ignore `.*.rbx-key-*.tmp`.

An AIFF's sound is unchanged byte for byte, but the decoder upstream's
analysis uses (symphonia's AIFF reader) reads 8 bytes past the sound data
when another chunk follows it. An AIFF whose new `ID3 ` chunk was added after
its sound therefore decodes to a few more samples at its end than before
(`tests/key_tag.rs`). rekordbox's own key write adds the chunk the same way.

### Outcomes

| `status` | Meaning |
|---|---|
| `written` | the tag holds `key` now (`null`: a swap took it out); `before` is what it held |
| `unsupported` | a format rekordbox writes no key into; nothing written |
| `read_only` | the file is not writable for this user, judged by opening it for writing as rekordbox does (a mode without write bits, or another user's file without write access); passed over, as rekordbox passes it over |
| `refused` | declined on purpose, with a `reason` (below); the file is unchanged |
| `failed` | `not_found`; `unreadable` (another I/O error: the folder does not take the new file, the path is a folder); `invalid_options` (the key); `internal` (the new file did not check out). The file is unchanged |

| `reason` | Meaning |
|---|---|
| `read_only_mode` | the caller's options say read-only (`AccessMode::ReadOnly`); nothing was looked at. Not the `read_only` status, which is about the file (`access.md`) |
| `unreadable_tag` | the tag could not be read strictly (a frame lofty cannot read, a comment block that does not parse): rewriting a tag that was only partly understood is how other frames get lost |
| `repeated_frame` | the ID3 tag repeats a frame lofty keeps once (two `TKEY`s, two `COMM`s with one language and description, two `TXXX` with one description). rekordbox keeps them all; the rewrite could not |
| `hard_links` | the file has other hard links, which a replacement would split off (rekordbox writes in place, so every name sees the key) |
| `foreign_owner` | the file belongs to another user, and a replacement could not be handed back to them |
| `key_changed` | a swap: the tag no longer holds the expected key; `found` is the key it holds (`null`: none) |

Upstream reports every tag it leaves alone as one error kind with a message;
the SDK tells the reasons apart by those messages
(`crates/rbx-sdk/src/tags/write/mod.rs`), and the tests pin them against
upstream for the cases a test file can produce. An unknown message is
`unreadable_tag`, with upstream's message.

## The `writable` precheck

`writable` in a tag read says whether this user, here, could replace the
file. It was made for the general writer (*Why the general writer was
retired*) and decides no write now: a key write is upstream's and follows the
rules above. The two disagree in places: the precheck refuses a file with
extended attributes, which upstream's writer does not, and lets another
user's file through when its folder hands its group on, where upstream's
writer refuses any file it cannot give back to its owner. Whether `writable`
stays, changes or goes is open.

### The owner rule and the xattr rule

Both are checked by `write_precheck`.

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

### The order of the checks

`write_precheck` runs the cheap checks in this order, and the first failing
one decides: not an MP3, AIFF or FLAC by content, or an ID3v2 version
other than 3 or 4 (`unsupported_format`); the file cannot be opened for
reading, or it or its folder is not writable for this user (`read_only`,
checked with `access(W_OK)`; nothing is opened for writing); more than one link
(`hard_links`); the owner rule (`foreign_owner`); a `user.*` or `com.apple.*`
attribute (`extended_attributes`). Otherwise it answers `Yes` with the tag
kind (no tag counts as `id3v2.4` for MP3 and AIFF). It depends on who runs
and where, so it is never part of a golden baseline.
