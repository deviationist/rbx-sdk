# Tag probe

> The general tag writer this probe was made for is retired (`tags.md`,
> *Why the general writer was retired*): the SDK writes only the key,
> through upstream's writer, whose rules are upstream's. The probe is kept
> as it is, and this page describes it as it was built; the decisions below
> wait on no writer now.

`rbx-tagprobe` measures, on a real music folder, how files fare under a tag
rewrite, so that the rules tag writing depends on are chosen from numbers
rather than guesses. It is a dev tool (`tools/rbx-tagprobe`, `publish =
false`); its analysis lives in the SDK (`crates/rbx-sdk/src/tags/probe/`,
`#[doc(hidden)]`, outside the schema promise) so the tag writer reuses the raw
frame walk instead of writing a second one.

**It writes nothing but its report.** Files and folders are opened read-only,
symlinks are reported and not followed, and the tool never writes, renames,
changes the mode of, or creates a temp file for anything it walks. lofty's
`dump_to` writes into memory only. Bytes, sizes, modification times and
listings never change (the tests run it on a read-only tree and compare).

Two things the probe does cause, and cannot avoid:

- **Access times.** Reading a file can update its access time on a file system
  that records it (`relatime` updates it at most once a day, `strictatime`
  every time, `noatime` never).
- **NFS open state.** Opening a file on an NFS mount makes the client open it
  on the server (and may take a delegation); this is state on the server for
  as long as the file is open, and it is closed again when the probe moves on.
  A run over a large mount is a lot of opens: run it when the mount is quiet,
  and use `--max-files` for a first try.

## The report file

`--out` must be a **new file** outside the walked folder. The tool refuses it
when:

- its folder, resolved through symlinks and `..`, is the walked folder or
  inside it (each ancestor of the folder of `--out` is compared with the
  walked folder by device and inode, so a bind mount of the walked folder is
  caught as well);
- it is a symlink (dangling or not), not a plain file, or a plain file with
  more than one hard link.

An existing plain, single-link file is removed and created again with
`create_new` (`O_EXCL`), which never follows a link. As a last guard the walk
skips any file with the report file's device and inode. Exit code 30 for every
refusal; nothing is written.

The report is **JSON Lines**, written and flushed one line at a time, so a
crash after hours loses nothing already written, and the tool holds no copy of
the report in memory. Each line is an object with a `kind`:

| `kind` | Line |
|---|---|
| `header` | first line: `version`, `created`, `label`, `root` (as given), `runner` (`uid`, `groups`), `groups_over_auth_sys_limit`, `max_files`, `max_tag_bytes` |
| `folder` | one per folder, **before** the files in it |
| `file` | one per audio file |
| `symlink` | a symlink seen (`path`); not followed |
| `unreadable` | a folder or entry the walk could not list or read (`message`: `path: error`) |
| `end` | last line, absent if the run died: `truncated` and the final `counts` |

Paths are relative to `root`; the root folder itself is `.`. The counts are
also printed on stdout. The report names private files: it stays on the machine
that ran it, like the golden files. Do not commit it.

## Running it

```sh
make tag-probe ARGS="<music folder> --out <report.jsonl> [--max-files N] [--max-tag-bytes N] [--label L]"
# or, with a built binary:
rbx-tagprobe <music folder> --out <report.jsonl> [--max-files N] [--max-tag-bytes N] [--label L]
```

- `--max-files N` stops after `N` audio files (`truncated` in the last line).
- `--max-tag-bytes N` does not read an `ID3v2` tag (or FLAC comment block)
  larger than `N` bytes: the file gets `too_large` and no tag analysis. Use it
  so one broken or huge tag cannot stall a run.
- `--label L` is copied into the header (for example the user that ran it).

Run it **as every user that will write tags** (the operator's own user, each
service user that touches the library), each with its own `--out` and
`--label`: the owner and group facts depend on who runs it.

**The 16-group limit.** Over NFS with `AUTH_SYS`, a request carries at most 16
supplementary groups. A user in more groups is seen by the server with only
some of them, so `runner.groups` (which lists them all) can claim a group
access the server will not grant. `groups_over_auth_sys_limit` in the header is
true when the runner has more than 16 groups; then `runner_in_group` and
`group_member` can overstate what a write would be allowed. Run as a user with
at most 16 groups, or read those numbers with that in mind.

