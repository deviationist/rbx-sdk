# Write checks: two tiers before a write to a library

Status: proposed 2026-12-06; the operator's decisions recorded the same day
(*Decisions recorded*), none left open. Base branch: `main`. Slug:
`write-checks`. Ships in rb's release B (rb-cli `docs/plans/cli-crud.md`,
Part 3) with the SDK release that ends the current cycle (the one after
`v0.9.0`, which already holds the form reads S1 to S3, #57 and #58).
Builds on `add-track.md` and `edit-delete-tracks.md` (the target guard and
its `not_at_rest` listing) and `read-only.md` (`AccessMode`). Upstream is
read at the pinned tag, `v1.11.0`, and every upstream `file:line` below is
there. SDK `file:line`s are `main` at `46baac5`; rb-cli's are its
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

And on what the first tier looks at: "So the DB check does not care about
its surroundings other than the sidecar files, if they are present that
means that some has the DB open, or something got stuck and the sidecar
files are orhpaned, then the override must be used."

They also asked how upstream makes these checks and whether the SDK can use
them: *What upstream offers*.

Today `add_track`, `edit_track` and `delete_tracks` refuse a library whose
folder shows it in use (`not_at_rest`), with no way past, and they count
more than the database's sidecar files: any database's `-wal`, `-shm` or
`-journal` in the folder, and rekordbox's other library files. Nothing looks
at running programs: the SDK writes only copies, and upstream's running
check guards the installed library only, so it never fires for a copy.

## Goal

1. **Tier 1, the database's sidecar files (every OS).** `-wal`, `-shm` or
   `-journal` beside the `master.db` given: something has it open, or
   stopped without closing it and left them orphaned. Nothing else in the
   folder counts. By default a write is refused.
2. **Tier 2, rekordbox, its agent or rbxport running (every OS).** rekordbox
   and its agent through upstream's library rule, rbxport through the SDK's
   own check. By default a write is refused.
3. **The program that has the file open, named (Linux and macOS).** When
   either tier finds something, the SDK says which programs of this user on
   this machine have the database or its sidecar files open, with their
   pids.
4. **The override in the SDK**: `override_write_checks: bool` on the options
   of `add_track`, `edit_track` and `delete_tracks`, `false` by default.
   With it the SDK writes anyway and records what it found in the outcome.
   **The SDK never prompts.**
5. **The override in rb**: `--force` on `rb library add`, `edit` and
   `delete`. A warning that lists what was found, programs and pids
   included, then a y/N question that defaults to No. With
   `--no-interaction` as well: the warning, then the write. Without a
   terminal and without `--no-interaction`: exit 2, since rb cannot ask.
   **Read-only mode wins over all of it.**
6. **The library check** reports the programs running and, when the
   database is in use, the programs that hold it; its verdict is unchanged.
7. Docs and tests; the SDK release, then rb's release B.

## Non-goals

- **Lifting any other refusal.** `--force` and `override_write_checks` lift
  the two tiers and nothing else: read-only mode, `target_unsafe` (a link,
  hard links, the installed library), `share_missing`, every other reason,
  and `delete`'s `--yes` stay as they are.
- **A standing override.** No config key and no environment variable (unlike
  upstream's `RBX_DISABLE_READ_ONLY`): the option is per call, and rb's flag
  is per run. An override that stays set stops being a decision.
- **A holder as a refusal of its own.** A program found holding the file
  names what the tiers found; it refuses nothing by itself (decision 2: the
  sidecar files are the check).
- **Tag writes**: `rb tags write-key`, the SDK's `write_key` and `swap_key`
  (*Which commands*).
- **The dev tool's own source check** (`tools/rbx-addtrack/src/source.rs`)
  keeps its rules, rekordbox's library files included: it picks a clean base
  for test copies, a different job from a write's guard. The dev tool never
  sets the override.
- Any upstream change.

## Decisions recorded

Operator, 2026-12-06:

| # | Question | Decision |
|---|---|---|
| 1 | Tier 2 on its own | **Refuse**, with the same override and question as tier 1. Not a warning only, and not only together with tier-1 evidence. |
| 2 | What tier 1 looks at | **The database's SQLite sidecar files only** (`-wal`, `-shm`, `-journal`), in the operator's words above. rekordbox's other library files (`masterPlaylists6.xml`, `automixPlaylist6.xml`, `networkAnalyze6.db`, `networkRecommend.db`, `master.backup*.db`) are **dropped from the check**: they no longer refuse anything. Sidecar files present means a refusal, and the override is the way past, orphaned ones included. This changes the shared listing: `library_in_use`, `not_at_rest` in add, edit and delete, `check_library`'s in-use part, and the read-backs (*Tier 1*). |
| 3 | Which rekordbox process counts | **The app and its agent**: upstream's `is_rekordbox_running()`, its library rule. The operator's rule: "If the agent interacts with the DB then we need to check both app and agent." The evidence is below (*Decision 3: the evidence*). |
| 4 | The flags | **`--force`** overrides the write checks (tiers 1 and 2) and nothing else. **`--no-interaction`** skips the question. rb's I0 flag `--no-input` is being renamed to `--no-interaction`, so one flag means "never ask" everywhere. `delete`'s `--yes` stays separate. |
| 5 | Tier 2 in the library check | **Reported** (`apps_running`); the verdict `at_rest_and_intact` is unchanged. |
| 6 | Naming the program that has the file open | **Linux and macOS now**, in release B (slice W3). The warning names the program and its pid. |

### Decision 3: the evidence

Cited as found for the decision:

- **Upstream.** rekordbox's `CloudAgentAPI::Agent::start` deletes and
  rewrites the agent's `options.json` on every launch
  (`crates/rbl-db/src/locate.rs:12-16`, `docs/reference/library-location.md:57-61`,
  both `[OBS 7.2.11]`); that file holds the library's `db-path` and the
  wrapped passphrase `dp` (`lib.rs:167-172`). Upstream's rule that the
  library waits for the agent (`lib.rs:217-228`, "it syncs the library with
  the cloud") carries no source tag, unlike the observation before it: an
  assumption.
- **Public.** rekordbox's FAQ says the agent "keeps your Library up-to-date
  through Cloud Library Sync" while rekordbox is not running
  (https://rekordbox.com/en/support/faq/v6/). pyrekordbox issue #64 found the
  database key in the agent's own bundle.
- **Confidence: medium.** No source has seen the agent hold `master.db` open,
  or write it, after rekordbox quit.
- **Consequence.** On a Mac with rekordbox installed the agent runs nearly
  all the time (upstream: it "keeps running after rekordbox is closed",
  `lib.rs:224-225`), so writes there need `--force`. Linux is unaffected:
  neither runs there.
- **A way to relax it later.** A read-only test the operator can run on a
  Mac (`$LIB` is the library's folder):
  1. Quit rekordbox and check `pgrep -lx rekordboxAgent`.
  2. `ls -lT "$LIB"/master.db*`.
  3. `lsof` on `master.db` and its sidecar files.
  4. `sudo fs_usage -w -f filesys rekordboxAgent | grep -i master.db` for 10
     to 30 minutes, with Cloud Library Sync on and then off.

  If the agent never touches the file, a later change can count the app
  alone (`is_rekordbox_app_running()`, already public upstream).

### Chosen in this plan

Not operator decisions; each follows from one, and the operator may change
any before its slice starts.

| Question | Choice | Why |
|---|---|---|
| The SDK option's name | **`override_write_checks`**, and `overridden_checks` in the outcome; not `force`, not `allow_in_use` | In a library's options, `force` does not say what it forces, and a reader may take it to lift the installed-library or read-only refusals. `allow_in_use` fits tier 1 but not a program merely running. The plan calls the two tiers the write checks, and `--force` lifts exactly those; rb maps one to the other in one place. |
| Whose sidecar files | **The database's own**: the file name given plus `-wal`, `-shm`, `-journal`, compared ignoring case (as today's listing compares) | Decision 2: nothing in the surroundings counts, and another database's sidecar files are surroundings. |
| The read-backs | **Narrowed the same way** | They ask whether this database's writer closed cleanly; other files say nothing about that. They call the shared listing, so they follow it. |
| macOS holders | **`lsof`**, not the `libproc` crate (*Holders*) | No new crate and no build-time `bindgen`; a pure parser tested in the Linux gate. |
| Testing the macOS half | **A parser unit-tested in the Linux gate, one run on a Mac for W3's PR, and the macOS build check offered for rb-cli as its standing home** (*Holders*, W2, W3) | The merge gate runs on Linux. |

## Open decisions

None.

## What upstream offers at `v1.11.0`

### The checks

- `is_rekordbox_running()` (`crates/rbl-db/src/lib.rs:218`): a process named
  `rekordbox` or `rekordboxagent`, or their `.exe` names, compared
  lowercased (`lib.rs:242-248`).
- `is_rekordbox_app_running()` (`lib.rs:229`): the app alone, which upstream
  uses for USB sticks (its comment, `lib.rs:221-228`, cites rekordbox
  rewriting a stick within a minute while the agent changed nothing).
- Both are public and go through `process_running` (`lib.rs:233`, private):
  `sysinfo` 0.32 with only its `system` feature (`crates/rbl-db/Cargo.toml`),
  one process list with no details, every name lowercased. `sysinfo` lists
  processes on macOS, Windows and Linux. Neither program runs on Linux, so
  both answer false there (a Windows build of rekordbox run through a
  compatibility layer would show its `.exe` name and be found).

### Where they apply

- `write_refusal_reason(is_real_install, test_mode, rekordbox_running)`
  (`lib.rs:255`) gives no reason for anything but the installed library
  (`lib.rs:264`). Its comment: a fixture "is a different file that rekordbox
  has never heard of, so refusing to write it while rekordbox runs protects
  nothing and makes the write tests impossible to run on a machine where
  rekordbox is open". For the installed library: "rekordbox is running. Quit
  it before making changes." (`lib.rs:270`).
- `Library::open` in `ReadWrite` asks it with `is_rekordbox_running()`, app
  and agent (`lib.rs:290`).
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
- SQLite sidecar files beside a library: nothing. The SDK's `not_at_rest`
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

### What the SDK uses

| Upstream | Use |
|---|---|
| `is_rekordbox_running()` | **Yes, as it is** (decision 3): tier 2's rekordbox check. |
| `is_rekordbox_app_running()` | **Yes**, to name which one runs (*Tier 2*). |
| `write_refusal_reason` | No: it gives no reason for a copy, which is all the SDK writes. |
| `enable_unsafe_writes` / `RBX_DISABLE_READ_ONLY` | No: process-wide, armed by the environment, and it lifts nothing for a copy. The SDK neither reads nor sets it. |
| An rbxport check, an open-file check | Upstream has neither. The SDK's own: rbxport on the same `sysinfo` (already in `Cargo.lock` at 0.32.1 through `rbl-db`); holders through `/proc` and `lsof`. |

## Where the SDK stands

- `library_in_use` (`crates/rbx-sdk/src/library/in_use.rs:89`) lists the
  folder once and counts SQLite's `-wal`, `-shm` and `-journal` **of any
  database** (`in_use_name`, `in_use.rs:40-47`) and rekordbox's working
  files (`LIBRARY_FILES`, `in_use.rs:23-28`, and `master.backup*.db`).
  Nothing is opened or stat'ed.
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
- Each read-back lists the folder again through the same listing and fails
  (`library_changed: true`) on any name it finds (`add.rs:980`,
  `track_edit.rs:558`, `delete.rs:455`).
- `check_library` reports the listing, taken twice, as `in_use`;
  `at_rest_and_intact` needs it empty (`library/check.rs:119-121`).
- Off unix the guard refuses every target, since hard links cannot be counted
  (`target.rs:94-100`): the SDK writes on Linux and macOS only.

**The mirror rule.** The SDK offers what upstream's crates offer, by calling
them (`edit-delete-tracks.md`, *The rules this round follows*). These checks
are not a mirrored feature but **SDK safety policy**, as the in-use listing
already is (`docs/library.md`, *In use*). So: wrap upstream where it has the
check (`is_rekordbox_running`, `is_rekordbox_app_running`, and its
`sysinfo`), and keep the SDK's own additions small and documented as the
SDK's (the rbxport check, the holders, the option).

## Design

### One read: `write_checks`

`write_checks(master_db) -> Result<WriteChecks, LibraryError>`, feature
`rekordbox`, a read: one listing of the folder, the process check, and,
when either finds something, the holders.

| Field | What it says |
|---|---|
| `sidecars` | Tier 1: the database's own `-wal`, `-shm`, `-journal` in its folder, sorted. Something has it open, or stopped without closing it |
| `apps_running` | Tier 2: rekordbox, its agent or rbxport running on this machine |
| `holders` | The programs of this user on this machine that have the database or one of its sidecar files open (`pid`, `name`), sorted by pid; `null` when not looked for (nothing found) or the look failed, `[]` when none was found |

A folder that cannot be listed is `not_found` or `unreadable`, as for
`library_in_use` today.

### Tier 1: the database's sidecar files

- **What counts**: `<file name>-wal`, `<file name>-shm`,
  `<file name>-journal` beside the `master_db` given, names compared
  ignoring case. For the libraries the SDK writes, copies of rekordbox's
  WAL-mode database, any open connection shows them: rekordbox, rbxport, an
  SQL client, a script. A program that stopped without closing the file can
  leave them behind, orphaned: the same refusal, the same way past.
- **What no longer counts** (decision 2): rekordbox's other library files,
  and another database's sidecar files in the same folder.
- **Default**: refused, `not_at_rest`. **The override** lifts it.
- **One listing for every caller**, as today: `library_in_use`, the guard's
  `not_at_rest`, `check_library`'s `in_use` and the read-backs all narrow
  together. `InUse { in_use, files }` keeps its shape; `files` now holds the
  database's sidecar files only, which are `write_checks`'s `sidecars`.

**What this changes, plainly:**

- A folder that is a rekordbox library folder (rekordbox's own, or one
  synced from the machine rekordbox runs on), holding no sidecar files, is
  no longer refused by this check: the write goes ahead, and
  `check_library` calls it at rest. What protects such a library is
  read-only mode and writing only to copies (*A library synced from the
  machine rekordbox runs on*). The installed library on the machine that
  writes stays refused (`target_unsafe`).
- A target whose folder holds another database's sidecar files is no longer
  refused for them.
- The docs (`docs/library.md`, `docs/library-edits.md`, rb's README) stop
  promising that a live library folder is refused, and say to pass a copy.

### Tier 2: rekordbox, its agent or rbxport running

- **rekordbox and its agent** (decision 3): refused when upstream's
  `is_rekordbox_running()` is true. To name which: `is_rekordbox_app_running()`
  true is `rekordbox`; `is_rekordbox_running()` true while the app is not is
  `rekordbox_agent`. When both run only `rekordbox` is named (upstream gives
  no agent-only check, and the SDK does not copy its name rule); the holders
  name both when they hold the file. The app check runs only when the first
  is true, so Linux pays one scan for rekordbox.
- **rbxport**: the SDK's own scan with the same `sysinfo` call, matching
  `rbxport` and `rbxport.exe` exactly, lowercased (`rbxport-helper` is not
  rbxport). The SDK's own code because upstream has none, and the docs say
  so.
- **Every OS, no `cfg(target_os)` branch.** `sysinfo` works everywhere; on
  Linux the check finds nothing unless a process has one of those names,
  which is how the same code is tested on Linux (W1).
- **The catch.** A running program does not say which library it has open,
  so tier 2 refuses writes to every copy while one runs (decision 1); with
  the agent counted, that is nearly always on a Mac with rekordbox
  installed. The holders say whether the program has *this* database open;
  the warning shows that, and the refusal stands either way.
- **The SDK's own tests never meet the real check.** The internal entries
  (`add_with`, `edit_with`, `delete_with`) take the process check as they
  take the installed paths today, so a test names the programs it wants, and
  a test machine with rekordbox installed passes the suite. One Linux test
  runs the real check (W1).

### Holders: which program has the file open

Looked for only when tier 1 or tier 2 found something: in `write_checks`, in
each write call's checks, and in `check_library` when `in_use` found
sidecar files. So the common case, nothing found, costs nothing more. A
holder refuses nothing by itself.

- **Linux.** For each numeric `/proc/<pid>`, its `fd/` entries this user may
  read (another user's give `EACCES` and are passed over): `fs::metadata` on
  each, which follows the link to the open file, compared by device and
  inode with `master_db` and each sidecar file found; the name from
  `/proc/<pid>/comm`. The standard library only, no `unsafe`.
- **macOS.** `/usr/sbin/lsof +c 0 -w -n -P -F pc -- <master_db> <sidecar>…`:
  the absolute path, no shell, fixed arguments, `LC_ALL=C`, and a time
  limit (killed after 5 s: the holders are then unknown, `null`). Exit 1
  with no output means no holder. The output's `p<pid>` lines start a
  process and `c<name>` lines name it; the parser keeps those two fields and
  ignores the rest.
- **Why `lsof` and not the `libproc` crate.** `libproc` 0.15.0 (the operator's
  dependency check allows `cargo:libproc`) builds its bindings with `bindgen`
  at build time, a build-dependency it always takes, which needs libclang on
  every Mac that builds the SDK or rb and puts `bindgen`'s tree into
  `Cargo.lock`. The workspace denies `unsafe_code`, which rules out calling
  `proc_pidinfo` directly. `lsof` ships with macOS, and its `-F` output is
  meant for programs, so the parser is pure and tested in the Linux gate.
  Its costs: the SDK's first subprocess at run time (today only tests spawn
  one), and a slower answer than an in-process call, since `lsof` looks at
  every process; both are paid only when something was found.
- **Both OSes see only this user's programs on this machine.** The caller's
  own process counts if it holds the file. A program on another machine,
  reaching the file over a network share or through a sync, is never seen.
- **Words.** With sidecar files and no holder: "no program of yours on this
  machine has it open: the sidecar files may be orphaned (left by a program
  that stopped), or belong to a program on another machine". Never "nothing
  has it open".
- **Other OSes**: `holders` is `null` (the SDK writes on Linux and macOS
  only).

**Testing the macOS half.** The merge gate runs on Linux, so:

1. The `lsof -F` parser and the matching are unit-tested there, on captured
   output.
2. A macOS-only test (a child process holding a copy open is named with its
   pid; after it closes the file it is not) runs once by hand on a Mac, by
   the operator, for W3's PR, which records the result.
3. Its standing home is the macOS build check offered for rb-cli: it builds
   the SDK's macOS code at every pin, and W2 adds a macOS-only rb test (`rb
   library check` names a child that holds the copy open) for it to run.
   Until that check exists, step 2 is the check. (The SDK already runs macOS
   runners for its helper build, `.github/workflows/helper.yml`, so an SDK
   twin is possible; it is not planned here.)

### The override in the SDK: `override_write_checks`

- A field on `AddTrackOptions`, `EditTrackOptions` and `DeleteTracksOptions`,
  `false` by default, shown by their `Debug`.
- With it, `sidecars` and `apps_running` do not refuse: the write goes on,
  and the outcome's `overridden_checks` records what was found, holders
  included.
- It never lifts read-only mode (refused before the option is read; the
  option is not access), `target_unsafe`, `share_missing` or any other
  reason.
- The SDK never prompts and never prints. The caller decides, or asks its
  user (rb).

### Order inside a write call

1. `access` is read-only: `read_only_mode`. Unchanged, the first statement.
2. The target guard: the listing first, as today. The database's sidecar
   files without the override: `not_at_rest`. Then the stats and the
   installed library: `target_unsafe`.
3. Tier 2: a program running, without the override: `app_running`, a new
   reason, with the message "rekordbox is running on this machine and may
   have this library open: quit it, or override the write checks"
   (`rekordbox's agent`, `rbxport` likewise; each one found is named). With
   holders found, the message names them.
4. The call's own steps, unchanged.

- **The add checks again** (steps 2 and 3, same rules) just before upstream's
  writer opens (its step 7): its analysis (step 6) can take seconds after
  the first check. This follows upstream, which checks before every
  transaction. An edit and a delete open the writer right after step 2 and
  check once.
- **The read-back** lists the folder through the narrowed listing. Without
  the override, a sidecar file of the database is a failure
  (`library_changed: true`), as today. With it, the sidecar files are
  recorded, not a failure: a program that holds the file keeps its `-wal`
  and `-shm` after the SDK's writer closes. `quick_check` and the read-back
  of the rows run unchanged.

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

`overridden_checks: Option<WriteChecks>` on `Added`, `Edited` and
`Deleted`: `null` unless the call had the override and a check found
something (at step 2 or 3, at the add's second check, or in the read-back's
listing; the lists merged, sorted, each name, program and pid once).
Refusals gain no field: the reason (`not_at_rest`, `app_running`) and the
message, as today. A caller that wants the lists calls `write_checks`.

### The library check

- `in_use` narrows with the listing (*Tier 1*).
- `apps_running`: always present, `[]` for none (decision 5).
- `holders`: as in `WriteChecks`, looked for when `in_use` found sidecar
  files.
- `at_rest_and_intact` is unchanged in its rule: the listings found nothing
  and `quick_check` said `ok`. A program running elsewhere on the machine
  does not change it. The docs say that a write is refused while
  `apps_running` is not empty, unless overridden.

### Types and functions

```rust
// library/model.rs (feature `rekordbox`)
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum RunningApp {
    /// The rekordbox app (upstream's `is_rekordbox_app_running`).
    Rekordbox,
    /// rekordbox's agent: upstream's `is_rekordbox_running` while the app is not.
    RekordboxAgent,
    /// rbxport's app (the SDK's own check).
    Rbxport,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Holder {
    pub pid: u32,
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WriteChecks {
    pub sidecars: Vec<String>,
    pub apps_running: Vec<RunningApp>,
    pub holders: Option<Vec<Holder>>,
}

impl WriteChecks {
    /// Neither tier found anything.
    pub fn is_clear(&self) -> bool;
}

pub fn write_checks(master_db: &Path) -> Result<WriteChecks, LibraryError>;
pub fn apps_running() -> Vec<RunningApp>;

// LibraryCheck gains:
pub apps_running: Vec<RunningApp>,
pub holders: Option<Vec<Holder>>,

// library/edit/model.rs: AddTrackOptions, EditTrackOptions, DeleteTracksOptions gain
pub override_write_checks: bool,
// Added, Edited, Deleted gain
pub overridden_checks: Option<WriteChecks>,
// AddRefusalReason, EditRefusalReason, DeleteRefusalReason gain
AppRunning, // "app_running"
```

### JSON and the version

- Library surface: `apps_running` (array of strings) and `holders` (array of
  `{ pid, name }`, or `null`) in the library check; `WriteChecks`
  (`{ sidecars, apps_running, holders }`), a new type. Additive. `in_use`
  keeps its shape and holds fewer names (*Tier 1*): no field is renamed,
  removed or retyped, so by the versioning rule (`json-shape.md`)
  `LIBRARY_SCHEMA_VERSION` stays 1, and `json-shape.md`'s versioning note and
  the release notes say what narrowed.
- Edit surface: `overridden_checks` (object or `null`) on `added`, `edited`
  and `deleted`, and the reason `app_running`. Additive:
  `EDIT_SCHEMA_VERSION` stays 1. `not_at_rest` keeps its name and narrows
  with the listing.
- Rust API: the new fields break a struct literal without `..`. rb builds
  its edit and delete options as such literals (rb-cli
  `src/library/edit.rs:432`, `src/library/delete.rs:91`), and its tests build
  outcomes and checks the same way; W2 adds the fields. The release is the
  cycle's minor bump.

### rb: `--force` and `--no-interaction`

#### Which commands

| Command | In scope |
|---|---|
| `rb library add` (with paths, `-i`, `--write-key-tag`) | Yes |
| `rb library edit` (`--set`, `--from-json`, `--local-path`, `-i`) | Yes |
| `rb library delete` | Yes |
| `rb library add --dry-run` (I1) | It writes nothing, so nothing is refused; the preview shows what `write_checks` found as a note. `--dry-run` takes no `--force` (exit 2). |
| `rb tags write-key` | **No.** It writes an audio file, not the database, through upstream's key writer: a new file beside the original, renamed over it (`docs/tags.md`, *The key tag*). No database, no sidecar files; a program reading the file keeps the one it opened. The key-tag writes of `add` and `edit --write-key-tag` follow the library write and are not checked themselves either. |
| `rb library check` and the other reads | Report only (*rb library check*) |

#### What happens

| `write_checks` found | No flag | `--force`, terminal | `--force --no-interaction` | `--force`, no terminal |
|---|---|---|---|---|
| Nothing | Written | Written; no warning, no question | Written | Written |
| Sidecar files or a program running | The SDK refuses (`not_at_rest` or `app_running`), exit 1, plus rb's hint | The warning, then `Write to <db> anyway? [y/N]`: `y` writes; any other key, exit 1, `rb: nothing written` | The warning, then written | Exit 2, naming the cause and `--no-interaction`; nothing written |

"No terminal" is I0's `Session::why_not_interactive` (`src/term/mod.rs`) for
any cause but the flag itself: stdin, stdout or stderr not a terminal, or
`TERM=dumb`. So `rb library edit --force --json > out.jsonl` and
`--from-json -` need `--no-interaction`: stdout, or stdin, is not a
terminal.

In order:

1. **The read-only gate**, unchanged, first (`src/main.rs`). `--force` never
   lifts it: `--read-only --force --no-interaction` is exit 2 before the
   folder is listed.
2. The command's own usage checks; `delete`'s `--yes`, which the in-use
   question never replaces.
3. With `--force`: `write_checks(<db>)` once, before the first write (with
   `-i`, before the preview or before the screen changes). Clear: the run
   goes on as without the flag. Otherwise: the warning on stderr, then the
   question, or `--no-interaction`.
4. The run as without the flag, with `override_write_checks: true` on every
   SDK call, only after a `y` or with `--no-interaction`.
5. **The yes covers what it was shown.** Each outcome's `overridden_checks`
   is compared with what the warning listed. Anything new (a sidecar file or
   a program the warning did not show; a new holder of one already shown
   does not count) stops the run after that line, as a refusal about the
   copy stops it: `rb: stopped: <what> appeared after the question; N more
   not tried`, exit 1. The write that saw it is made and recorded in its
   line. A delete is one call, so nothing comes after it.

#### `--no-interaction`

- **One flag for "never ask"** (decision 4): I0's `--no-input` is being
  renamed to `--no-interaction`; W2 builds on the new name. Under it rb never
  waits for a key.
- **Where the answer is on the command line, it is the answer.** With
  `--force`, `--no-interaction` means yes: the warning, then the write. It
  does not take the question's default (No), as some tools read the same
  flag. Where there is no answer (`-i`), the run is exit 2, as today. Its
  help names both.
- **`delete --yes` stays separate**: it confirms the removal. `delete --yes
  --force` still asks the in-use question unless `--no-interaction` is
  given.

**The prompt rule moves.** cli-crud's Part 3 says "Without `-i` nothing
prompts, ever". With this plan: nothing prompts without `-i` or `--force`. A
script still never waits on a key: without terminals the run is exit 2, and
`--no-interaction` is its yes. W2 amends cli-crud.md.

#### With `-i`

- `add -i --force`: the in-use question first, then I1's preview and `Add N
  file(s) to <library>? [y/N]`. `add -i --no-interaction` stays exit 2 (I0).
- `edit -i --force`: the in-use question before the screen changes. The
  form's check again before the write (I2b) runs `write_checks` too, and
  anything new is refused there.
- `-i` without the flag: `write_checks` before the preview or the screen.
  Anything found stops the run there (exit 1, with the reason and the hint)
  instead of a form that ends in a refusal. A convenience: the SDK still
  refuses at the write.

#### Messages (stderr)

```
rb: warning: /work/library/master.db looks in use:
rb:   sidecar files beside it: master.db-shm, master.db-wal
rb:   open in: sqlitebrowser (pid 4121)
rb:   running on this machine: rekordbox's agent (it may have this library open)
rb:   a program that has the library open may write over this change, or fail on it; keep a copy to go back
Write to /work/library/master.db anyway? [y/N]
```

- The `sidecar files` line only when some were found; `running` only when a
  program was.
- `open in` lists each holder with its pid. With sidecar files and no
  holder: `rb:   no program of yours on this machine has it open: the
  sidecar files may be orphaned, or belong to a program on another
  machine`. When the holders could not be looked for: `rb:   could not tell
  which program has it open`.
- Without the flag, after an in-use refusal, one hint: `rb: if nothing should
  have it open, --force writes anyway after a warning`.
- With `--json`, the warning and the question stay on stderr; stdout carries
  the SDK's outcomes, with `overridden_checks`.

#### Exit codes

- **1**: the question answered with anything but `y` (`rb: nothing written`,
  as I0's add confirm); an in-use refusal, as today; a stop because something
  new appeared.
- **2**: `--force` with no terminal and no `--no-interaction`, before
  anything is written (the message names the stream and `--no-interaction`);
  `--force` with `--dry-run`.

#### `rb library check`

Text gains `apps running: rekordbox's agent` (or `none`) and, when in use,
`open in: <name> (pid <pid>)`; JSON is the SDK's line. The exit code stays
the verdict.

### A library synced from the machine rekordbox runs on

When rekordbox runs on another machine and the library reaches this one
through a sync:

- **Tier 2 finds nothing here**, and the holders see this machine only.
- **Tier 1 sees the other machine's sidecar files only if the sync carries
  them**, and only as of the last sync. A sync that leaves them out, or a
  moment when rekordbox is closed there, shows the library as at rest.
- **With decision 2, a synced library folder holding no sidecar files is not
  refused by these checks**: rb writes into it, and the sync carries the
  change to the machine where rekordbox may open it. rekordbox's library
  files beside it used to refuse that; they no longer do.
- **What protects such a library** is read-only mode (the gate before any of
  this, on the machine that should only read) and **writing only to copies**:
  copy `master.db` into a folder of its own, edit the copy, and install it by
  hand on the machine rekordbox runs on, with rekordbox closed. The SDK
  refuses the installed library of the machine that writes, which is not
  that one.
- The checks are a net for programs on the machine that writes. They do not
  replace the copy rule, and the docs say so where `not_at_rest` is
  described.

### What the checks cannot see

- An open on another machine, unless its sidecar files show here.
- An idle connection to a database in a rollback-journal mode: no sidecar
  file, so no refusal (the holders are not looked for then).
- A program of another user, or one the OS hides (on Linux, `/proc` mounted
  with `hidepid`), or one renamed.
- A program that starts after the last check: the SDK checks before it
  writes and lists after; rb stops when an outcome shows something new.

---

## Slices

Each slice runs targeted checks and lists them in its PR
(`docs/releasing.md`, *Development cycles*); the cycle's end runs the full
gates once.

### W1: the SDK's write checks

Branch `feat/write-checks` (rbx-sdk). Agent: **`builder-deep`**: it changes
the guard and the read-back of every write and narrows a public read; a
mistake lets a write through or breaks every write. Merges into `main` in
the current cycle. Starts now: every decision is taken.

| Path | Content |
|---|---|
| `crates/rbx-sdk/Cargo.toml`, `Cargo.lock` | `sysinfo = { version = "0.32", default-features = false, features = ["system"], optional = true }`, upstream's own line, in `rekordbox` as `dep:sysinfo`. The lock gains no package. A comment: the version follows `rbl-db`'s (a bump that moves upstream's shows two in `cargo tree -d`). |
| `scripts/check-default-tree.sh` | `sysinfo` among the crates the default tree must not hold. |
| `src/library/in_use.rs` | The listing narrowed to the database's own sidecar files (`LIBRARY_FILES` and the `master.backup*.db` pattern removed); `write_checks` (sidecars and programs; `holders` stays `None` until W3). |
| `src/library/apps.rs` (new) | `apps_running()`: upstream's `is_rekordbox_running()` and `is_rekordbox_app_running()`, the SDK's rbxport scan and its name rule; comments say which part is upstream's and which the SDK's. |
| `src/library/model.rs` | `RunningApp`, `Holder`, `WriteChecks`, `LibraryCheck.apps_running` and `.holders`; `InUse`'s doc. |
| `src/library/check.rs` | `apps_running` filled; the verdict's rule unchanged. |
| `src/library/mod.rs`, `src/lib.rs` | Re-exports; the crate docs name the checks. |
| `src/library/edit/target.rs` | The guard takes the option and the process check, refuses by the order above, and returns what it overrode. |
| `src/library/edit/{add,track_edit,delete}.rs` | The option threaded through; `app_running`; the add's second check before its writer; the read-back's listing with the option; `overridden_checks` filled. The `*_with` entries take the process check. |
| `src/library/edit/model.rs` | The option (three structs, their `Default` and `Debug`), `overridden_checks` (three), `app_running` (three enums, `as_str`, the names tests); `not_at_rest`'s doc. |
| `Makefile` | The new test files in the `write` test line. |
| `docs/library-edits.md` | *The target* becomes *The target and the write checks*: the two tiers, the narrowed listing and what it no longer refuses, the override and what it never lifts, the order, the add's second check, the read-back, the risks, what the checks cannot see, the synced-library paragraph, and which parts are upstream's. |
| `docs/library.md` | *In use* narrowed; *Library check*: `apps_running`, `holders`; a section *Write checks* for `write_checks` and `apps_running()`. |
| `docs/json-shape.md` | The fields, the types, the reason; `in_use.files` narrowed (its example without `masterPlaylists6.xml`); the versioning note. |
| `docs/access.md` | One line: the override is not access; read-only refuses first. |
| `README.md` | The API list. |

Tests:

- **Unit** (`in_use.rs`): `master.db-wal`, `MASTER.DB-SHM`, `master.db-journal`
  count; `masterPlaylists6.xml`, `networkAnalyze6.db`, `master.backup3.db`,
  `other.db-wal` and `wal` do not; `write_checks`'s `sidecars` equal
  `library_in_use`'s `files`. (`target.rs`): `not_at_rest_is_the_in_use_read`
  over the new sets. (`apps.rs`): `rbxport` and `RBXPORT.EXE` match;
  `rbxport-helper` and `xrbxport` do not; the naming of the app and the
  agent from the two upstream answers.
- **The narrowing, per edit** (`tests/edit_add.rs`, `edit_track.rs`,
  `edit_delete.rs` and their `*_no_events.rs`): the cases that put
  rekordbox's library files or another database's sidecar files beside the
  copy now expect the write to go ahead; a sidecar file of the database is
  still `not_at_rest`, with no write event.
- **`tests/write_checks.rs`** (new; `write`; generated fixtures copied to
  temp folders), for each of add, edit and delete:
  - `master.db-wal` and `master.db-shm` beside the copy, nothing holding
    them (orphaned): without the override `not_at_rest`, nothing written
    (bytes and mtime); with it, written, read back,
    `overridden_checks.sidecars` the two names.
  - A program running (the injected check): `app_running` without the
    override; with it, written, `apps_running` recorded.
  - With the override: read-only mode is `read_only_mode`; a symlink is
    `target_unsafe`.
  - **A real held connection**: a `test-support` helper opens the copy
    through upstream's `Library::open` (as `testing/library.rs` does; the
    copy in WAL mode, as rekordbox's is) and keeps it. Without the override,
    refused; with it, written, and the held connection then reads the new
    value. The helper holding a write transaction instead: `failed`,
    upstream's locked error, `library_changed: true`.
  - The add: a sidecar file that appears between its first check and its
    writer (a test hook between the steps, as `check.rs`'s `check_with` has)
    is caught by the second check: refused, nothing written.
  - The read-back with the override: the held connection's sidecar files are
    recorded, not a failure.
- **`tests/write_checks_apps.rs`** (new; linux): a copy of a harmless system
  binary that waits (such as `sleep`), named `rbxport`, then `rekordbox`,
  then `rekordboxAgent`, in a temp folder and started: `apps_running()`
  holds the matching value while it runs. The test asserts only presence,
  so a machine where one really runs cannot fail it.
- `tests/library_check.rs`: a folder with rekordbox's library files and no
  sidecar file is at rest; `apps_running` present; the verdict unchanged
  with a program running.
- Schema: `schema_edit.rs` gains an `edited` line with `overridden_checks`
  and a `refused` line with `app_running`; `schema_library.rs` and its
  fixture: `in_use` without rekordbox's files, `apps_running`, `holders`,
  a `WriteChecks` line. The versions stay.
- Every existing write test passes no running program through the internal
  entries.

Checks: fmt; clippy for the `rekordbox` and the `write` builds;
`scripts/check-default-tree.sh` (and its negative case by hand once);
`RBXPORT_TEST=1 cargo test --locked -p rbx-sdk --features
rbx-sdk/rekordbox,rbx-sdk/test-support,rbx-sdk/write --lib --test
write_checks --test write_checks_apps --test edit_add --test edit_track
--test edit_delete --test edit_add_no_events --test edit_track_no_events
--test edit_delete_no_events --test library_check --test schema_edit --test
schema_library`; `cargo test --locked -p rbx-addtrack` (its own source check
must be unaffected); `scripts/check-write-surface.py`;
`scripts/check-write-api.sh` (no new write function, so unchanged). The PR
reports how long one `apps_running()` takes on Linux, and asks the operator
to confirm rbxport's process name on macOS.

### W3: holders, Linux and macOS

Branch `feat/write-checks-holders` (rbx-sdk). Agent: `builder`. After W1;
beside I1 and I2a. Part of release B.

| Path | Content |
|---|---|
| `src/library/holders/mod.rs` (new) | `holders(master_db, sidecars) -> Option<Vec<Holder>>`: the platform source, sorted by pid, each pid once; `None` off Linux and macOS and when the source fails. |
| `src/library/holders/proc.rs` (new, linux) | The `/proc` source (*Holders*). |
| `src/library/holders/lsof.rs` (new) | The `lsof` call (macOS) and its parser, a pure function compiled and tested on every OS. |
| `src/library/in_use.rs`, `check.rs`, `edit/target.rs`, `edit/add.rs` | `holders` filled where something was found: `write_checks`, the guard's checks (and the add's second), `check_library`; the refusal messages name them. |
| `scripts/write-surface-allowlist.txt`, if a rule matches the `lsof` call | A reasoned entry: a read-only subprocess, fixed arguments. |
| Docs | `docs/library.md` (*Write checks*: holders, the two sources, what they cannot see, why `lsof`), `docs/library-edits.md` (the messages), `docs/json-shape.md` (`holders`). |

Tests:

- **Parser** (every OS, in the gate): captured `lsof -F` output for one
  process, several, one process with several files, the caller's own pid;
  exit 1 with no output (no holder); unknown field letters (ignored); a
  truncated line, a pid that is not a number (the holders unknown, not a
  guess).
- **Linux** (gate): a child process given the copy as an open file (for
  example `sleep` with the copy as its stdin) is named with its pid and
  `comm`; the test's own open of the copy names the test process; after the
  child exits it is not named; a sidecar file held, not `master.db`, is
  found too.
- **macOS** (`#[cfg(target_os = "macos")]`): the same child test through
  `lsof`; and a hung `lsof` stand-in killed at the time limit (holders
  `null`). Run once by hand on a Mac by the operator for this PR; the PR
  records it (*Testing the macOS half*).

Checks: fmt; clippy for the `rekordbox` and the `write` builds; the tests
named, with the `write` test line; `scripts/check-write-surface.py`.

### W2: rb's `--force` and `--no-interaction`

Branch `feat/cli-crud-write-checks` (rb-cli), a PR into rb's SDK cycle
branch `chore/rbx-sdk-v<next>`, the SDK pinned by `rev` at or after W3's
merge. Agent: `builder`. After I0 (`Session`, the flag renamed to
`--no-interaction`, `confirm`, the pty harness), I1 (both change `add.rs`'s
entry), W1 and W3. Beside I2a (disjoint paths). Before I2b and I3, whose
`-i` entries call W2's check.

Owns: `src/library/in_use.rs` (new: the `write_checks` call, the decision as
a pure function, the warning, the question through I0's `confirm`, the
check for anything new); `src/library/args.rs` (`--force` on `AddArgs`,
`EditArgs`, `DeleteArgs`; its conflict with `--dry-run`); the entries of
`src/library/{add,edit,delete}.rs` (the step before the run, the option, the
stop); `src/library/render_check.rs`; `src/term/args.rs`
(`--no-interaction`'s help); README (*Usage* of `add`, `edit`, `delete` and
`check`, where the `not_at_rest` text narrows; *Interactive use*; the global
flags; the exit tables); the docs in `src/exit.rs`; `docs/plans/cli-crud.md`
(W1 and W3 in *SDK items*, W2 in *Slices* and *Order*, the prompt rule);
`tests/library_write_checks_cli.rs` and `tests/library_write_checks_pty.rs`
(new); the fake SDK outcomes and checks in the existing tests gain the new
fields.

Tests:

- **Unit**: the decision over what was found (clear, or not) × the flag ×
  the session (interactive, or each cause) × `--no-interaction`: write, ask,
  or exit 2. The warning's lines (sidecar files, holders with pids, no
  holder, holders unknown, programs); the hint; the check for anything new
  (a new file, a new program, a new holder of a known file, nothing new).
- **With fake SDK calls**: `override_write_checks` is true only after a `y`
  or with `--no-interaction`, on every call of the run; a run stops after an
  outcome with something new; `delete` asks only once `--yes` has passed.
- **On a pty** (linux), a fixture copy with a `master.db-wal` placed beside
  it: the warning (with the "no program of yours" line) and the question;
  `y` writes (`rb library track` reads it back); `n`, Enter, Esc and Ctrl-C
  write nothing (inotify on the copy's folder) and give the terminal back;
  `--no-interaction`: the warning, no question, written; stdout piped
  without `--no-interaction`: exit 2, nothing written; `--read-only`: exit 2
  by the gate, no warning; `add -i --force`: the in-use question, then the
  add's; `edit --from-json -` with `--force`: exit 2 without
  `--no-interaction`.
- **Holders end to end** (linux): a child process holding the copy open is
  named with its pid in the warning and in `rb library check`.
- **Tier 2 end to end** (linux): a process started as `rbxport` (as in W1's
  test): refused `app_running` without the flag; with `--force
  --no-interaction`, written, and the `--json` line holds
  `overridden_checks.apps_running`.
- **macOS** (`#[cfg(target_os = "macos")]`): `rb library check` names a child
  that holds the copy open: for the macOS build check offered for rb-cli
  (*Testing the macOS half*).
- `rb library check` with a fake check: the apps and holders lines in text
  and JSON.

Checks: fmt; clippy; `RBXPORT_TEST=1 cargo test --locked --bin rb in_use`;
`--test library_write_checks_cli --test library_write_checks_pty --test
library_add_cli --test library_edit_cli --test library_edit_json_cli --test
library_delete_cli --test library_check_cli --test read_only_cli --test
no_write_api`; `scripts/check-write-surface.py`.

### Release B

W1 and W3 merge into the SDK's `main` in this cycle. The SDK's version PR at
the cycle's end carries S1 to S3, W1 and W3: the cycle's one full SDK gate,
then the tag. W2 lands on rb's cycle branch with I2b and I3; release B moves
the pin to the tag and runs rb's `make check` once (cli-crud.md, *Release
B*).

## Order

```
rb:   I0 ─┬─> I1 ─────────┬─> W2 ─┬─> I2b ─> I3 ─> release B
          └─> I2a ────────┼───────┘
SDK:  W1 ─> W3 ───────────┘
SDK:  S1 to S3 (merged) + W1 + W3 ─> version PR, tag ─> release B
```

- **W1 now**: every decision is taken, S1 to S3 are merged, and W1 touches
  none of their files.
- **W3 after W1**, beside I1 and I2a: it fills the `holders` W1 declares.
- **W2 after I1 and W3**, beside I2a: its warning names the holders, and its
  end-to-end tests need them. I2a is the larger piece, so I2b is not
  expected to wait for W2.
- **I2b and I3 after W2**: their `-i` entries call W2's check before the
  screen changes or `fzf` runs.

## For the critic

`builder-deep`: W1 (the guard and the read-back of every write, and a public
read narrowed).

Risks to look at:

1. **The override must not reach past the two tiers.** Read-only mode,
   `target_unsafe`, `share_missing` and every other reason refuse with the
   override exactly as without it; a test per reason.
2. **The narrowing loosens a refusal.** A live library folder without
   sidecar files is now written to, and `check_library` calls it at rest
   (decision 2). Check that every doc that promised otherwise is changed, in
   the SDK and in rb's README, and that each says to pass a copy.
3. **The read-back with the override.** Only the sidecar check changes, and
   only with the override; `quick_check` and the row read-back run
   unchanged on a copy that includes the `-wal`.
4. **The yes covers the run.** rb stops on anything new, but the write that
   saw it is made. Upstream's own override is wider: one click for the
   session.
5. **Cost.** Up to three process scans per call (rekordbox, the app only when
   that is true, rbxport), a second check in the add, and a holder look when
   something is found (`lsof` on macOS is the slow one). A batch edit pays
   the scans per field and track. The PRs measure them.
6. **Process names.** rbxport's macOS name is not in the code (W1 asks). The
   match is exact. Linux truncates names at 15 characters, which these names
   fit. When the app and the agent both run, only the app is named.
7. **Refusals on a Mac with rekordbox installed** (decisions 1 and 3): the
   agent runs nearly always, so every write there needs `--force`. The test
   in *Decision 3: the evidence* is the way to relax it.
8. **`lsof`.** The SDK's first subprocess at run time: the absolute path, no
   shell, fixed arguments, a time limit, and a parser that refuses to guess.
   Check that a hung or missing `lsof` gives `holders: null` and never
   blocks or fails the write.
9. **False confidence on a synced library** (*A library synced from the
   machine rekordbox runs on*): the docs must say what the checks cannot
   see.
10. **`--no-interaction` means yes to the in-use question.** Some tools read
    the same flag as "take each question's default". The help and README say
    which it is here.
11. **A test machine with rekordbox installed.** The SDK's tests inject the
    process check; rb's tests that write run on Linux.
12. **Words.** "looks in use", "may have this library open", "no program of
    yours on this machine": no message claims more than a listing, a process
    list and this user's open files can show.

## Follow-ups (not this plan)

- Counting the app alone, if the test in *Decision 3: the evidence* shows the
  agent never touches the file.
- A busy timeout for a write with the override, should upstream let a
  caller set one on its connection.
- If upstream adds an rbxport check, an agent-only check or makes its name
  rule public, the SDK wraps it and drops its own.
- An SDK twin of rb-cli's macOS build check, if the SDK's macOS code grows.
