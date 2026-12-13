# Upstream tracking

How the pinned upstream release is kept honest. Plan:
`docs/plans/phase-1-analysis.md`, slice S4. Variables: the table in
`README.md`; placeholder values in `deploy/rbx-sdk.env.example`.

The pin is every `rbl-*` line in the workspace `Cargo.toml` (the upstream
URL `https://github.com/chrisle/rbxport.git`, same tag), `UPSTREAM_TAG` in
`crates/rbx-sdk/src/version.rs` and the `channel` in `rust-toolchain.toml`. The `pins` test checks that they agree. One function,
`pin_rewrite` in `scripts/lib/common.sh`, rewrites all of them (of the
toolchain file, the channel line only: *The toolchain file*, below); the
canary and the bump script both use it.

The mirror is not a build source. Its role is `mirror-sync`'s detection of a
tag that moved or differs between upstream and the mirror.

**Emergency line.** If upstream disappears or a tag is tampered with, builds
can be pointed at the mirror for one command, with no change to any file or to
global git config:
`GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=url.<mirror URL>.insteadOf GIT_CONFIG_VALUE_0=https://github.com/chrisle/rbxport.git cargo fetch --locked`.
A warm cargo cache (checkouts already present) never contacts the remote, so
the line has no effect there; a fresh cache fetches from the mirror.

## Scripts

All three take one lock (`$RBX_CACHE_DIR/lock`): a second run waits.

| Command | What it does |
|---|---|
| `make mirror-sync` | Keeps a bare clone in `$RBX_CACHE_DIR/upstream.git`; fetches upstream `main`, `dev` (forced) and all tags (never forced); pushes exactly those refs to the mirror. Creates no commits, touches no other ref. |
| `make canary` | Runs the sync, then builds and golden-tests newer upstream releases against the pin (below). Flags: `--no-sync`, `--only <ref>`. |
| `make bump TAG=<tag>` | Moves the pin to `<tag>` on branch `chore/upstream-<tag>`; never pushes. `--accept-changes` (call the script directly) writes new baselines when results changed. |

### Mirror sync

A tag that moved upstream, or that differs between upstream and the mirror,
stops the sync before anything is pushed: exit 30, and a mail every time
(this is outside the canary's new-verdict rule; upstream promises immutable
tags, so a moved one is an anomaly). The mirror keeps its tag. Look at upstream
before doing anything else; the mirror is never edited by hand.

Any other sync failure (cannot reach upstream or the mirror, a failed fetch or
push) also exits 30 and mails; pushes are atomic, so the mirror is never left
half updated.

**While an anomalous tag blocks the nightly**, every run stops at the sync and
mails again. To keep testing in the meantime, run the canary without the sync:
`scripts/canary.sh --no-sync` (it uses the last good clone). To resolve it:
check with upstream whether the tag was moved on purpose. If upstream is right
and the mirror holds a stale object, the operator deletes that one tag on the
mirror by hand and the next sync pushes upstream's. If upstream's tag moved,
decide whether to trust it; until then the pin stays where it is.

### Canary

Candidates: `v*` and `triode-v*` tags whose commit descends from the pin's
commit and is not the pin's commit, one per commit. `triode-*` tags that do not
descend, and `dev` HEAD, are **advisory**: tested and mailed on a new bad
verdict, but they never set the exit code. Older `v*` tags that do not
descend are ignored. `--only <ref>` skips selection (it exits 30 when `<ref>` is the pin itself).
Its candidate is never advisory: its verdict sets the exit code. `--only dev`
tests the `dev` branch, as the nightly does (never a tag named `dev`), and
keeps dev's own mail rule and record (*Exception, `dev` HEAD*, below); any
other `--only` ref follows the release rules.
Only tags that look like `v<digit>...` or `triode-v<digit>...` are considered.

