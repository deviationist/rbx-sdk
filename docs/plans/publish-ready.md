# Publish-ready: the code builds and reads right for an outside user

Status: proposed 2026-12-03, revised the same day after critic review and the
operator's narrowing of the scope. Approved by the operator on 2026-12-03
with every recommended decision (collected at the end), with one change: the
dependency switch goes first, as its own PR (S1), before the rest of S (S2). Base branch: `main` in each repo (rbx-sdk, rb-cli). Slug:
`publish-ready`. Companion pointer in the CLI repo:
`rb-cli/docs/plans/publish-ready.md` (its slice L is specified here).
**Runs before the consumer-bump round** (`docs/plans/consumer-bump.md`);
*Order* says what that means for it.

## Why

The operator (2026-12-03): "Please treat rbx-sdk and rb-cli as public repo's,
they are ment to be public, just like the "parent" repo rbxport." And: "SO we
don't want to publish this repo now. We just want to be able to do it." On
the scope: publishing itself "is outside of our concern, the repos are
private." The standing rule holds throughout: "let's ensure that we don't
break anything. This goes for our audio files and Rekordbox DB file."

So this round is about the code only: on the day either repo is made public,
an outside user can build it and read it without a private setup. Today they
could not:

- rbx-sdk takes the upstream `rbl-*` crates from a **private** mirror over
  `ssh://` (`Cargo.toml`, `Cargo.lock`).
- rb-cli takes rbx-sdk over `ssh://` (`Cargo.toml`), and its README tells the
  reader to load an SSH key that GitHub accepts for two private repos.
