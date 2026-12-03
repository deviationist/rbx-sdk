# Read-only mode: the `write` feature and the access mode

Status: proposed 2026-12-03, revised the same day after critic review
(verdict: go with changes). The operator approved it on 2026-12-03 with every
recommended decision (collected at the end). Base branch:
`main`. Slug: `read-only`.
Companion plan in the CLI repo: `rb-cli/docs/plans/config-and-read-only.md`
(its config file, `--db` and the CLI's access gate). Builds on
`docs/plans/path-mapping.md` (built, tagged `v0.3.0`). Implements the first
item of `TODO.md` (*Read-only mode*). No phase number: phase 3 is reserved for
library edits.

## Why

The operator (2026-12-03): "let's add read only control in config as well as
CLI arg. So that we have certain safety measures", and the standing rule
"let's ensure that we don't break anything. This goes for our audio files and
Rekordbox DB file."

Today the SDK writes nothing because no writer exists: `write_tags` and
`write_tags_files` are stubs that answer `unsupported`. `TODO.md` asks for
more: the SDK must be able to **promise** it writes nothing, before the first
write feature (tag writing, parked in `docs/plans/phase-2-tags-library.md` S2;
library edits) ships. Two locks, independent of each other:

1. **Compile time**: everything that can write sits behind a cargo feature,
   `write`, off by default. A consumer built without it has no write API.
2. **Run time**: every write entry point takes an explicit access mode,
   read-only by default, and in read-only mode refuses before it opens,
   copies or stats anything.

## Goal

SDK `v0.4.0`, with:

1. The `write` feature (`write = ["rekordbox"]`), not in `default`, not
   implied by `rekordbox`. Without it, `write_tags` and `write_tags_files`
   do not exist.
2. `AccessMode { ReadOnly (default), ReadWrite }` at the crate root, and
   `WriteOptions.access`. A write call with `ReadOnly` returns `refused` with
   the new reason `read_only_mode`, before anything else, dry run included.
3. Tests: each write entry point refuses in read-only mode (with an inotify
   no-events proof), and the stub still answers `unsupported` with
   `ReadWrite`.
4. A merge-gate check that the default and `rekordbox` builds have no write
   API, and that no workspace tool turns `write` on.
5. Docs; release `v0.4.0`.

## Non-goals

- A writer. Tag writing and library edits stay parked; the stubs stay stubs.
- Library edit entry points, or a library access mode: there are none yet.
  `docs/access.md` states the rule they will follow (*Decisions*).
- A `[write]` marker in the write-surface allowlist (the TODO's open
  question): deferred to the writer round, when there is a write site to
  mark (*Follow-ups*).
- Any change to reading: `LibraryCopy`'s private temp copy, tag reads and the
  path check are unchanged and need no access mode (they never write the
  caller's files).
- Any upstream change, new dependencies, CI. The gate stays `make check`.
- The CLI's own switch, config file and gate (rb-cli's plan).

## Decisions recorded

| Question | Decision |
|---|---|
| What the feature gates | Decided (operator, 2026-12-03, as recommended): the **functions that can write**: today `write_tags` and `write_tags_files` (and the `tags::write` module). The data types stay where they are (`rekordbox`): `TagChanges`, `TagField`, `TagValue`, `WriteOptions`, `AccessMode`, `WriteOutcome` and its parts. They are inert: a consumer validates arguments with them (rb-cli's `tags write` parses `--set`/`--expect` through `TagChanges` and `WriteOptions`) and reads outcome JSON with them. Gating them too would make rb-cli enable `write` just to parse its arguments, the opposite of the point. "No write API" therefore means "nothing callable that writes". |
| Feature name and shape | `write = ["rekordbox"]`. Every writer needs the tag or library crates. `default` stays `[]`, `rekordbox` does not list `write`. |
| Where the gate sits | `#[cfg(feature = "write")]` on `mod write;` and its re-exports in `tags/mod.rs` and `lib.rs`. |
| Access mode | `pub enum AccessMode { #[default] ReadOnly, ReadWrite }` in `src/access.rs`, re-exported at the root, in **every** build (no feature): a tiny enum that library edits will share with tags, so it does not belong to `tags`. |
| `ReadWrite` and the write-surface guard | The guard's rule `db_readwrite` matches the word `ReadWrite` (`scripts/check-write-surface.py`). The variant's definition is the one non-test site: it gets one reviewed allowlist entry, `crates/rbx-sdk/src/access.rs | db_readwrite | 1 | AccessMode::ReadWrite, the caller's explicit per-call write permission; the variant itself writes nothing`. The count of 1 makes any other non-test use of the word in that file fail the gate, and a use in any other non-test file fails as unlisted, so library code never names `ReadWrite` (it compares against `ReadOnly`), and neither does the probe. Tests may (they are exempt). |
| Where the mode is passed | A field on the options every write entry point takes: `WriteOptions.access` (default `ReadOnly`). A future library edit's options carry the same field. Not a global or a thread-local: a caller states it per call. |
| What read-only refuses | **Every** write call, dry run included. One rule, provable now. A dry run builds a candidate in a private temp folder and, in the designed writer, sweeps stale `.rbx-tagwrite-*` files beside the original: not something read-only should allow without a writer's own review. Whether dry runs may run read-only is decided with the writer (*Follow-ups*). |
| Order | The access check is the first statement of each write entry point (`if options.access == AccessMode::ReadOnly { … }`): before the stub's answer, before `changes` or the path are looked at. So a read-only call never stats, opens, copies or sweeps. |
| The refusal | `WriteOutcome::Refused(WriteRefusal { reason: RefusalReason::ReadOnlyMode, message: "read-only mode: the caller did not allow writes (AccessMode::ReadOnly)", planned: [] })`. `refused` is "understood and declined on purpose", which this is; the caller's exit code follows from it as from any refusal. |
| Reason name | `read_only_mode`, **not** `read_only`: `RefusalReason::ReadOnly` already means "the file is read-only for this user" (permissions, `write_precheck`). Two different facts get two names; `docs/tags.md` and `docs/access.md` say which is which. |
| Schema | `RefusalReason` is `#[non_exhaustive]` and `docs/json-shape.md` says the set may grow, so a new value is additive: `TAGS_SCHEMA_VERSION` stays 1. The schema fixture gains one `refused` line with it. |
| `write_tags_files` | One `refused` per path, in input order (as the stub's `failed` lines today); an empty list gives nothing. |
| With `ReadWrite` | The stub as today: `failed`, `unsupported`, "tag writing is not available in this release". So the order is visible in tests: read-only refuses first, a granted call reaches the stub. |
| Version | `0.4.0`: removing `write_tags`/`write_tags_files` from builds without `write` breaks a consumer that calls them, and the new `WriteOptions` field breaks a struct literal without `..`. rb-cli uses `..WriteOptions::default()` and calls neither function (checked: no `write_tags` in rb-cli `src/`), so its pin moves without code changes. |
| Proving "no write API" | A probe crate (`tools/write-api-probe`, a workspace member, `publish = false`) whose body sits behind its **own** feature, `probe`, so `cargo check --workspace`, `cargo test --workspace` and rust-analyzer see an empty `main` and stay green. With `probe` on, the body names every write function. `scripts/check-write-api.sh` requires `cargo check -p write-api-probe --features probe` to **fail** with exactly the expected errors, and `--features probe,write` to **pass** (the control that the probe is not blind). Rejected: a `compile_fail` doctest (it passes for any compile error, a typo included, and needs feature-dependent doc attributes); a text scan of `cfg` attributes (no proof the build lacks the item). |
| The probe's expected errors | The body has one `use rbx_sdk::{write_tags, write_tags_files};` and calls each function once **by full path** (`rbx_sdk::write_tags(…)`), with arguments built from `WriteOptions::default()` (never naming `ReadWrite`). Without `write`: one `E0432` per item for the import, and `E0425` only for the two full-path calls. Any other error code, or a missing one, fails the check: the probe must fail for the right reason. |
| No tool turns `write` on | The same script checks `cargo tree -e features -i rbx-sdk` for each of `rbx-golden`, `rbx-tagprobe`: no `write`. |
| One slice | Decided (operator, 2026-12-03, as recommended): one slice W instead of C0 plus slices (*W*). |

## What `rbx-sdk` looks like after this round

```
crates/rbx-sdk/Cargo.toml          + write = ["rekordbox"]
crates/rbx-sdk/src/access.rs       AccessMode (new)
crates/rbx-sdk/src/lib.rs          + pub use access::AccessMode; write re-exports behind `write`
crates/rbx-sdk/src/tags/mod.rs     `mod write` and its re-export behind `write`
crates/rbx-sdk/src/tags/write/mod.rs   the access check first
crates/rbx-sdk/src/tags/fields.rs  + WriteOptions.access
crates/rbx-sdk/src/tags/model.rs   + RefusalReason::ReadOnlyMode
tools/write-api-probe/             the probe (new; body behind feature `probe`)
scripts/check-write-api.sh         the check (new)
scripts/write-surface-allowlist.txt   + one entry: access.rs, db_readwrite
docs/access.md                     the feature, the mode, the rule for every write entry point (new)
```

## The merge gate

`make check` gains three lines, in this order after the existing clippy lines
and checks:

```
cargo clippy --locked --all-targets -p rbx-sdk --features rbx-sdk/rekordbox,rbx-sdk/test-support,rbx-sdk/write -- -D warnings
scripts/check-write-api.sh
RBXPORT_TEST=1 cargo test --locked -p rbx-sdk --features rbx-sdk/rekordbox,rbx-sdk/test-support,rbx-sdk/write --lib --test write_access --test write_access_no_events --test schema_tags
```

The existing `rekordbox` lines stay without `write`, so the build consumers
get is the one most tests run on. The new test files start with
`#![cfg(feature = "write")]` (the inotify one also `target_os = "linux"`), so
they compile empty elsewhere. `scripts/check-write-surface.py` passes with
the one new allowlist entry (*Decisions*); the other entries are unchanged.
The nightly canary's test runs are unchanged (no `write`): the stub has
nothing upstream can break.

---

## W: the whole round, one slice

Branch `feat/read-only`. Agent: `builder`. Worktree `~/code/rbx-sdk-slot-1`.
Runs beside rb-cli's C0 (two builds, the host's limit); rb-cli's slices A and
L start building only after W has finished.

**One slice instead of C0 plus slices** (operator, 2026-12-03).
Every file here is either the contract (the feature, `AccessMode`, the field,
the reason) or a few lines around it, nothing inside the SDK runs in
parallel, and rb-cli does not build against this work until `v0.4.0` (its
slices are independent; only its pin step waits). A separate C0 would add a
review round and an alpha tag for no consumer. The slice keeps the order
inside its commits: the contract first (feature, types, gating, the docs'
shapes), then behaviour, then tests and checks.

### Files

| Path | Content |
|---|---|
| `crates/rbx-sdk/Cargo.toml` | `write = ["rekordbox"]` with a comment: "The write API (`write_tags`, `write_tags_files`, later library edits). Off by default and not implied by `rekordbox`; see `docs/access.md`." Description: "tag reads and writes" becomes "tag reads (writes behind the `write` feature)". |
| `Cargo.toml` (workspace), `Cargo.lock` | `tools/write-api-probe` in `members`, not in `default-members`. The lock gains only that path package. |
| `crates/rbx-sdk/src/access.rs` | `AccessMode` (`Debug, Clone, Copy, PartialEq, Eq, Default`), doc comment: read-only refuses every write before touching anything; `ReadWrite` is the caller's explicit, per-call permission; the `write` feature must also be on for anything to write. The one allowlisted `ReadWrite`. |
| `crates/rbx-sdk/src/lib.rs` | `mod access; pub use access::AccessMode;`; `write_tags`, `write_tags_files` re-exported only with `write`; the crate docs name the feature. |
| `crates/rbx-sdk/src/tags/mod.rs` | `#[cfg(feature = "write")] mod write;` and the gated re-export; the module doc says writing needs `write`. |
| `crates/rbx-sdk/src/tags/write/mod.rs` | `write_tags`: `if options.access == AccessMode::ReadOnly { return read_only_refusal(path); }` as its first statement, then today's stub. Doc comments say both. Non-test code here does not name `ReadWrite`. The existing unit tests set `access: AccessMode::ReadWrite` where they assert `unsupported` (exempt: `#[cfg(test)]`); new unit tests for the refusal. |
| `crates/rbx-sdk/src/tags/fields.rs` | `WriteOptions.access: AccessMode` with a doc comment (default read-only; a write needs `ReadWrite` **and** the `write` feature). |
| `crates/rbx-sdk/src/tags/model.rs` | `RefusalReason::ReadOnlyMode` (`read_only_mode`), `as_str`, the doc comment telling it from `ReadOnly`, the names test. |
| `crates/rbx-sdk/tests/write_access.rs` | Below. |
| `crates/rbx-sdk/tests/write_access_no_events.rs` | Below. |
| `crates/rbx-sdk/tests/schema_tags.rs`, `tests/fixtures/schema-tags-v1.json` | A `refused` outcome with `read_only_mode`; round trip; the version stays 1. |
| `tools/write-api-probe/Cargo.toml`, `src/main.rs` | `publish = false`; depends on `rbx-sdk = { path = "../../crates/rbx-sdk", features = ["rekordbox"] }`; features `probe = []` and `write = ["rbx-sdk/write"]`. `main.rs`: `fn main() {}` always, plus `#[cfg(feature = "probe")] mod probe { … }` with the import and the full-path calls (*Decisions*), and a comment: every write entry point added later is added here in the same PR. Names no `ReadWrite`. |
| `scripts/check-write-api.sh` | (1) `cargo check --locked -p write-api-probe --features probe` must fail, with exactly one `E0432` per listed item and one `E0425` per full-path call, and no other error. (2) `cargo check --locked -p write-api-probe --features probe,write` must pass. (3) For `rbx-golden` and `rbx-tagprobe`, `cargo tree --locked -e features -p <tool> -i rbx-sdk` shows no `rbx-sdk feature "write"`. Prints `check-write-api: ok (...)` on success. `PROBE_FEATURES=probe,write` turns step (1) into the negative case (the check must then fail), like `check-default-tree.sh`'s `FEATURES=`. |
| `scripts/write-surface-allowlist.txt` | The one new entry for `crates/rbx-sdk/src/access.rs` (*Decisions*), under a comment line saying why. No other entry changes. |
| `Makefile` | The three lines in *The merge gate*. |
| `docs/access.md` | New, the single home of the rule: the two locks; what the feature gates and why the types do not; `AccessMode` and its default; **the rule for every write entry point** (takes options with `access`; checks it first; returns `refused` / `read_only_mode` before any stat, open, copy, sweep or temp file; is added to the probe); that only `access.rs` names `ReadWrite` outside tests (the allowlist entry); dry runs are refused too, for now; the checks in the gate; how a consumer opts in (`features = ["rekordbox", "write"]` plus `access: AccessMode::ReadWrite` per call) and that a consumer should hold `ReadWrite` behind its own gate (rb-cli's `WriteGrant` as the example). |
| `docs/tags.md` | Status paragraph: writing is not available, **and** needs the `write` feature and `AccessMode::ReadWrite`; *Writing* opens with a pointer to `docs/access.md`; *Refusals* gains `read_only_mode` next to `read_only`, saying which is which. The stale "0.2.0" mentions become "this release". |
| `docs/json-shape.md` | `read_only_mode` in the list of refusal reasons. |
| `README.md` | *Features*: a `write` row ("the write API; off by default; nothing writes without it, and with it every call still needs `AccessMode::ReadWrite`"); *Merge gate*: the new checks; *Docs*: `docs/access.md`. |

### Tests

`tests/write_access.rs` (`#![cfg(feature = "write")]`, generated fixtures in
temp dirs):
- `WriteOptions::default().access` is `ReadOnly`; `AccessMode::default()` is
  `ReadOnly`.
- `write_tags` with the default options, for a tagged MP3, with and without
  changes, with `dry_run` and with `expect`: `refused`, `read_only_mode`,
  `planned` empty, the message as specified; file bytes and mtime unchanged.
- The order, by paths whose stat or open would answer differently: a missing
  file, a directory, a file in a folder with mode 000, a dangling symlink, an
  empty path: each `refused` / `read_only_mode`, never `not_found` or
  `unreadable`. (A stat is not visible to inotify; these cases show the
  answer comes before any look at the path.)
- `write_tags_files` read-only: one `refused` per path, in input order; an
  empty list gives nothing.
- With `access: ReadWrite`: the stub's `failed` / `unsupported`, exactly as
  in `0.3.0`; the file unchanged.
- The JSON of the refusal matches `docs/json-shape.md` (`status`,
  `schema_version`, `path`, `reason`, `message`, `planned`).

`tests/write_access_no_events.rs` (its own test binary; `write` and linux):
fixtures written first, then an inotify watch on their folder and on each
file with `OPEN`, `ACCESS`, `CLOSE_WRITE`, `CLOSE_NOWRITE`, `MODIFY`,
`ATTRIB`, `CREATE`, `DELETE`, `MOVED_FROM`, `MOVED_TO`; drain; call both
entry points read-only (with `dry_run` too) and with `ReadWrite` (the stub);
assert **no event at all**. Controls: a read of one file shows `OPEN` and
`ACCESS`; a write-mode open shows `CLOSE_WRITE`.

Unit tests (`tags/write/mod.rs`, `model.rs`): the refusal's fields; the
existing stub tests with `ReadWrite`; `read_only_mode` in the names test.

### Acceptance

- `make check` passes, the new lines included; every `0.3.0` test passes
  unchanged apart from the stub tests' `access` field.
- `cargo check --workspace` and `cargo test --workspace --no-run` (default
  features) stay green: the probe's body is off without `probe`.
- `scripts/check-write-api.sh` passes; by hand once: with `write` added to
  `rekordbox` or to `default` in a scratch copy, and with
  `PROBE_FEATURES=probe,write`, it fails naming the probe compiling; with a
  typo in the probe's import, it fails naming an unexpected error. The
  results go in the PR.
- `git diff main -- scripts/write-surface-allowlist.txt` shows only the new
  `access.rs` entry and its comment line.
- `cargo tree -e features -i rbx-sdk` for the tools shows no `write`.
- No host names, real paths or homelab addresses in any doc.

Proof: `make check`.

### Version PR `0.4.0`

Branch `chore/release-0.4.0`. Orchestrator, alone (no build beside it). After
W is merged: `version = "0.4.0"`; `README.md` status (read-only by default:
the `write` feature and `AccessMode`; tag writing still not available);
`TODO.md`: tick *Read-only mode* with a pointer to this plan and
`docs/access.md`, leaving its open question about the allowlist marker as a
note for the writer round; `make check`. Tag the merge commit `v0.4.0`. Then,
on the host that runs the nightly, pull the SDK checkout it archives and run
the nightly unit once by hand: the control must stay CLEAN (nothing here
touches analysis or the library read).

---

## Order and parallelism

```
1. W (sdk slot-1)  ║  rb-cli C0                 two builds
2. (W done)           rb-cli A ║ rb-cli L       two builds, rb-cli only
3. version PR 0.4.0, tag v0.4.0                 alone
4. rb-cli pin step (after rb-cli L merged)      alone
5. rb-cli release 0.4.0                         alone
```

- At most two builds at a time: W runs only beside rb-cli's C0, and rb-cli's
  A and L wait for W to finish.
- Nothing in rb-cli waits for W except its pin step, which also waits for
  rb-cli's L to merge (rb-cli plan, *Order*).

## For the critic

No slice needs `builder-deep`: the rules are short and fixed here; the risk
is in getting the checks to fail for the right reason, which the acceptance
proves by hand once.

Risks to look at:
1. **The types stay ungated.** `WriteOptions { access: ReadWrite, .. }` can be
   built without `write`; it does nothing, because nothing takes it. Check
   that no non-write function accepts `WriteOptions` or `AccessMode` and
   acts on them.
2. **The probe must fail for the right reason.** The script accepts only the
   listed `E0432`/`E0425` errors; a typo in the probe or a broken build must
   fail the check, not pass it. Its body is behind `probe`, so it costs
   nothing outside the check.
3. **A future write entry point that forgets the probe or the access check.**
   `docs/access.md` makes both part of the rule; a reviewer still checks the
   first statement. The allowlist marker for write sites comes with the
   writer (*Follow-ups*).
4. **Dry runs refused in read-only.** Stricter than a dry run needs; chosen
   so the promise has no exception today. The writer round revisits it.
5. **Two "read-only" reasons.** `read_only` (permissions) and
   `read_only_mode` (the caller's mode). Names and docs must keep them apart.
6. **Build cost.** One more clippy and one more test build of `rbx-sdk` with
   `write`, plus two `cargo check`s of the probe: the dependencies are shared
   with the `rekordbox` builds, so it is mainly `rbx-sdk` itself compiled
   again.

## Follow-ups (not this round)

- With the first real writer: the `[write]` marker in the write-surface
  allowlist (a write site that may exist only behind the feature, and a
  guard check that its file is gated); whether a dry run may run read-only
  (and then without sweeping), decided together with rb-cli's `--dry-run`
  rule.
- Library edits: their options carry `access`, their entry points go into the
  probe.

## Decisions taken by the operator (2026-12-03, all as recommended)

1. The `write` feature gates **only the write functions**; the types stay.
2. Dry runs **refused** in read-only mode (with rb-cli's `--dry-run` needing
   `--write`).
3. **One slice**, no separate C0.
