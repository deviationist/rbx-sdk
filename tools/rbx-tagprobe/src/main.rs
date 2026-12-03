//! `rbx-tagprobe`: a read-only probe of how real files fare under a tag
//! rewrite. It walks a folder, measures every audio file and folder with the
//! SDK's probe, and writes one report. It writes nothing else. See
//! `docs/tag-probe.md`.

mod report;
mod walk;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use rbx_sdk::tags::probe::Runner;

use report::{Counts, Report, REPORT_VERSION};

/// Exit code for a configuration or usage error.
const CONFIG: u8 = 30;

const USAGE: &str = "usage: rbx-tagprobe <folder> --out <report.json> [--max-files N] [--label L]
  Walks <folder> read-only and writes the report to --out, which must not be
  inside <folder>. The counts are printed on stdout.";

struct Args {
    folder: PathBuf,
    out: PathBuf,
    max_files: Option<usize>,
    label: Option<String>,
}

fn parse(argv: &[String]) -> Result<Args, String> {
    let mut folder = None;
    let mut out = None;
    let mut max_files = None;
    let mut label = None;
    let mut it = argv.iter();
    while let Some(arg) = it.next() {
        let mut value = |name: &str| it.next().cloned().ok_or(format!("{name} needs a value"));
        match arg.as_str() {
            "--out" => out = Some(PathBuf::from(value("--out")?)),
            "--label" => label = Some(value("--label")?),
            "--max-files" => {
                let text = value("--max-files")?;
                max_files = Some(
                    text.parse::<usize>()
                        .map_err(|_| format!("--max-files wants a number, not `{text}`"))?,
                );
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
        label,
    })
}

/// `--out` must not be inside the walked folder: the probe writes nothing
/// there, and a report in the tree would be listed by the next run.
fn check_out(folder: &Path, out: &Path) -> Result<(), String> {
    let root = folder
        .canonicalize()
        .map_err(|e| format!("cannot open the folder {}: {e}", folder.display()))?;
    if !root.is_dir() {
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
    if parent.join(name).starts_with(&root) {
        return Err(format!(
            "--out {} is inside the folder being probed",
            out.display()
        ));
    }
    Ok(())
}

fn run(args: &Args) -> Result<(), String> {
    check_out(&args.folder, &args.out)?;
    let runner = Runner::current();
    let walked = walk::walk(&args.folder, &runner, args.max_files);
    let counts = Counts::from_entries(
        &walked.files,
        &walked.folders,
        walked.symlinks.len(),
        walked.non_audio_files,
        walked.stale_tagwrite_temps,
    );
    let report = Report {
        version: REPORT_VERSION,
        created: report::now_iso(),
        label: args.label.clone(),
        root: args.folder.to_string_lossy().into_owned(),
        runner,
        truncated: walked.truncated,
        files: walked.files,
        folders: walked.folders,
        symlinks: walked.symlinks,
        unreadable: walked.unreadable,
        counts,
    };
    let json = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
    std::fs::write(&args.out, json + "\n")
        .map_err(|e| format!("cannot write {}: {e}", args.out.display()))?;
    let counts = serde_json::to_string_pretty(&report.counts).map_err(|e| e.to_string())?;
    println!("{counts}");
    eprintln!("rbx-tagprobe: report written to {}", args.out.display());
    Ok(())
}

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    if argv.is_empty() || argv.iter().any(|a| a == "--help" || a == "-h") {
        println!("{USAGE}");
        return ExitCode::from(if argv.is_empty() { CONFIG } else { 0 });
    }
    match parse(&argv).and_then(|args| run(&args)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("rbx-tagprobe: {message}\n{USAGE}");
            ExitCode::from(CONFIG)
        }
    }
}
