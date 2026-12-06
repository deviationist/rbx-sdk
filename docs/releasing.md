# Releasing, and carrying a release to the consumers

The single home of the release procedure. Plan: `docs/plans/consumer-bump.md`.
Variables: the table in `README.md`; placeholder values in
`deploy/rbx-sdk.env.example`. The first half of the chain (upstream tag to a
merged bump PR) is `docs/upstream-tracking.md`.

## Development cycles

Work is released in cycles: one or more features, then one SDK release, one
carry to each consumer and one consumer release. The checks are sized to that.

- **During a cycle, targeted checks.** A slice or a review fix runs
  `cargo fmt --check`, clippy for the builds it touches and the tests it
  touches or adds, plus the script tests only when it changes a script. Its PR
  says which checks ran. The full `make check` is not run per slice or per fix
  round.
- **SDK feature PRs merge into `main` during the cycle**, after review. Between
  releases `main` has had targeted checks only, so a nightly BROKEN during a
  cycle is checked against the cycle's own merges first.
- **A consumer change that needs unreleased SDK work** goes on the consumer's
  branch `chore/rbx-sdk-v<next>` (the branch the bump would open for the coming
  release), as a draft PR. During the cycle it pins the SDK by
  `rev = "<a commit on the SDK's main>"` with `cargo update -p rbx-sdk`, moved
  forward as SDK work merges.
- **At the end of the cycle**, in order:
  1. The version PR (section 1). Its `make check` is the cycle's one full SDK
     gate.
  2. `make release-tag VERSION=<x.y.z>`.
  3. On each consumer's cycle branch: the pin moved from `rev` to
     `tag = "v<x.y.z>"`, the lockfile updated, the consumer's own version
     bumped when it releases with this cycle, and its full gate run once. Then
     the PR is marked ready.
  4. `make bump-consumers TAG=v<x.y.z>`. A consumer with a cycle branch is
     reported `PR-OPEN` (exit 10) and left alone; the others get a bump PR, and
     the gate the bump runs is their one full gate.
  5. Review and merge each consumer PR, then tag each consumer release.
- **The nightly is not run by hand after a release.** Its timer checks the new
  tag the same night.

## 1. The release rule

A release is an annotated tag `v<version>` on `main`, where `<version>` equals
`[workspace.package] version` in `Cargo.toml` at the tagged commit:
`SDK_VERSION` and every result's `provenance.sdk_version` come from it. The
version is bumped in a PR, the PR is merged, and the merge commit is tagged.
**Tags are never moved.** A wrong release is fixed by the next version
(`v0.1.0` reports `0.1.0-alpha.1` for that reason, and `v0.1.1` replaces it).

### The version PR (by hand)

Branch `chore/release-<version>`. It holds:

1. `[workspace.package] version` set to `<version>`;
2. `cargo update --workspace`, so `Cargo.lock` carries the version;
3. the status line in `README.md` and `TODO.md`, in prose a person writes;
4. `make check`, with its result in the PR: the cycle's one full gate
   (*Development cycles*);
5. when the cycle changed code with a macOS branch, the on-demand macOS run
   on the branch (below), with its result in the PR.

The helper workflow (`.github/workflows/helper.yml`, no secret) runs on
version PRs only (their branch is `chore/release-<version>`) and on demand;
on every other PR its job is skipped. The version PR changes `Cargo.toml` and
`Cargo.lock`, so the workflow runs on it and proves the helper builds for its
targets at the version about to be tagged. A person merges it.

### The on-demand macOS run

Some of the SDK's code has a macOS branch that the Linux gate never compiles
or runs: the holders through `/usr/sbin/lsof`, the process check (rekordbox,
its agent, rbxport) as macOS answers it, and the macOS halves of the
write-check tests. `.github/workflows/macos-tests.yml` runs them on a macOS
runner (`macos-15`, Apple Silicon). Only a person starts it: no pull request,
push or schedule does. It needs no secret.

