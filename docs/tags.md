# Tags

Reading the tags of an audio file, and the one tag the SDK writes: the
musical key. Feature `rekordbox`; writing the key needs `write` as well
(`access.md`). The code is `crates/rbx-sdk/src/tags/`, the JSON shape is in
`json-shape.md` (*Tags*, *Key tag*). Phase 2 plan:
`plans/phase-2-tags-library.md` (its writer slice, S2, is retired: *Why the
general writer was retired*, below).

## Reading

`read_tags(path)` returns every field rekordbox import reads from the file,
the audio properties and a fingerprint of the artwork. It calls upstream's
own reader (`rbl_db::import::read_tags` and `read_artwork`), so the SDK
reads exactly what rekordbox import reads.

Which tag each field comes from (an MP3's ID3v2 against its ID3v1 and APE
tags, a WAV's RIFF INFO, a FLAC's Vorbis comments, the label and key
sources) is upstream's `field_sources`, `tag_key` and `tag_label` in
`crates/rbl-db/src/import.rs`. This page does not restate it: it is
upstream's to change, and the SDK follows the pin.

Reading opens no file for writing and changes nothing, so a folder watcher
(inotify and the like) sees no `close_write`, `modify` or `attrib` event.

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

Two parts of that design went with it. `writable` in a tag read (and the
precheck behind it, with its owner and extended-attribute rules) said
whether that writer would replace a file; upstream's key writer decides that
itself, by its own rules (*Outcomes*), so the field is gone and the tag
surface's schema version is 2 (`json-shape.md`). The tag probe
(`rbx-tagprobe`), which measured real files to choose that writer's rules,
is retired with it: no SDK writer is left whose rules it would choose.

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
  anything a file holds. The lock is upstream's and per process: it does not
  hold off another process, and a change another program makes to the file
  between upstream's read and its rename is overwritten.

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

### The key text

The key is written as given, as upstream writes it: what an analysis gives
(the `name` or the `camelot` of an analysis `key` result, `Dbm` or `12A`, as
rekordbox writes them), or any other text, such as an edited spelling
(`G#m`, `1m`). The empty string empties the tag's key, as clearing the key
in rekordbox's information panel does. The SDK checks no key itself: text
the tag cannot hold as given is upstream's to find, and it is `failed` with
`invalid_options`, the file unchanged. Three cases are known:

- a key that is only a NUL, in an ID3v2 tag: upstream's read-back of the new
  file does not give it back;
- characters outside Latin-1 (`F♯m`) written into a file whose `TKEY` frame
  is Latin-1: upstream keeps the frame's encoding, as rekordbox's `TagLib`
  does, so the read-back does not give the key back;
- a FLAC comment that, with the key, is over a metadata block's 16 MiB.
  Upstream's error for that ("metadata block too large") can also come from
  the padding: a comment that shrinks hands its bytes to the padding block,
  and one already near the limit goes over it. It is `invalid_options` too.

### How a file is written

These are upstream's guarantees; the SDK adds none and removes none.

- **Never in place.** A new file is built beside the original (same folder,
  so the rename is a rename), the key is written into it, and it is read back
  and compared with the original: the audio byte for byte (an MP3's frames
  after its ID3v2 tag, every AIFF chunk but `ID3 `, a FLAC's frames and every
  metadata block but the comment and the padding), every other tag item as it
  was (ID3 frames, Vorbis comments), the key as written. Only then is it
  renamed over the original, with the original's owner, group, mode and
  creation date (the group where this user belongs to it; otherwise upstream
  logs it and still replaces the file, which its owner keeps; the creation
  date on macOS and Windows only). A failure at any step removes the new file
  and leaves the original unchanged.
- **A new file, on Linux.** The replacement is a new inode, its modification
  time is the write's, and it does not carry the original's extended
  attributes or ACLs: it gets the folder's inherited ACL, as any new file
  there does. (Upstream's copy keeps them where the platform's copy does.)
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
| `failed` | `not_found`; `unreadable` (another I/O error: the folder does not take the new file, the path is a folder, or an OS error upstream reports as a tag error); `invalid_options` (the tag cannot hold the key as given: *The key text*); `internal` (the new file did not check out). The file is unchanged |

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
(`crates/rbx-sdk/src/tags/write/mod.rs`). The tests pin each message the SDK
reads against upstream's source, and by behaviour where a test file can
produce it. An unknown message is `unreadable_tag`, with upstream's message;
a bare OS error (`Permission denied (os error 13)`) is `failed`,
`unreadable`.

A granted call opens the file for writing before it decides anything (that
is how upstream judges `read_only`, as rekordbox does), so a folder watcher
sees an open and a close-after-write (`IN_OPEN`, `IN_CLOSE_WRITE`) even when
the answer is `unsupported`, a refusal such as `hard_links` or
`key_changed`, or a failure, and nothing was written. A read-only call opens
nothing (`access.md`).
