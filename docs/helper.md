# The `rbx-analyze` helper

A small executable that a host app runs as a child process: cratedig ships
it next to itself, and a Linux service can call it where it is installed. It
wraps the SDK's analysis and prints the result as JSON Lines. It is the first
step of the plan in cratedig's
`docs/plans/bpm-analysis-options.md` (section *The two ways to ship the Rust
core inside cratedig*, paragraph *Helper executable*).

It takes the SDK's **default features only**: no `rekordbox` (no SQLCipher), no
`write`. It writes nothing but stdout and stderr, so the write-surface guard
needs no allowlist entry for it. No platform-specific code.

## Targets

| Target | Built on | Self-check runs | Artifact |
|---|---|---|---|
| `aarch64-apple-darwin` (Apple Silicon) | Apple Silicon Mac | natively | `rbx-analyze-<version>-aarch64-apple-darwin` |
| `x86_64-apple-darwin` (Intel Mac) | Apple Silicon Mac, cross-built | under Rosetta 2 | `rbx-analyze-<version>-x86_64-apple-darwin` |
| `x86_64-pc-windows-msvc` (Windows x64) | Windows x64 | natively | `rbx-analyze-<version>-x86_64-pc-windows-msvc.exe` |
| `x86_64-unknown-linux-gnu` (Linux x64) | Linux x64 | natively | `rbx-analyze-<version>-x86_64-unknown-linux-gnu` |

Each artifact has a `.sha256` beside it. There is no universal Mac binary: a
consumer that wants one joins the two Mac builds itself.

- **Intel Mac** needs the Rust target (`rustup target add x86_64-apple-darwin`)
  and Rosetta 2. The script checks Rosetta with `arch -x86_64 /usr/bin/true`
  and, if it is missing, fails with one `build-helper:` line; it never skips
  the self-check. To install it: `softwareupdate --install-rosetta --agree-to-license`.
- **Windows** is built with MSVC and the C runtime linked statically
  (`RUSTFLAGS=-C target-feature=+crt-static`), so the executable needs no
  VC++ redistributable. Set that variable yourself for a local Windows build;
  the CI job sets it. The script runs in Git Bash.
- **Linux** links glibc dynamically. The binary needs a glibc at least as new
  as the newest symbol version it uses, which is never newer than the glibc
  it was built on:
  `objdump -T <binary> | grep -o 'GLIBC_[0-9.]*' | sort -Vu | tail -1`. The
  CI build is made on Ubuntu 24.04 (glibc 2.39), so it runs on Ubuntu 24.04,
  Debian 13 and later at least; `0.9.0` built on Ubuntu 26.04 asked for 2.35.
  An older system builds it itself with the same script.
- Any other non-host target is refused before building.

## Contract

```
rbx-analyze [--steps bpm,key,waveform] [--preset rekordbox|rbxport] <file>...
rbx-analyze --version
```

- **stdout**: one JSON object per file, in input order, one per line. The
  object is the SDK's `FileOutcome` (`docs/json-shape.md`): `status` is
  `analyzed` (with `bpm`, `provenance`, ...) or `failed` (with `error`).
  Defaults: steps `bpm` only, preset `rekordbox`. Each step carries its own
  `status` (`ok`, `not_found`, `failed`): a file with no findable tempo is
  `analyzed` with `bpm.status = "not_found"`, exit 0.
- **stderr**: for each file that cannot be decoded (or is missing), one line
  `rbx-analyze: <path>: <reason>`. That file also gets a `failed` line on
  stdout, and the other files are still analysed.
- **Exit code**: `0` all files analysed; `1` at least one file failed; `2`
  usage error (nothing on stdout); `3` stdout closed or a result could not be
  serialised.
- **`--version`**: one line,
  `rbx-analyze <helper> (rbx-sdk <sdk>, upstream <tag>)`. The helper version is
  the workspace version; the SDK's and upstream's come from the SDK.

The `schema_version` in each line is the SDK's analysis schema; a consumer
checks it and treats an unknown value as an error.

## The one script

