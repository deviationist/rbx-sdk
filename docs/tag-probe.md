# Tag probe

`rbx-tagprobe` measures, on a real music folder, how files fare under a tag
rewrite, so that the rules tag writing depends on are chosen from numbers
rather than guesses. It is a dev tool (`tools/rbx-tagprobe`, `publish =
false`); its analysis lives in the SDK (`crates/rbx-sdk/src/tags/probe/`,
`#[doc(hidden)]`, outside the schema promise) so the tag writer reuses the raw
frame walk instead of writing a second one.

**It writes nothing but its report.** Files and folders are opened read-only,
symlinks are reported and not followed, and the tool never writes, renames,
changes the mode of, or creates a temp file for anything it walks. lofty's
`dump_to` writes into memory only. `--out` inside the walked folder is refused
(exit 30). Reading can update a file's access time on a file system that
records it; modification times, bytes and listings never change.

## Running it

```sh
make tag-probe ARGS="<music folder> --out <report.json> [--max-files N] [--label L]"
# or, with a built binary:
rbx-tagprobe <music folder> --out <report.json> [--max-files N] [--label L]
```

- `--out` is where the report goes. It must be outside `<music folder>`.
- `--max-files N` stops after `N` audio files (the report says `truncated`).
  Use it for a first try.
- `--label L` is copied into the report (for example the user that ran it).

Run it **as every user that will write tags** (the operator's own user, each
service user that touches the library), each with its own `--out` and
`--label`: the owner and group facts depend on who runs it. The counts are
printed on stdout; the report is the full record.

Hidden files and folders are skipped, except existing `.rbx-tagwrite-*.tmp`
files, which are counted (`stale_tagwrite_temps`). Files that are not one of
`mp3`, `aiff`/`aif`/`aifc`, `flac`, `wav`, `m4a` (by extension) are counted in
`non_audio_files` and not listed. Exit code 0 on success, 30 for a usage or
configuration error.

The report names private files: it stays on the machine that ran it, like the
golden files. Do not commit it.

## The report

`{ version, created, label, root, runner, truncated, files, folders, symlinks,
unreadable, counts }`. Paths are relative to `root` (the folder as given); the
root itself is `.`.

### `runner`

`uid` and `groups` (the supplementary groups and the effective group) of the
process, the values the owner rule compares a file with.

### Per file (`files[]`)

| Field | Meaning |
|---|---|
| `path`, `size`, `format` | `mp3`, `aiff`, `flac`, `wav`, `m4a` |
| `error` | the file could not be probed (or part of it could not be read) |
| `owner_uid`, `owner_is_runner` | the file's owner, and whether it is the running user |
| `gid`, `runner_in_group` | the file's group, and whether the runner is in it (supplementary or effective) |
| `mode` | permission bits, four octal digits (`0640`; a leading digit is setuid/setgid/sticky) |
| `links` | hard-link count |
| `xattrs` | names of extended attributes, sorted |
| `tag_type` | `id3v2`, `vorbis_comments`, `none`, or `unchecked` (WAV and M4A: file facts only) |
| `id3_version` | `2.2`, `2.3` or `2.4`, from the header byte |
| `id3_header_flags`, `id3_unsynchronised`, `id3_extended_header` | the header flag byte and bits 7 and 6 |
| `id3_padding`, `frames` | padding bytes after the last frame; number of frames |
| `repeated_frames[]` | frame ids that occur more than once: `id`, `count`, and `colliding` (how many repeat a key lofty keeps one frame for, so a rewrite through lofty would merge them: the id for most frames, language plus description for `COMM`/`USLT`, description for `TXXX`/`WXXX`) |
| `raw_walk_error` | the raw frame walk did not come out clean (a frame running past the tag, an id that is not one) |
| `strict_parse_error` | lofty's strict parse of the tag failed, with its error |
| `fidelity` | the diff against lofty's rewrite at the same version, below |
| `fidelity_note` | why `fidelity` is absent for a file that has an `ID3v2` tag (an `ID3v2.2` tag: lofty only writes v2.3 and v2.4, so a rewrite always upgrades) |
| `flac` | FLAC only: `comment_block`, `fields`, `trailing_bytes` (bytes after the last field; should be 0), `parse_error`, `repeated_fields[]` (`name`, `count`; names compare case-insensitively) |

### Fidelity at the same version (`fidelity`)

For a file with an `ID3v2.3` or `ID3v2.4` tag: parse it strictly with lofty,
dump it again with lofty into memory at the **same version** (`use_id3v23` for
2.3) with no padding, walk the original and the dump as raw frames, and diff
frame by frame; padding is ignored. Frames are paired by id in order of
appearance. `identical` is true when no frame differs. `header_flags_changed`
records that the header flag byte differs (for example the original is
unsynchronised and the dump is not); it is not a frame difference.

Each differing frame has one `cause`:

