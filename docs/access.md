# Access: the `write` feature and the access mode

The SDK can promise it writes nothing. Two locks, independent of each other:

1. **Compile time.** Everything that can write sits behind the cargo feature
   `write`. It is off by default and `rekordbox` does not imply it. A
   consumer built without it has no write API: `write_tags`,
   `write_tags_files` and `add_track` do not exist.
2. **Run time.** Every write entry point takes an explicit access mode and, in
   read-only mode, refuses before it opens, copies or stats anything.

## What the feature gates

The functions that can write: `write_tags` and `write_tags_files` (and the
`tags::write` module), and `add_track` (the modules `library::edit::add` and
`library::edit::anlz_write`; `library-edits.md`). The data types stay where
they are: `TagChanges`, `TagField`, `TagValue`, `WriteOptions`,
`AccessMode`, `WriteOutcome` and its parts, `AddTrackOptions`, `AddOutcome`
and its parts. They are inert, so a consumer can validate arguments and read
outcome JSON without turning `write` on. The read-back an add is checked
with (`LibraryCopy::row_snapshot`, `summarize_analysis`) is read-only and
needs no `write`. "No write API" means "nothing callable that writes".

## The access mode

`AccessMode { ReadOnly (default), ReadWrite }` is at the crate root, in every
build. A write call carries it in its options (`WriteOptions.access`,
`AddTrackOptions.access`, default `ReadOnly`), per call: no global, no
thread-local.

Read-only refuses **every** write call, dry runs included: a dry run builds a
candidate in a private temp folder, which read-only should not allow without
the writer's own review. (Whether a dry run may run read-only is decided with
the first writer.) The answer is `refused` with the reason `read_only_mode`,
`planned` empty, message "read-only mode: the caller did not allow writes
(AccessMode::ReadOnly)". `write_tags_files` gives one refusal per path, in
input order. `add_track` gives the same reason and message, with its own
refusal shape (`local_path`, `ids` empty).

`read_only_mode` is not `read_only`. `read_only` is about the file: it, or its
folder, is not writable for this user. `read_only_mode` is about the caller's
options: the file was never looked at.

With `ReadWrite` (and the feature) a tag call reaches the stub as before:
`failed`, `unsupported`, "tag writing is not available in this release".
`add_track` with `ReadWrite` adds the track (`library-edits.md`). It writes
the target library copy and its share folder, and, like every library read,
private temporary copies of the library under the system's temp directory,
removed when it is done.

## The rule for every write entry point

1. It takes options that carry `access`.
2. Its first statement checks it: `if options.access == AccessMode::ReadOnly`
   returns the refusal. Before any stat, open, copy, sweep or temp file; the
   path and the changes are not looked at.
3. It is added to the probe (`tools/write-api-probe`) in the same PR.
4. Library code compares against `ReadOnly` and never names `ReadWrite`: only
   `src/access.rs` does outside tests, through one reviewed entry in
   `scripts/write-surface-allowlist.txt`. A use anywhere else fails the
   write-surface check.

`add_track`, the first library edit, follows it. Its write sites are
`[write]` entries of the allowlist: the write-surface check also fails if
their files could be built without the feature (its `mod` line, or an
ancestor's, must carry `#[cfg(feature = "write")]`).

## The checks (part of `make check`)

- `scripts/check-write-api.sh`: the probe names every write entry point. Built
  without `write` it must fail with exactly the expected errors (one `E0432`
  per imported item, one `E0425` per full-path call, naming those items) and
  nothing else; with `write` it must compile (the control). The probe names
  `write_tags`, `write_tags_files` and `add_track`: three of each error. It
  also requires that `rbx-analyze`, `rbx-golden` and `rbx-tagprobe` do not
  turn `write` on, and that the add-track dev tool (`tools/rbx-addtrack`,
  never published; `library-edits.md`, *Test copies*) does: it is the one
  workspace tool built with `write`. Every other tool under `tools/` is
  checked, whatever its name. A build that selects `rbx-addtrack` with other
  packages (`cargo build --workspace`) turns `write` on for them too, through
  cargo's feature unification: build the other tools with `-p`.
  `PROBE_FEATURES=probe,write` runs the first step with `write` on, which must
  fail the check.
- `tests/write_access.rs` and `tests/write_access_no_events.rs` (built with
  `write`): read-only refuses before looking at the path, and raises no
  inotify event at all, for the tag calls and `add_track`;
  `tests/edit_add_no_events.rs`: a granted add writes nothing outside the
  target's folder (but its private temp copies) and never the local audio
  file.
- `scripts/check-write-surface.py`: see `README.md`.

## Opting in

A consumer enables `features = ["rekordbox", "write"]` and sets
`access: AccessMode::ReadWrite` per call. It should hold `ReadWrite` behind
its own gate, so no code path can reach it by accident: rb-cli's `WriteGrant`
is the example.