```
scripts/build-helper.sh [--target <triple>] [--out <dir>]    # or: make helper ARGS="..."
```

Locally and in CI it is the same command, with no choices inside it:

1. builds `rbx-analyze` in release for the target (default: the host; the
   target must be one whose binary the machine can run, because the built
   binary is then run: the host, or Intel Mac on Apple Silicon, see *Targets*),
2. generates a click track at 128 BPM (24 s, mono WAV, in a temp dir),
3. runs the built binary on it and checks the JSON shape and that the BPM is
   within 1.0 of 128,
4. runs it on a file that is not audio: exit 1, exactly one stderr line, a
   `failed` JSON line,
5. writes `<out>/rbx-analyze-<version>-<target>` (with `.exe` for Windows) and
   `<out>/rbx-analyze-<version>-<target>[.exe].sha256` (`<hash>  <name>`, the
   `sha256sum -c` / `shasum -a 256 -c` format). `<out>` defaults to `dist/`.

It exits non-zero with one `build-helper:` line on any failure. It needs
`cargo`, `python3` (or `python`, as on Windows; standard library only) and
`sha256sum` or `shasum`. It touches only `target/`, `<out>` and a temp dir it removes.

`make check` builds, lints and tests the helper too; `scripts/tests/run.sh`
covers the script's argument errors (not a full build).

## The CI job

`.github/workflows/helper.yml`: one matrix job per target (`macos-15` for both
Mac targets, `windows-2025` for Windows, `ubuntu-24.04` for Linux). It runs
on demand (`workflow_dispatch`) and on release version PRs (branch
`chore/release-<version>`, `docs/releasing.md`) that touch the helper, the
SDK, the lockfile, the toolchain pin or the workflow. On any other PR the job
is skipped (a job-level `if:`), so it uses no minutes; start it by hand
(`gh workflow run helper.yml -R deviationist/rbx-sdk --ref <branch>`) when a
PR needs the helper built before its release. Each leg installs the toolchain
from `rust-toolchain.toml`, runs
`scripts/build-helper.sh --target <target> --out dist` in bash and uploads
`dist/` as the artifact `rbx-analyze-<target>`. The Intel Mac leg first adds
the Rust target and installs Rosetta 2 if it is missing; the Windows leg sets
the static C runtime flag. The two actions
used are `actions/checkout` (v4.4.0) and `actions/upload-artifact` (v4.6.2), vetted
with `dep-vet.py` and pinned by full commit SHA, with the version in a
comment.

The job needs no secret and runs with no credentials: the upstream crates
come from a public repository over HTTPS.

## How a consumer pins and verifies an artifact

Pin the artifact by name **and** checksum, not by name alone. For example in
the consumer's config: `rbx-analyze-0.4.0-aarch64-apple-darwin` with
`sha256 = <hash from the .sha256 file>`. When fetching:

```
shasum -a 256 -c rbx-analyze-0.4.0-aarch64-apple-darwin.sha256   # macOS
sha256sum -c rbx-analyze-0.4.0-aarch64-apple-darwin.sha256       # Linux
```

then run `rbx-analyze --version` and compare it with what the consumer
expects (helper, SDK and upstream version). A new SDK or upstream pin changes
the version line and the checksum, so an update is always a deliberate change
of two pinned values. The binary is not code-signed or notarised by this repo;
that is the consumer's step when it bundles the helper into an app.

## Does the nightly canary cover the helper?

No. `scripts/canary.sh` runs `cargo test -p rbx-sdk` (default and `rekordbox`
features) and the golden comparison (`rbx-golden`); it never builds
`rbx-analyze`. An upstream release that breaks the SDK's analysis breaks the
canary through `rbx-sdk` first, and the helper only calls the SDK's public
API, so it is covered indirectly; the helper itself (CLI, JSON lines, release
build) is checked by `make check`, by the pull-request CI job and by
`scripts/build-helper.sh`. Adding the helper to the `tools/` tree changes the
canary's verdict-cache key (it hashes `tools`), so the next run re-tests the
candidates once.