Each candidate is built in a temp tree from `git archive HEAD` (the checkout
is never touched): `pin_rewrite` with a `rev`, `cargo update -p rbl-analysis`,
`cargo fetch --locked` (the SDK's `pins` test runs `cargo metadata --offline`,
so every crate must be in the cache first; a failed fetch is infrastructure:
CONFIG, not cached, retried next run; the control and the cause-detection
tree fetch the same way), then four test runs, `cargo test --locked -p rbx-sdk`,
`cargo test --locked -p rbx-sdk --features rekordbox,test-support`, a
`write` build under `RBXPORT_TEST=1`: the library's own tests (`--lib`), the
access tests (`write_access`, `write_access_no_events`), the edit tests
(`edit_add`, `edit_add_no_events`, `edit_names`, `edit_upstream_pins`,
`schema_edit`) and the key-tag tests (`key_tag`, with its pins of
upstream's messages, and `schema_tags`), on fixtures only (`access.md`,
`library-edits.md`, `tags.md`), and the `write` build's USB export tests
(the `usb_*` tests and `schema_usb`, with the pins of upstream's export),
run as `make test-usb` runs them: built first with the environment as it
is (`--no-run`; a failure is BROKEN, `cargo test (write: building the USB
export tests) failed`), then run with `HOME` and `XDG_CONFIG_HOME` an empty
folder of the run's own and `RBX_SDK_USB_TESTS=1` (`usb-export.md`; a
failure is BROKEN, `cargo test (write: the USB export tests) failed`), then
`rbx-golden compare` for every
golden set that has a baseline. Verdicts:

| Verdict | Meaning |
|---|---|
| CLEAN | builds, tests pass, golden compare exit 0 |
| CHANGED | golden compare exit 10 |
| BROKEN | resolve, build or test failed, or compare crashed |
| configuration | compare exit 30: exit 30, nothing cached, nothing mailed |

**What the second test run covers.** The `rekordbox` build runs the tag-read
tests (values written by an independent tagger, so an upstream change to what
`read_tags` returns fails them), the library tests and the `lofty` `pins`
test. A failure there, or an API rename that stops the build, is BROKEN with
the cause `cargo test (rekordbox) failed`; the mail lists the failing test
names above the log tail.

**Golden sets.** `default`, `rbxport` and `library`, each compared when
`$RBX_GOLDEN_DIR/baselines/<pin>/<set>.json` exists. `default.json` and
`rbxport.json` are required: without either the run exits 30. The control, the
candidate and the cause detection all use the same sets. The baseline hash
covers every `*.json` there, so adding `library.json` invalidates the cached
verdicts once.

**The frozen-copy rule.** `library.json` is made from `RBX_GOLDEN_MASTER_DB`,
and `baseline --force` (and `make bump`'s) writes it only when that variable is
set. The nightly's `RBX_GOLDEN_MASTER_DB` must be the same frozen copy the
baseline was made from; a fresh copy of a live library changes the results
without any upstream change, and the control then fails (exit 30).

**The nightly env needs it once `library.json` exists.** `rbx-golden compare
--set library` exits 30 (a configuration error) when `RBX_GOLDEN_MASTER_DB` is
unset, when the file's identity differs from the baseline's, or when
`RBX_GOLDEN_PATH_MAP` differs. The canary's control would then fail with exit
30 and no candidate gets a verdict. So `~/.config/rbx-sdk/env` must set
`RBX_GOLDEN_MASTER_DB` (and `RBX_GOLDEN_PATH_MAP` if the baseline used one)
before the library baseline lands.

On CHANGED with a different toolchain than the pin's, the cause is found by
building the pin with the candidate's toolchain: clean means `code`; changed
means the candidate is compared with that result: clean is `toolchain`,
changed is `code and toolchain`. Same toolchain: `code`.

Before the first candidate is built, the **control** must pass: the pinned
build against its own baselines must be CLEAN. If not, exit 30 "baseline
stale or golden setup broken" and no candidate verdicts. (The control, like
every verdict, is cached, so a night with nothing new builds nothing.)

Infrastructure failures (a toolchain that cannot be installed, a network error
while resolving dependencies, a failed mail) are never cached as verdicts, so
the candidate is retried on the next run; a failed mail exits 30.

