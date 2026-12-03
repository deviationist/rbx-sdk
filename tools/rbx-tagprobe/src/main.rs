//! `rbx-tagprobe`: a read-only probe of how real files fare under a tag
//! rewrite. It walks a folder, measures every audio file and folder with the
//! SDK's probe, and streams one report (JSON Lines). It writes nothing else.
//! See `docs/tag-probe.md`.

mod report;
mod walk;

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use rbx_sdk::tags::probe::{ProbeFile, ProbeFolder, ProbeOptions, Runner};

use report::{Counter, Header, Line, AUTH_SYS_GROUPS, REPORT_VERSION};

/// Exit code for a configuration or usage error.
const CONFIG: u8 = 30;
/// Exit code for a failure while writing the report.
const IO_FAILURE: u8 = 1;

const USAGE: &str = "usage: rbx-tagprobe <folder> --out <report.jsonl> [--max-files N] [--max-tag-bytes N] [--label L]
  Walks <folder> read-only and streams the report (JSON Lines) to --out, which
  must be a new file outside <folder> (an existing plain file is replaced; a
  symlink or a hard-linked file is refused). The counts are printed on stdout.";

struct Args {
    folder: PathBuf,
    out: PathBuf,
    max_files: Option<usize>,
    max_tag_bytes: Option<u64>,
    label: Option<String>,
}

fn number<T: std::str::FromStr>(name: &str, text: &str) -> Result<T, String> {
    text.parse::<T>()
        .map_err(|_| format!("{name} wants a number, not `{text}`"))
}

fn parse(argv: &[String]) -> Result<Args, String> {
    let mut folder = None;
    let mut out = None;
    let mut max_files = None;
    let mut max_tag_bytes = None;
    let mut label = None;
    let mut it = argv.iter();
    while let Some(arg) = it.next() {
        let mut value = |name: &str| it.next().cloned().ok_or(format!("{name} needs a value"));
        match arg.as_str() {
            "--out" => out = Some(PathBuf::from(value("--out")?)),
            "--label" => label = Some(value("--label")?),
            "--max-files" => max_files = Some(number("--max-files", &value("--max-files")?)?),
            "--max-tag-bytes" => {
                max_tag_bytes = Some(number("--max-tag-bytes", &value("--max-tag-bytes")?)?);
            }
            flag if flag.starts_with("--") => return Err(format!("unknown flag `{flag}`")),
            path => {
                if folder.replace(PathBuf::from(path)).is_some() {
                    return Err("more than one folder given".into());
                }
            }
        }
    }
    Ok(Args {
        folder: folder.ok_or("no folder given")?,
        out: out.ok_or("--out is required")?,
        max_files,
        max_tag_bytes,
        label,
    })
}

/// Opens the report file, refusing anything that could write inside the
/// walked folder or through a link.
///
/// The folder of `--out` is resolved (symlinks, `..`) and each of its
/// ancestors is compared by device and inode with the walked folder, so a
/// bind mount of the walked folder is caught too. The file itself must not be
/// a symlink or have other hard links; it is created with `create_new`
/// (`O_EXCL`, which never follows a link). Returns the file and its device and
/// inode.
fn open_out(folder: &Path, out: &Path) -> Result<(File, (u64, u64)), String> {
    let root = folder
        .canonicalize()
        .map_err(|e| format!("cannot open the folder {}: {e}", folder.display()))?;
    let root_meta = fs::metadata(&root).map_err(|e| format!("cannot stat the folder: {e}"))?;
    if !root_meta.is_dir() {
        return Err(format!("{} is not a folder", folder.display()));
    }
    let name = out
        .file_name()
        .ok_or_else(|| format!("--out {} has no file name", out.display()))?;
    let parent = match out.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    };
    let parent = parent.canonicalize().map_err(|e| {
        format!(
            "the folder of --out ({}) is not usable: {e}",
            parent.display()
        )
    })?;
    for ancestor in parent.ancestors() {
        let meta = fs::metadata(ancestor)
            .map_err(|e| format!("cannot stat {}: {e}", ancestor.display()))?;
        if (meta.dev(), meta.ino()) == (root_meta.dev(), root_meta.ino()) {
            return Err(format!(
                "--out {} is inside the folder being probed",
                out.display()
            ));
        }
    }
    let target = parent.join(name);
    match fs::symlink_metadata(&target) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(format!("--out {} is a symlink", out.display()));
            }
            if !meta.is_file() {
                return Err(format!("--out {} is not a plain file", out.display()));
            }
            if meta.nlink() > 1 {
                return Err(format!(
                    "--out {} has more than one hard link",
                    out.display()
                ));
            }
            fs::remove_file(&target)
                .map_err(|e| format!("cannot replace {}: {e}", out.display()))?;
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("cannot stat --out {}: {e}", out.display())),
    }
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&target)
        .map_err(|e| format!("cannot create {}: {e}", out.display()))?;
    let meta = file.metadata().map_err(|e| e.to_string())?;
    Ok((file, (meta.dev(), meta.ino())))
}