Hidden files and folders are skipped, except existing `.rbx-tagwrite-*.tmp`
files, which are counted (`stale_tagwrite_temps`). Files that are not one of
`mp3`, `aiff`/`aif`/`aifc`, `flac`, `wav`, `m4a` (by extension) are counted in
`non_audio_files` and not listed. A panic in the tag analysis (lofty, the raw
walk) is caught per file and recorded in that file's `error`; the walk goes on.
Exit code 0 on success, 30 for a usage or configuration error, 1 for a failure
writing the report.

## Per file (`file` lines)

| Field | Meaning |
|---|---|
| `path`, `size`, `format` | `mp3`, `aiff`, `flac`, `wav`, `m4a` |
| `error` | the file could not be probed (or part of it could not be read, or the analysis panicked) |
| `stat_failed` | the file could not be stat'd: its owner, group and mode are unknown and are counted nowhere (never as a foreign owner) |
| `owner_uid`, `owner_is_runner` | the file's owner, and whether it is the running user |
| `gid`, `runner_in_group` | the file's group, and whether the runner is in it (supplementary or effective) |
| `mode`, `group_write` | permission bits, four octal digits (a leading digit is setuid/setgid/sticky); whether the group-write bit is set |
| `links` | hard-link count |
| `xattrs` | names of extended attributes, sorted |
| `tag_type` | `id3v2`, `vorbis_comments`, `none`, or `unchecked` (WAV and M4A: file facts only) |
| `id3_version` | `2.2`, `2.3` or `2.4`, from the header byte |
| `id3_header_flags`, `id3_unsynchronised`, `id3_extended_header` | the header flag byte and bits 7 and 6 |
| `unsync_flagged_only` | the tag or a frame is flagged unsynchronised and no byte was inserted anywhere: a rewrite changes no content for that |
| `id3_padding`, `frames` | padding bytes after the last frame; number of frames |
| `compressed_frames`, `encrypted_frames` | frames flagged compressed or encrypted; reported, never decoded |
| `repeated_frames[]` | frame ids that occur more than once: `id`, `count`, and `colliding` (how many repeat a key lofty keeps one frame for, so a rewrite through lofty would merge them: the id for most frames, language plus description for `COMM`/`USLT`, description for `TXXX`/`WXXX`, picture type plus description for `APIC`, owner for `PRIV`) |
| `has_id3v1`, `has_ape` | an MP3 with an `ID3v1` tag or an APE tag at its end |
| `too_large` | the tag was over `--max-tag-bytes` and not read |
| `raw_walk_error` | the raw frame walk did not come out clean (a frame running past the tag, an id that is not one) |
| `strict_parse_error` | lofty's strict parse of the tag failed, with its error (for example an encrypted or compressed frame, or a text that is not valid in its encoding) |
| `fidelity` | the diff against lofty's rewrite at the same version, below |
| `fidelity_upgrade` | for a v2.3 tag only: the diff against lofty's rewrite as v2.4 (what the "upgrade" option of the version rule would do) |
| `fidelity_note` | why `fidelity` is absent for a file that has an `ID3v2` tag (an `ID3v2.2` tag: lofty only writes v2.3 and v2.4, so a rewrite always upgrades) |
| `flac` | FLAC only: `comment_block`, `fields`, `trailing_bytes` (bytes after the last field; should be 0), `parse_error`, `repeated_fields[]` (`name`, `count`; names compare case-insensitively), `leading_id3v2` (the file starts with an `ID3v2` tag before `fLaC`, skipped), `too_large` |

### Fidelity at the same version (`fidelity`)

For a file with an `ID3v2.3` or `ID3v2.4` tag: parse it strictly with lofty,
dump it again with lofty into memory at the **same version** (`use_id3v23` for
2.3) with no padding, walk the original and the dump as raw frames, and diff
frame by frame; padding is ignored. Frames are paired with their rewrite in
three passes over the whole tag, so a frame lofty merged cannot misalign the
ones after it: identical bytes first, then the same lofty key, then the same id
by position. `identical` is true when no frame differs. `header_flags_changed`
records that the header flag byte differs; it is not a frame difference.

Each differing frame has one `cause`:

