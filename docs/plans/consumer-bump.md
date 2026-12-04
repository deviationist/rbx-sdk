# Consumer bump: carry a new rbx-sdk tag to every repo that uses it

Status: proposed 2026-12-03, revised the same day after critic review
(verdict: go with changes). The operator approved it on 2026-12-03 with every
recommended choice below. Base branch: `main` in each repo
(rbx-sdk, rb-cli). Slug: `consumer-bump`.
Builds on `docs/upstream-tracking.md` (mirror sync, canary, `bump-upstream.sh`)
and on the SDK's release rule (`README.md`, *Releasing*). Starts after the
helper PR (#24: `tools/rbx-analyze`, `scripts/build-helper.sh`,
`.github/workflows/helper.yml`, `docs/helper.md`) has merged.

## Why

The operator (2026-12-03): "We want to be able to pull the latest changes from
rbxport, pull out the code parts, align our "wrapper", if needed update our
implementations (media-bridge, CLI tool), then we are still in position to keep
ourself up to date." And: "if we can build a script that does this for us,
that would be nice. We are trying to build systems that help build systems,
not just pure AI reliance." "The more that is scriptable, the better." The
standing rule holds throughout: "let's ensure that we don't break anything.
This goes for our audio files and Rekordbox DB file."

Today the chain is scripted up to the SDK's own pin and stops there:

```
upstream tag -> mirror-sync -> canary (mail) -> bump-upstream.sh (branch, commit)
             -> [by hand] PR, merge, version PR, merge, tag
             -> [by hand, per consumer] branch, pin, toolchain, lock, gate, PR
```

The tag and the per-consumer work are mechanical and repeated for every
consumer on every release (rb-cli PR #18 was one of them). This round scripts
them, and leaves the judgement steps (a CHANGED verdict, the version PR's
prose, every merge) to people.

## Goal

1. **`scripts/release.sh --tag <version>`**: after a person has merged the
   version PR, put the annotated tag `v<version>` on its merge commit on
   `main` and push that tag. Never moves a tag. The version PR itself stays
   by hand this round (*Decisions*, *Follow-ups*).
2. **`scripts/bump-consumers.sh [<tag>]`**: for each registered consumer, in
   the script's own clone of that repo: a branch `chore/rbx-sdk-<tag>`, every
   declared pin moved, declared files copied from the SDK at the tag (the
   toolchain file), the lockfile updated, the consumer's gate run, the branch
   pushed and a PR opened (draft when the gate failed). A PR that already
   exists is reported, never touched, never duplicated. Ends with one summary
   table and an exit code that says the worst result.
3. **A consumer declaration**, `rbx-sdk.consumer` at the root of each consumer
   repo, and **a registry**, `consumers.txt` in rbx-sdk: the only per-repo
   input. A new consumer joins with one line in each.
4. **Tests** in `scripts/tests/run.sh` style: fake consumer repos and a fake
   SDK remote as bare repos in a temp dir, a fake `gh`, no network, no real PR.
5. **One home for the procedure**: `docs/releasing.md`.
6. **rb-cli declared** (its `rbx-sdk.consumer`), so the next SDK release
   reaches it through the script.

## Non-goals

- Merging anything, closing a PR, editing a PR after it is opened, marking a
  draft ready, force-pushing, deleting a remote branch. People do those.
- Judging a CHANGED verdict. `bump-upstream.sh` keeps that step and is not
  chained into anything (*Decisions*).
- Source changes in a consumer when the gate fails. The script opens a draft
  PR with the log; a person fixes it on that branch.
- The version PR (`release.sh <version>`): deferred. It would need one more
  full rbx-sdk build tree, and most of that PR is prose (README status,
  `TODO.md`) a person writes anyway.
- A consumer's own release (rb-cli's version PR and tag) (*Follow-ups*).
- cratedig's pin and media-bridge's pin: neither exists yet. This plan defines
  what they declare when they do (*Consumers*); their own rounds add it.
- A GitHub Action, a schedule or mail for the bump. By hand this round;
  `--check` is built so a timer can use it later.
- Any change to the canary, the mirror sync, the golden tool, the helper
  workflow or the SDK's Rust code. No new Rust dependencies, no `Cargo.lock`
  change in rbx-sdk.
- New third-party tools. The scripts use what the existing ones use: bash,
  git, `flock`, coreutils, cargo, make, and `gh` (the GitHub CLI, logged in
  as someone who may push branches and open PRs in the consumer repos).

## Decisions recorded

Every row was decided by the operator on 2026-12-03, as recommended. The open questions are
collected at the end.

