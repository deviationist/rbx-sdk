# To-do

- [x] **Read-only mode** (operator, 2026-12-03; done in 0.4.0: plan
  `docs/plans/read-only.md`, docs `docs/access.md`. Left for the writer round:
  whether the write-surface allowlist marks entries only a `write` build
  needs, the `[write]` marker). The SDK must be able to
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

## Review follow-ups (noted 2026-12-03)

Low-severity findings from the path-mapping and canary reviews, all resolved in
#36, together with the same failing-`git status` flaw in `bump-upstream.sh`
(the last item).

- [x] **`has_scheme` reads `Word:` relative paths as URIs**
  (`crates/rbx-sdk/src/path_map.rs`, `has_scheme`). A relative path whose
  first folder name contains a colon, e.g. `Artist: Live/x.mp3`, counts as
  URI-like, so `is_cwd_relative` is false and a head does not join its working
  directory:
  `rb library track --local-path 'Artist: Live/x.mp3'` looks up the path as
  given and finds nothing. Fix: a tighter rule (a scheme only when `//`
  follows, or a known-scheme list), or a doc note on `is_cwd_relative`.
  Done in #36 (a scheme only when `//` follows).
- [x] **Test: the full JSON key set without a map**
  (`crates/rbx-sdk/tests/library_mapped.rs`). The "byte-for-byte 0.2.0 key
  set" claim is checked only as "`mapped` is absent"; a different stray key
  would pass. Compare the whole key list. Done in #36.
- [x] **Test: two rows with the same library path**
  (`crates/rbx-sdk/tests/library_lookup.rs`). The ambiguous outcome for two
  library rows with one path is untested, and so are a `..` query that leads
  above the root and a relative `../x` (handled by `normalize`). Done in #36.
- [x] **Canary: `--only dev` follows the tag rule** (`scripts/canary.sh`,
  candidate loop). `--only` candidates are added with `adv=0`, so dev's own
  record (`dev-last`) is skipped and `--only dev` writes a `dev` line into
  `mailed.tsv` and mails by the release rule. Tested as is; decide whether
  `--only dev` should use dev's record instead. Decided: it does (dev's mail
  rule and `dev-last`, no `mailed.tsv` line; it still sets the exit code).
  Done in #36.
- [x] **Canary: a failing `git status` passes the dirty-input check**
  (`scripts/canary.sh`, the refusal before `SDK_KEY`). On failure the output is
  empty and the check passes, so a broken checkout is not refused. Check the
  exit status, and exit 30 when it fails. Done in #36.
- [x] **Bump: a failing `git status` passes the clean-tree check**
  (`scripts/bump-upstream.sh`, the refusal before the mirror sync). The same
  flaw as the canary's, found while fixing it: it now exits 30 with git's first
  error line, and nothing runs. Done in #36.
