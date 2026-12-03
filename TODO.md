# To-do

- [ ] **Read-only mode** (operator, 2026-12-03). The SDK must be able to
  *promise* it writes nothing, not only happen to write nothing because no
  write code exists yet. It has to be in place before the first write feature
  ships (tag writing, parked in `docs/plans/phase-2-tags-library.md` S2, or
  library edits). The CLI's side is in rb-cli's `TODO.md`.
  - **Compile time**: everything that can write (today only the
    `write_tags` / `write_tags_files` stubs) sits behind a cargo feature that
    is off by default. A consumer built without it has no write API at all.
  - **Run time**: an explicit access mode in the options every write entry
    point takes. In read-only mode a write returns `refused` before it opens,
    copies or stats anything for writing.
  - **Tests**: each write entry point refuses in read-only mode, proven with
    the no-write-events (inotify) check; a merge-gate check that the default
    build has no write API (in the style of `scripts/check-default-tree.sh`).
  - **Open**: the default mode (recommended: read-only, writes only on
    explicit opt-in); whether the write-surface allowlist tells read-only
    builds apart.
