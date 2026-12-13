//! `rbx-addtrack`: the dev tool the test-copy scripts (`scripts/testcopy/`)
//! drive. It adds tracks to a working copy of a library with the SDK's
//! `add_track`, edits and removes them with `edit_track` and `delete_tracks`
//! (`edit.rs`), changes a track's My Tags with `edit_my_tags` (`my_tags.rs`)
//! and the playlist tree and a playlist's tracks with `edit_playlist`
//! (`playlist.rs`), reads and edits a track's cues with `edit_cue` and
//! surveys every track's cues (`cue.rs`), reloads a track's row from its own file's tags with
//! `reload_tags` (`reload.rs`), sets and clears a track's artwork through `edit_track`'s
//! `artwork` field, makes the image and share checks an artwork set makes
//! (`artwork.rs`), writes and reads the key in a test audio file's tag
//! (`write_key`, `read_key`), reads tracks back (with their artwork
//! folder's files), and checks and diffs library copies (the artwork tree
//! of their share folders too); it also makes the fixture libraries a
//! fixture base starts from (`fixture.rs`); and it exports a working copy's
//! selection to a folder with `export_to_folder`, reads that folder back
//! and lists it (`usb.rs`). Never published; the plans are
//! `docs/plans/add-track.md`, `docs/plans/edit-delete-tracks.md`,
//! `docs/plans/more-edits.md` and `docs/plans/usb-export.md`, the procedure
//! `docs/library-edits.md` (*Test copies*).
//!
//! Its own code reads no environment variable: every input is a flag. (Rust's
//! standard library reads `TMPDIR`; upstream's installed-library detection
//! reads `HOME`, `RBXPORT_OPTIONS` and `RBXPORT_TEST`. Under the scripts'
//! `env -i` on Linux that detection cannot fire: the live library is guarded
//! by the protected list and Landlock.) Output is JSON on
//! stdout. Exit: 0 yes, 1 no (a refusal, a check that failed), 2 an error (an
//! add that failed, a library that cannot be read), 30 usage.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

mod artwork;
mod cue;
mod diff;
mod edit;
mod fixture;
mod keys;
mod my_tags;
mod playlist;
mod reload;
mod source;
mod usb;

// The SDK's own SHA-256 (FIPS 180-4, checked against the standard's
// vectors), built here as well: it is private to the SDK, and no hash crate
// is added for one function.
// The SDK's `write` feature, which one of its functions names in a
// `cfg_attr`, is not a feature of this crate.
#[allow(dead_code, unexpected_cfgs)]
#[path = "../../../crates/rbx-sdk/src/sha256.rs"]
mod sha256;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use rbx_sdk::{
    add_track, summarize_analysis, AccessMode, AddOutcome, AddTrackOptions, AnalyzeOptions,
    EditField, FieldEdit, LibraryCopy, LibraryOptions, PathMap, Preset,
};
use serde_json::{json, Value};

/// Exit codes.
const YES: u8 = 0;
const NO: u8 = 1;
const ERROR: u8 = 2;
const USAGE: u8 = 30;