| Cause | Meaning |
|---|---|
| `missing_terminator` | the text differs only by a trailing NUL (one side has it, the other does not) |
| `utf16_bom_endianness` | the same text in another UTF-16 byte order or with another BOM |
| `unsynchronisation` | the original is unsynchronised (the whole tag in v2.3, where it matters only for frames holding a false sync pattern; or the frame's own flag in v2.4) and the dump is not |
| `v23_writer_dropped` | the `ID3v2.3` writer leaves the frame out (expected among `TSOP`, `TSOA`, `TDRL`, and other v2.4-only ids; any id is recorded) |
| `v23_writer_rewritten` | the `ID3v2.3` writer changes the frame or writes it as other frames (for example `TDRC` as `TYER`/`TDAT`/`TIME`, `TIPL` as `IPLS`; the entry's `detail` names the replacement) |
| `frame_flags` | the same content under other frame flags |
| `other` | anything else; `offset` is the first differing byte of the frame's content. In v2.4 this includes a frame the rewrite left out (a repeated frame it merged, for example) or added |

What the generated fixtures show lofty does (the probe's tests exercise these, so a
lofty upgrade that changes one fails loudly; the real numbers still come from
the real folder):

- v2.3: `TSOP`, `TSOA`, `TDRL` and `TDRC` are dropped; `TIPL` is written as
  `IPLS`; a numeric `TCON` such as `(17)` and `TIT2` come back unchanged.
- Frame flags: undefined flag bits are dropped (`frame_flags`); the defined
  status flags, grouping and the unsynchronisation flag are kept. A frame with
  the data length indicator flag comes back with that flag and no content
  (`other`, offset 0).
- Repeated frames with the same key (two `TKEY`, two `COMM` with the same
  language and description) are merged: both copies show as differences.
- A trailing NUL on a text frame is dropped, and UTF-16 text is written in
  one byte order (little endian, with a BOM).

### Per folder (`folders[]`)

`mode`, `setgid` (files created in the folder get its group), `default_acl`
(`system.posix_acl_default`), `nfs4_acl` (`system.nfs4_acl`), `xattrs`. The ACL
attributes are asked for by name as well as listed, since a file system may
hold one without listing it.

### `counts`

Counts are of files (or folders), once per file however many frames are
involved; the tool computes them from the entries, so they always add up.

| Count | Meaning |
|---|---|
| `files_probed`, `non_audio_files`, `errors` | audio files in the report; other files skipped; files with `error` |
| `by_format`, `by_tag` | by `format`; by `id3v2.2`/`id3v2.3`/`id3v2.4`/`vorbis_comments`/`none`/`unchecked` |
| `identical`, `fidelity_checked` | files whose `ID3v2` tag came back with no frame differing, out of the files a diff was made for |
| `by_cause` | files with at least one frame of that cause |
| `by_cause_and_frame` | files with a frame of that cause, keyed `cause:FRAME` (for example `v23_writer_dropped:TSOP`) |
| `repeated_frames`, `colliding_frames` | files with a repeated frame id (or FLAC field name); files with a repeat lofty would merge |
| `strict_parse_failed` | files lofty's strict parse, the raw walk or the FLAC block walk rejected |
| `owner_is_runner`, `group_member` | files owned by the runner; files whose group the runner is in |
| `by_xattr_name` | files per extended-attribute name |
| `links_gt_1` | files with more than one hard link |
| `folders_probed`, `folders_setgid`, `folders_default_acl` | folders, and how many carry the setgid bit or a default ACL |
| `folders_nfs4_acl_only` | folders with an NFSv4 ACL and neither setgid nor a default ACL |
| `symlinks`, `stale_tagwrite_temps` | symlinks seen (not followed); leftover `.rbx-tagwrite-*.tmp` files |

## The decisions the numbers feed

Tag writing (`docs/tags.md`) starts only after the operator has read the
numbers from the real folder and decided three rules.

1. **Byte-identity rule for untouched ID3 frames.** Strict raw-byte equality
   (refuse any file where a rewrite re-encodes a frame), or per-frame parsed
   equality for the causes shown to be harmless. Read `identical` against
   `fidelity_checked`, then `by_cause` and `by_cause_and_frame`: a cause that
   covers few files and changes no content (`missing_terminator`,
   `utf16_bom_endianness`) is a candidate for "harmless"; `unsynchronisation`
   and `other` need a look at the entries.
2. **ID3 version rule.** Keep v2.3 as v2.3, upgrade to v2.4, or refuse v2.3
   files. Read `by_tag` for how many files are v2.3, and `by_cause_and_frame`
   for `v23_writer_dropped:*` and `v23_writer_rewritten:*`: the frames lofty's
   v2.3 writer would lose.
3. **NFSv4 inheritance.** If `folders_setgid` and `folders_default_acl` are
   zero or small and `folders_nfs4_acl_only` is large, the owner rule's
   group-inheritance test finds nothing to rely on; decide whether an
   inheritable NFSv4 ACE should count (that means parsing `system.nfs4_acl`).
   Read `owner_is_runner` and `group_member` per user for who can write what.

Also worth a look before writing: `colliding_frames` (repeats a rewrite would
merge), `strict_parse_failed` (files a writer must refuse), `links_gt_1` and
`by_xattr_name` (what a replace-by-rename would lose or break), and
`stale_tagwrite_temps`.

## Tests

`crates/rbx-sdk/tests/tag_probe.rs` probes one generated file per cause, the
file facts and the folder facts, and shows that probing changes no byte,
listing or modification time. `tools/rbx-tagprobe/tests/command.rs` runs the
command on a generated tree: the report, the counts against the entries, the
refused `--out`, `--max-files`, and the same read-only proof. Every input is
built in a temp folder from the committed untagged fixtures and
`testing::id3_raw`; nothing reads real audio or a real library.