**When.** Before a release, on the version PR's branch, when the cycle
changed the holders, the process check, the write checks or the target
guards. Any other branch can run it too, once it has the workflow file.

**How.**

```
gh workflow run macos-tests.yml -R deviationist/rbx-sdk --ref chore/release-<version>
gh run watch -R deviationist/rbx-sdk
```

or the Actions tab: *macos-tests*, *Run workflow*, the branch.

**What it runs**, under `RBXPORT_TEST=1` with the features `rekordbox`,
`test-support` and `write` (the list is the workflow's `TESTS`):

- `--lib`: the library's own tests, among them the holders' `lsof` run and
  parser (the real `/usr/sbin/lsof` on macOS) and the process check's units;
- `write_checks`: the write checks end to end, among them a child process
  holding the copy open, named with its pid through `lsof`;
- `library_check`: the in-use read and the check, with the holders;
- `edit_track` and `edit_delete`: the write calls, which meet the real
  process check and the target guards.

It also prints `sw_vers`, `uname -m` and `lsof -v`, and runs the manual check
from PR #61, `/usr/sbin/lsof -w -F pc -- /etc/hosts /nonexistent`, printing
its exit code, stdout and stderr (expected: exit 1, nothing on stdout, an
error on stderr). Left out because they are Linux-only: `write_checks_apps`
(its stand-in is a renamed `/bin/sh`, named by its file name on Linux only),
`library_check_no_open` and the `*_no_events` tests (inotify).

**Cost.** A macOS minute counts as 10 of the account's included minutes, and
each run is rounded up to whole minutes. Estimates: about 70 billed minutes
for a run without the cache (the first one, or after `Cargo.lock` or the
toolchain changes), about 40 with it. The cache (`~/.cargo/registry`,
`~/.cargo/git`, `target/`, keyed on `Cargo.lock`, `rust-toolchain.toml` and
the runner) is saved after the build, before the tests run, so a failing test
keeps it. The job's 30-minute timeout caps a run at 300 billed minutes.

### The tag

```
make release-tag VERSION=<x.y.z>
```

`scripts/release.sh --tag <version>` works in its own bare clone of the SDK
(it never touches a checkout anyone works in). It finds the **merged** PR whose
head is `chore/release-<version>`, checks that its merge commit is reachable
from `main` and that `[workspace.package] version` there is `<version>`, makes
the annotated tag `v<version>` on it (`rbx-sdk <version>` as the message) and
pushes the tag only, through `push_new_ref` (below).

- The tag already on that commit: exit 0, nothing pushed.
- A lightweight tag on the remote, or more than one merged PR for the branch:
  exit 30 (it does not guess, and it never replaces a tag).
- A leading `v` in `--tag` (`v0.5.0`): exit 2; the argument is the bare
  version.
- The tag on another commit, no merged PR (open or closed only), the merge
  commit not on `main`, or a version mismatch: exit 30, nothing pushed.
- It builds nothing: the version PR was gated before its merge.
- It ends by printing `make bump-consumers TAG=v<version>` (it does not run
  it).

## 2. `bump-consumers.sh`: the carry to every consumer

```
make bump-consumers TAG=<tag> [ARGS="--dry-run"]
scripts/bump-consumers.sh [<tag>] [--only <name>] [--dry-run | --check]
```

For each registered consumer, in the script's own clone of that repo: a branch
`chore/rbx-sdk-<tag>`; every declared pin moved; declared files copied from
the SDK at the tag (the toolchain file); the lockfile updated; the consumer's
gate run; the branch pushed; a PR opened (a draft when the gate failed). Commit
subject and PR title: `chore(deps): pin rbx-sdk <tag>`. The run ends with one
summary table and an exit code that says the worst result.

### What it never does

Merge, close or edit a PR, mark a draft ready, force-push, delete a remote
branch, push to a base branch, push to a branch or tag that already exists,
touch a checkout someone works in, or change a consumer's source code when its
gate fails (it opens a draft PR with the log instead). A PR that already
exists is reported, never touched, never duplicated.

### What the machine running it needs

SSH access to the consumer repos (and to the SDK repo), a logged-in `gh` that
may push branches and open PRs in them, and room for one build tree per
consumer (a Rust consumer's `target/` takes several GB).

### The tag

Without an argument: the highest stable `v<N>.<N>.<N>` tag on the SDK remote.
A pre-release is used only when named. Versions compare by **semver
precedence** (`semver_cmp`): on an equal numeric core a pre-release is lower
than the final (`v0.6.0-rc.1` < `v0.6.0`), two pre-releases compare by their
identifiers. Not `sort -V`. A tag is accepted only when it is annotated,
reachable from the SDK's `main`, and its `[workspace.package] version` equals
the tag without the `v`. Otherwise exit 30, before any consumer is touched.

### Modes

| Mode | Does |
|---|---|
| default | everything |
| `--dry-run` | everything except pushes and `gh` writes; prints the title, body and diff it would send |
| `--check` | no branch, no gate: validates the tag, the registry and every declaration, and reports who is behind (the one to put on a timer later) |
| `--only <name>` | one consumer |

### Results and exit codes

Per consumer: `UP-TO-DATE`, `AHEAD` (the consumer pins a newer tag: nothing
done), `OPENED`, `OPENED-DRAFT`, `RECOVERED`, `PR-OPEN`, `DECLINED`,
`WOULD-OPEN` (dry run), `BEHIND` (check), `CONFIG`; with the gate result where
one ran (`pass`, `fail`, `none`).

| Exit | Meaning |
|---|---|
| 0 | nothing waits on a person beyond the PRs this run opened |
| 10 | needs a person: an existing open PR (`PR-OPEN`), or a consumer behind (`--check`) |
| 20 | a gate failed |
| 30 | configuration or infrastructure |
| 2 | usage |

The worst result wins. A consumer's failure never stops the next one.

States the script finds and what it does:

- **An open PR for the branch**: report its number, URL, draft state and
  `mergeable`; push, gate, edit and create nothing (`PR-OPEN`). A draft means
  its gate failed when it was opened.
- **Closed unmerged, branch still on the remote**: `DECLINED`, nothing done.
  Deleting the branch enables the bump again. Merged: the base holds the tag,
  `UP-TO-DATE`.
- **A branch on the remote and no PR** (the push worked and `gh pr create`
  failed): if the branch head is exactly the script's single commit (one
  parent, reachable from `origin/<base>`, the subject above, only declared
  files changed) the PR is opened **without pushing** (`RECOVERED`), as a
  draft whose body says the gate result is unknown. Anything else on that
  branch: `CONFIG`, nothing done; delete the branch to clear it.
- **A failing gate**: the branch is pushed and the PR opened as a draft, with
  the failing command, its exit code and the last 40 lines of the gate log in
  the body; exit 20. A person fixes the code on that branch.

The PR body is written once at creation and never edited: old and new tag,
whether the toolchain changed, the gate command, the head sha and the result,
the SDK's first-parent commit subjects between the tags, the compare link, the
files changed, and what a person does next.

### Where it works, and the disk

Its own clones, at fixed paths: the bare SDK clone `$RBX_CACHE_DIR/sdk.git` and
one clone per consumer, `$RBX_CACHE_DIR/consumers/<name>`, cloned from the
registry URL and marked as the script's own by a file in its `.git` (a folder
without the marker is refused, never touched). The paths stay the same from run
to run, so a clone's `target/` is reused and later builds are incremental.