- The helper workflow (PR #24) needs a deploy-key secret only because the
  mirror is private.
- Both declare `GPL-2.0-or-later` in `Cargo.toml`, but each `LICENSE` is the
  bare GPL-2.0 text: nothing in the repo says "or any later version".
- Nothing keeps private-setup details (SSH sources, home paths, private
  addresses, database or key files) out of the tracked files.

## Goal

1. **HTTPS dependency sources.** rbx-sdk takes the `rbl-*` crates straight
   from upstream rbxport by tag; rb-cli takes rbx-sdk from its HTTPS URL.
   While rbx-sdk is private, every machine that builds rb-cli maps that URL
   to SSH with one git setting. Nothing secret in either repo; making a repo
   public later changes no file.
2. **No credential prompts**: `GIT_TERMINAL_PROMPT=0` wherever a build may
   fetch, so a missing setting fails at once.
3. **Helper CI without a secret or deploy key.**
4. **A `COPYRIGHT` file** with the "or later" notice, `LICENSE` unchanged.
5. **A small offline `make public-check`** in `make check`: generic rules
   that keep private-setup details out of the tracked files.
6. **Docs** rewritten where they assume the private setup (rbx-sdk's
   *Building*, rb-cli's *Depending on rbx-sdk*), plus the one-line emergency
   setting for when upstream disappears.
7. Releases rbx-sdk `0.4.1` and rb-cli `0.4.1`, so a tag exists that an
   outside user can build.

## Non-goals

- Publishing: changing visibility, and anything about what a visibility
  change would expose (history, pull requests, issues, Actions logs). The
  repos are private; that is outside this round.
- Making the mirror public, or deleting it. It stays private for
  `mirror-sync`.
- Routing the canary or `bump-upstream.sh` through the mirror (*Decisions*).
- Distributing binaries, and the licence bundle that would need
  (*Follow-ups*).
- `SECURITY.md`, `CONTRIBUTING.md`, a note on `docs/plans/`.
- Any change to the SDK's or the CLI's Rust code, analysis, tag or library
  behaviour, or the write-surface rule. No new dependency, no new tool: the
  check is Python 3's standard library, as `check-write-surface.py`.
- CI for rb-cli.

## Decisions recorded

| Question | Choice |
|---|---|
| Where rbx-sdk takes the `rbl-*` crates | Decided (operator, 2026-12-03, as recommended): **upstream over HTTPS, by tag**: `git = "https://github.com/chrisle/rbxport.git", tag = "<pin>"`, the same URL as `RBX_UPSTREAM_URL`'s default. Upstream is public, so anyone can fetch it and the helper workflow needs no secret. Rejected: making the mirror public. |
| What protects the build | **Integrity from the lockfile, detection from `mirror-sync`.** `Cargo.lock` records the commit of every git source, and `--locked` builds get exactly that commit or fail: a moved upstream tag cannot silently build different code. `mirror-sync` keeps comparing upstream's tags with the mirror's and mails when one moves (unchanged). |
| How the scripts fetch | Decided (operator, 2026-12-03, as recommended): **straight from the manifest's URL, like every other build.** A scoped rewrite for the canary would not hold: cargo keys git sources by the manifest URL in the shared cargo home, so once any build has fetched from upstream the canary would never contact the mirror. Instead the docs hold a **one-line emergency setting** for the day upstream deletes a tag or disappears: `git config --global url."<mirror URL>".insteadOf https://github.com/chrisle/rbxport.git`. A warm cargo cache keeps building without it; a fresh one needs it. `RBX_MIRROR_URL` and its default stay, for `mirror-sync`. |
| Where rb-cli takes rbx-sdk | Decided (operator, 2026-12-03, as recommended): **HTTPS now**: `git = "https://github.com/deviationist/rbx-sdk.git"`. While rbx-sdk is private, **every machine that builds rb-cli, on any OS** (by hand, and later the one that runs `bump-consumers.sh`), has one global git setting: `git config --global url."ssh://git@github.com/deviationist/rbx-sdk.git".insteadOf https://github.com/deviationist/rbx-sdk.git`. The lockfile records the HTTPS URL, so nothing changes in the repo when rbx-sdk becomes public. Rejected: keeping `ssh://` until then with a scripted switch (a manifest and lock PR, a gate and a release at that moment); a `[patch]` to the SSH URL in `.cargo/config.toml` (the tag twice, the lock records SSH). Alternative to the git setting: `gh auth setup-git`. |
| No credential prompts | HTTPS to a private repo without the setting **asks for a password** instead of failing. So `scripts/lib/common.sh` and both `Makefile`s export `GIT_TERMINAL_PROMPT=0`. A missing setting then fails at once with git's "could not read Username". The consumer-bump round's gate must not set `GIT_CONFIG_GLOBAL` or `GIT_CONFIG_NOSYSTEM` (it would drop the setting); S adds a test that no script does. |
| CI secrets | **None.** `helper.yml` drops its SSH step, and `actions/checkout` gets `persist-credentials: false`, so cargo's fetch carries no token and the job shows that a machine with no credentials fetches everything. No deploy key or secret is ever created for it. |
| Old tags | Releases up to `v0.4.0` (both repos) fetch from private repositories over SSH. Not rewritten (tags never move); each README says `v0.4.1` or later builds without access to anything private. |
| Licence notice | Decided (operator, 2026-12-03, as recommended): **`LICENSE` stays the verbatim GPL-2.0 text** (tools detect it from the exact text); **new `COPYRIGHT`** with the notice (below); the README *Licence* section points at both. No per-file headers, as upstream. Holder: "the rbx-sdk contributors" / "the rb-cli contributors". |
| Licence facts for binaries | Every build links LAME through `mp3lame-sys` (crate licence `LGPL-3.0`; LAME's own `COPYING` in its vendored folder is LGPL-2), and the `rekordbox` feature adds a vendored OpenSSL 3 (Apache-2.0). Neither combines with GPL version 2, both with version 3, so a **binary** is distributable only under GPL-3.0-or-later. `COPYRIGHT` says so in one paragraph. Nothing in this round distributes a binary (*Follow-ups*). |
| The check | `make public-check`, last in `make check`: offline, generic rules (*Contracts*), over the files the next commit would contain (`git ls-files --cached --others --exclude-standard`). It names no host, domain, person or real path. Exceptions in `scripts/publish/allowlist.txt` (`path glob | rule | reason`; an entry matching nothing fails, as in the write-surface allowlist). |
| Where the check lives | **In rbx-sdk only**, `scripts/publish/public-check.py`, taking the repo to check as an argument. rb-cli runs it from the SDK checkout cargo already fetched for its pinned tag (`scripts/sdk-root.sh`, with `cargo metadata` as `tests/toolchain.rs` does): one copy, at the version rb-cli pins. An SDK release that changes a rule says so in its version PR (rb-cli's gate may then fail on the next pin move). |
| Versions | Decided (operator, 2026-12-03, as recommended): rbx-sdk `0.4.1` (no API change; the lockfile's sources change); rb-cli `0.4.1`. |

---

## Contracts

The rules and the command line below are the contract between the two
slices; S lands them before L starts.

### Dependency sources

```
# rbx-sdk Cargo.toml, [workspace.dependencies]; the tag is unchanged
rbl-analysis = { git = "https://github.com/chrisle/rbxport.git", tag = "<pin>" }
(the same for rbl-audio, rbl-db, rbl-index)

# rb-cli Cargo.toml, both lines; features unchanged
rbx-sdk = { git = "https://github.com/deviationist/rbx-sdk.git", tag = "v0.4.1", … }
```

`pin_rewrite` and `pin_of` match any URL and rewrite only `tag` or `rev`; the
`pins` test compares the URLs with one another. Neither changes.

### The rules

| Rule | Looks at | Matches |
|---|---|---|
| `manifest-source` | every tracked `Cargo.toml`, `.cargo/config.toml` | a `git =` value that is not `https://`; any `ssh://`, `git@`, `file://`; a `path =` that leaves the repo; `[patch` or `[source` tables in `.cargo/config.toml` |
| `lock-source` | `Cargo.lock` | a `source =` that is neither `registry+https://github.com/rust-lang/crates.io-index` nor `git+https://` |
| `home-path` | text | `/home/<name>/`, `/Users/<name>/`, `C:\Users\<name>\`, `/root/`, where `<name>` is literal (not `<…>`, `$…`, `${…}` or `~`) |
| `private-ip` | text | IPv4 in `10/8`, `172.16/12`, `192.168/16`, `100.64/10`, `169.254/16` (four octets, word-bounded); IPv6 `fc00::/7` |
| `sensitive-file` | paths | `.env` and `*.env` (not `*.env.example`); `*.pem`, `*.key`, `*.p12`, `*.pfx`, `id_rsa*`, `id_ed25519*`, `id_ecdsa*`; `*.db`, `*.sqlite*`, `*.db-wal`, `*.db-shm`, `master.db*`; audio files (`mp3 m4a mp4 aac flac wav aif aiff ogg opus`) outside allowlisted fixture folders; `CLAUDE.local.md`, `.claude/agents/`, `.crew/` (local agent files) |
| `licence` | repo | `COPYRIGHT` present with the exact "or later" sentence; every `license` in a `Cargo.toml` is `GPL-2.0-or-later` (or `license.workspace = true` resolving to it) |

Content rules skip binary files (a NUL byte in the first 8 KiB). Every
finding fails the check.

```
scripts/publish/public-check.py [--repo <dir>] [--allowlist <file>]   # exit 0 clean, 1 findings, 2 usage
make public-check
```

Output: one line per finding, `<rule> <path>:<line> <detail>`.

### COPYRIGHT text

```
rbx-sdk is licensed under the GNU General Public License, version 2 or (at
your option) any later version (GPL-2.0-or-later).

Copyright (C) 2026 the rbx-sdk contributors

This program is free software; you can redistribute it and/or modify it
under the terms of the GNU General Public License as published by the Free
Software Foundation; either version 2 of the License, or (at your option)
any later version.

This program is distributed in the hope that it will be useful, but WITHOUT
ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or
FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License for
more details.

You should have received a copy of the GNU General Public License along
with this program; if not, see <https://www.gnu.org/licenses/>. The text of
version 2 is in LICENSE.

rbx-sdk uses the rbl-* crates of rbxport (https://github.com/chrisle/rbxport),
Copyright (c) 2026 Chris Le, GPL-2.0-or-later, unmodified.

Binaries: every build links LAME through mp3lame-sys (LGPL-3.0) and, with
the `rekordbox` feature, OpenSSL 3 (Apache-2.0). These combine with version
3 of the GPL, not version 2, so a binary built from this repository is
distributed under GPL-3.0-or-later.
```

rb-cli's is the same with `rb-cli` for `rbx-sdk`; its attribution paragraph
names rbx-sdk (same owner and licence) and rbxport.

---

## S: rbx-sdk, the whole round in one slice

Agent: `builder`. PR #24 (the helper workflow) is merged, so S starts from
`main`. **S is delivered as two PRs, the switch first** (operator):
**S1** (branch `feat/https-sources`): the `Cargo.toml`/`Cargo.lock` source
switch, `helper.yml` without the SSH step, `docs/helper.md`,
`GIT_TERMINAL_PROMPT=0` in `scripts/lib/common.sh` and the `Makefile`, the
source and emergency-line parts of `docs/upstream-tracking.md`, README
*Building* and *Environment*, `deploy/rbx-sdk.env.example`; acceptance: the
lock check, the helper job green with no secret, the emergency-line trace.
**S2** (branch `feat/publish-ready`, after S1 merged): `COPYRIGHT`,
`make public-check` with its scripts, tests and allowlist, the remaining
README parts. Both merge before the consumer-bump round's C0 starts.

| Path | Content |
|---|---|
| `Cargo.toml`, `Cargo.lock` | The four `rbl-*` lines on the upstream HTTPS URL, same tag; the lock updated without `cargo update` of anything else (a build without `--locked` writes only the changed sources). |
| `.github/workflows/helper.yml` | The SSH step and the key-removal step removed; `actions/checkout` with `persist-credentials: false`; the header comment no longer mentions setup. Same actions, same SHAs. |
| `docs/helper.md` | *What the operator sets up* removed; one line: the job needs no secret and runs with no credentials. |
| `scripts/lib/common.sh` | `export GIT_TERMINAL_PROMPT=0`. |
| `Makefile` | `export GIT_TERMINAL_PROMPT=0` at the top; target `public-check` (`.PHONY`); `check` gains `$(MAKE) public-check` as its last line. |
| `scripts/publish/public-check.py`, `scripts/publish/allowlist.txt` | The check (*Contracts*); the allowlist with the entry for `crates/rbx-sdk/tests/fixtures/audio/*` (generated sine tones, see the README there) and whatever else the check finds that is reviewed as fine, each with its reason. |
| `scripts/tests/run.sh` | Cases: each rule with one hit and one near miss (near misses: `git@github.com:` in a docs URL, `/home/<name>/`, `$HOME/.cache`, `~/.config`, the version `10.0.1`, an `https://` git source, `rbx-sdk.env.example`, a Cargo.lock checksum); `ssh://`, `git@`, `file://`, `path = "../outside"` and a `[patch.…]` in `.cargo/config.toml` each found; an allowlist entry exempts only its glob and rule, a stale or reason-less entry fails; `common.sh` exports `GIT_TERMINAL_PROMPT=0`; no file under `scripts/` sets `GIT_CONFIG_GLOBAL` or `GIT_CONFIG_NOSYSTEM` (the runner's own line excepted). |
| `COPYRIGHT` | The notice. |
| `README.md` | *Building*: upstream crates over HTTPS, no key needed; `git-fetch-with-cli` stays (harmless; needed by consumers of a private fork); releases before `v0.4.1` need access to a private mirror. *Environment*: `RBX_MIRROR_URL`'s row says it is the maintainers' mirror, used by `mirror-sync`. *Merge gate*: `make public-check`. *Licence*: `LICENSE` and `COPYRIGHT`. |
| `docs/upstream-tracking.md` | The pin paragraph names the upstream URL; the mirror's role (`mirror-sync`'s detection) and the **emergency line**, with what a warm and a fresh cargo cache do; the positive control's step 3 patches `"https://github.com/chrisle/rbxport.git"` and checks that no upstream source is left in the lockfile. |
| `deploy/rbx-sdk.env.example` | `RBX_MIRROR_URL`'s comment: the maintainers' mirror, for `mirror-sync`. |

Acceptance:
- `make check` passes, `public-check` included.
- `git diff -U0 main -- Cargo.lock | grep '^[-+]source' | sed 's/.*#//' | sort -u`
  prints exactly one commit: the pin's.
- The helper job runs on the PR and passes with no secret and
  `persist-credentials: false`; its log goes in the PR.
- By hand once: in a fresh, empty cargo home with the emergency rewrite given
  for that command only (`GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=url.<mirror>.insteadOf GIT_CONFIG_VALUE_0=https://github.com/chrisle/rbxport.git`),
  `cargo fetch --locked` succeeds and `GIT_TRACE=1` shows the mirror. Trace
  lines go in the PR with paths replaced by placeholders.
- After merge: the nightly once by hand; the control is CLEAN (the canary's
  inputs hash changed, so every candidate is re-tested once; nothing is
  mailed twice).
- The changed docs name no machine, home-directory path or network address.

Proof: `make check`.

Then the **version PR `0.4.1`** by hand, as for `0.4.0`: `[workspace.package]
version`, the workspace's own entries in `Cargo.lock`, the README status
line, `make check`; merge; tag `v0.4.1` on the merge commit; the nightly once
by hand.

---

## L: rb-cli moves to `v0.4.1` over HTTPS (repo rb-cli)

Branch `feat/publish-ready`. Agent: `builder`. Starts after rbx-sdk `v0.4.1`
is tagged **and after the operator has set the rbx-sdk `insteadOf` line on
every machine that builds rb-cli** (any OS). Without it every rb-cli build
fails from this merge on until rbx-sdk is public (at once, not at a prompt).

| Path | Content |
|---|---|
| `Cargo.toml`, `Cargo.lock` | Both `rbx-sdk` lines on `https://github.com/deviationist/rbx-sdk.git` at `v0.4.1`, same features; `cargo update -p rbx-sdk`. The lock's `rbx-sdk` source and the `rbl-*` sources move to HTTPS. `rust-toolchain.toml` copied from the SDK at `v0.4.1` (byte-equal; `tests/toolchain.rs`). |
| `scripts/sdk-root.sh` | Prints the pinned SDK's workspace root from `cargo metadata --locked --format-version 1 --filter-platform <host>` (the `rbx-sdk` package's manifest, three levels up, as `tests/toolchain.rs`). |
| `Makefile` | `export GIT_TERMINAL_PROMPT=0`; `public-check` runs `python3 "$$(scripts/sdk-root.sh)/scripts/publish/public-check.py" --repo .`; `check` gains `$(MAKE) public-check` after the tests. |
| `scripts/publish/allowlist.txt` | rb-cli's reviewed entries, if any. |
| `COPYRIGHT` | rb-cli's notice. |
| `README.md` | *Depending on rbx-sdk* rewritten: an HTTPS git dependency pinned to a tag; no key needed once rbx-sdk is public; while it is private, the one git setting on every machine that builds rb-cli; `GIT_TERMINAL_PROMPT=0` and the error it gives instead of a prompt; `git-fetch-with-cli` stays; the `[patch."https://github.com/deviationist/rbx-sdk.git"]` examples; `make check` runs the pinned SDK's `public-check`. *Assets*: "the same access as a normal build". *Status*: rbx-sdk `v0.4.1`; releases before rb-cli `v0.4.1` need private access. *Merge gate*: `public-check`. *Licence*: `LICENSE` and `COPYRIGHT`. |

Acceptance:
- `make check` passes, `public-check` included.
- `Cargo.lock` holds no `ssh://` source; `grep -c 'rbx-sdk.git' Cargo.toml`
  is 2 (what the consumer-bump round's declaration will say).
- With the global git config left out for one command
  (`GIT_CONFIG_GLOBAL=/dev/null cargo fetch` with a fresh cargo home), the
  fetch fails at once without a prompt.

Proof: `make check`.

Then rb-cli's version PR `0.4.1` and its tag, by hand as before.

---

## Order and parallelism

```
0. Helper PR #24 (merged)
1. S1 (the switch), then S2 (rbx-sdk)
2. rbx-sdk version PR 0.4.1, tag v0.4.1, nightly once by hand
3. Operator: the rbx-sdk insteadOf line on every machine that builds rb-cli
4. L (rb-cli)  ║  consumer-bump C0 (rbx-sdk)      different repos
5. rb-cli version PR 0.4.1, tag
6. The rest of the consumer-bump round (its D after L: both edit rb-cli's README)
```

What this means for the consumer-bump round:
- **rb-cli's pin URL changes before the bump script exists.** L moves rb-cli
  to `v0.4.1` by hand, as earlier pins were moved. The bump round's
  declaration (`pin Cargo.toml 2 rbx-sdk.git`) matches the HTTPS lines, and
  its registry keeps the SSH clone URL (it pushes). Its slice D's README
  edit lands on top of L's rewrite.
- **Its by-hand acceptance** (`--check` and `--dry-run` against the real
  repos) uses `v0.4.1`, the tag rb-cli pins then, instead of `v0.4.0`.
- **Its risk 4** (a lock update when the SDK's `rbl-*` source changes) is no
  longer met on its first live run: L makes that source change by hand, and
  its `--locked` gate proves it. The first scripted bump is the next SDK
  release after `0.4.1`.
- **The machine that runs `bump-consumers.sh` needs the `insteadOf` line**,
  since rb-cli's gate fetches rbx-sdk over HTTPS. `GIT_TERMINAL_PROMPT=0`
  (from S's `common.sh`) makes a missing line fail the gate at once; the
  test in S keeps the gate from dropping global git config.
- **Shared files**: S edits `scripts/lib/common.sh`, the `Makefile`, the
  README and `scripts/tests/run.sh`, which the bump round's C0 edits next; C0
  starts on top of S.

## For the critic

No slice needs `builder-deep`: the rules are short and fixed here, and the
risk is in getting the sources and the lock right, which the acceptance
commands prove.

Risks to look at:
1. **Lock resolution across a source change.** S changes only the `rbl-*`
   source lines (one commit sha, checked). L's `cargo update -p rbx-sdk` must
   drop the old mirror-sourced `rbl-*` entries; the `--locked` gate fails if
   it does not.
2. **The `insteadOf` line is a precondition L cannot check from the repo.**
   Forgetting it fails a build at once with git's "could not read Username";
   the README says what it means.
3. **The check's false positives and negatives.** Generic patterns only; it
   is a tripwire for private-setup details, not a proof (like the
   write-surface guard). A false positive goes on the allowlist with a
   reason.
4. **Running the SDK's script from cargo's checkout** (rb-cli). Same trust as
   building the SDK at that tag; the script reads only and takes `--repo`.
5. **cargo's GitHub fast path.** For `https://github.com/…` URLs cargo first
   asks GitHub's API whether a ref moved; in the emergency case that request
   fails and cargo should fall back to a fetch, which the rewrite sends to
   the mirror. S's by-hand test covers the fresh-cache fetch, not the API
   failure.
6. **Verdict-cache churn.** S changes the canary's inputs hash once; every
   candidate is re-tested the next night; nothing is mailed twice.

## Follow-ups (not this round)

- **When a consumer distributes the helper binary** (or any binary): it is
  under GPL-3.0-or-later because of LGPL-3.0 LAME (and Apache-2.0 OpenSSL
  with `rekordbox`); ship `LICENSE`, `COPYRIGHT`, the third-party licence
  texts (including vendored folders: LAME's in `mp3lame-sys`, OpenSSL's in
  `openssl-src`, SQLCipher's) and a source pointer (commit and
  `Cargo.lock`) with it.
- cratedig and media-bridge, when they pin rbx-sdk: the HTTPS URL plus the
  same `insteadOf` line while rbx-sdk is private.

## Open decisions for the operator

All decided by the operator on 2026-12-03, as recommended.

1. **rbx-sdk takes the `rbl-*` crates from public upstream over HTTPS**; the
   mirror stays private for `mirror-sync`, with a one-line emergency setting.
   Decided (operator, 2026-12-03, as recommended): yes.
2. **rb-cli takes rbx-sdk over HTTPS now, with the per-machine `insteadOf`
   line** while rbx-sdk is private. Decided (operator, 2026-12-03, as recommended): yes.
   Alternative: `gh auth setup-git`.
3. **The canary and `bump-upstream.sh` fetch from upstream like every other
   build.** Decided (operator, 2026-12-03, as recommended): yes.
4. **`LICENSE` verbatim plus a `COPYRIGHT` notice**, holder "the <repo>
   contributors", no per-file headers. Decided (operator, 2026-12-03, as recommended): yes.
5. **Releases `0.4.1`** in both repos. Decided (operator, 2026-12-03, as recommended): yes.
6. **This round before the consumer-bump round**, with S merged right after
   PR #24 so no deploy key is ever created. Decided (operator, 2026-12-03, as recommended):
   yes.