Verdict cache: `$RBX_STATE_DIR/canary/verdicts.tsv`, keyed by (candidate
commit, SDK inputs hash, hash of the baseline files). The SDK inputs hash is
made from the git tree ids at `HEAD` of `crates/`, `tools/`, `Cargo.toml`,
`Cargo.lock`, `rust-toolchain.toml`, `.cargo/config.toml`, `scripts/canary.sh`
and `scripts/lib/`: the content that the build reads (it builds from
`git archive HEAD`) plus the canary's own logic. A docs or TODO commit leaves
it unchanged and costs no re-test; a change to any of those paths re-tests
every candidate. The report and mail still show the short `HEAD` (and the
short inputs hash). Uncommitted changes to tracked files in those paths make
the run exit 30 ("uncommitted changes in the canary's inputs"): the build
would ignore them while the logic would not, so the verdict could not be
filed under an honest key. A `git status` that fails (a broken checkout) exits
30 as well ("cannot check the canary's inputs"), with git's first error line.
Changing the key format invalidates the cache once: the first run after it
re-tests every candidate, and `mailed.tsv` (below) keeps that from mailing old
verdicts again. A CHANGED or BROKEN
verdict is cached only after its mail was sent. A cache hit is reported
(`[cached]`) and not rebuilt. Reports and per-candidate build logs are in
`$RBX_STATE_DIR/canary/` (`latest.txt` is the last report).

Exit codes: 0 CLEAN or nothing to test, 10 CHANGED, 20 BROKEN, 30
configuration or infrastructure (the worst non-advisory verdict wins).

Mail: sent for a CHANGED or BROKEN verdict that is **new for its ref**
(see below), and for the first CLEAN of a stable release tag (below), as one message
per run, advisory ones labelled. Other CLEAN verdicts and configuration errors send nothing.

**Once per verdict, every candidate except `dev`** (stable and `triode-v*`
tags alike). `$RBX_STATE_DIR/canary/mailed.tsv` holds one line per change, as
`<ref><TAB><upstream commit><TAB><CLEAN|CHANGED|BROKEN>`; the last line of a
ref wins. A CHANGED or BROKEN verdict is mailed only when its verdict or its
commit differs from that line, so an unadopted release that is re-tested after
an SDK change does not mail the same news again, while a changed verdict or a
moved tag does. A CLEAN verdict (mailed or not) is recorded too, so
CHANGED, CLEAN, CHANGED mails the second CHANGED. Lines are appended only after
the mail went out (a failed send is retried next run) and only for a verdict
that differs from the last line. The first CLEAN of a stable tag still goes
through `clean-mailed.tsv`, so a CHANGED tag that later tests CLEAN mails one
adoption mail. When `mailed.tsv` is absent it is seeded from the newest
verdict of each ref in `verdicts.tsv`, at the ref's current upstream commit.

**CLEAN stable release tag** (`v<digit>...`, not `triode-v*`, not `dev`): the
first CLEAN verdict of a tag mails "upstream `<tag>` tested CLEAN, ready to
adopt", with the report line and the adoption command
`scripts/bump-upstream.sh <tag>` (see *Bump*). It mails once per tag. The
decision is made on every run against `$RBX_STATE_DIR/canary/clean-mailed.tsv`,
cache hit or not, and the tag is recorded there only after the mail went out,
so a failed mail is retried on the next run. A re-test of the same tag after an
SDK or baseline change mails only if the tag was not mailed CLEAN before, that
is, after a CHANGED or BROKEN. When the file is absent it is seeded from the
`v*` CLEAN lines in `verdicts.tsv`, so existing verdicts are not mailed again.
If one run has several new verdicts, one message lists them all; the subject
names the tags when they are all CLEAN. Beta (`triode-v*`) and `dev` CLEAN stay
quiet. The CHANGED and BROKEN rules are unchanged.

**Exception, `dev` HEAD** (advisory as a nightly candidate; `--only dev`
follows this rule and record too, but sets the exit code). It moves daily, so a
new sha with the same verdict as the last dev verdict sends nothing. Mail goes out
when the verdict changes (CLEAN to CHANGED, CHANGED to BROKEN, BROKEN to CLEAN,
...), or for a first-ever CHANGED or BROKEN; a first-ever CLEAN sends nothing.
The decision is made on every run from the current dev verdict against
`$RBX_STATE_DIR/canary/dev-last`, cache hit or not, and `dev-last` is written
only after the mail went out: a failed mail is retried on the next run, and a
revert to an earlier sha is seen. Every dev result still goes in the report.
When `dev-last` is absent it is seeded from the newest `dev` line in
`verdicts.tsv`; once present it wins over that file.