Each consumer clone keeps **one** build tree, its own `target/`. When a run
changes the consumer's toolchain file, `target/` is removed before the gate:
the old toolchain's artefacts would never be used again. Before each gate the
script checks free space under `RBX_CACHE_DIR` against `RBX_MIN_FREE_GB`
(default 20) and stops that consumer with `CONFIG` below it. Removing a
consumer from the registry leaves its clone: delete
`$RBX_CACHE_DIR/consumers/<name>` by hand then.

Reports: the table on stdout (logs on stderr); a copy in
`$RBX_STATE_DIR/consumers/latest.txt`; each gate's full log in
`$RBX_STATE_DIR/consumers/<name>-<tag>.log`.

### The lock, and one gate at a time

Consumers run one after another, never in parallel: gates are heavy builds.
The run takes the scripts' shared lock (`$RBX_CACHE_DIR/lock`), so it never
overlaps the canary, `bump-upstream.sh` or `release.sh`.

### Which push guard holds

Every push goes through one function, `push_new_ref` in
`scripts/lib/remote.sh`. **Its refspec check is the guard that holds**: it
refuses any ref but `refs/heads/chore/rbx-sdk-v<version>` (bump) or
`refs/tags/v<version>` (release), and a branch whose name equals the base. The
push is `git push --force-with-lease=<ref>: origin <sha>:<ref>`, an empty
expected value, so it succeeds only while the ref does not exist on the
remote: a lost race is `CONFIG` and nothing is overwritten. With `DRY_RUN=1`
it logs and pushes nothing.

