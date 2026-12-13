# Access: the `write` feature and the access mode

The SDK can promise it writes nothing. Two locks, independent of each other:

1. **Compile time.** Everything that can write sits behind the cargo feature
   `write`. It is off by default and `rekordbox` does not imply it. A
   consumer built without it has no write API: `write_key`, `swap_key`,
   `add_track`, `edit_track`, `edit_my_tags`, `reload_tags`,
   `delete_tracks`, `edit_playlist`, `edit_cue` and `export_to_folder` do
   not exist.
2. **Run time.** Every write entry point takes an explicit access mode and, in
   read-only mode, refuses before it opens, copies or stats anything.

## What the feature gates

The functions that can write: `write_key` and `swap_key`, the key-tag
write (the `tags::write` module; `tags.md`, *The key tag*), `add_track`
(the modules `library::edit::add` and `library::edit::anlz_write`),
`edit_track` (the module `library::edit::track_edit`), `edit_my_tags`
(the module `library::edit::my_tags`), `reload_tags` (the module
`library::edit::reload`), `delete_tracks` (the module
`library::edit::delete`), `edit_playlist` (the module
`library::edit::playlist`) and `edit_cue` (the module `library::edit::cue`;
all of them `library-edits.md`), and `export_to_folder` (the modules
`usb::export`, the one that calls upstream's export writes, and
`usb::readback`, which only reads; `usb-export.md`). The target
guard the edits share (`library::edit::target`) is built with them and
writes nothing. The data types stay where they are: `AccessMode`,
`KeyWriteOptions`, `KeyWriteOutcome` and its parts, `AddTrackOptions`,
`AddOutcome` and its parts, `EditTrackOptions`, `FieldEdit`, `EditField`,
`EditOutcome` and its parts, `MyTagEdit`, `MyTagOp`, `MyTagsOutcome` and
its parts, `ReloadOutcome` and its parts, `DeleteTracksOptions`, `DeleteOutcome` and its parts,
`EditPlaylistOptions`, `PlaylistChange`, `NewPlaylistKind`,
`PlaylistOutcome` and its parts, `EditCueOptions`, `CueChange` and its
parts, `CueOutcome` and its parts, `ExportRequest`,
`ExportToFolderOptions`, `ExportProgress`, `ExportOutcome` and its parts.
They are inert, so a consumer can validate
arguments and read outcome JSON without turning `write` on. `read_key`, and
the read-back an add is checked with (`LibraryCopy::row_snapshot`,
`summarize_analysis`), are read-only and need no `write`; so are the
USB reads (`LibraryCopy::preview_export`, `read_folder`, `verify_folder`). "No write API"
means "nothing callable that writes".

## The access mode

`AccessMode { ReadOnly (default), ReadWrite }` is at the crate root, in every
build. A write call carries it in its options (`KeyWriteOptions.access`,
`AddTrackOptions.access`, `EditTrackOptions.access` (`edit_track`,
`edit_my_tags` and `reload_tags`), `DeleteTracksOptions.access`, `EditPlaylistOptions.access`,
`EditCueOptions.access`, `ExportToFolderOptions.access`, default
`ReadOnly`), per call: no global, no thread-local.