/// Writes each entry as a line, as it is found, and counts it.
struct Recorder {
    out: File,
    counter: Counter,
}

impl Recorder {
    fn line(&mut self, line: &Line) -> io::Result<()> {
        let mut text = serde_json::to_string(line).map_err(io::Error::other)?;
        text.push('\n');
        // Unbuffered: a line is in the file when this returns.
        self.out.write_all(text.as_bytes())
    }
}

impl walk::Sink for Recorder {
    fn folder(&mut self, folder: &ProbeFolder) -> io::Result<()> {
        self.counter.folder(folder);
        self.line(&Line::Folder(folder.clone()))
    }

    fn file(&mut self, file: &ProbeFile) -> io::Result<()> {
        self.counter.file(file);
        self.line(&Line::File(Box::new(file.clone())))
    }

    fn symlink(&mut self, path: &str) -> io::Result<()> {
        self.counter.symlink();
        self.line(&Line::Symlink { path: path.into() })
    }

    fn unreadable(&mut self, message: &str) -> io::Result<()> {
        self.counter.unreadable();
        self.line(&Line::Unreadable {
            message: message.into(),
        })
    }

    fn non_audio(&mut self) {
        self.counter.non_audio();
    }

    fn stale_temp(&mut self) {
        self.counter.stale_temp();
    }
}

fn run(args: &Args) -> Result<(), (u8, String)> {
    let (out, id) = open_out(&args.folder, &args.out).map_err(|e| (CONFIG, e))?;
    let runner = Runner::current();
    let mut recorder = Recorder {
        out,
        counter: Counter::default(),
    };
    let io_failure = |e: io::Error| {
        (
            IO_FAILURE,
            format!("cannot write {}: {e}", args.out.display()),
        )
    };
    recorder
        .line(&Line::Header(Header {
            version: REPORT_VERSION,
            created: report::now_iso(),
            label: args.label.clone(),
            root: args.folder.to_string_lossy().into_owned(),
            groups_over_auth_sys_limit: runner.groups.len() > AUTH_SYS_GROUPS,
            runner: runner.clone(),
            max_files: args.max_files,
            max_tag_bytes: args.max_tag_bytes,
        }))
        .map_err(io_failure)?;
    let settings = walk::Settings {
        runner: &runner,
        options: ProbeOptions {
            max_tag_bytes: args.max_tag_bytes,
        },
        max_files: args.max_files,
        skip: Some(id),
    };
    let truncated = walk::walk(&args.folder, &settings, &mut recorder).map_err(io_failure)?;
    let counts = recorder.counter.counts.clone();
    recorder
        .line(&Line::End {
            truncated,
            counts: counts.clone(),
        })
        .map_err(io_failure)?;
    let printed = serde_json::to_string_pretty(&counts).map_err(|e| (IO_FAILURE, e.to_string()))?;
    println!("{printed}");
    eprintln!("rbx-tagprobe: report written to {}", args.out.display());
    Ok(())
}

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    if argv.is_empty() || argv.iter().any(|a| a == "--help" || a == "-h") {
        println!("{USAGE}");
        return ExitCode::from(if argv.is_empty() { CONFIG } else { 0 });
    }
    match parse(&argv)
        .map_err(|e| (CONFIG, e))
        .and_then(|args| run(&args))
    {
        Ok(()) => ExitCode::SUCCESS,
        Err((code, message)) => {
            eprintln!("rbx-tagprobe: {message}");
            if code == CONFIG {
                eprintln!("{USAGE}");
            }
            ExitCode::from(code)
        }
    }
}