A moved tag in an own clone (the remote's tag differs from the local one) is a
configuration error (exit 30), not a transient failure: nothing is forced and a
person looks at it.

A `pre-push` hook in each clone rejects the same refs (and every delete), but
it is only a **backstop**: `git push --no-verify` or a `core.hooksPath`
setting skips it.

`lock` and `gate` commands from a declaration run with `bash -c` in the
consumer clone's root, under `nice -n 10` and `timeout $RBX_GATE_TIMEOUT` (default
`3h`; a gate that times out counts as failed, a lock command that does is
`CONFIG`), with every `RBX_*` variable and the GitHub tokens unset.
The trust is the same as running that repo's `make check` by hand, and the
registry is what limits which repos are trusted. After lock and gate,
`git status --porcelain` may list only the pin files, the copy targets and
the declared lockfiles; anything else is `CONFIG`, nothing committed.

## 3. The declaration and the registry

### The declaration, `rbx-sdk.consumer` (version 1)

A file at the root of each consumer repo; the only per-repo input besides the
registry line. Line-oriented, read by bash with no parser dependency.

```
# Read by rbx-sdk's scripts/bump-consumers.sh. Format: rbx-sdk docs/releasing.md.
version 1
pin  Cargo.toml 2 rbx-sdk.git
copy rust-toolchain.toml rust-toolchain.toml
lock Cargo.lock cargo update -p rbx-sdk
gate make check
```

- One directive per line; `#` starts a comment line; blank lines are ignored.
- `version 1` is the first directive. Another version: `CONFIG`.
- `pin <file> <count> <marker>`: repeatable (several files). `<marker>` is a
  literal without spaces, matched as a fixed string. The lines of `<file>` that
  contain it must each hold exactly one tag token `v<N>.<N>.<N>[-<pre>]`;
  there must be exactly `<count>` of them, and every pin line of every file
  must hold the same tag. One rule covers a Cargo manifest (`rbx-sdk.git`) and
  a plain env file (`RBX_SDK_TAG=`). The rewrite is made in a staging copy and
  written only when all of it is valid.
- `copy <sdk path> <consumer path>`: optional, repeatable. A **byte copy** from
  the SDK at the tag; it is never edited (a consumer may compare the two files
  byte for byte).
- `lock <lockfile> <command…>`: optional, repeatable; the rest of the line is
  the command.
- `gate <command…>` or `gate none`: exactly one. With `none` the consumer's own
  CI on the PR is the gate.
- Every path is relative, without `..`, inside the repo. An unknown directive,
  a missing `gate`, a count that does not match, pins that disagree, a line
  with zero or two tag tokens: `CONFIG`, exit 30, nothing written.