| Cause | Meaning |
|---|---|
| `missing_terminator` | the text differs only by a trailing NUL (one side has it, the other does not) |
| `utf16_bom_endianness` | the same text in another UTF-16 byte order or with another BOM |
| `reencoded` | the same text in another encoding (not a UTF-16 byte-order change): a re-encoding, not a change of content |
| `unsynchronisation` | the original has a byte inserted by unsynchronisation (the whole tag, or the frame's own flag in v2.4) and the rewrite does not. Only an actually inserted byte counts, in v2.3 and v2.4 alike; a flag with nothing inserted is counted apart (`unsync_flagged_only`) |
| `v23_writer_dropped` | the `ID3v2.3` writer leaves the frame out |
| `v23_writer_rewritten` | the `ID3v2.3` writer changes the content of the frame, or writes it as other frames (`detail` names the replacement) |
| `frame_flags` | the same content under other frame flags (or another grouping byte) |
| `data_length_indicator_lost` | a v2.4 frame with the data length indicator flag: lofty keeps the flag and writes the frame **without its content**. A writer must refuse such a file |
| `other` | anything else; `offset` is the first differing byte of the frame's content. In v2.4 this includes a frame the rewrite left out (a repeated frame it merged, for example) or added |

The upgrade diff (`fidelity_upgrade`, `version` `2.3->2.4`) uses its own causes:
`v24_upgrade_renamed` (the frame is written under another id, or merged into
one: `TYER`, `TDAT`, `TIME` into `TDRC`; `IPLS` into `TIPL`; `TORY` into
`TDOR`), `v24_upgrade_dropped`, `v24_upgrade_reencoded` (same text, another
encoding: expected on upgrade, not a loss), `v24_upgrade_changed` (content
differs beyond encoding), plus `frame_flags`.

What the generated fixtures show lofty 0.22.4 does (the probe's tests exercise
these, so a lofty upgrade that changes one fails loudly; the real numbers still
come from the real folder):

- v2.3 rewrite: `TSOP`, `TSOA`, `TDRL` and `TDRC` are dropped (`TDRC` is not
  converted to `TYER`/`TDAT`/`TIME`); `TIPL` is written as `IPLS`; a numeric
  `TCON` such as `(17)`, `TIT2` and the v2.3 `TYER`/`TDAT`/`TIME` frames come
  back unchanged. As v2.4 (the upgrade), `TYER`/`TDAT`/`TIME` are merged into
  `TDRC`.
- Frame flags: undefined flag bits are dropped (`frame_flags`); the defined
  status flags, grouping and the unsynchronisation flag are kept. A frame with
  the data length indicator flag comes back with that flag and no content
  (`data_length_indicator_lost`).
- Repeated frames with the same key (two `TKEY`, two `COMM` with the same
  language and description) are merged: the later one is kept and the other
  shows as a difference; frames with other keys are untouched.
- A trailing NUL on a text frame is dropped, and UTF-16 text is written in
  one byte order (little endian, with a BOM).

## Per folder (`folder` lines)

| Field | Meaning |
|---|---|
| `owner_uid`, `gid` | the folder's owner and group |
| `runner_in_group` | the runner is in the folder's group |
| `runner_can_write` | the runner can create files in the folder (`access` for write and search, by the real user and groups) |
| `mode`, `setgid` | permission bits; the setgid bit (files created in the folder get its group) |
| `default_acl` | a POSIX default ACL (`system.posix_acl_default`) |
| `nfs4_acl` | an NFSv4 ACL (`system.nfs4_acl`) |
| `nfs4_aces`, `nfs4_inheritable`, `nfs4_error` | the NFSv4 ACL parsed from its XDR form: the number of ACEs, whether any carries `FILE_INHERIT` or `DIRECTORY_INHERIT`, or why it could not be read |
| `xattrs` | names of extended attributes |

The ACL attributes are asked for by name as well as listed, since a file system
may hold one without listing it.

## `counts` (the `end` line, and stdout)

Counts are of files (or folders), once per file however many frames are
involved; they are accumulated as entries are written, so they always add up.
Files are counted against their own folder.

| Count | Meaning |
|---|---|
| `files_probed`, `non_audio_files`, `errors` | audio files in the report; other files skipped; files with `error` (including a caught panic) |
| `stat_errors` | files that could not be stat'd; counted nowhere below |
| `unreadable_entries` | `unreadable` lines |
| `by_format`, `by_tag` | by `format`; by `id3v2.2`/`id3v2.3`/`id3v2.4`/`vorbis_comments`/`none`/`unchecked` |
| `too_large` | files whose tag was over the ceiling |
| `identical`, `fidelity_checked` | files whose `ID3v2` tag came back with no frame differing, out of the files a diff was made for |
| `by_cause` | files with at least one frame of that cause |
| `by_cause_and_frame` | files with a frame of that cause, keyed `cause:FRAME` (for example `v23_writer_dropped:TSOP`) |
| `upgrade_checked`, `upgrade_identical`, `by_upgrade_cause`, `by_upgrade_cause_and_frame` | the same for the v2.3 to v2.4 diff |
| `unsync_flagged_nothing_inserted` | files flagged unsynchronised with no byte inserted |
| `files_with_compressed_frames`, `files_with_encrypted_frames` | files with such a frame (reported, not decoded) |
| `mp3_with_id3v1`, `mp3_with_ape`, `flac_leading_id3v2` | other tags around the one that matters |
| `repeated_frames`, `colliding_frames` | files with a repeated frame id (or FLAC field name); files with a repeat lofty would merge |
| `strict_parse_failed` | files lofty's strict parse, the raw walk or the FLAC block walk rejected |
| `owner_is_runner`, `group_member` | files owned by the runner; files whose group the runner is in |
| `foreign_owner` | files owned by someone else than the runner |
| `foreign_owner_in_setgid_folder`, `foreign_owner_in_posix_default_acl_folder`, `foreign_owner_in_nfs4_only_folder` | foreign-owned files by what their folder hands on (the last: an NFSv4 ACL and neither setgid nor a default ACL) |
| `foreign_owner_group_member_group_write` | foreign-owned, the runner is in the file's group and it is group-writable: the files the owner rule could still let the runner replace |
| `by_xattr_name` | files per extended-attribute name |
| `links_gt_1` | files with more than one hard link |
| `folders_probed`, `folders_setgid`, `folders_default_acl` | folders, and how many carry the setgid bit or a default ACL |
| `folders_nfs4_acl_only`, `folders_nfs4_inheritable` | folders with an NFSv4 ACL and neither setgid nor a default ACL; folders whose NFSv4 ACL has an inheritable ACE |
| `folders_not_writable` | folders the runner cannot create files in |
| `symlinks`, `stale_tagwrite_temps` | symlinks seen (not followed); leftover `.rbx-tagwrite-*.tmp` files |

## The decisions the numbers feed

Tag writing (`docs/tags.md`) starts only after the operator has read the
numbers from the real folder and decided three rules.

1. **Byte-identity rule for untouched ID3 frames.** Strict raw-byte equality
   (refuse any file where a rewrite re-encodes a frame), or per-frame parsed
   equality for the causes shown to be harmless. Read `identical` against
   `fidelity_checked`, then `by_cause` and `by_cause_and_frame`: a cause that
   covers few files and changes no content (`missing_terminator`,
   `utf16_bom_endianness`, `reencoded`) is a candidate for "harmless";
   `unsynchronisation`, `data_length_indicator_lost` and `other` need a look at
   the entries.
2. **ID3 version rule.** Keep v2.3 as v2.3, upgrade to v2.4, or refuse v2.3
   files. Read `by_tag` for how many files are v2.3, `by_cause_and_frame` for
   `v23_writer_dropped:*` and `v23_writer_rewritten:*` (what staying on v2.3
   loses), and `by_upgrade_cause_and_frame` for what upgrading changes (mostly
   `v24_upgrade_renamed`, which loses nothing).
3. **NFSv4 inheritance.** If `folders_setgid` and `folders_default_acl` are
   zero or small and `folders_nfs4_acl_only` is large, the owner rule's
   group-inheritance test finds nothing to rely on. `folders_nfs4_inheritable`
   says whether those folders carry an inheritable ACE, which is what counting
   NFSv4 inheritance in the owner rule would rest on. Read `foreign_owner`
   against `foreign_owner_in_*` and `foreign_owner_group_member_group_write`
   per user for how many foreign-owned files each rule would let through.

Also worth a look before writing: `colliding_frames` (repeats a rewrite would
merge), `strict_parse_failed` (files a writer must refuse), `links_gt_1` and
`by_xattr_name` (what a replace-by-rename would lose or break),
`stale_tagwrite_temps`, `folders_not_writable`, and `groups_over_auth_sys_limit`.

## Tests

`crates/rbx-sdk/tests/tag_probe.rs` probes generated files: one per cause, the
file and folder facts, a zero-byte and a truncated MP3, an unreadable file, a
read-only tree (nothing changes, the root folder's mtime included).
`tools/rbx-tagprobe/tests/command.rs` runs the command on generated trees: the
streamed report, the counts against the entries, every refused `--out`
(inside, relative, `..`, symlink, hard link, symlinked directory), unreadable
entries, the tag-size ceiling, `--max-files`, and the same read-only proof. The
NFSv4 ACL parser has unit tests on crafted values. Every input is built in a
temp folder from the committed untagged fixtures and `testing::id3_raw`;
nothing reads real audio or a real library.