const USAGE_TEXT: &str = "usage: rbx-addtrack <command> [flags] --json
  source-check --db <file> --settle-secs N --partial-suffixes <a:b:...|none>
  quick-check  --db <file> [--passphrase-file <file>]
  add          --db <file> [--path-map <from=to;...>] [--row-only] [--preset rekordbox|rbxport]
               [--passphrase-file <file>] <local path>...
  keys         --db <file> [--passphrase-file <file>]
  readback     --db <file> [--passphrase-file <file>] <id>...   (each track's cues too)
  diff         --db <file> --against <file> [--passphrase-file <file>]
  edit         --db <file> --id <id> --set <field=value>... [--path-map <from=to;...>]
               [--passphrase-file <file>]   (artwork=<absolute image path> sets, artwork= clears)
  reload-tags  --db <file> --id <id> [--path-map <from=to;...>] [--passphrase-file <file>]
  artwork-check --image <file>
  share-check  --db <file>
  delete       --db <file> [--path-map <from=to;...>] [--passphrase-file <file>] <id>...
  my-tags      --db <file> --id <id> --op replace|add|remove [--path-map <from=to;...>]
               [--passphrase-file <file>] <tag id>...
  my-tags      --db <file> --list [--passphrase-file <file>]
  playlist     --db <file> [--passphrase-file <file>] <op> ..., where <op> ... is one of
                 list
                 create  --name <name> [--parent <folder id>] [--folder] [--at <index from 0>]
                 rename  --id <id> --name <name>
                 delete  --id <id>
                 add     --id <playlist id> [--allow-duplicates] <track id>...
                 remove  --id <playlist id> <track id>...
                 reorder --id <playlist id> <track id>...
  cues         --db <file> (--id <track id> | --cue <cue id>) [--passphrase-file <file>]
  cue-survey   --db <file> [--passphrase-file <file>]
  cue          --db <file> [--passphrase-file <file>] <op> ..., where <op> ... is one of
                 add         --id <track id> --pad memory|<A-P> --at <milliseconds>
                 loop        --id <track id> --pad memory|<A-P> --in <ms> --out <ms> [--beats <n|a/b>]
                 pad         --cue <cue id> --pad <A-P>
                 color       --cue <cue id> --color <value>|none
                 comment     --cue <cue id> --comment <text>   (\"\" clears)
                 active-loop --cue <cue id> --state on|off
                 delete      --cue <cue id>
  write-key    --work <working copy> --file <audio under its audio/> --key <key>
  read-key     --file <audio>
  fixture      --dir <empty folder> [--shape empty|default]
  usb-show     --folder <dir> [--db <file>] [--passphrase-file <file>]
  usb-verify   --folder <dir>
  usb-preview  --db <file> --folder <dir> [--playlist <id>]... [--track <id>]...
               [--passphrase-file <file>]
  usb-export   --db <file> --folder <dir> [--playlist <id>]... [--track <id>]...
               [--cancel-after <events>] [--abort-at <stage>] [--passphrase-file <file>]
  usb-list     --folder <dir>
Every input is a flag; no environment variable is read. JSON on stdout.";

/// The flags of one command line.
#[derive(Debug, Default)]
struct Args {
    db: Option<PathBuf>,
    dir: Option<PathBuf>,
    file: Option<PathBuf>,
    /// `--image` of `artwork-check`.
    image: Option<PathBuf>,
    work: Option<PathBuf>,
    id: Option<String>,
    key: Option<String>,
    shape: Option<String>,
    /// The `--set` edits, in the order given.
    edits: Vec<FieldEdit>,
    against: Option<PathBuf>,
    path_map: Option<String>,
    preset: Option<String>,
    passphrase_file: Option<PathBuf>,
    settle_secs: Option<u64>,
    partial_suffixes: Option<String>,
    row_only: bool,
    /// `--op` of `my-tags`.
    op: Option<String>,
    /// `--name`, `--parent` and `--at` of `playlist`.
    name: Option<String>,
    parent: Option<String>,
    at: Option<usize>,
    /// `--cue`, `--pad`, `--color`, `--comment` and `--state` of `cue`
    /// (`--at` is its position, in milliseconds).
    cue: Option<String>,
    pad: Option<String>,
    color: Option<String>,
    comment: Option<String>,
    state: Option<String>,
    /// `--in`, `--out` and `--beats` of `cue loop`.
    in_ms: Option<String>,
    out_ms: Option<String>,
    beats: Option<String>,
    /// `--folder` of the `usb-*` commands, the ids of `--playlist` and
    /// `--track` (each may be given again), and `usb-export`'s
    /// `--cancel-after` and `--abort-at`.
    folder: Option<PathBuf>,
    playlists: Vec<String>,
    tracks: Vec<String>,
    cancel_after: Option<usize>,
    abort_at: Option<String>,
    /// The flags without a value, but `--row-only`: `--list`, `--folder`,
    /// `--allow-duplicates`.
    switches: BTreeSet<String>,
    rest: Vec<String>,
}

/// The flags that take no value. `--folder` is one for `playlist` only: the
/// `usb-*` commands' `--folder` takes the folder.
const SWITCHES: [&str; 4] = ["--row-only", "--list", "--folder", "--allow-duplicates"];

/// Whether `arg` is a flag without a value for `command`.
fn is_switch(command: &str, arg: &str) -> bool {
    SWITCHES.contains(&arg) && !(arg == "--folder" && command.starts_with("usb-"))
}

impl Args {
    /// Whether a flag without a value was given.
    fn on(&self, switch: &str) -> bool {
        self.switches.contains(switch)
    }
}

/// Which flags each command takes.
fn allowed(command: &str) -> Option<&'static [&'static str]> {
    Some(match command {
        "source-check" => &["--db", "--settle-secs", "--partial-suffixes"],
        "quick-check" | "keys" | "readback" | "cue-survey" => &["--db", "--passphrase-file"],
        "cues" => &["--db", "--id", "--cue", "--passphrase-file"],
        "cue" => &[
            "--db",
            "--id",
            "--cue",
            "--pad",
            "--at",
            "--in",
            "--out",
            "--beats",
            "--color",
            "--comment",
            "--state",
            "--passphrase-file",
        ],
        "artwork-check" => &["--image"],
        "reload-tags" => &["--db", "--id", "--path-map", "--passphrase-file"],
        "share-check" => &["--db"],
        "add" => &[
            "--db",
            "--path-map",
            "--row-only",
            "--preset",
            "--passphrase-file",
        ],
        "diff" => &["--db", "--against", "--passphrase-file"],
        "edit" => &["--db", "--id", "--set", "--path-map", "--passphrase-file"],
        "delete" => &["--db", "--path-map", "--passphrase-file"],
        "my-tags" => &[
            "--db",
            "--id",
            "--op",
            "--list",
            "--path-map",
            "--passphrase-file",
        ],
        "playlist" => &[
            "--db",
            "--id",
            "--name",
            "--parent",
            "--folder",
            "--at",
            "--allow-duplicates",
            "--passphrase-file",
        ],
        "write-key" => &["--work", "--file", "--key"],
        "read-key" => &["--file"],
        "fixture" => &["--dir", "--shape"],
        "usb-show" => &["--folder", "--db", "--passphrase-file"],
        "usb-verify" | "usb-list" => &["--folder"],
        "usb-preview" => &[
            "--db",
            "--folder",
            "--playlist",
            "--track",
            "--passphrase-file",
        ],
        "usb-export" => &[
            "--db",
            "--folder",
            "--playlist",
            "--track",
            "--cancel-after",
            "--abort-at",
            "--passphrase-file",
        ],
        _ => return None,
    })
}

fn parse(command: &str, words: &[String]) -> Result<Args, String> {
    let flags = allowed(command).ok_or_else(|| format!("unknown command `{command}`"))?;
    let mut args = Args::default();
    let mut it = words.iter();
    while let Some(arg) = it.next() {
        if arg == "--json" {
            continue;
        }
        if arg == "--" {
            args.rest.extend(it.by_ref().cloned());
            break;
        }
        if !arg.starts_with("--") {
            args.rest.push(arg.clone());
            continue;
        }
        if !flags.contains(&arg.as_str()) {
            return Err(format!("{command} takes no flag `{arg}`"));
        }
        if is_switch(command, arg) {
            if arg == "--row-only" {
                args.row_only = true;
            } else {
                args.switches.insert(arg.clone());
            }
            continue;
        }
        let value = it
            .next()
            .cloned()
            .ok_or_else(|| format!("{arg} needs a value"))?;
        match arg.as_str() {
            "--db" => args.db = Some(PathBuf::from(value)),
            "--dir" => args.dir = Some(PathBuf::from(value)),
            "--file" => args.file = Some(PathBuf::from(value)),
            "--image" => args.image = Some(PathBuf::from(value)),
            "--work" => args.work = Some(PathBuf::from(value)),
            "--id" => args.id = Some(value),
            "--key" => args.key = Some(value),
            "--op" => args.op = Some(value),
            "--name" => args.name = Some(value),
            "--parent" => args.parent = Some(value),
            "--cue" => args.cue = Some(value),
            "--pad" => args.pad = Some(value),
            "--color" => args.color = Some(value),
            "--comment" => args.comment = Some(value),
            "--state" => args.state = Some(value),
            "--in" => args.in_ms = Some(value),
            "--out" => args.out_ms = Some(value),
            "--beats" => args.beats = Some(value),
            "--at" => {
                args.at = Some(value.parse().map_err(|_| {
                    format!("--at wants a whole number from 0 (an index, or milliseconds), not `{value}`")
                })?);
            }
            "--shape" => args.shape = Some(value),
            "--folder" => args.folder = Some(PathBuf::from(value)),
            "--playlist" => args.playlists.push(value),
            "--track" => args.tracks.push(value),
            "--abort-at" => args.abort_at = Some(value),
            "--cancel-after" => {
                args.cancel_after = Some(value.parse().map_err(|_| {
                    format!("--cancel-after wants a whole number of events, not `{value}`")
                })?);
            }
            "--set" => args.edits.push(field_edit(&value)?),
            "--against" => args.against = Some(PathBuf::from(value)),
            "--path-map" => args.path_map = Some(value),
            "--preset" => args.preset = Some(value),
            "--passphrase-file" => args.passphrase_file = Some(PathBuf::from(value)),
            "--settle-secs" => {
                args.settle_secs = Some(
                    value
                        .parse()
                        .map_err(|_| format!("--settle-secs wants a number, not `{value}`"))?,
                );
            }
            _ => args.partial_suffixes = Some(value),
        }
    }
    check(command, &args)?;
    Ok(args)
}

/// What a command needs of its flags, once they are read.
fn check(command: &str, args: &Args) -> Result<(), String> {
    match command {
        "fixture" => {
            if args.dir.is_none() {
                return Err("fixture needs --dir".into());
            }
            if let Some(shape) = &args.shape {
                if fixture::shape(shape).is_none() {
                    return Err(format!("--shape wants empty or default, not `{shape}`"));
                }
            }
        }
        "usb-show" | "usb-verify" | "usb-preview" | "usb-export" | "usb-list" => {
            return usb::check(command, args);
        }
        "artwork-check" => {
            if args.image.is_none() {
                return Err("artwork-check needs --image".into());
            }
        }
        "write-key" | "read-key" => {
            if args.file.is_none() {
                return Err(format!("{command} needs --file"));
            }
            if command == "write-key" && args.key.is_none() {
                return Err("write-key needs --key (it may be empty)".into());
            }
            if command == "write-key" && args.work.is_none() {
                return Err("write-key needs --work (the file must be under its audio/)".into());
            }
        }
        _ if args.db.is_none() => return Err(format!("{command} needs --db")),
        "edit" => {
            if args.id.is_none() {
                return Err("edit needs --id".into());
            }
            if args.edits.is_empty() {
                return Err("edit needs at least one --set <field=value>".into());
            }
        }
        "my-tags" => my_tags::check(args)?,
        "reload-tags" => {
            if args.id.is_none() {
                return Err("reload-tags needs --id".into());
            }
        }
        "playlist" => playlist::check(args)?,
        "cue" | "cues" | "cue-survey" => cue::check(command, args)?,
        _ => {}
    }
    if matches!(
        command,
        "fixture"
            | "write-key"
            | "read-key"
            | "edit"
            | "artwork-check"
            | "share-check"
            | "reload-tags"
    ) && !args.rest.is_empty()
    {
        return Err(format!("{command} takes no other argument"));
    }
    Ok(())
}

/// One `--set <field=value>`: a field by its `snake_case` name, and
/// everything after the first `=` (which may be empty).
fn field_edit(text: &str) -> Result<FieldEdit, String> {
    let (name, value) = text
        .split_once('=')
        .ok_or_else(|| format!("--set wants <field=value>, not `{text}`"))?;
    let field = EditField::parse(name).ok_or_else(|| {
        let names: Vec<&str> = EditField::ALL.iter().map(|f| f.as_str()).collect();
        format!(
            "--set: no field `{name}` (the fields: {})",
            names.join(", ")
        )
    })?;
    Ok(FieldEdit {
        field,
        value: value.to_string(),
    })
}

/// The passphrase from `--passphrase-file` (one line; the line end is not
/// part of it), or `None` for rekordbox's own.
fn passphrase(args: &Args) -> Result<Option<String>, String> {
    let Some(file) = &args.passphrase_file else {
        return Ok(None);
    };
    let text = std::fs::read_to_string(file)
        .map_err(|e| format!("cannot read --passphrase-file {}: {e}", file.display()))?;
    let line = text.trim_end_matches(['\n', '\r']);
    if line.is_empty() || line.contains('\n') {
        return Err("--passphrase-file must hold one non-empty line".into());
    }
    Ok(Some(line.to_string()))
}

/// Opens a private copy of `db` (the SDK's copy rule: the file given is only
/// read).
fn open(db: &Path, passphrase: Option<&str>) -> Result<LibraryCopy, String> {
    let options = LibraryOptions {
        passphrase: passphrase.map(str::to_string),
        ..LibraryOptions::default()
    };
    LibraryCopy::open(db, &options).map_err(|e| format!("cannot open {}: {e}", db.display()))
}

fn print(value: &Value) {
    match serde_json::to_string_pretty(value) {
        Ok(text) => println!("{text}"),
        Err(e) => eprintln!("rbx-addtrack: cannot print JSON: {e}"),
    }
}

fn shown(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn quick_check(args: &Args, db: &Path) -> Result<u8, String> {
    let library = open(db, passphrase(args)?.as_deref())?;
    let check = library
        .quick_check()
        .map_err(|e| format!("quick_check failed: {e}"))?;
    let ok = check == ["ok"];
    print(&json!({
        "db": shown(db),
        "ok": ok,
        "quick_check": check,
        "tracks": library.info().tracks,
    }));
    Ok(if ok { YES } else { NO })
}

/// `--path-map`, parsed.
fn path_map(args: &Args) -> Result<Option<PathMap>, String> {
    args.path_map
        .as_deref()
        .map(PathMap::parse)
        .transpose()
        .map_err(|e| format!("--path-map: {e}"))
}

fn add(args: &Args, db: &Path) -> Result<u8, String> {
    if args.rest.is_empty() {
        return Err("add needs at least one local path".into());
    }
    let path_map = path_map(args)?;
    let mut analyze = AnalyzeOptions::default();
    if let Some(preset) = &args.preset {
        analyze.preset = preset
            .parse::<Preset>()
            .map_err(|e| format!("--preset: {e}"))?;
    }
    let options = AddTrackOptions {
        // An add on the working copy the scripts made. `add_track` itself
        // refuses anything that is not such a copy.
        access: AccessMode::ReadWrite,
        path_map,
        passphrase: passphrase(args)?,
        analyze,
        analysis_files: !args.row_only,
        // The dev tool never overrides the write checks.
        override_write_checks: false,
    };
    let mut outcomes = Vec::new();
    let mut code = YES;
    for local in &args.rest {
        let outcome = add_track(db, Path::new(local), &options);
        let stop = match &outcome {
            AddOutcome::Added(_) => false,
            AddOutcome::Refused(_) => {
                code = code.max(NO);
                false
            }
            AddOutcome::Failed(failure) => {
                code = ERROR;
                failure.library_changed
            }
        };
        outcomes.push(serde_json::to_value(&outcome).map_err(|e| e.to_string())?);
        if stop {
            break;
        }
    }
    print(&json!({
        "db": shown(db),
        "row_only": args.row_only,
        "outcomes": outcomes,
    }));
    Ok(code)
}

/// `<folder of master.db>/share`, as an add lays it out.
fn share_of(db: &Path) -> PathBuf {
    db.parent().unwrap_or(Path::new(".")).join("share")
}

fn readback(args: &Args, db: &Path) -> Result<u8, String> {
    if args.rest.is_empty() {
        return Err("readback needs at least one track id".into());
    }
    let library = open(db, passphrase(args)?.as_deref())?;
    let share = share_of(db);
    let mut code = YES;
    let mut tracks = Vec::new();
    for id in &args.rest {
        let mut entry = BTreeMap::new();
        entry.insert("id", json!(id));
        match library.track(id) {
            Ok(details) => {
                // The files of the track's artwork folder, as the copy's
                // share holds them.
                if let Some(path) = details.artwork_path.as_deref() {
                    entry.insert("artwork", artwork::readback(&share, path));
                }
                entry.insert(
                    "details",
                    serde_json::to_value(&details).map_err(|e| e.to_string())?,
                );
                // The track's cues, as `cues` lists them.
                match cue::readback(&library, id) {
                    Ok(cues) => {
                        entry.insert("cues", cues);
                    }
                    Err(e) => {
                        code = ERROR;
                        entry.insert("cues_error", json!(e));
                    }
                }
            }
            Err(e) => {
                code = ERROR;
                entry.insert("error", json!(format!("details: {e}")));
            }
        }
        match library.row_snapshot(id) {
            Ok(row) => {
                if let Some(path) = row.analysis_data_path.as_deref().filter(|p| !p.is_empty()) {
                    match summarize_analysis(&share, path) {
                        Ok(summary) => {
                            entry.insert(
                                "analysis",
                                serde_json::to_value(&summary).map_err(|e| e.to_string())?,
                            );
                        }
                        Err(e) => {
                            code = ERROR;
                            entry.insert("analysis_error", json!(e.to_string()));
                        }
                    }
                }
                entry.insert(
                    "row",
                    serde_json::to_value(&row).map_err(|e| e.to_string())?,
                );
            }
            Err(e) => {
                code = ERROR;
                entry.insert("row_error", json!(e.to_string()));
            }
        }
        tracks.push(entry);
    }
    print(&json!({ "db": shown(db), "tracks": tracks }));
    Ok(code)
}

fn run(command: &str, args: &Args) -> Result<u8, String> {
    let db = args.db.clone().unwrap_or_default();
    match command {
        "source-check" => source::run(args, &db),
        "quick-check" => quick_check(args, &db),
        "add" => add(args, &db),
        "keys" => keys::run(&open(&db, passphrase(args)?.as_deref())?, &db),
        "artwork-check" => Ok(artwork::check(
            args.image.as_deref().unwrap_or(Path::new("")),
        )),
        "share-check" => Ok(artwork::share(&db)),
        "readback" => readback(args, &db),
        "edit" => edit::edit(args, &db),
        "delete" => edit::delete(args, &db),
        "my-tags" => my_tags::run(args, &db),
        "reload-tags" => reload::run(args, &db),
        "playlist" => playlist::run(args, &db),
        "cue" => cue::run(args, &db),
        "cues" => cue::list(args, &db),
        "cue-survey" => cue::survey(args, &db),
        "write-key" => Ok(edit::tag_key_write(
            args.work.as_deref().unwrap_or(Path::new("")),
            args.file.as_deref().unwrap_or(Path::new("")),
            args.key.as_deref().unwrap_or(""),
        )),
        "read-key" => Ok(edit::tag_key_read(
            args.file.as_deref().unwrap_or(Path::new("")),
        )),
        "fixture" => fixture::run(
            args.dir.as_deref().unwrap_or(Path::new("")),
            args.shape.as_deref().unwrap_or("empty"),
        ),
        "usb-show" | "usb-verify" | "usb-preview" | "usb-export" | "usb-list" => {
            let folder = args.folder.clone().unwrap_or_default();
            match command {
                "usb-show" => usb::show(args, &folder),
                "usb-verify" => usb::verify(&folder),
                "usb-preview" => usb::preview(args, &db, &folder),
                "usb-export" => usb::export(args, &db, &folder),
                _ => usb::list(&folder),
            }
        }
        _ => {
            let against = args.against.clone().ok_or("diff needs --against")?;
            diff::run(&db, &against, passphrase(args)?.as_deref())
        }
    }
}

fn main() -> ExitCode {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let Some((command, rest)) = words.split_first() else {
        eprintln!("{USAGE_TEXT}");
        return ExitCode::from(USAGE);
    };
    if command == "--help" || command == "-h" {
        println!("{USAGE_TEXT}");
        return ExitCode::SUCCESS;
    }
    let args = match parse(command, rest) {
        Ok(args) => args,
        Err(e) => {
            eprintln!("rbx-addtrack: {e}\n{USAGE_TEXT}");
            return ExitCode::from(USAGE);
        }
    };
    match run(command, &args) {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            print(&json!({ "error": e }));
            eprintln!("rbx-addtrack: {e}");
            ExitCode::from(ERROR)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(items: &[&str]) -> Vec<String> {
        items.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn flags_belong_to_their_command() {
        assert!(parse("add", &argv(&["--db", "x", "--row-only", "a.wav"])).is_ok());
        assert!(parse("keys", &argv(&["--db", "x", "--row-only"])).is_err());
        assert!(parse(
            "source-check",
            &argv(&["--db", "x", "--passphrase-file", "p"])
        )
        .is_err());
        assert!(parse("nope", &argv(&["--db", "x"])).is_err());
        assert!(parse("add", &argv(&["a.wav"])).is_err(), "--db is required");
        assert!(
            parse("add", &argv(&["--db"])).is_err(),
            "a flag needs its value"
        );
        let a = parse("add", &argv(&["--db", "x", "--json", "--", "--odd.wav"])).unwrap();
        assert_eq!(a.rest, ["--odd.wav"]);
        assert!(parse("source-check", &argv(&["--db", "x", "--settle-secs", "-1"])).is_err());
        let f = parse("fixture", &argv(&["--dir", "d", "--json"])).unwrap();
        assert_eq!(f.dir.as_deref(), Some(Path::new("d")));
        assert!(parse("fixture", &argv(&["--db", "x"])).is_err(), "no --db");
        assert!(parse("fixture", &argv(&[])).is_err(), "--dir is required");
        assert!(parse("fixture", &argv(&["--dir", "d", "extra"])).is_err());
        assert!(parse("add", &argv(&["--db", "x", "--dir", "d"])).is_err());
        let f = parse("fixture", &argv(&["--dir", "d", "--shape", "default"])).unwrap();
        assert_eq!(f.shape.as_deref(), Some("default"));
        assert!(parse("fixture", &argv(&["--dir", "d", "--shape", "big"])).is_err());
    }

    #[test]
    fn edit_takes_an_id_and_the_sets_in_order() {
        let a = parse(
            "edit",
            &argv(&[
                "--db",
                "x",
                "--id",
                "10000",
                "--set",
                "genre=Deep = House",
                "--set",
                "key=",
                "--json",
            ]),
        )
        .unwrap();
        assert_eq!(a.id.as_deref(), Some("10000"));
        assert_eq!(
            a.edits,
            [
                FieldEdit {
                    field: EditField::Genre,
                    value: "Deep = House".into()
                },
                FieldEdit {
                    field: EditField::Key,
                    value: String::new()
                },
            ]
        );
        assert!(
            parse("edit", &argv(&["--db", "x", "--set", "genre=a"])).is_err(),
            "--id"
        );
        assert!(
            parse("edit", &argv(&["--db", "x", "--id", "1"])).is_err(),
            "a --set"
        );
        assert!(
            parse("edit", &argv(&["--id", "1", "--set", "genre=a"])).is_err(),
            "--db"
        );
        let e = parse(
            "edit",
            &argv(&["--db", "x", "--id", "1", "--set", "bpm=120"]),
        )
        .unwrap_err();
        assert!(
            e.contains("no field `bpm`") && e.contains("play_count"),
            "{e}"
        );
        assert!(parse("edit", &argv(&["--db", "x", "--id", "1", "--set", "genre"])).is_err());
        assert!(parse(
            "edit",
            &argv(&["--db", "x", "--id", "1", "--set", "genre=a", "extra"])
        )
        .is_err());
    }

    #[test]
    fn the_artwork_reads_take_an_image_or_a_library() {
        let a = parse("artwork-check", &argv(&["--image", "/i/a.png", "--json"])).unwrap();
        assert_eq!(a.image.as_deref(), Some(Path::new("/i/a.png")));
        assert!(parse("artwork-check", &argv(&[])).is_err(), "--image");
        assert!(parse("artwork-check", &argv(&["--db", "x", "--image", "a"])).is_err());
        assert!(parse("artwork-check", &argv(&["--image", "a", "b"])).is_err());
        let s = parse("share-check", &argv(&["--db", "x"])).unwrap();
        assert_eq!(s.db.as_deref(), Some(Path::new("x")));
        assert!(parse("share-check", &argv(&[])).is_err(), "--db");
        assert!(parse(
            "share-check",
            &argv(&["--db", "x", "--passphrase-file", "p"])
        )
        .is_err());
        assert!(parse("share-check", &argv(&["--db", "x", "extra"])).is_err());
        let e = parse(
            "edit",
            &argv(&[
                "--db",
                "x",
                "--id",
                "1",
                "--set",
                "artwork=/i/a.png",
                "--set",
                "artwork=",
            ]),
        )
        .unwrap();
        assert_eq!(e.edits[0].field, EditField::Artwork);
        assert_eq!(e.edits[1].value, "");
    }

    #[test]
    fn delete_takes_ids() {
        let d = parse("delete", &argv(&["--db", "x", "--json", "10000", "10001"])).unwrap();
        assert_eq!(d.rest, ["10000", "10001"]);
        assert!(parse("delete", &argv(&["--db", "x", "--id", "1"])).is_err());
        assert!(parse("delete", &argv(&["10000"])).is_err(), "--db");
    }

    #[test]
    fn the_key_commands_take_a_file_and_no_library() {
        let w = parse(
            "write-key",
            &argv(&["--work", "w", "--file", "a.aiff", "--key", ""]),
        )
        .unwrap();
        assert_eq!(w.work.as_deref(), Some(Path::new("w")));
        assert_eq!(w.file.as_deref(), Some(Path::new("a.aiff")));
        assert_eq!(w.key.as_deref(), Some(""));
        assert!(
            parse("write-key", &argv(&["--work", "w", "--file", "a.aiff"])).is_err(),
            "--key"
        );
        assert!(
            parse("write-key", &argv(&["--work", "w", "--key", "Am"])).is_err(),
            "--file"
        );
        assert!(
            parse("write-key", &argv(&["--file", "a.aiff", "--key", "Am"])).is_err(),
            "--work"
        );
        assert!(parse("read-key", &argv(&["--work", "w", "--file", "a"])).is_err());
        assert!(parse("read-key", &argv(&["--file", "a.aiff", "--key", "Am"])).is_err());
        assert!(parse("read-key", &argv(&["--db", "x", "--file", "a"])).is_err());
        assert!(parse("read-key", &argv(&["--file", "a", "b"])).is_err());
        assert!(parse("read-key", &argv(&["--file", "a"])).is_ok());
    }
}