Read-only refuses **every** write call. The answer is `refused` with the
reason `read_only_mode`, message "read-only mode: the caller did not allow
writes (AccessMode::ReadOnly)": for `write_key` and `swap_key` with `found`
`null`, for `add_track` with its own refusal shape (`local_path`, `ids`
empty), for `edit_track` with its own (`id`, `field`, `value` as given), for
`edit_my_tags` with its own (`id`, `field` `my_tags`, `op`, `tags` as
given), for `reload_tags` with its own (`id` as given, no `file`), for
`delete_tracks` with its own (`ids` as given), for
`edit_playlist` with its own (`op`, and the node `id` or a create's
`parent` as given), for `edit_cue` with its own (`op`, and an add's
`track` or an edit's `cue` as given), for `export_to_folder` with its own
(`folder` as given, `recovered` false; the progress callback and the
cancel are never called). The key, the track, the value, the
ids or the change are not looked at either: read-only answers first (a
delete with no ids, or an export with none, is refused too, not
`invalid_options`).

The edits' `override_write_checks` is not access: it lifts only the write
checks (`not_at_rest`, `app_running`; `library-edits.md`, *The target and
the write checks*), and read-only mode refuses first, before the option is
read, so `ReadOnly` with the override is still `read_only_mode`.

`read_only_mode` is not `read_only`. `read_only` (a key write's status) is
about the file: it is not writable for this user, and is passed over as
rekordbox passes it over. `read_only_mode` is about the caller's options:
the file was never looked at.

With `ReadWrite` (and the feature) `write_key` and `swap_key` write the key
through upstream's writer (`tags.md`, *The key tag*): the audio file at the
path given, by a new file built beside it in the same folder, checked, and
renamed over it. `add_track` with `ReadWrite` adds the track
(`library-edits.md`). It writes the target library copy and its share
folder, and, like every library read, private temporary copies of the
library under the system's temp directory, removed when it is done.
`edit_track` with `ReadWrite` edits one field of one track: it writes the
target library copy only (no share folder, no audio file), and the private
temporary copy of its read-back. `delete_tracks` with `ReadWrite` removes
tracks from the collection: the same, the target library copy only and the
private temporary copy of its read-back; the files a removed track had stay.
`edit_my_tags` with `ReadWrite` changes one track's My Tags: the same, the
target library copy only (no share folder, no audio file) and the private
temporary copy of its read-back.
`edit_playlist` with `ReadWrite` makes one change to the playlist tree or
to a playlist's tracks (added, removed, reordered): the target library copy
only and the private temporary copy of its read-back.
`edit_cue` with `ReadWrite` makes one change to one track's cues: the
target library copy only (no share folder, no analysis file, no audio
file) and the private temporary copy of its read-back.
`export_to_folder` with `ReadWrite` writes the folder it is given, through
upstream's export pipeline (`usb-export.md`, *The write*): the audio under
`Contents/`, the export root's analysis, artwork, databases and its own
record, the lock file, and while it runs a stage and a journal; with an
interrupted export's journal there, what recovery restores. It writes no
library file (the `master.db` given is read as bytes into a private copy;
the share folder and every audio file are only read), and the private
temporary folders of the copy and of the call (the preparation cache),
removed when it returns. It has no override: rekordbox running refuses it,
and nothing lifts that.
`reload_tags` with `ReadWrite` reads one track's row again from its own
file: it **reads the audio file and never writes it** (no tag writer is
called; its size, modification time and SHA-256 are read back), writes the
target library copy, for a track with no artwork may file the file's
picture in the copy's share folder (one new folder), and writes the private
temporary copies of its first check and its read-back.

## The rule for every write entry point

1. It takes options that carry `access`.
2. Its first statement checks it: `if options.access == AccessMode::ReadOnly`
   returns the refusal. Before any stat, open, copy, sweep or temp file; the
   path and the other arguments are not looked at.
3. It is added to the probe (`tools/write-api-probe`) in the same PR.
4. Library code compares against `ReadOnly` and never names `ReadWrite`: only
   `src/access.rs` does outside tests, through one reviewed entry in
   `scripts/write-surface-allowlist.txt`. A use anywhere else fails the
   write-surface check.

`write_key`, `swap_key`, `add_track`, `edit_track`, `edit_my_tags`,
`reload_tags`, `delete_tracks`, `edit_playlist`, `edit_cue` and
`export_to_folder` follow it. Their write sites are
`[write]` entries of the allowlist: the write-surface check also fails if
their files could be built without the feature (its `mod` line, or an
ancestor's, must carry `#[cfg(feature = "write")]`). The key writes' one
site is the call to upstream's `key_tag::swap_key` (rule
`upstream_key_tag`): the writes themselves happen inside `rbl_db`, so the
check counts the calls. So are the export's two: its calls to upstream's
`rbl_export::recover` and `rbl_export::export_cancellable` (rule
`upstream_export`, which also catches upstream's other export writes,
`verify` included since it recovers first, and `rbl_devices`' eject,
format and settings writes, in any file).

## The checks (part of `make check`)

- `scripts/check-write-api.sh`: the probe names every write entry point. Built
  without `write` it must fail with exactly the expected errors (one `E0432`
  per imported item, one `E0425` per full-path call, naming those items) and
  nothing else; with `write` it must compile (the control). The probe names
  `write_key`, `swap_key`, `add_track`, `edit_track`, `delete_tracks`,
  `edit_my_tags`, `edit_playlist`, `reload_tags`, `edit_cue` and
  `export_to_folder`: one of each error per entry point. It
  also requires that `rbx-analyze` and `rbx-golden` do not
  turn `write` on, and that the add-track dev tool (`tools/rbx-addtrack`,
  never published; `library-edits.md`, *Test copies*) does: it is the one
  workspace tool built with `write`. Every other tool under `tools/` is
  checked, whatever its name. A build that selects `rbx-addtrack` with other
  packages (`cargo build --workspace`) turns `write` on for them too, through
  cargo's feature unification: build the other tools with `-p`.
  `PROBE_FEATURES=probe,write` runs the first step with `write` on, which must
  fail the check.
- `tests/write_access.rs` and `tests/write_access_no_events.rs` (built with
  `write`): read-only refuses before looking at the path, leaves a file's
  bytes and stat as they were, and raises no inotify event at all, for the
  key writes, `add_track`, `edit_track`, `edit_my_tags`, `reload_tags`,
  `delete_tracks`, `edit_playlist`, `edit_cue` and `export_to_folder`
  (whose folder and library are not looked at, and whose callbacks are not
  called); `tests/usb_export_no_events.rs`: an export refused for each
  reason it gives after the library is opened writes nothing to the
  folder, the library or the audio;
  `tests/key_tag.rs`: what a granted key write does;
  `tests/edit_add_no_events.rs`: a library in use or a program running is
  refused with `master.db` and the audio never opened, and a granted add
  writes nothing outside the target's folder (but its private temp copies)
  and never the local audio file; `tests/edit_track_no_events.rs`,
  `tests/edit_my_tags_no_events.rs`, `tests/edit_delete_no_events.rs`,
  `tests/edit_playlist_no_events.rs` and `tests/edit_cue_no_events.rs`: a
  library in use or a program running is refused with `master.db` never
  opened, and a granted edit, My Tag edit, delete, playlist edit or cue
  edit writes nothing outside the target's folder and never opens an audio
  file or the share folder;
  `tests/edit_artwork_no_events.rs`: an artwork edit in a library in use is
  refused with `master.db` and the image never opened, and a granted
  artwork set writes only the target, its one new folder in the share and
  private temp copies (removed when it returns), never the image given or
  any other file of the share; a clear does not open the share;
  `tests/edit_reload_no_events.rs`: a reload of a library in use is
  refused with `master.db` and the audio file never opened, and a granted
  reload only reads the audio file (no modify, close-write, attribute,
  create, delete or move event on it or its folder), writes only the
  target, for a track with no artwork its cover's one new folder in the
  share, and private temp copies (removed when it returns); a reload of a
  track with artwork does not open the share.
- `scripts/check-write-surface.py`: see `README.md`.

## Opting in

A consumer enables `features = ["rekordbox", "write"]` and sets
`access: AccessMode::ReadWrite` per call. It should hold `ReadWrite` behind
its own gate, so no code path can reach it by accident: rb-cli's `WriteGrant`
is the example.