A consumer that pins through an env file declares, for example,
`pin rbx-sdk.env 1 RBX_SDK_TAG=` and `gate none`. A consumer joins when it pins
a tag in its own repo; one that only calls a CLI by path does not.

### The registry, `consumers.txt` (rbx-sdk root)

```
# name    base  clone url
rb-cli    main  ssh://git@github.com/deviationist/rb-cli.git
```

- `name` is `[a-z0-9-]+` and names the clone folder.
- The clone URL is `git@github.com:<owner>/<repo>.git` or
  `ssh://git@github.com/<owner>/<repo>.git`; `<owner>/<repo>` is derived from
  it (`github_slug`) and used for every `gh --repo`, never typed a second
  time. Any other form: `CONFIG`. The SDK's own `<owner>/<repo>` is derived
  from `RBX_SDK_URL` by the same rule.
- A registered consumer whose base branch has no `rbx-sdk.consumer` is
  `CONFIG`. `RBX_CONSUMERS_FILE` points to another registry (tests).

**Add a consumer:** put `rbx-sdk.consumer` in the repo, then one line in
`consumers.txt`, and run `make bump-consumers TAG=<tag> ARGS="--check"`.
**Remove one:** delete its line, then its clone folder (above).

## 4. The `gh` surface

The scripts call `gh` only through `$RBX_GH`, and only these two, each with
`--repo <owner>/<repo>`:

```
gh pr list --repo <owner>/<repo> --head <branch> --state <all|merged> \
  --json number,url,state,isDraft,headRefOid,mergeCommit,mergeable \
  --jq '.[] | [.number, .url, .state, .isDraft, .headRefOid, (.mergeCommit.oid // ""), .mergeable] | @tsv'

gh pr create --repo <owner>/<repo> --base <base> --head <branch> \
  --title <title> --body-file <file> [--draft]
```

`pr list` prints one TSV line per PR: number, URL, state, isDraft,
headRefOid, mergeCommit oid (empty when not merged), mergeable. The bump uses
`--state all`; `release.sh --tag` uses `--state merged`. The fake `gh` in the
script tests implements exactly these calls and exits 99 on anything else, so
a new call fails the tests until the fake learns it.

## 5. What the operator runs

On a machine with an SDK checkout, SSH access to the consumer repos, and a
logged-in `gh`:

1. The version PR, by hand (above), with the on-demand macOS run on its
   branch when the cycle needs one. Merge it.
2. `make release-tag VERSION=<x.y.z>`.
3. `make bump-consumers TAG=v<x.y.z>` (or with `ARGS="--dry-run"` first).
4. Review and merge each consumer PR from the table. A draft means its gate
   failed and needs a code change on that branch first. Exit 10 lists PRs that
   were already open: they wait for you, the script did nothing to them.

## 6. The whole chain

1. Upstream publishes a tag.
2. `mirror-sync` copies it to the mirror and notices a moved tag
   (`docs/upstream-tracking.md`).
3. The nightly canary builds the SDK against it and runs the golden tests;
   mail on a clean tag or a change.
4. CHANGED is judged by a person; `scripts/bump-upstream.sh <tag>` moves the
   pin on `chore/upstream-<tag>` and never pushes. Of upstream's toolchain
   file it takes the channel only; any other setting upstream changed stops
   it for a person to decide (`docs/upstream-tracking.md`, *The toolchain
   file*), so the file the consumers copy keeps the SDK's comment.
5. A person pushes the branch, opens the PR and merges it.
6. The version PR, by hand (section 1). Merge it.
7. `make release-tag VERSION=<x.y.z>`: the annotated tag on the merge commit.
8. `make bump-consumers TAG=v<x.y.z>`: one PR per consumer, or `PR-OPEN` for a
   consumer whose cycle branch is already open.
9. A person reviews and merges each consumer PR.

Steps 1 to 5 are `docs/upstream-tracking.md`; 6 to 9 are this file.
