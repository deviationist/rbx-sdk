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

- [ ] **Add a track from a local path** (operator, 2026-12-03). A file added
  on the machine where the SDK runs (for example over a network mount) is not
  yet in the library or on the machine where rekordbox runs. The SDK adds it to
  the library and stores its analysis, so it is ready the next time rekordbox
  opens. Part of the library-edits work (staged copy, see `README.md` scope
  item 4); read-only mode (above) lands first. rb-cli's side is in its
  `TODO.md`.
  - **One input, two paths**: the caller gives only the local path. The SDK
    reads and analyses the file through it, and derives the path to store
    through the reverse path map (local → library, from the path-mapping
    round). The library path is never typed by hand.
  - **Strict reverse for writes**: the stored path must come from exactly one
    map pair. Lookup's fallback (a path no pair covers maps to itself) must
    not be used for writes: refuse an unmapped path, so a local-only path never
    lands in the library where rekordbox cannot find it. Refuse an ambiguous
    one (two pairs) too.
  - **Analysis files**: rekordbox keeps beat grids and waveforms in ANLZ files,
    whose locations the library also stores as rekordbox-side paths (its share
    folder). The map must cover that folder as well, and the writing machine
    must be able to reach it. Check both before planning.
  - **Safe write**: a staged copy only, while rekordbox and every other writer
    or sync of the library is idle (WAL/SHM checks), with the change queued and
    confirmed before the caller installs the copy.
  - **Open**: whether this lives in the SDK alone, or partly in a consumer that
    already writes the library (where to draw the line).
