//! `rbx-analyze`: the SDK's analysis as JSON Lines, for a host app to run as a
//! child process. Contract and exit codes: `docs/helper.md`.
//!
//! Files in as arguments, one JSON object per file on stdout, in input order
//! (the SDK's `FileOutcome`: `status` is `analyzed` or `failed`). A file that
//! cannot be decoded also gets a one-line reason on stderr and makes the exit
//! code 1; the other files are still analysed. Writes nothing else anywhere.

use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use rbx_sdk::{
    analyze_files, AnalyzeOptions, FileOutcome, Preset, StepSet, SDK_VERSION, UPSTREAM_TAG,
};

const HELPER_VERSION: &str = env!("CARGO_PKG_VERSION");

const USAGE: &str = "usage: rbx-analyze [--steps bpm,key,waveform] [--preset rekordbox|rbxport] <file>...\n       rbx-analyze --version";

enum Cli {
    Version,
    Run(Box<AnalyzeOptions>, Vec<PathBuf>),
}

fn parse(args: &[String]) -> Result<Cli, String> {
    let mut options = AnalyzeOptions {
        steps: "bpm".parse::<StepSet>().map_err(|e| e.to_string())?,
        ..AnalyzeOptions::default()
    };
    let mut files = Vec::new();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--version" | "-V" => return Ok(Cli::Version),
            "--steps" => {
                let v = it.next().ok_or("--steps needs a value")?;
                options.steps = v.parse::<StepSet>().map_err(|e| e.to_string())?;
            }
            "--preset" => {
                let v = it.next().ok_or("--preset needs a value")?;
                options.preset = v.parse::<Preset>().map_err(|e| e.to_string())?;
            }
            "--" => files.extend(it.by_ref().map(PathBuf::from)),
            flag if flag.starts_with("--") => return Err(format!("unknown option {flag}")),
            file => files.push(PathBuf::from(file)),
        }
    }
    if files.is_empty() {
        return Err("no files given".into());
    }
    Ok(Cli::Run(Box::new(options), files))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (options, files) = match parse(&args) {
        Ok(Cli::Version) => {
            println!(
                "rbx-analyze {HELPER_VERSION} (rbx-sdk {SDK_VERSION}, upstream {UPSTREAM_TAG})"
            );
            return ExitCode::SUCCESS;
        }
        Ok(Cli::Run(o, f)) => (o, f),
        Err(reason) => {
            eprintln!("rbx-analyze: {reason}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    if let Err(e) = options.validate() {
        eprintln!("rbx-analyze: {e}");
        return ExitCode::from(2);
    }

    let mut out = io::stdout().lock();
    let mut failed = false;
    for outcome in analyze_files(&files, &options) {
        if let FileOutcome::Failed(f) = &outcome {
            failed = true;
            // One line: the message can carry a newline from a decoder.
            let reason = f.error.message.replace('\n', " ");
            eprintln!("rbx-analyze: {}: {reason}", f.path);
        }
        let line = match serde_json::to_string(&outcome) {
            Ok(l) => l,
            Err(e) => {
                eprintln!("rbx-analyze: cannot serialise a result: {e}");
                return ExitCode::from(3);
            }
        };
        // A closed stdout (the host went away) ends the run quietly.
        if writeln!(out, "{line}").and_then(|()| out.flush()).is_err() {
            return ExitCode::from(3);
        }
    }
    if failed {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}
