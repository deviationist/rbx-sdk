# rbx-sdk

A headless Rust library built on the Rekordbox library crates (`rbl-*`) of
[rbxport](https://github.com/chrisle/rbxport). It uses those crates as they
are, pinned to one upstream release, and changes no upstream code.

Status: `0.2.0`. Phase 1 (analysis, compute only) and the read side of phase 2
(tag reads and library reads, feature `rekordbox`) are built. **Tag writing is
not available in this release**: `write_tags` and `write_tags_files` return an
`unsupported` failure ("tag writing is not available in this release") and
touch nothing. See `docs/plans/`.

## Scope, in order

1. **Analysis, compute only**: BPM and beat grid, key, waveform, each
   a separate step, run on any audio file with one decode per file. No
   library is read or written. (Phrase and vocal detection are stubs
   upstream and wait for it.)
2. **Tags** (phase 2): read every field and the artwork. Writing, with a
   verified rewrite (new file built beside the original, audio compared, then
   renamed), is designed but **not available in 0.2.0**. See `docs/tags.md`.
3. **Library reads** (phase 2): queries against a copy of a `master.db`,
   read-only. See `docs/library.md`.
4. **Library edits**, only when a concrete job needs them: applied to a staged
   copy of `master.db` that the caller provides. This SDK never installs a
   database over a live one; the caller's own safe-write path does that.

This repo is the library only. Anything that uses it (a CLI, a service, an
integration in another app) lives in its own repo and depends on this one as
a git dependency pinned to a tag.

## Features

| Feature | Builds | For |
|---|---|---|
| `default` | analysis only: no SQLCipher, no library crates | a consumer that only analyses audio |
| `rekordbox` | tags and library reads: `rbl-db` (SQLCipher with vendored OpenSSL, slow on a first build), `rbl-index`, `lofty` | a consumer that reads tags or reads a library |
| `test-support` | the `testing` module (generated and committed audio, fixtures); its tag and library helpers also need `rekordbox` | tests, here and in a crate that depends on this one |

The default build is kept free of SQLCipher by `scripts/check-default-tree.sh`,
part of the merge gate.

## Tracking upstream

Upstream moves fast and promises no API stability. The pinned release is
checked ahead of every upgrade: a scheduled job builds this workspace against
newer upstream releases and runs golden tests on real audio and a real
library copy. A failure means the upgrade waits.

## Merge gate

There is no CI. Before a PR merges, its author runs

```
make check
```

(`cargo fmt --check`; `cargo clippy -D warnings` on the default build and,
over all targets, on the library, the golden tool and the tag probe with
`rekordbox`; `scripts/check-default-tree.sh`; `scripts/check-write-surface.py`;
`cargo test` on the default build and with `rekordbox` (under
`RBXPORT_TEST=1`); and the script tests) and puts the result in the PR. The
reviewer reruns it before approving.

**The write-surface rule: no code writes audio files or a master.db; any new
write site needs a reviewed allowlist entry.** `scripts/check-write-surface.py`
fails when non-test Rust source calls anything that can write, create, rename,
truncate, remove or change the permissions of a file (`OpenOptions` with
write, create, append or truncate, `File::create`, `fs::write`, `fs::rename`,
`remove_file`, `remove_dir_all`, `set_permissions`, `set_len`, `OpenMode::ReadWrite`,
`Writer::`, a temp file, and the like) outside `scripts/write-surface-allowlist.txt`,
which names each permitted file, the rules it may use and why. Code under
`#[cfg(test)]` (including a `#[cfg(test)] mod name;` file), `tests/`, and
`src/testing/` is exempt. An allowlist entry that matches nothing fails too,
so the list stays true. A PR that adds an entry is reviewed for that entry
alone; the script is a textual tripwire for review, not a proof.

## Environment

Every variable, once. The same list with placeholder values is in
`deploy/rbx-sdk.env.example`.

| Variable | Used by | Meaning |
|---|---|---|
| `RBX_GOLDEN_DIR` | rbx-golden, canary, bump | golden folder; default `golden/local` in the checkout |
| `RBX_GOLDEN_AUDIO_ROOT` | rbx-golden | folder of real audio the corpus paths are relative to; read-only |
| `RBX_GOLDEN_MASTER_DB` | rbx-golden `reference` | a **copy** of a `master.db`; never the live library |
| `RBX_GOLDEN_PATH_MAP` | rbx-golden `reference` | `;`-separated `from=to` pairs: a library path prefix and the local prefix it maps to (`<library prefix>=<local prefix>`) |
| `RBX_UPSTREAM_URL` | scripts | upstream repo; default its public GitHub URL |
| `RBX_MIRROR_URL` | scripts | the mirror; default `ssh://git@github.com/deviationist/rbxport-mirror.git` |
| `RBX_CACHE_DIR` | scripts | default `${XDG_CACHE_HOME:-$HOME/.cache}/rbx-sdk` (bare upstream clone, canary target dirs, temp trees) |
| `RBX_STATE_DIR` | canary | default `${XDG_STATE_HOME:-$HOME/.local/state}/rbx-sdk` (verdict cache, reports) |
| `RBX_SENDMAIL` | canary | a sendmail-compatible command, called as `<cmd> -t -i` with `To:` and `Subject:` headers; default `/usr/sbin/sendmail` |
| `RBX_MAILTO` | canary | recipient; unset = print the report, send nothing |
| `RBX_CANARY_KEEP_TARGETS` | canary | target dirs kept, one per toolchain; default 2 |

## Building

Upstream crates come from the mirror over SSH, so cargo needs
`git-fetch-with-cli = true` (set in `.cargo/config.toml`) and an SSH key that
can read the mirror. Every build uses `--locked`.

A project that depends on `rbx-sdk` by git over SSH needs the same
`[net] git-fetch-with-cli = true` in **its own** cargo config: cargo does not
read a dependency's `.cargo/config.toml`.

## Docs

- `docs/json-shape.md`: the JSON schema (analysis, tags, library), field by
  field, and its versioning rule
- `docs/tags.md`: tag reads and writes, the owner and xattr rules, refusals
- `docs/library.md`: library reads, the copy rule, queries, the path map
- `docs/tag-probe.md`: the read-only probe of real files (placeholder)
- `docs/plans/`: the plans
- `docs/golden.md`: the golden tool (corpus, baseline, compare, reference, agree)
- `docs/upstream-tracking.md`: mirror sync, the canary, bumping the pin, the
  nightly unit and its post-merge setup

## Releasing

A release is a tag `v<version>` on `main`, where `<version>` equals
`[workspace.package] version` in `Cargo.toml` at that commit: `SDK_VERSION`
and every result's `provenance.sdk_version` come from it. Bump the version in
a PR, merge it, then tag the merge commit. Tags are never moved; a wrong
release is fixed by the next version (`v0.1.0` reports `0.1.0-alpha.1` for
that reason, and `v0.1.1` replaces it).

## Licence

GPL-2.0-or-later, as required by the upstream crates. See `LICENSE`.
