# The `rbx-analyze` helper

A small executable that a host app (cratedig) ships next to itself and runs as
a child process. It wraps the SDK's analysis and prints the result as JSON
Lines. It is the first step of the plan in cratedig's
`docs/plans/bpm-analysis-options.md` (section *The two ways to ship the Rust
core inside cratedig*, paragraph *Helper executable*).

It takes the SDK's **default features only**: no `rekordbox` (no SQLCipher), no
`write`. It writes nothing but stdout and stderr, so the write-surface guard
needs no allowlist entry for it. No platform-specific code. Apple Silicon
(`aarch64-apple-darwin`) is the first target; Windows comes later; there is no
Intel Mac build.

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
   target must be the host, because the built binary is then run),
2. generates a click track at 128 BPM (24 s, mono WAV, in a temp dir),
3. runs the built binary on it and checks the JSON shape and that the BPM is
   within 1.0 of 128,
4. runs it on a file that is not audio: exit 1, exactly one stderr line, a
   `failed` JSON line,
5. writes `<out>/rbx-analyze-<version>-<target>` and
   `<out>/rbx-analyze-<version>-<target>.sha256` (`<hash>  <name>`, the
   `sha256sum -c` / `shasum -a 256 -c` format). `<out>` defaults to `dist/`.

It exits non-zero with one `build-helper:` line on any failure. It needs
`cargo`, `python3` (standard library only) and `sha256sum` or `shasum`. It
touches only `target/`, `<out>` and a temp dir it removes.

`make check` builds, lints and tests the helper too; `scripts/tests/run.sh`
covers the script's argument errors (not a full build).

## The CI job

`.github/workflows/helper.yml`: runs on `macos-15` (Apple Silicon), on
`workflow_dispatch` and on pull requests that touch the helper, the SDK, the
lockfile, the toolchain pin or the workflow. It installs the toolchain from
`rust-toolchain.toml`, sets up SSH for the private mirror, runs
`scripts/build-helper.sh --target aarch64-apple-darwin --out dist` and uploads
`dist/` as the artifact `rbx-analyze-aarch64-apple-darwin`. The two actions
used are `actions/checkout` (v4.4.0) and `actions/upload-artifact` (v4.6.2), vetted
with `dep-vet.py` and pinned by full commit SHA, with the version in a
comment.

### What the operator sets up (once)

The upstream crates come from the private mirror
`deviationist/rbxport-mirror` over SSH, so the job needs a key that can read
it. Nothing of this exists yet:

1. Make a key pair used for nothing else:
   `ssh-keygen -t ed25519 -N '' -C rbx-sdk-ci -f rbx-sdk-ci` (ed25519, never RSA).
2. On the **mirror** repo: Settings, Deploy keys, add `rbx-sdk-ci.pub`, **read-only**
   (leave "Allow write access" off).
3. On **this** repo: Settings, Secrets and variables, Actions, new repository
   secret named **`RBXPORT_MIRROR_SSH_KEY`**, value: the whole private key file
   (`rbx-sdk-ci`, including the BEGIN and END lines).
4. Delete the local private key file.

Pull requests from forks get no secrets, so the job fails there with a
message naming the secret; that is intended. If the key is rotated, repeat
steps 1 to 4 and remove the old deploy key.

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
