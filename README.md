# rbx-sdk

A headless Rust SDK and CLI built on the Rekordbox library crates (`rbl-*`) of
[rbxport](https://github.com/chrisle/rbxport). It uses those crates as they
are, pinned to one upstream release, and changes no upstream code.

Status: being planned. See `docs/plans/`.

## Scope, in order

1. **Analysis, compute only**: BPM and beat grid, key, waveform, phrases, each
   a separate step, run on any audio file with one decode per batch. No
   library is read or written.
2. **Tags**: read every field and the artwork; later, write with a verified
   rewrite (new file built beside the original, audio compared, then renamed).
3. **Library reads**: queries against a copy of a `master.db`, read-only.
4. **Library edits**, only when a concrete job needs them: applied to a staged
   copy of `master.db` that the caller provides. This SDK never installs a
   database over a live one; the caller's own safe-write path does that.

This repo is the library only. Anything that uses it (a CLI, a service, an
integration in another app) lives in its own repo and depends on this one as
a git dependency pinned to a tag.

## Tracking upstream

Upstream moves fast and promises no API stability. The pinned release is
checked ahead of every upgrade: a scheduled job builds this workspace against
newer upstream releases and runs golden tests on real audio and a real
library copy. A failure means the upgrade waits.

## Licence

GPL-2.0-or-later, as required by the upstream crates. See `LICENSE`.