Mail uses `RBX_SENDMAIL -t -i` and `RBX_MAILTO`; with no recipient the text is
printed instead.

Target dirs: `$RBX_CACHE_DIR/canary/target-<toolchain>`, the newest
`RBX_CANARY_KEEP_TARGETS` kept. Every candidate changes the crate hashes, so one
toolchain's dir grows without limit: at the start of a run and again on exit,
any `target-*` dir larger than `RBX_CANARY_MAX_TARGET_GB` (default 15, measured
with `du` in KiB, symlinks not followed) is removed whole, and the next build
refills it from the compile cache. Set the cap above one full build of a
candidate, or every run starts cold. The exit-time pass is skipped when a
signal ends the run, because a cargo still running may be writing there. Temp trees are removed on every exit path,
including SIGTERM.

### Bump

`bump-upstream.sh <tag>` refuses a dirty tree (or one `git status` fails on:
exit 30, with git's first error line) and a tag the mirror lacks or
holds at a different object than upstream. On branch `chore/upstream-<tag>`
it runs `pin_rewrite`, `cargo update -p rbl-analysis`, `make check`, builds
`rbx-golden --features reference`, and (when `$RBX_GOLDEN_DIR/corpus.json`
exists) compares against the old pin's baselines. CHANGED without
`--accept-changes`: exit 10, branch left uncommitted for inspection. Otherwise
it writes baselines for the new pin and commits. It never pushes. On any failure it deletes the new branch and checks the
original one out again (except CHANGED without `--accept-changes`, where the
branch stays for inspection and the log prints how to give up).
After the bump PR merges, release and carry it on to the consumers per
`docs/releasing.md`.

### App rules the SDK restates

Some rules the SDK applies are upstream's app's, not its crates', so no
build or golden test sees them change: a person re-reads them at the new
tag in the bump PR and carries any change over, with its tests. The cue
check (`docs/library.md`, *Cues*): `src-tauri/src/cues.rs`
(`memory_addition`, `apply_recorded`, `beat_fraction`, `CueKind`),
`src/views/player/CueColorMenu.tsx` (the picker's `HOT` table, copied as
`HOT_CUE_PICKER` in `crates/rbx-sdk/src/library/cues.rs`),
`src/lib/memoryCueColours.ts` (the memory colours' names) and the comment
field in `src/views/player/Player.tsx`.

The USB export selection (`usb-export.md`, *Selection*) restates the app's
export code whole, in `crates/rbx-sdk/src/usb/selection.rs` and
`usb/options.rs`, each function naming its source. At the new tag, re-read
in `src-tauri/src/commands.rs`: `ExportSelection` (the struct,
`from_playlists`, `from_playlists_and_tracks`, `for_stick`,
`for_stick_inspected`), `folder_contents`, `tree_rank`, `source_my_tag`,
`source_track`, `source_audio`, `held_on_stick`,
`playlist_export_selection`, `track_export_selection`,
`missing_export_files` and `validate_export_files` (the selection and the
preflight); `estimate_sync` (how the app calls `plan::preview` and words
its estimate); `write_export` and `reserve_export` (the options, the
settings files, the refusals and their words); for the write
(`crates/rbx-sdk/src/usb/export.rs`), `write_export_registered` (the
`can_cancel` rule), `sync_error`, `export_media_failed`,
`media_failure_source`, `media_failed`, `MEDIA_FAILED` and
`MEDIA_FAILURE_CODES` (a failure's words) and `disconnected_during_export`;
for the folder reads (`crates/rbx-sdk/src/usb/reads.rs`),
`device_sync_state` (the order of the lease and the journal check, the
`selected` and `automatic` rules) and `playlists_on_device`; in
`crates/rbl-export/src/`, `verify_databases` (what it checks, and that it
still does not recover) and `export_root_name_with`'s rule for a root.
The words themselves are pinned against the source by
`usb::export::tests::the_words_are_the_apps`; the rules are not. In `src-tauri/src/device_settings.rs`:
`library_defaults` and `dev_defaults`. In `src/lib/preferences.ts`: the
`djSystem` and `usbExport` defaults (the stick defaults, "Delete music not
in any playlist"), and in `src/app/App.tsx` how they reach every export
call. Upstream's crate side is pinned by the tests (`tests/usb_upstream_pins.rs`
for the write): `plan::preview`'s
signature, its refusal of a pending journal, its up-to-date shortcut
(the one estimate it gives that is not approximate), the conflicts the
preview passes on, and `reconcile::DEVICE_PLAYLIST_ID_BASE` (copied in
`usb/preview.rs`, crate-private upstream); what `export_cancellable` takes
that the app never sends, the folders and lock file it makes before its
first refusal, its mapping of any failure to `Cancelled` once the flag is
set, its journal from `finalizing` on, and the conflict messages the SDK
passes on. Re-read the two up-to-date
shortcuts side by side, since the preview's `up_to_date` stands for the
export's: `plan::preview`'s (`crates/rbl-export/src/plan.rs`, about lines
32 to 45 at `v1.11.0`) and `export_cancellable`'s own
(`crates/rbl-export/src/lib.rs`, about lines 1284 to 1300, with
`requested_audio_migration`, Windows-only at `:739`). A condition added to
one and not the other is a difference `docs/usb-export.md` (*Known
limits*) must name.

### The toolchain file

`rust-toolchain.toml` is the SDK's own file with upstream's channel. On a
pin move `pin_rewrite` copies one line from upstream's file at the new pin,
the `channel = "..."` line, and keeps the rest of ours, its comment included
(rb-cli copies the file from the SDK unchanged, so the comment is written
for both). Upstream's comment is never copied.

Upstream's other settings (`profile`, `components`, `targets`, ...) are not
copied but compared: they must equal ours, line by line and in their order,
with comments, blank lines and spacing ignored. When they differ, or either
file has no `channel = "..."` line or more than one, `pin_rewrite` writes
nothing and fails, logging the difference (`-` ours, `+` upstream's). The
bump then exits 30 and deletes its branch, as on any failure; in the canary
that candidate is BROKEN with the cause `pin rewrite failed`, and the mail's
log tail shows the difference. The SDK never silently differs from upstream
there. A person decides:

- **Ours follows.** Change the setting in our file on a branch, commit it,
  and run `bump-upstream.sh <tag>` from that branch: the change and the bump
  land in one PR. (On `main` alone the change would make ours differ from
  upstream's at the current pin, and the canary's own `pin_rewrite` calls
  would refuse.)
- **Ours keeps its own value.** That is a change to `pin_rewrite`'s rule,
  in its own reviewed PR; until then every bump stops here.

## The nightly unit

`deploy/systemd/rbx-sdk-nightly.service.in` and `.timer.in` are templates
(one user timer, `OnCalendar` with an explicit `Europe/Oslo` zone and a random
delay; the service runs `canary.sh`, which syncs first; exit 10 counts as
success). Install on the machine that holds the checkout and the audio:

1. Render both with the checkout path (it must not contain spaces; the
   unit's `ExecStart` is not quoted):
   `sed "s|@CHECKOUT@|<checkout path>|g" rbx-sdk-nightly.service.in > ~/.config/systemd/user/rbx-sdk-nightly.service`
   (the same for the timer).
2. Write `~/.config/rbx-sdk/env` from `deploy/rbx-sdk.env.example`
   (`RBX_GOLDEN_AUDIO_ROOT`, `RBX_MAILTO`, `RBX_SENDMAIL`, ...).
3. `systemctl --user daemon-reload`, `systemctl --user enable --now rbx-sdk-nightly.timer`,
   then run the service once by hand and read `$RBX_STATE_DIR/canary/latest.txt`.
4. For a timer that must run with nobody logged in: `loginctl enable-linger`.

## Tests

`scripts/tests/run.sh` (part of `make check` through `make test-scripts`) runs
against bare repos in a temp dir and stubbed `cargo`, `rustup`, `make` and
sendmail. With `RBX_TEST=1` the scripts refuse any URL that is not `file://`
and any `RBX_SENDMAIL` outside `RBX_TEST_ROOT`, so a test cannot reach GitHub,
the real mirror or a mailbox. `shellcheck` runs too when it is installed.

## Positive control for tags and library (phase 2; not yet run)

The control below proves the analysis path. The tag and library surfaces need
their own, run once after the tag-read, library and golden library-set work
has merged and a library baseline exists:

1. In the upstream clone find an older tag pair where
   `crates/rbl-db/src/import.rs` or `crates/rbl-index/src` changed
   (`git log vA..vB -- crates/rbl-db/src/import.rs crates/rbl-index/src`) and
   the older tag still builds.
2. `scripts/canary.sh --only <older tag>` must report BROKEN naming a tag-read
   test (an `import.rs` change) or CHANGED on the library set (an index
   change).
3. If no such pair builds, use a `file://` clone of the mirror with one local
   commit, never pushed, that changes the title fallback in `read_tags`, as
   the analysis control did.
4. Record here which was used and the date.

Result: not run yet.

## Positive control (acceptance, after the engine and the golden tool merge)

The machinery above is tested with stubs. Whether the canary detects a real
analysis change needs the engine and the golden tool, so it is run once after
both are merged and a baseline exists:

1. In the upstream clone (`$RBX_CACHE_DIR/upstream.git`), find an older tag
   pair whose analysis code changed:
   `git log vA..vB -- crates/rbl-analysis crates/rbl-audio`, where the older
   tag still builds against the SDK.
2. `scripts/canary.sh --only <older tag>` against the pinned baseline must
   report CHANGED. Use the real corpus when one is configured, otherwise a
   generated one in a temporary `RBX_GOLDEN_DIR`.
3. If no older tag both builds and differs: change upstream's analysis on
   purpose in a throwaway copy and run the same `compare` the canary runs.
   `pin_rewrite` changes only the tag or rev, never the repository URL, so
   pointing `RBX_MIRROR_URL` at a local clone does not make cargo build it.
   Instead:
   1. `git archive <pin> crates Cargo.toml | tar -x` from the upstream clone
      into a temporary folder; in its `Cargo.toml` set
      `members = ["crates/*"]` and drop the `[patch.*]` tables (they belong to
      the desktop app).
   2. Make one deliberate change, e.g. in `crates/rbl-analysis/src/lib.rs`
      `if grid.half_beat_off {` → `if !grid.half_beat_off {` (every grid moves
      half a beat).
   3. In a detached worktree of this repo, build the golden tool with every
      `rbl-*` crate from that copy:
      `cargo build --release -p rbx-golden --config 'patch."https://github.com/chrisle/rbxport.git".rbl-analysis.path="<copy>/crates/rbl-analysis"'`,
      repeated for each `rbl-*` crate in `Cargo.lock` (check that no
      upstream source is left in the lockfile).
   4. `rbx-golden compare --set default --baseline <pin> --label positive-control`
      must exit 10. Remove the worktree and the copy afterwards.
4. Record here which was used and the date.

Result, 2026-12-03, pin v1.11.0, real corpus of 10 tracks:
- `canary.sh --only v1.10.0`: CLEAN. It built `rbl-analysis` at v1.10.0
  (`d0ff75b`), all SDK tests passed, 0 of 10 files outside tolerance in both
  sets: that release's beat-phase change does not move these tracks.
- `canary.sh --only v1.9.0`: BROKEN (`cargo test failed`: the SDK's
  `analyse_grid_with`, `wave_creator` and `MonoStream::next_frames` do not
  exist there). The BROKEN path works.
- Step 3 with the half-beat flip: `compare` exit 10, CHANGED on 10 of 10
  files, on exactly `bpm.first_beat_ms`, `bpm.segment.first_beat_ms` and
  `bpm.beats.match`; BPM unchanged. The CHANGED path works.
