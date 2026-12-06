# Write checks: two tiers before a write to a library

Status: proposed 2026-12-06. Base branch: `main`. Slug: `write-checks`. Ships
in rb's release B (rb-cli `docs/plans/cli-crud.md`, Part 3) with the SDK
release that ends the current cycle (the one after `v0.9.0`, which already
holds the form reads S1 to S3, #57 and #58); the operator approved that on
2026-12-06. Builds on `add-track.md` and `edit-delete-tracks.md` (the target
guard and its `not_at_rest` listing) and `read-only.md` (`AccessMode`).
Upstream is read at the pinned tag, `v1.11.0`, and every upstream `file:line`
below is there. SDK `file:line`s are `main` at `46baac5`; rb-cli's are its
`feat/terminal` branch (slice I0, rb-cli #44, open).

## Why

The operator (2026-12-06): "I think we should build two tiers of write
checks, the first one runs on Ubuntu and MacOS, it checks for signs of the
SQLite file being open (it can be Rekordbox, rbxport or an SQL Client, we
don't know). The default behaviour should be an error message then aborting
the operation. There should be an possibility to override it using a flag,
but there should be a warning and confirmation before it proceeds unless
"--no-interaction" is passed as well. Then when running on Mac then it should
also check for Rekordbox or rbxport running."

They also asked how upstream makes these checks and whether the SDK can use
them: *What upstream offers*.

Today the SDK has most of tier 1 and none of tier 2. `add_track`,
`edit_track` and `delete_tracks` refuse a library whose folder shows it in
use (`not_at_rest`), with no way past. Nothing looks at running programs:
the SDK writes only copies, and upstream's running check guards the
installed library only, so it never fires for a copy.

## Goal

1. **Tier 1, signs the file is open (every OS).** The existing listing of
   the folder. By default a write is refused, as today.
2. **Tier 2, rekordbox or rbxport running (every OS).** rekordbox (the app)
   through upstream's check, rbxport through the SDK's own. By default a
   write is refused (decision 1).
3. **The override in the SDK**: `allow_in_use: bool` on the options of
   `add_track`, `edit_track` and `delete_tracks`, `false` by default. With
   it the SDK writes anyway and records what it found in the outcome. **The
   SDK never prompts.**
4. **The override in rb**: `--allow-in-use` on `rb library add`, `edit` and
   `delete`. A warning that lists what was found, then a y/N question that
   defaults to No. With `--no-input` as well: the warning, then the write.
   Without a terminal and without `--no-input`: exit 2, since rb cannot ask.
   **Read-only mode wins over all of it.**
5. **The library check** reports tier 2 (decision 5).
6. Docs and tests; the SDK release, then rb's release B.

## Non-goals

- **Changing what is refused without the override**, beyond adding tier 2:
  a call without `allow_in_use` refuses what it refuses today.
- **Lifting any other refusal.** Read-only mode, `target_unsafe` (a link,
  hard links, the installed library), `share_missing`, every other reason,
  and `delete`'s `--yes` stay as they are. The override covers in-use
  evidence only, and only the part decision 2 gives it.
- **A standing override.** No config key and no environment variable (unlike
  upstream's `RBX_DISABLE_READ_ONLY`): the option is per call, and rb's flag
  is per run. An override that stays set stops being a decision.
- **Naming the program that has the file open**: decision 6. Not built
  unless chosen (slice W3).
- **Tag writes**: `rb tags write-key`, the SDK's `write_key` and `swap_key`
  (*Which commands*).
- The dev tool `rbx-addtrack` and `scripts/testcopy/`: unchanged; they never
  set the option.
- Any upstream change.

## Decisions recorded

None of the choices below is taken yet. Given by the operator on
2026-12-06: the request quoted in *Why*, and that this work ships in rb's
release B. Every choice left is under *Open decisions*; the design is
written with each recommendation and marks where each decision applies.

## What upstream offers at `v1.11.0`

### The checks

- `is_rekordbox_running()` (`crates/rbl-db/src/lib.rs:218`): a process named
  `rekordbox` or `rekordboxagent`, or their `.exe` names, compared
  lowercased (`lib.rs:242-248`).
- `is_rekordbox_app_running()` (`lib.rs:229`): the app alone. Its comment
  (`lib.rs:221-228`) cites an observation that rekordbox rewrote a stick
  within a minute, while its agent, "which keeps running after rekordbox is
  closed", changed nothing; and it adds: "The library itself still waits for
  the agent too ([`is_rekordbox_running`]): it syncs the library with the
  cloud."
- Both are public and go through `process_running` (`lib.rs:233`, private):
  `sysinfo` 0.32 with only its `system` feature (`crates/rbl-db/Cargo.toml`),
  one process list with no details, every name lowercased. `sysinfo` lists
  processes on macOS, Windows and Linux. Neither app runs on Linux, so both
  answer false there (a Windows build of rekordbox run through a
  compatibility layer would show its `.exe` name and be found).

### Where they apply

- `write_refusal_reason(is_real_install, test_mode, rekordbox_running)`
  (`lib.rs:255`) gives no reason for anything but the installed library
  (`lib.rs:264`). Its comment: a fixture "is a different file that rekordbox
  has never heard of, so refusing to write it while rekordbox runs protects
  nothing and makes the write tests impossible to run on a machine where
  rekordbox is open". For the installed library: "rekordbox is running. Quit
  it before making changes." (`lib.rs:270`).
- `Library::open` in `ReadWrite` asks it, with `is_rekordbox_running()`,
  app and agent (`lib.rs:290`).
- The writer asks again before every transaction, because "rekordbox can be
  launched between one edit and the next" (`crates/rbl-db/src/write.rs:5752`,
  `prepare`), for the installed library only.
- Upstream's app uses the app-only check for USB sticks
  (`src-tauri/src/device_library.rs:321`, `src-tauri/src/commands.rs:2211`)
  and app and agent for the library.

### The override

`RBX_DISABLE_READ_ONLY` (`lib.rs:40`), set when the app is launched, lets
`enable_unsafe_writes()` (`lib.rs:50`) arm a process-wide flag for the
session. The app calls it from one click on its read-only indicator
(`src-tauri/src/commands.rs:88-98`, "requires both an environment opt-in and
an explicit gesture in the UI"), with no confirm. The flag lifts the refusal
at open only: `prepare` (`write.rs:5752`) does not read it.

### What upstream does not check

- Whether rbxport itself is running: no such function.
- Which process has a file open: nothing.
- SQLite companions beside a library: nothing. The SDK's `not_at_rest`
  listing is the SDK's own rule.

### Two facts the design uses

- **rekordbox's `master.db` is in WAL mode**, and the mode is kept in the
  file (`crates/rbl-db/src/new_library.rs:293-297`). A copy of it is in WAL
  mode too, so while any connection has it open its `-wal` and `-shm` are
  beside it. A database in a rollback-journal mode shows a `-journal` only
  while a write is under way.
- **rbxport's process name.** The app's `productName` is `rbxport`
  (`src-tauri/tauri.conf.json:3`), its Cargo package is `rbxport`
  (`src-tauri/Cargo.toml:2`) and no `mainBinaryName` is set, so its process
  is `rbxport` (`rbxport.exe` on Windows) in each bundle it builds (`app`,
  `dmg`, `nsis`, `appimage`, `deb`). The macOS process name is not written
  in the code: W1's PR asks the operator to confirm it once (`ps -o comm=`
  with rbxport open).

### What the SDK can use

| Upstream | Use |
|---|---|
| `is_rekordbox_app_running()` | **Yes, as it is**: public, stateless. Tier 2's rekordbox check wraps it. |
| `is_rekordbox_running()` (app and agent) | Possible; not recommended (decision 3). |
| `write_refusal_reason` | No: it gives no reason for a copy, which is all the SDK writes. |
| `enable_unsafe_writes` / `RBX_DISABLE_READ_ONLY` | No: process-wide, armed by the environment, and it lifts nothing for a copy. The SDK neither reads nor sets it. |
| An rbxport check | Upstream has none. The SDK's own, on the same `sysinfo` (already in `Cargo.lock` at 0.32.1 through `rbl-db`). |

## Where the SDK stands

- `library_in_use` (`crates/rbx-sdk/src/library/in_use.rs:89`) lists the
  folder once: SQLite's `-wal`, `-shm` and `-journal` of any database
  (`in_use_name`, `in_use.rs:40-47`) and rekordbox's working files
  (`LIBRARY_FILES`, `in_use.rs:23-28`, and `master.backup*.db`). Nothing is
  opened or stat'ed.
- The edits' guard (`library/edit/target.rs:51-77`) runs the same listing
  (`in_use_names`) first and refuses `not_at_rest` (`target.rs:56-64`); then
  the stats, and the installed library (`target_unsafe`,
  `open::refuse_installed`, `library/open.rs:129`; the installed paths are
  rekordbox's configured `master.db` and the agent's `options.json`
  `db-path`, `open.rs:46-59`). Each edit maps it to its own reason
  (`edit/add.rs:184`, `edit/track_edit.rs:187`, `edit/delete.rs:192`).
- Each opens upstream's `Writer` on the copy with `is_real_install: false`
  (`add.rs:898`, `track_edit.rs:482`, `delete.rs:303`), so upstream's
  running check never fires for it.
- Each read-back lists the folder again and fails (`library_changed: true`)
  on any companion left (`add.rs:980`, `track_edit.rs:558`,
  `delete.rs:455`).
- `check_library` reports the listing, taken twice, as `in_use`;
  `at_rest_and_intact` needs it empty (`library/check.rs:119-121`).
- Off unix the guard refuses every target, since hard links cannot be counted
  (`target.rs:94-100`): the SDK writes on Linux and macOS only.

**The mirror rule.** The SDK offers what upstream's crates offer, by calling
them (`edit-delete-tracks.md`, *The rules this round follows*). These checks
are not a mirrored feature but **SDK safety policy**, as the in-use listing
already is (`docs/library.md`, *In use*). So: wrap upstream where it has the
check (`is_rekordbox_app_running`, and its `sysinfo`), and keep the SDK's own
additions small and documented as the SDK's (the rbxport check, the split of
the listing, the option).

## Design

### One read, two tiers: `write_checks`

`write_checks(master_db) -> Result<WriteChecks, LibraryError>`, feature
`rekordbox`, a read: one listing of the folder (the same `in_use_names`),
split in two, and the process check.

| Field | Tier | What it says |
|---|---|---|
| `open_files` | 1 | SQLite companions in the folder (`-wal`, `-shm`, `-journal`, of any database), sorted: something has a database here open, or stopped without closing it |
| `library_files` | 1 | rekordbox's working files (`masterPlaylists6.xml`, `automixPlaylist6.xml`, `networkAnalyze6.db`, `networkRecommend.db`, `master.backup*.db`), sorted: the folder is a rekordbox library folder (or all of one copied), not a copy of `master.db` |
| `apps_running` | 2 | rekordbox (the app) or rbxport running on this machine |

`library_in_use` is unchanged: its `files` are `open_files` and
`library_files` together (a test pins it). A folder that cannot be listed is
`not_found` or `unreadable`, as for `library_in_use`.

### Tier 1: signs the file is open

- **The signs**: `open_files`. For the libraries the SDK writes, copies of
  rekordbox's WAL-mode database, any open connection shows them: rekordbox,
  rbxport, an SQL client, a script.
- **Default**: refused, `not_at_rest`, as today.
- **The override covers `open_files` only** (decision 2). `library_files`
  stay a refusal with or without it: they do not say that a file is open,
  they say the folder is rekordbox's own, and the SDK writes only copies.
  The way past them is a copy of `master.db` (and its `share`, for an add)
  in a folder of its own.

### Tier 2: rekordbox or rbxport running

- `apps_running()`: rekordbox through upstream's `is_rekordbox_app_running()`;
  rbxport through the SDK's own scan with the same `sysinfo` call, matching
  `rbxport` and `rbxport.exe` exactly, lowercased (`rbxport-helper` is not
  rbxport). The rbxport check is the SDK's own code because upstream has
  none, and the docs say so.
- **The app, not the agent** (decision 3). The agent keeps running after
  rekordbox quits (`lib.rs:221-228`), so counting it would refuse almost
  every write on a machine with rekordbox installed and make the override
  routine. The library the agent syncs is the one rekordbox is set to use,
  which the SDK already refuses as the installed library (`target_unsafe`;
  `detect_installed` reads the agent's `options.json`, `open.rs:46-59`).
- **Every OS, no `cfg(target_os)` branch.** `sysinfo` works everywhere; on
  Linux the check finds nothing unless a process has one of those names, and
  that is how the same code is tested on Linux (*Slices*, W1).
- **The catch.** A running program does not say which library it has open.
  Refusing on tier 2 alone refuses writes to every copy while rekordbox is
  open on that machine, which is why upstream limits its check to the
  installed library. Recommended (decision 1): refuse anyway, with the same
  override and question as tier 1. The operator asked for the check; a
  rekordbox or rbxport on the same machine is the likeliest program to have
  a library open that a write then collides with; a false refusal costs one
  flag and one key; and without decision 6 the SDK cannot tell which library
  a program holds.
- **The SDK's own tests never meet the real check.** The internal entries
  (`add_with`, `edit_with`, `delete_with`) take the process check as they
  take the installed paths today, so a test names the programs it wants, and
  a test machine with rekordbox open passes the suite. One Linux test runs
  the real check (W1).

### The override in the SDK: `allow_in_use`

- A field on `AddTrackOptions`, `EditTrackOptions` and `DeleteTracksOptions`,
  `false` by default, shown by their `Debug`.
- With it, `open_files` and `apps_running` do not refuse: the write goes on,
  and the outcome's `allowed_in_use` records what was found.
- It never lifts read-only mode (refused before the option is read; the
  option is not access), `library_files`, `target_unsafe`, `share_missing`
  or any other reason.
- The SDK never prompts and never prints. The caller decides, or asks its
  user (rb).

### Order inside a write call

1. `access` is read-only: `read_only_mode`. Unchanged, the first statement.
2. The target guard: the listing first, as today.
   - `library_files`: `not_at_rest`, whatever the option.
   - `open_files` without the option: `not_at_rest`, as today.
   - Then the stats and the installed library: `target_unsafe`.
3. Tier 2: `apps_running` without the option: `app_running`, a new reason,
   with the message "rekordbox is running on this machine and may have this
   library open: quit it, or allow the write (allow_in_use)" (rbxport
   likewise; both named when both run).
4. The call's own steps, unchanged.

- **The add checks again** (steps 2 and 3, same rules) just before upstream's
  writer opens (its step 7): its analysis (step 6) can take seconds after
  the first check. This follows upstream, which checks before every
  transaction. An edit and a delete open the writer right after step 2 and
  check once.
- **The read-back** lists the folder as today. Without the option, any
  companion is a failure (`library_changed: true`), as today. With it,
  companions are recorded, not a failure: a program that holds the file keeps
  its `-wal` and `-shm` after the SDK's writer closes. Library files are
  still a failure. `quick_check` and the read-back of the rows run unchanged.
- The `not_at_rest` message with the option names the library files and says
  the option does not cover them.

### What a write with the override risks

The docs say this where the option is described, and rb's warning says it in
short:

- A program that has the library open may hold its own state and write over
  the change later, or fail on it.
- SQLite's locks still hold. A program in the middle of a write makes
  upstream's write fail with SQLite's "database is locked" (upstream sets no
  busy timeout). The outcome is `failed`; the SDK cannot tell whether
  upstream's transaction began, so it says `library_changed: true`, as it
  does today for any unexpected error from upstream's call.
- The read-back's private copy includes the `-wal` (`docs/library.md`, *The
  copy rule*), so it sees the committed change. A copy taken while the other
  program writes may be torn, which fails the read-back (`failed`,
  `library_changed: true`): discard the copy.

### The outcome

`allowed_in_use: Option<WriteChecks>` on `Added`, `Edited` and `Deleted`:
`null` unless the call had `allow_in_use` and a check found something (at
step 2 or 3, at the add's second check, or in the read-back's listing; the
lists merged, sorted, each name and program once). Refusals gain no field:
the reason (`not_at_rest`, `app_running`) and the message, as today. A caller
that wants the lists calls `write_checks`.

### The library check

`LibraryCheck.apps_running`: the programs `apps_running()` found, always
present, `[]` for none (decision 5). `at_rest_and_intact` is unchanged: it
says whether the file is at rest and intact, and a program running elsewhere
on the machine does not change that. The docs say that a write is refused
while `apps_running` is not empty, unless allowed.

### Types and functions

```rust
// library/model.rs (feature `rekordbox`)
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum RunningApp {
    /// The rekordbox app (upstream's `is_rekordbox_app_running`).
    Rekordbox,
    /// rbxport's app (the SDK's own check).
    Rbxport,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WriteChecks {
    pub open_files: Vec<String>,
    pub library_files: Vec<String>,
    pub apps_running: Vec<RunningApp>,
}

impl WriteChecks {
    /// Nothing found.
    pub fn is_clear(&self) -> bool;
    /// Something found, and `allow_in_use` covers all of it: no library files.
    pub fn is_allowable(&self) -> bool;
}

pub fn write_checks(master_db: &Path) -> Result<WriteChecks, LibraryError>;
pub fn apps_running() -> Vec<RunningApp>;

// LibraryCheck gains:
pub apps_running: Vec<RunningApp>,

// library/edit/model.rs: AddTrackOptions, EditTrackOptions, DeleteTracksOptions gain
pub allow_in_use: bool,
// Added, Edited, Deleted gain
pub allowed_in_use: Option<WriteChecks>,
// AddRefusalReason, EditRefusalReason, DeleteRefusalReason gain
AppRunning, // "app_running"
```

### JSON and the version

- Library surface: `apps_running` (array of strings) in the library check,
  and `WriteChecks` (`{ open_files, library_files, apps_running }`), a new
  type. Additive: `LIBRARY_SCHEMA_VERSION` stays 1.
- Edit surface: `allowed_in_use` (object or `null`) on `added`, `edited` and
  `deleted`, and the reason `app_running`. Additive: `EDIT_SCHEMA_VERSION`
  stays 1 (`json-shape.md`, *Versioning rule*).
- Rust API: the new fields break a struct literal without `..`. rb builds
  its edit and delete options as such literals (rb-cli
  `src/library/edit.rs:432`, `src/library/delete.rs:91`), and its tests build
  outcomes and checks the same way; W2 adds the fields. The release is the
  cycle's minor bump.

### rb: `--allow-in-use`

#### Which commands

| Command | In scope |
|---|---|
| `rb library add` (with paths, `-i`, `--write-key-tag`) | Yes |
| `rb library edit` (`--set`, `--from-json`, `--local-path`, `-i`) | Yes |
| `rb library delete` | Yes |
| `rb library add --dry-run` (I1) | It writes nothing, so nothing is refused; the preview shows what `write_checks` found as a note |
| `rb tags write-key` | **No.** It writes an audio file, not the database, through upstream's key writer: a new file beside the original, renamed over it (`docs/tags.md`, *The key tag*). No database, no companions; a program reading the file keeps the one it opened. The key-tag writes of `add` and `edit --write-key-tag` follow the library write and are not checked themselves either. |
| `rb library check` and the other reads | Report only (*rb library check*) |

#### What happens

| `write_checks` found | No flag | `--allow-in-use`, terminal | `--allow-in-use --no-input` | `--allow-in-use`, no terminal |
|---|---|---|---|---|
| Nothing | Written | Written; no warning, no question | Written | Written |
| Only what the override covers | The SDK refuses (`not_at_rest` or `app_running`), exit 1, plus rb's hint | The warning, then `Write to <db> anyway? [y/N]`: `y` writes; any other key, exit 1, `rb: nothing written` | The warning, then written | Exit 2, naming the cause and `--no-input`; nothing written |
| Library files | The SDK refuses `not_at_rest`, exit 1 | No question: the SDK refuses `not_at_rest`, exit 1, with rb's hint to make a copy | The same | The same |

"No terminal" is I0's `Session::why_not_interactive` (`src/term/mod.rs`) for
any cause but `--no-input`: stdin, stdout or stderr not a terminal, or
`TERM=dumb`. So `rb library edit --allow-in-use --json > out.jsonl` and
`--from-json -` need `--no-input`: stdout, or stdin, is not a terminal.

In order:

1. **The read-only gate**, unchanged, first (`src/main.rs`).
   `--allow-in-use` never lifts it: `--read-only --allow-in-use --no-input`
   is exit 2 before the folder is listed.
2. The command's own usage checks; `delete`'s `--yes`, which the in-use
   question never replaces.
3. With `--allow-in-use`: `write_checks(<db>)` once, before the first write
   (with `-i`, before the preview or before the screen changes). Clear: the
   run goes on as without the flag. Allowable: the warning on stderr, then
   the question, or `--no-input`. Library files: the run goes on without
   the option, so the SDK refuses.
4. The run as without the flag, with `allow_in_use: true` on every SDK call,
   only after a `y` or with `--no-input`.
5. **The yes covers what it was shown.** Each outcome's `allowed_in_use` is
   compared with what the warning listed. Anything new (a file or a program
   the warning did not show) stops the run after that line, as a refusal
   about the copy stops it: `rb: stopped: <what> appeared after the question;
   N more not tried`, exit 1. The write that saw it is made and recorded in
   its line. A delete is one call, so nothing comes after it.

#### `--no-input` instead of a new `--no-interaction`

Recommended (decision 4):

- **It exists** (I0: global, anywhere on the line, `src/term/args.rs`) and
  means "never ask anything", which is what the operator's
  `--no-interaction` asks for. A second flag with the same meaning invites a
  script that passes one and not the other.
- **One rule**: under `--no-input` rb never waits for a key. Where the answer
  is on the command line (`--allow-in-use`), rb uses it; where there is none
  (`-i`), the run is exit 2, as today. Its help changes from "a command given
  -i exits 2 instead of prompting" to name both.
- **Not `--yes`**: on `delete`, `--yes` already confirms the removal, and one
  flag would answer two questions.
- **Not `--force`** for the override: it names no cause, and rb's other
  refusals (a link, the installed library, read-only mode) are not lifted.

**The prompt rule moves.** cli-crud's Part 3 says "Without `-i` nothing
prompts, ever". With this plan: nothing prompts without `-i` or
`--allow-in-use`. A script still never waits on a key: without terminals the
run is exit 2, and `--no-input` is its yes. W2 amends cli-crud.md.

#### With `-i`

- `add -i --allow-in-use`: the in-use question first, then I1's preview and
  `Add N file(s) to <library>? [y/N]`. `add -i --no-input` stays exit 2 (I0).
- `edit -i --allow-in-use`: the in-use question before the screen changes.
  The form's check again before the write (I2b) runs `write_checks` too, and
  anything new is refused there.
- `-i` without the flag: `write_checks` before the preview or the screen.
  Anything found stops the run there (exit 1, with the reason and the hint)
  instead of a form that ends in a refusal. A convenience: the SDK still
  refuses at the write.

#### Messages (stderr)

```
rb: warning: /work/library/master.db looks in use:
rb:   beside it: master.db-shm, master.db-wal (a program has it open, or one stopped without closing it)
rb:   running on this machine: rekordbox (it may have this library open)
rb:   a program that has the library open may write over this change, or fail on it; keep a copy to go back
rb:   to see which program has the file open: lsof /work/library/master.db
Write to /work/library/master.db anyway? [y/N]
```

The `beside it` and `lsof` lines only when files were found; the `running`
line only when a program was. Without the flag, after a refusal the override
covers, one hint: `rb: if nothing has it open, --allow-in-use writes anyway
after a warning`. After a refusal for library files: `rb: --allow-in-use does
not cover rekordbox's library files: copy master.db into a folder of its
own`. With `--json`, the warning and the question stay on stderr; stdout
carries the SDK's outcomes, with `allowed_in_use`.

#### Exit codes

- **1**: the question answered with anything but `y` (`rb: nothing written`,
  as I0's add confirm); an in-use refusal, as today; a stop because something
  new appeared.
- **2**: `--allow-in-use` with no terminal and no `--no-input`, before
  anything is written (the message names the stream and `--no-input`).

#### `rb library check`

Text gains `apps running: rekordbox` (or `none`); JSON is the SDK's line, with
`apps_running`. The exit code stays the verdict.

### A library synced from the machine rekordbox runs on

When rekordbox runs on another machine and the library reaches this one
through a sync:

- Tier 2 finds nothing here: it sees this machine only.
- Tier 1 sees the other machine's `-wal` and `-shm` only if the sync carries
  them, and only as of the last sync. A sync that leaves them out shows a
  library in use as one at rest. A sync's own temporary files are not in the
  listing.
- What protects such a library is **read-only mode** (the gate before any of
  this) and **writing only to copies**: the installed library is refused
  (`target_unsafe`), and a folder that holds rekordbox's library files is
  refused even with the override (decision 2). To change the synced library:
  copy `master.db` into a folder of its own, edit the copy, and install it by
  hand on the machine rekordbox runs on, with rekordbox closed.
- So the checks are a net for programs on the machine that writes. They do
  not replace the copy rule, and the docs say so. With decision 2 (b),
  `--allow-in-use` would write into a synced library folder, and the sync
  would carry the change to a machine where rekordbox may have it open: the
  main reason to recommend (a).

### What the checks cannot see

- An open on another machine, unless its companions show here.
- An idle connection to a database in a rollback-journal mode.
- A program the OS hides from this user (on Linux, `/proc` mounted with
  `hidepid`), or one renamed.
- A program that starts after the last check: the SDK checks before it
  writes and lists after; rb stops when an outcome shows something new.

---

## Slices

Each slice runs targeted checks and lists them in its PR
(`docs/releasing.md`, *Development cycles*); the cycle's end runs the full
gates once.

### W1: the SDK's write checks

Branch `feat/write-checks` (rbx-sdk). Agent: **`builder-deep`**: it changes
the guard and the read-back of every write; a mistake lets a write through or
breaks every write. Merges into `main` in the current cycle. Starts once
decisions 1 to 5 are taken.

| Path | Content |
|---|---|
| `crates/rbx-sdk/Cargo.toml`, `Cargo.lock` | `sysinfo = { version = "0.32", default-features = false, features = ["system"], optional = true }`, upstream's own line, in `rekordbox` as `dep:sysinfo`. The lock gains no package. A comment: the version follows `rbl-db`'s (a bump that moves upstream's shows two in `cargo tree -d`). |
| `scripts/check-default-tree.sh` | `sysinfo` among the crates the default tree must not hold. |
| `src/library/in_use.rs` | The listing split into the two lists; `write_checks`. `library_in_use` unchanged. |
| `src/library/apps.rs` (new) | `apps_running()`: upstream's `is_rekordbox_app_running()` and the SDK's rbxport scan, the name rule; comments say which part is upstream's and which the SDK's. |
| `src/library/model.rs` | `RunningApp`, `WriteChecks`, `LibraryCheck.apps_running`. |
| `src/library/check.rs` | `apps_running` filled; the verdict unchanged. |
| `src/library/mod.rs`, `src/lib.rs` | Re-exports; the crate docs name the checks. |
| `src/library/edit/target.rs` | The guard takes the option and the process check, refuses by the order above, and returns what it allowed. |
| `src/library/edit/{add,track_edit,delete}.rs` | The option threaded through; `app_running`; the add's second check before its writer; the read-back's listing with the option; `allowed_in_use` filled. The `*_with` entries take the process check. |
| `src/library/edit/model.rs` | The option (three structs, their `Default` and `Debug`), `allowed_in_use` (three), `app_running` (three enums, `as_str`, the names tests). |
| `Makefile` | The new test files in the `write` test line. |
| `docs/library-edits.md` | *The target* becomes *The target and the write checks*: the two tiers, the override and what it never lifts, the order, the add's second check, the read-back, the risks, what the checks cannot see, the synced-library paragraph, and which parts are upstream's. |
| `docs/library.md` | *Library check*: `apps_running`; a section *Write checks* for `write_checks` and `apps_running()`. |
| `docs/json-shape.md` | The fields, the type, the reason; the versioning note. |
| `docs/access.md` | One line: the override is not access; read-only refuses first. |
| `README.md` | The API list. |

Tests:

- **Unit** (`in_use.rs`): each name to its list; the two lists together equal
  `library_in_use`'s `files`. (`apps.rs`): `rbxport` and `RBXPORT.EXE` match;
  `rbxport-helper` and `xrbxport` do not.
- **`tests/write_checks.rs`** (new; `write`; generated fixtures copied to
  temp folders), for each of add, edit and delete:
  - `-wal` and `-shm` beside the copy: without the option `not_at_rest`,
    nothing written (bytes and mtime); with it, written, read back,
    `allowed_in_use.open_files` the two names.
  - `masterPlaylists6.xml` beside it: `not_at_rest` with and without the
    option.
  - A program running (the injected check): `app_running` without the
    option; with it, written, `apps_running` recorded.
  - With the option: read-only mode is `read_only_mode`; a symlink is
    `target_unsafe`.
  - **A real held connection**: a `test-support` helper opens the copy
    through upstream's `Library::open` (as `testing/library.rs` does; the
    copy in WAL mode, as rekordbox's is) and keeps it. Without the option,
    refused; with it, written, and the held connection then reads the new
    value. The helper holding a write transaction instead: `failed`,
    upstream's locked error, `library_changed: true`.
  - The add: a companion that appears between its first check and its writer
    (a test hook between the steps, as `check.rs`'s `check_with` has) is
    caught by the second check: refused, nothing written.
  - The read-back with the option: the held connection's companions are
    recorded, not a failure.
- **`tests/write_checks_apps.rs`** (new; linux): a copy of a harmless system
  binary that waits (such as `sleep`), named `rbxport` and then `rekordbox`
  in a temp folder and started: `apps_running()` holds it while it runs. The
  test asserts only presence, so a machine where either really runs cannot
  fail it.
- `tests/library_check.rs`: `apps_running` present; the verdict unchanged
  with a program running.
- The `*_no_events.rs` tests: refusals for `app_running`, and for
  `not_at_rest` with the option, raise no write event.
- Schema: `schema_edit.rs` gains an `edited` line with `allowed_in_use` and a
  `refused` line with `app_running`; `schema_library.rs` gains
  `apps_running` and a `WriteChecks` line. The versions stay.
- Every existing write test passes no running program through the internal
  entries.

Checks: fmt; clippy for the `rekordbox` and the `write` builds;
`scripts/check-default-tree.sh` (and its negative case by hand once);
`RBXPORT_TEST=1 cargo test --locked -p rbx-sdk --features
rbx-sdk/rekordbox,rbx-sdk/test-support,rbx-sdk/write --lib --test
write_checks --test write_checks_apps --test edit_add --test edit_track
--test edit_delete --test edit_add_no_events --test edit_track_no_events
--test edit_delete_no_events --test library_check --test schema_edit --test
schema_library`; `scripts/check-write-surface.py`; `scripts/check-write-api.sh`
(no new write function, so unchanged). The PR reports how long one
`apps_running()` takes on Linux, and asks the operator to confirm rbxport's
process name on macOS.

### W2: rb's `--allow-in-use`

Branch `feat/cli-crud-write-checks` (rb-cli), a PR into rb's SDK cycle
branch `chore/rbx-sdk-v<next>`, the SDK pinned by `rev` at or after W1's
merge. Agent: `builder`. After I0 (`Session`, `--no-input`, `confirm`, the
pty harness), I1 (both change `add.rs`'s entry) and W1. Beside I2a (disjoint
paths). Before I2b and I3, whose `-i` entries call W2's check.

Owns: `src/library/in_use.rs` (new: the `write_checks` call, the decision as
a pure function, the warning, the question through I0's `confirm`, the
check for anything new); `src/library/args.rs` (`--allow-in-use` on
`AddArgs`, `EditArgs`, `DeleteArgs`); the entries of
`src/library/{add,edit,delete}.rs` (the step before the run, the option, the
stop); `src/library/render_check.rs`; `src/term/args.rs` (`--no-input`'s
help); README (*Usage* of `add`, `edit`, `delete` and `check`, *Interactive
use*, the global flags, the exit tables); the docs in `src/exit.rs`;
`docs/plans/cli-crud.md` (W1 in *SDK items*, W2 in *Slices* and *Order*,
the prompt rule); `tests/library_write_checks_cli.rs` and
`tests/library_write_checks_pty.rs` (new); the fake SDK outcomes and checks
in the existing tests gain the new fields.

Tests:

- **Unit**: the decision over what was found (clear, allowable, library
  files) × the flag × the session (interactive, or each cause) ×
  `--no-input`: write, ask, exit 2, or leave the refusal to the SDK. The
  warning's lines; both hints; the check for anything new (a new file, a new
  program, nothing new).
- **With fake SDK calls**: `allow_in_use` is true only after a `y` or with
  `--no-input`, on every call of the run; a run stops after an outcome with
  something new; `delete` asks only once `--yes` has passed.
- **On a pty** (linux), a fixture copy with a `-wal` placed beside it: the
  warning and the question; `y` writes (`rb library track` reads it back);
  `n`, Enter, Esc and Ctrl-C write nothing (inotify on the copy's folder)
  and give the terminal back; `--no-input`: the warning, no question,
  written; stdout piped without `--no-input`: exit 2, nothing written;
  `--read-only`: exit 2 by the gate, no warning; `add -i --allow-in-use`:
  the in-use question, then the add's; `edit --from-json -` with
  `--allow-in-use`: exit 2 without `--no-input`.
- **Tier 2 end to end** (linux): a process started as `rbxport` (as in W1's
  test): refused `app_running` without the flag; with
  `--allow-in-use --no-input`, written, and the `--json` line holds
  `allowed_in_use.apps_running`.
- `rb library check` with a fake check: the apps line in text and JSON.

Checks: fmt; clippy; `RBXPORT_TEST=1 cargo test --locked --bin rb in_use`;
`--test library_write_checks_cli --test library_write_checks_pty --test
library_add_cli --test library_edit_cli --test library_edit_json_cli --test
library_delete_cli --test library_check_cli --test read_only_cli --test
no_write_api`; `scripts/check-write-surface.py`.

### W3 (optional): which program has the file open

Only if decision 6 is (b) or (c). Branch `feat/write-checks-holders`
(rbx-sdk), after W1. Release B does not wait for it.

- `WriteChecks.holders: Vec<Holder>` (`pid`, `name`; additive), filled only
  when `open_files` is not empty, which bounds the cost to the case that
  needs it.
- **Linux**: for each `/proc/<pid>/fd/*` this user may read, `fs::metadata`
  (which follows the link to the open file) compared by device and inode
  with `master_db` and its `-wal`; the name from `/proc/<pid>/comm`. The
  standard library only.
- **macOS** (decision 6 (c)): the `libproc` crate (the process's open files,
  each file's path; the operator's dependency check allows `cargo:libproc`),
  or `lsof -F pc -- <path>`, which macOS ships (no crate; slower; its output
  parsed). The merge gate runs on Linux, so the macOS half is checked by
  hand on a Mac.
- Messages: "held by sqlitebrowser (pid 4121)"; with none found, "no
  program of this user on this machine has it open: the companions may be
  left by a program that stopped, or come from another machine", never
  "nothing has it open".
- Tier 2 can then say whether a running rekordbox or rbxport holds this
  library.
- Tests: a child process that holds the copy open is named; after it closes
  the file, it is not.

### Release B

W1 merges into the SDK's `main` in this cycle. The SDK's version PR at the
cycle's end carries S1 to S3 and W1 (and W3, when built): the cycle's one
full SDK gate, then the tag. W2 lands on rb's cycle branch with I2b and I3;
release B moves the pin to the tag and runs rb's `make check` once
(cli-crud.md, *Release B*).

## Order

```
rb:   I0 ─┬─> I1 ──┬─> W2 ─┬─> I2b ─> I3 ─> release B
          └─> I2a ─┼───────┘
SDK:  W1 ──────────┘
      W1 ─> W3 (optional)
SDK:  S1 to S3 (merged) + W1 (+ W3) ─> version PR, tag ─> release B
```

- **W1 first**: W2 needs its API. It can start once decisions 1 to 5 are
  taken: S1 to S3 are merged, and W1 touches none of their files.
- **W2 after I1, beside I2a.** I2a is the larger piece, so I2b is not
  expected to wait for W2.
- **I2b and I3 after W2**: their `-i` entries call W2's check before the
  screen changes or `fzf` runs.
- **W3 only if chosen**; it does not hold the release.

## For the critic

`builder-deep`: W1 (the guard and the read-back of every write).

Risks to look at:

1. **The override must not reach past in-use evidence.** Read-only mode,
   `library_files`, `target_unsafe`, `share_missing` and every other reason
   refuse with the option exactly as without it; a test per reason.
2. **The read-back with the option.** Only the companion check changes, and
   only with the option; `quick_check` and the row read-back run unchanged on
   a copy that includes the `-wal`.
3. **The yes covers the run.** rb stops on anything new, but the write that
   saw it is made. Upstream's own override is wider: one click for the
   session.
4. **Cost.** Two process scans per call (upstream's and the SDK's), and a
   second check in the add. A batch edit pays it per field and track. The
   PR measures it; one scan for both names would need upstream to expose its
   name rule.
5. **Process names.** rbxport's macOS name is not in the code (W1 asks).
   The match is exact. Linux truncates names at 15 characters, which these
   names fit.
6. **False refusals on a machine running rekordbox** (decision 1): every
   write to a copy there needs the override.
7. **False confidence on a synced library** (*A library synced from the
   machine rekordbox runs on*): the docs must say what the checks cannot
   see.
8. **`--no-input` now also answers the in-use question** (decision 4). A
   script that passes `--no-input` writes only if it also passes
   `--allow-in-use`.
9. **A test machine with rekordbox open.** The SDK's tests inject the
   process check; rb's tests that write run on Linux.
10. **Words.** "looks in use", "may have this library open": no message
    claims more than a listing and a process list can show.

## Follow-ups (not this plan)

- Naming the program that has the file open (W3), and its macOS half, if
  decision 6 defers them.
- A busy timeout for a write with the override, should upstream let a
  caller set one on its connection.
- If upstream adds an rbxport check or makes its name rule public, the SDK
  wraps it and drops its own.

## Open decisions

1. **Tier 2 on its own.**
   (a) Refuse, with the same override and question as tier 1.
   (b) Warn only; never refuse on tier 2 alone.
   (c) Refuse only together with tier-1 evidence; otherwise warn.
   **Recommended: (a).** It is what the operator asked for; a false refusal
   costs one flag and one key, and the SDK cannot tell which library a
   program holds.
2. **What the override covers in tier 1.**
   (a) SQLite companions only; rekordbox's library files stay a refusal.
   (b) The whole listing, library files included.
   **Recommended: (a).** The library files say "not a copy", not "open", and
   (b) would let rb write into a synced library folder.
3. **Which rekordbox process counts in tier 2.**
   (a) The app only (`is_rekordbox_app_running`).
   (b) App and agent (`is_rekordbox_running`, upstream's library rule).
   **Recommended: (a).** The agent keeps running after rekordbox quits, and
   the library it syncs is already refused as the installed one.
4. **The flags' names.**
   (a) `--allow-in-use`, with `--no-input` skipping the question.
   (b) `--allow-in-use`, with `--yes` skipping it (`--no-input` stays exit 2).
   (c) A new `--no-interaction`, as the operator wrote it (or `--force` for
   the override).
   **Recommended: (a).** `--no-input` already means "never ask"; `--yes`
   already confirms a delete's removal.
5. **Tier 2 in the library check.**
   (a) Reported (`apps_running`), verdict unchanged.
   (b) Reported, and the verdict false while a program runs.
   (c) Not reported.
   **Recommended: (a).** The verdict is about the file; the field tells a
   head why a write would be refused.
6. **Naming the program that has the file open.**
   (a) Not now: rb's warning names `lsof <path>`; W3 is a follow-up.
   (b) Linux now (W3, standard library only), macOS later.
   (c) Linux and macOS now (macOS through `libproc` or `lsof`).
   **Recommended: (a).** Tier 1 already sees every open connection to a
   WAL-mode copy, the decision it leaves the user is the same, and the macOS
   half cannot run in the merge gate.