| Question | Decided (operator, 2026-12-03, as recommended) |
|---|---|
| What "the bump" is | Per consumer: branch, pins, copied files, lock, gate, push, PR, one report line. Per run: one tag, every consumer, one table, worst exit wins. |
| The SDK's release | Only the **tag step** is scripted now, in a sibling, `scripts/release.sh --tag <version>`: it acts on rbx-sdk itself, the bump acts on other repos. It builds nothing (the version PR was gated before its merge), so it needs no build tree: it works in the bare SDK clone the bump already keeps. The prepare step (`release.sh <version>`) is a follow-up. |
| Chaining | **None between judgement points.** `bump-upstream.sh` ends at a CHANGED decision and a PR a person opens; it gains one closing log line naming the next step (the version PR per `docs/releasing.md`, then `make release-tag`). `release.sh --tag` prints the exact `make bump-consumers TAG=<tag>` command rather than running it: consumer gates are full builds, so a person starts them knowingly (open decision 4). |
| Where the per-repo facts live | **In the consumer**: `rbx-sdk.consumer` names its pin files, files to copy, lock command and gate (rb-cli's manifest layout is rb-cli's fact). **In rbx-sdk**: `consumers.txt` lists who consumes: name, base branch, clone URL. The GitHub `owner/repo` used for `--repo` is **derived from the clone URL**, never typed a second time. |
| Declaration format | Line-oriented, read by bash with no parser dependency; versioned (`version 1`). Grammar in *Contracts*. |
| How a pin is found | `pin <file> <count> <marker>`: the lines of `<file>` that contain the literal `<marker>`; each must hold exactly one tag token `v<N>.<N>.<N>[-<pre>]`; there must be exactly `<count>` of them, and every pin line of every file must hold the same tag. One rule covers a Cargo manifest (`rbx-sdk.git`) and a plain env file (`RBX_SDK_TAG=`). As `pin_rewrite` does: count what you expect, rewrite in a staging copy, write only when all of it is valid. |
| The toolchain file | `copy <sdk path> <consumer path>`: **byte copy** from the SDK at the tag. rb-cli's `tests/toolchain.rs` compares the two files byte for byte, so the file is copied, never edited. Same bytes, no change. |
| Versions | **Semver precedence**: compare the numeric core; on an equal core a pre-release is lower than the final (`v0.6.0-rc.1` < `v0.6.0`); two pre-releases compare by their identifiers as semver says. Not `sort -V` (it puts `-rc.1` after the final). The default tag is the highest stable `v<N>.<N>.<N>` on the SDK remote; a pre-release is used only when named. |
| Which tag is acceptable | Annotated, reachable from the SDK's `main`, and its `[workspace.package] version` equals the tag without `v`. Otherwise exit 30 before any consumer is touched. |
| A consumer ahead of the tag | `AHEAD`: informational, nothing done, exit 0 for that consumer. |
| Where it works | **Its own clones**, one fixed path per consumer, `$RBX_CACHE_DIR/consumers/<name>` (cloned from the registry URL, marked as the script's by a file in its `.git`), and one bare SDK clone, `$RBX_CACHE_DIR/sdk.git`. Never a checkout someone works in. The path stays the same from run to run, so the clone's `target/` is reused and later builds are incremental. Open decision 3. |
| Pruning and disk | Each consumer clone keeps **one** build tree, its own `target/` (the canary's `RBX_CANARY_KEEP_TARGETS` idea with a fixed count of one: a consumer builds with one toolchain at a time). When a run changes the consumer's toolchain file, the clone's `target/` is removed before the gate; the old toolchain's artefacts would never be used again. A Rust consumer's build tree takes several GB. Before each gate the script checks free space under `RBX_CACHE_DIR` against `RBX_MIN_FREE_GB` (default 20) and stops that consumer with `CONFIG` below it. Removing a consumer from the registry leaves its clone; `docs/releasing.md` says to delete `$RBX_CACHE_DIR/consumers/<name>` then. |
| No push to a base branch | **The guard that holds is the refspec check**: the one push function (`push_new_ref`, C0) refuses any ref but `refs/heads/chore/rbx-sdk-<tag>` (bump) or `refs/tags/v<version>` (release), and a branch name equal to the base. A `pre-push` hook in each script clone rejects the same refs, but it is only a **backstop**: `git push --no-verify` or a `core.hooksPath` setting skips it. |
| Never push to an existing branch | Atomic: every branch push is `git push --force-with-lease=refs/heads/<branch>: origin <sha>:refs/heads/<branch>` (an empty expected value: the push succeeds only while the branch does not exist on the remote). A lost race is `CONFIG`, nothing overwritten. Tags: `--force-with-lease=refs/tags/<tag>:` the same way. |
| An existing open PR | **Report and stop**: the PR number, URL, draft state and `mergeable` go in the report line; nothing is pushed, gated, edited or created; the result is `PR-OPEN`, exit 10 ("needs a person"). The person reads the PR (a draft means its gate failed when it was opened). No re-gate, no body patching. |
| Branch on the remote, no PR | The state left when the push worked and `gh pr create` failed. If the remote branch head is **exactly the script's single commit**: one parent, that parent reachable from `origin/<base>`, the subject `chore(deps): pin rbx-sdk <tag>`, and only declared files changed; then the PR is opened **without pushing** (`RECOVERED`), as a draft, its body saying the gate result is unknown. Anything else on that branch: `CONFIG`, exit 30, nothing done. |
| Closed PRs | Closed unmerged with the branch still on the remote: `DECLINED`, nothing done, exit 0 (a person said no; deleting the branch re-enables the bump). Merged: the base holds the tag, `UP-TO-DATE`. |
| A failing gate | Push the branch and open the PR as a **draft**, with the failing command, its exit code and the last 40 lines of the gate log in the body; exit 20. A person then fixes the code on that branch. Open decision 5. |
| PR body | Written once at creation, never edited: rbx-sdk old and new tag, toolchain changed or not, the gate command, the head sha and the result, the SDK's first-parent commit subjects between the tags, the compare link, the files changed, what a person does next. |
| Forks | Every `gh` call passes `--repo <owner>/<repo>` (derived from the clone URL), and `pr create` also `--base <base> --head <branch>`. Never left to `gh`'s default-repo guess, so cratedig (a fork of slskd/slskd) gets its PR on its own repo. Pushes go to the clone's `origin`, which is the registry URL. |
| Commands from a declaration | `lock` and `gate` run with `bash -c` in the consumer clone's root, under `nice -n 10`, with every `RBX_*` variable unset (as `bump-upstream.sh` runs `make check`). The trust is the same as running that repo's `make check` by hand. |
| Stray changes | After lock and gate, `git status --porcelain` may list only the pin files, the copy targets and the declared lockfiles. Anything else is `CONFIG`, exit 30, nothing committed. |
| One gate at a time | Consumers run **one after another**, never in parallel: gates are heavy builds. The run takes the scripts' shared lock (`$RBX_CACHE_DIR/lock`), so it never overlaps the canary, `bump-upstream.sh` or `release.sh`. How much else a machine can build beside it is that machine's concern (see the host's own notes). |
| Modes | Default (everything); `--dry-run` (everything except pushes and `gh` writes: prints the title, body and diff it would send); `--check` (no branch, no gate: validates the tag, the registry and every declaration, and reports who is behind); `--only <name>`. |
| Results and exit codes | Per consumer: `UP-TO-DATE`, `AHEAD`, `OPENED`, `OPENED-DRAFT`, `RECOVERED`, `PR-OPEN`, `DECLINED`, `WOULD-OPEN` (dry run), `BEHIND` (check), `CONFIG`; with the gate result where one ran (`pass`, `fail`, `none`). Exit: **0** nothing waits on a person beyond the PRs this run opened; **10** needs a person: an existing open PR (`PR-OPEN`), or a consumer behind (`--check`); **20** a gate failed; **30** configuration or infrastructure; **2** usage. Worst wins, as in the canary. |
| Reports | The table on stdout (logs on stderr, as `common.sh`'s `log`); a copy in `$RBX_STATE_DIR/consumers/latest.txt`; each gate's full log in `$RBX_STATE_DIR/consumers/<name>-<tag>.log`. |
| `release.sh --tag` rules | Fetch `sdk.git`; find the **merged** PR whose head is `chore/release-<version>` (`gh pr list --state merged`, `mergeCommit`); check that commit is reachable from `main` and its `[workspace.package] version` is `<version>`; `git tag -a v<version> -m "rbx-sdk <version>"` on it; push the tag only (`push_new_ref`). The tag already on that commit: exit 0, nothing pushed. On another commit: exit 30 (tags never move). No merged PR, or a mismatch: exit 30. |
| CI in rbx-sdk | rbx-sdk is gaining one workflow, `.github/workflows/helper.yml` (PR #24): on a PR that touches `tools/rbx-analyze/**`, `crates/rbx-sdk/**`, `scripts/build-helper.sh`, `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, `.cargo/config.toml` or the workflow, one build job with a matrix builds and verifies the helper for three targets: aarch64 and x86_64 macOS on `macos-15`, and x86_64 Windows on `windows-2025`. It needs no secret: the upstream crates come from the public upstream repository over HTTPS. The merge gate is still `make check`. **A version PR changes `Cargo.toml` and `Cargo.lock`, so it runs that job** (its timeout is 45 minutes): wanted, it proves the helper builds at the version about to be tagged; no path filter change. `bump-consumers.sh` and `release.sh --tag` push nothing to rbx-sdk's branches, so they trigger nothing there. |
| Trigger | **By hand** this round, on a machine that has the SDK checkout, SSH access to the SDK repo and the consumer repos, and a logged-in `gh` (open decision 2). An Action for the bump is still rejected: the helper workflow needs no secret at all, while the bump needs a token that can **write** branches and PRs in every consumer repo, stored as a secret in rbx-sdk, plus read keys for the SDK, and a cold build of each consumer per run. `--check` fetches only and is the first thing to put on a timer later. |

## Consumers

| Consumer | Today | Declaration |
|---|---|---|
| rb-cli | Pins `rbx-sdk` by `tag` on two lines (`[dependencies]`, `[dev-dependencies]`); `rust-toolchain.toml` must equal the SDK's; gate `make check` (includes `check-sdk-features.sh`) | Slice D, below |
| cratedig | No pin yet. Its BPM analysis plan (`docs/plans/bpm-analysis-options.md`, not yet on its `main`; *The update pipeline*, step 4) builds `rbx-analyze` from a pinned SDK tag and proposed a scheduled workflow to bump it; this script takes that job. A fork of slskd/slskd (`FORK.md`) | When its pin lands: an env file such as `rbx-sdk.env` holding `RBX_SDK_TAG=v<x.y.z>` (read by its helper build), declared as `pin rbx-sdk.env 1 RBX_SDK_TAG=`; `gate none` when its gate cannot run where the bump runs (its CI on the PR is then the gate). One registry line with its own clone URL, base `main`. |
| media-bridge | **Neither uses nor pins** rbx-sdk or `rb` today. `PLAN-bpm-measurement.md` (tentative) calls a CLI by path (`BPM_ANALYSER`, set at deploy), so no tag lives in the repo | Joins only when it pins a tag in the repo (open decision 6), the same way as cratedig. |

---

## Contracts (C0, on `main` before B, R or D starts)

C0 lands the formats, the CLI surfaces, the shared remote helpers and the
shared test fixtures. Nothing in it runs a consumer.

### The declaration, `rbx-sdk.consumer` (version 1)

```
# Read by rbx-sdk's scripts/bump-consumers.sh. Format: rbx-sdk docs/releasing.md.
version 1
pin  Cargo.toml 2 rbx-sdk.git
copy rust-toolchain.toml rust-toolchain.toml
lock Cargo.lock cargo update -p rbx-sdk
gate make check
```

- One directive per line; `#` starts a comment line; blank lines ignored.
- `version 1` is the first directive. Another version: `CONFIG`.
- `pin <file> <count> <marker>`: repeatable (several files). `<marker>` is a
  literal without spaces, matched as a fixed string.
- `copy <sdk path> <consumer path>`: optional, repeatable.
- `lock <lockfile> <command…>`: optional, repeatable; the rest of the line is
  the command.
- `gate <command…>` or `gate none`: exactly one.
- Every path is relative, without `..`, inside the repo. An unknown
  directive, a missing `gate`, a count that does not match, pins that
  disagree, a line with zero or two tag tokens: `CONFIG`, exit 30, nothing
  written.

### The registry, `consumers.txt` (rbx-sdk root)

```
# name    base  clone url
rb-cli    main  ssh://git@github.com/deviationist/rb-cli.git
```

- `name` is `[a-z0-9-]+` and names the clone folder.
- The clone URL is `git@github.com:<owner>/<repo>.git` or
  `ssh://git@github.com/<owner>/<repo>.git`; `<owner>/<repo>` is taken from it
  for `--repo`. Any other form: `CONFIG`. With `RBX_TEST=1` the only accepted
  form is `file://$RBX_TEST_ROOT/github.com/<owner>/<repo>.git`, derived the
  same way, so tests exercise the same function.
- The SDK's own `<owner>/<repo>` is derived from `RBX_SDK_URL` by the same
  rule.
- A registered consumer whose base has no `rbx-sdk.consumer` is `CONFIG`.
  `RBX_CONSUMERS_FILE` points elsewhere (tests).

### Command lines

```
scripts/bump-consumers.sh [<tag>] [--only <name>] [--dry-run | --check]
scripts/release.sh --tag <version>
make bump-consumers TAG=<tag> [ARGS="--dry-run"]
make release-tag VERSION=<version>
```

Exit codes and results as in *Decisions*. Branch name: `chore/rbx-sdk-<tag>`.
The version PR's branch (by hand): `chore/release-<version>`. Commit subject
and PR title: `chore(deps): pin rbx-sdk <tag>`.

### The `gh` surface

The scripts call `gh` only through `$RBX_GH`, and only these, each with
`--repo <owner>/<repo>`:

- `pr list --head <branch> --state all --json number,url,state,isDraft,headRefOid,mergeCommit,mergeable --jq <expr>`
  (the bump's lookup; `release.sh --tag` uses it with `--state merged`)
- `pr create --base <base> --head <branch> --title <title> --body-file <file> [--draft]`

`docs/releasing.md` lists the exact `--jq` expressions (one TSV line per PR:
number, url, state, isDraft, headRefOid, mergeCommit oid, mergeable). The fake
`gh` implements exactly those and exits 99 on anything else, so a new call
fails the tests until the fake learns it.

### Shared helpers, `scripts/lib/remote.sh`

Used by both scripts, so the guard that holds lives once:

- `github_slug <url>`: the derivation above; non-zero for any other form.
- `own_clone <url> <dir> [--bare]`: clone once with the marker file and the
  `pre-push` hook; afterwards refuse a folder without the marker; `fetch`
  (tags never forced).
- `push_new_ref <dir> <sha> <ref> <base>`: refuses any ref outside the two
  allowed patterns and a branch equal to `<base>`; pushes with
  `--force-with-lease=<ref>:` (expects absent); in `--dry-run` it logs and
  pushes nothing.
- `semver_cmp <a> <b>`: semver precedence, as in *Decisions*.

### New variables (README table and `deploy/rbx-sdk.env.example`, same commit)

| Variable | Used by | Meaning |
|---|---|---|
| `RBX_SDK_URL` | release, bump-consumers | the SDK's own repo; default `ssh://git@github.com/deviationist/rbx-sdk.git` |
| `RBX_GH` | release, bump-consumers | the `gh` command; default `gh` |
| `RBX_CONSUMERS_FILE` | bump-consumers | the registry; default `consumers.txt` in the checkout |
| `RBX_MIN_FREE_GB` | bump-consumers | free space under `RBX_CACHE_DIR` required before a gate; default 20 |

`RBX_CACHE_DIR` and `RBX_STATE_DIR` gain the folders named in *Decisions*. The
test guard (`common.sh`) extends: with `RBX_TEST=1`, `RBX_SDK_URL` and every
registry URL must have the `file://` form above, and `RBX_GH` must sit inside
`RBX_TEST_ROOT` (as `RBX_SENDMAIL` must today).

### C0: files

Branch `feat/consumer-bump-c0`. Agent: `builder`. **Starts after the helper
PR (#24) has merged**, so the shared files (`Makefile`, `README.md`,
`scripts/tests/run.sh`) are edited once, on top of it.

| Path | Content |
|---|---|
| `docs/releasing.md` | New, **the single home**: (1) the release rule (tag `v<version>` equals `[workspace.package] version`, annotated, on `main`, never moved; moved here from README); the version PR by hand (version, `cargo update --workspace`, README status, `TODO.md`, `make check`, and that it runs the helper workflow); `make release-tag`; then the nightly once by hand (pointer to `docs/upstream-tracking.md`); (2) `bump-consumers.sh`: what it does and never does, what the machine running it needs (SSH access to the mirror and the consumer repos, a logged-in `gh`, room for one build tree per consumer), modes, results, exit codes, where it works, pruning and the disk check, the lock and one gate at a time, which push guard holds and which is a backstop; (3) the declaration and the registry (above), how to add or remove a consumer; (4) the `gh` surface with the exact `--jq` expressions; (5) **what the operator runs** (*Operator procedure*); (6) the whole chain from an upstream tag to consumer PRs, one line per step, pointing at `docs/upstream-tracking.md` for the first half. Nothing about where it runs. |
| `consumers.txt` | The header and the rb-cli line. |
| `scripts/lib/remote.sh` | The four helpers above. |
| `scripts/lib/common.sh` | Defaults and exports for the new variables; the extended `test_guard`; nothing else. |
| `README.md` | *Releasing* shrinks to two lines and a pointer to `docs/releasing.md`; *Environment* gains the new rows; *Docs* gains `docs/releasing.md`. |
| `deploy/rbx-sdk.env.example` | The new variables, commented, placeholder values. |
| `docs/upstream-tracking.md` | *Bump* ends with one sentence: after the bump PR merges, release and carry it on per `docs/releasing.md`. |
| `Makefile` | `release-tag` and `bump-consumers` targets (usage message without `VERSION`/`TAG`, as `bump`); `.PHONY`. They fail with "no such file" until B and R land. |
| `scripts/tests/run.sh` | (1) Before the runner, `for f in "$HERE"/cases-*.sh; do . "$f"; done`, so B and R add cases in their own files without touching this one. (2) `build_stubs` gains a fake `gh`: PR state under `$T/ctl/gh/` (including `mergeCommit` and `mergeable`), every call logged to `calls.log`, exactly the surface above, exit 99 otherwise, and a switch that makes `pr create` fail once. (3) `world` gains `build_sdk_remote`: a bare `$T/github.com/deviationist/rbx-sdk.git` with annotated tags `v0.4.0` and `v0.5.0` on `main` (`v0.5.0` with a different `rust-toolchain.toml`), an annotated `v0.6.0-rc.1` on `main`, and a lightweight tag and an off-`main` tag for the refusal cases; a case that needs a final `v0.6.0` adds it itself. (4) `envrun` sets `RBX_SDK_URL`, `RBX_GH`, unsets `GH_TOKEN` and `GITHUB_TOKEN`. (5) `case_shellcheck` also covers `tests/cases-*.sh` and `lib/remote.sh`. (6) `case_guard` gains the new guard lines. (7) Cases for `lib/remote.sh`: `github_slug` on both GitHub forms, the test form, and refusals (`https://`, another host, a missing `.git`, extra path segments); `push_new_ref` refuses `refs/heads/main`, a branch equal to the base and any other ref, and a push to a branch that exists is rejected by the lease and changes nothing; the `pre-push` hook rejects `HEAD:main`, and `--no-verify` gets past the hook but not past `push_new_ref` (the documented layering); `semver_cmp` orders `v0.6.0-rc.1` < `v0.6.0` < `v0.10.0`, and `-rc.2` > `-rc.1`; `own_clone` refuses a folder without the marker. |

Acceptance: `make check` passes; the existing script tests pass unchanged; a
case shows the fake `gh` exits 99 on an unknown call; the changed docs name no
machine, home-directory path or network address (the portable-docs check).

Proof: `make check`.

---

## B: `bump-consumers.sh`

Branch `feat/consumer-bump-b`. Agent: `builder`. Starts after C0 merged.

`builder`, not `builder-deep`: with an existing PR now reported and left alone,
no re-gate and no body patching, the state machine is short (up to date,
ahead, open PR, closed PR, branch without PR, new), and the remote-write
guards are C0's tested helpers. The critic's attention belongs on the
branch-without-PR recognition (*For the critic*).

### Files

| Path | Content |
|---|---|
| `scripts/bump-consumers.sh` | The script, per *Decisions* and *Contracts*. Order per run: usage; `acquire_lock`; `own_clone` of the SDK (bare); resolve and verify the tag; read the registry; then per consumer: `own_clone`, `reset --hard`, `clean -fd` without `-x` (so `target/` stays), read the declaration from `origin/<base>`, read the current pin, look up PRs and the remote branch, decide (`UP-TO-DATE`, `AHEAD`, `PR-OPEN`, `DECLINED`, `RECOVERED` or `CONFIG`, new branch), and for a new branch: rewrite, copy, remove `target/` when the toolchain file changed, free-space check, lock, gate, stray-change check, commit, `push_new_ref`, `pr create`; then the table, `latest.txt`, exit. A consumer's failure never stops the next one. |
| `scripts/lib/consumer.sh` | The declaration reader, the pin rewrite (staging copy first, as `pin_rewrite`), the tag checks, the "exactly the script's commit" test, the body template. |
| `scripts/tests/cases-consumers.sh` | Cases below, plus helpers that build fake consumers: bare `$T/github.com/<owner>/<name>.git` repos with a `Cargo.toml` holding two pin lines on `v0.4.0`, a `rust-toolchain.toml` equal to the SDK's at `v0.4.0`, a `Cargo.lock`, an `rbx-sdk.consumer`, and a test registry. The `make` stub's `make_rc` decides the gate; the `cargo` stub logs `update -p rbx-sdk` and appends a line to `Cargo.lock`. |

### Tests

- **Fresh bump** to `v0.5.0`: one `pr create` with `--repo deviationist/<name>`
  (derived), `--base main`, `--head chore/rbx-sdk-v0.5.0`; the remote has the
  branch with one commit `chore(deps): pin rbx-sdk v0.5.0`; both pin lines
  rewritten and nothing else in `Cargo.toml`; `rust-toolchain.toml` byte-equal
  to the SDK's at `v0.5.0`; the clone's `target/` (a marker file put there by
  the test) removed because the toolchain changed, and kept on a bump that
  does not change it; `Cargo.lock` changed; the gate ran in the consumer
  clone (the `make` stub logs `$PWD`) with `RBX_*` unset; the remote's `main`
  unchanged; `OPENED pass`; exit 0.
- **Gate fails**: `--draft`, the body holds the exit code and the log tail,
  `OPENED-DRAFT fail`, exit 20.
- **Re-run, same tag, PR open**: no push, no gate, no `pr create`; the line
  shows the PR number, `isDraft` and `mergeable`; `PR-OPEN`, exit 10.
- **Branch without PR** (the fake `gh` fails `pr create` once, then a re-run):
  first run exit 30 with the branch on the remote; second run opens a draft
  PR **without a push** (remote sha unchanged, no `git push` in the log),
  `RECOVERED`. With an extra commit on that branch, or a commit whose subject
  or files differ: `CONFIG`, nothing created.
- **Lost race**: the branch appears on the remote after the lookup (the test
  calls the push step directly with the branch present): the lease rejects
  it, `CONFIG`, the remote branch unchanged.
- **Closed unmerged PR, branch still there**: `DECLINED`, exit 0, no
  `pr create`.
- **Already on the tag**: `UP-TO-DATE`. **Pin newer** (`v0.6.0-rc.1` pinned,
  bump to `v0.5.0`): `AHEAD`, exit 0, the next consumer still processed.
  **Pin `v0.6.0-rc.1`, bump to `v0.6.0`** (the case adds `v0.6.0`): a normal
  bump (pre-release below final).
- **Declarations**: a wrong count, pins that disagree, two tags on a line, an
  unknown directive, `version 2`, no `gate`, an absolute or `..` path, no
  declaration at all: each `CONFIG`, exit 30, nothing pushed.
- **Registry**: an `https://` URL, another host, a bad name: `CONFIG`.
- **Stray change** left by the gate: `CONFIG`, nothing committed.
- **Free space** below `RBX_MIN_FREE_GB` (set very high): `CONFIG` before the
  gate, nothing pushed.
- **Tag checks**: missing, lightweight, not on `main`, version mismatch: exit
  30 before any consumer clone is touched. No argument: `v0.5.0` chosen,
  `v0.6.0-rc.1` ignored; named `v0.6.0-rc.1`: accepted.
- **`gate none`**: `OPENED none`, exit 0.
- **Fork**: a consumer whose URL names `deviationist/forky` gets every `gh`
  call with `--repo deviationist/forky`.
- **`--dry-run`**: no push, no `pr create` (only `pr list` in the log), the
  body printed, `WOULD-OPEN`.
- **`--check`**: no branch, no gate, `BEHIND`, exit 10; all current: exit 0.
- **Safety**: the operator's checkout (`$T/sdk`: `HEAD`, branch list,
  `status --porcelain`) is identical before and after every mode; no script
  calls bare `gh` (a grep case: every call goes through `$RBX_GH`).
- **Lock**: a run waits for a held lock (as `case_lock_serialises`).

### Acceptance

- `make check` passes.
- After D has merged, by hand **from B's branch**, against the real repos and
  the real `gh` (read calls only): `make bump-consumers TAG=v0.4.0
  ARGS=--check` reports rb-cli `UP-TO-DATE` and exits 0, and `ARGS=--dry-run`
  for the same tag does the same. The output goes in **B's PR** before it
  merges.
- The changed docs name no machine, home-directory path or network address.

Proof: `make check`.

---

## R: `release.sh --tag`

Branch `feat/consumer-bump-r`. Agent: `builder`. Starts after C0 merged; runs
beside B once D has finished.

### Files

| Path | Content |
|---|---|
| `scripts/release.sh` | `--tag <version>` only, per *Decisions*; any other argument is usage (exit 2) and names the follow-up. Works in the bare `sdk.git` (`own_clone`), pushes through `push_new_ref`. Ends by printing `make bump-consumers TAG=v<version>` and the reminder to run the nightly once by hand. |
| `scripts/bump-upstream.sh` | One closing log line on success: push the branch, open the PR, and after it merges the version PR and `make release-tag` (`docs/releasing.md`). Nothing else changes. |
| `scripts/tests/cases-release.sh` | Cases below. |

### Tests

- With a fake merged PR for `chore/release-0.5.0` (its `mergeCommit` on the
  fake SDK's `main`, version `0.5.0`): an annotated `v0.5.0` on that commit
  on the remote (`git cat-file -t` is `tag`), no branch pushed, the next
  command printed, exit 0. Again: exit 0, nothing pushed.
- Exit 30, nothing pushed: `v0.5.0` already on another commit; no merged PR
  (open or closed only); the merge commit not on `main`; its version differs.
- The operator's checkout unchanged.
- `bump-upstream.sh`'s existing cases still pass; `case_bump` checks the new
  closing line.

### Acceptance

`make check` passes. Not run against the real repo in this slice: the first
real use is the next SDK release (*Order*, step 6).

Proof: `make check`.

---

## D: rb-cli declares itself

Repo rb-cli, branch `feat/consumer-bump-d`. Agent: `builder`. Starts after C0
merged (the format is fixed there); **merges before B**, so B's acceptance can
run against it.

| Path | Content |
|---|---|
| `rbx-sdk.consumer` | The example in *Contracts*, exactly: two pins in `Cargo.toml` (marker `rbx-sdk.git`), the toolchain copy, `lock Cargo.lock cargo update -p rbx-sdk`, `gate make check`. |
| `README.md` | *Depending on rbx-sdk*: the bullet "Bump the SDK tag and the toolchain file in one PR" becomes: the bump is scripted from rbx-sdk (`docs/releasing.md` there) and driven by `rbx-sdk.consumer`; it moves both pins, copies the toolchain file, runs `make check` and opens the PR; keep the declaration true when the manifest changes. |

No source change; no Rust change, so `make check` is unaffected apart from the
build itself.

Acceptance: `make check` passes; `grep -c 'rbx-sdk.git' Cargo.toml` is 2, as
declared.

Proof: `make check`.

---

## Order and parallelism

```
0. helper PR #24 merges           (C0 waits for it)
1. C0
2. B  ║  D                         in parallel
3. D merges first
4. R  ║  B                         R starts once D has finished
5. B's by-hand acceptance from B's branch, output in B's PR; B merges; R merges
6. Next SDK release, first live run: version PR by hand -> merge ->
   make release-tag -> make bump-consumers
```

- **Contracts first**: C0 merges before B, R or D starts. B and R own disjoint
  paths (their script, their `lib` file, their `cases-*.sh` file; R alone
  touches `bump-upstream.sh`); neither edits `run.sh`, `lib/remote.sh`, the
  Makefile or the docs (C0 wrote the spec; a slice that finds the spec wrong
  reports it rather than editing `docs/releasing.md` beside the other slice).
- cratedig and media-bridge join in their own rounds by adding a declaration
  and one registry line (*Consumers*).

## Operator procedure (what `docs/releasing.md` will say)

On a machine with the SDK checkout, SSH access to the SDK repo and the consumer
repos, and a logged-in `gh`:

1. The version PR, by hand: `[workspace.package] version`, `cargo update
   --workspace`, the README status line, `TODO.md`, `make check`; the helper
   workflow runs on it too. Merge it.
2. `make release-tag VERSION=<x.y.z>`; run the nightly once by hand
   (`docs/upstream-tracking.md`).
3. `make bump-consumers TAG=v<x.y.z>` (or `ARGS=--dry-run` first).
4. Review and merge each consumer PR from the table; a draft means its gate
   failed and needs a code change on that branch first. Exit 10 lists PRs
   that were already open: they wait for you, the script did nothing to them.

## For the critic

No slice needs `builder-deep` after this revision (see B).

Risks to look at:
1. **Remote writes.** Every push goes through `push_new_ref`: the refspec
   check is the guard that holds; the lease makes "never push to an existing
   branch or tag" atomic; the `pre-push` hook is a backstop that
   `--no-verify` or `core.hooksPath` skips. In `--dry-run` and `--check` no
   push and no `gh` write may happen. The tests prove it against fakes; the
   first live run against GitHub.
2. **Recognising the script's own commit** on a branch without a PR (one
   parent on the base, the exact subject, only declared files). Too loose
   opens a PR for someone else's work; too strict leaves the stuck state as
   `CONFIG`, which is safe and says how to clear it (delete the branch).
3. **The fake `gh` versus the real one.** The fake implements two calls with
   fixed `--jq` expressions; a field the real `gh` names differently
   (`mergeCommit`, `mergeable`) would pass the tests. B's by-hand
   `--dry-run` (read calls only) is the check for the bump; `release.sh`
   meets the real `mergeCommit` first at the next release.
4. **Lockfile resolution.** `cargo update -p rbx-sdk` must also bring the
   SDK's new `rbl-*` pins (a different mirror tag is a different source). The
   gate builds with `--locked`, so a wrong lock fails the gate rather than
   passing quietly; check this on the first release that moves the upstream
   pin.
5. **Running commands from a repo.** `lock` and `gate` come from the
   consumer's own file, so a change to that file in a merged PR runs on the
   next bump. Same trust as running that repo's `make check`; the registry is
   what limits which repos are trusted.
6. **Disk.** One build tree per Rust consumer, several GB each, the first
   build cold. The free-space check stops a gate before the disk fills;
   deleting a retired consumer's clone is a documented manual step.
7. **A stale declaration** is found only at bump time (exit 30 with the
   reason). `--check` is cheap and catches it early; a timer for it is a
   follow-up.
8. **The log tail in a PR body** can carry local paths from compiler output.
   The repos are private; the tail is cut to 40 lines.
9. **Two styles of working tree.** `bump-upstream.sh` still works in the
   operator's checkout (it refuses a dirty tree); the new scripts never do.

## Follow-ups (not this round)

- `release.sh <version>`: the version PR (its own clone and build tree, the
  mechanical edits, `make check`, the PR with a checklist for the prose).
- A timer that runs `bump-consumers.sh --check` (and mails on exit 10 through
  `notify`), then, once a few hand runs were clean, the full bump after a new
  SDK tag.
- A `release <version file>` directive, so rb-cli's own release uses the same
  script.
- `bump-upstream.sh` in its own clone, like the new scripts.
- cratedig's plan replaces its "scheduled workflow" step with a declaration
  and a registry line (its own round; its plan is read-only here).

## Open decisions for the operator

All recommendations were approved by the operator on 2026-12-03.

1. **Script only the tag step of the SDK release now (`release.sh --tag`),
   and the version PR later?** Recommended: yes; the version PR would need
   one more full build tree and is mostly prose.
2. **Trigger: by hand now, a timer on `--check` later, no GitHub Action for
   the bump?** Recommended: yes. Unlike the helper workflow, the bump needs
   write access to every consumer repo as a secret.
3. **Work in the script's own clones (fixed paths under `RBX_CACHE_DIR`, one
   build tree each, a free-space check) rather than in checkouts people work
   in?** Recommended: own clones; nobody's working tree or branch list is
   touched.
4. **Should `release.sh --tag` run the consumer bump itself?** Recommended:
   no for now, print the command; chaining is a one-line follow-up.
5. **On a failed gate, push and open a draft PR with the log?** Recommended:
   yes, so there is a branch to fix; the alternative leaves nothing.
6. **media-bridge**: not a consumer until it pins a tag in its repo.
   Recommended: when its BPM step starts, pin through an env file
   (`RBX_SDK_TAG=`) and join the registry, as cratedig will.
7. **An existing PR stops the bump for that consumer (exit 10) instead of
   being re-gated or edited.** Recommended: yes, as the critic advised.
