//! Dev-only golden tool: baselines, regression compare, and agreement with a
//! library copy. See `docs/golden.md`.

mod agree;
mod args;
mod baseline;
mod compare;
mod corpus;
mod exit;
mod files;
mod fsutil;
mod library;
mod matching;
mod pathmap;
#[cfg(feature = "reference")]
mod reference;
mod runner;
mod sets;
#[cfg(test)]
mod testlib;
mod tolerance;

use std::process::ExitCode;

const COMMANDS: [&str; 5] = ["corpus", "baseline", "compare", "reference", "agree"];

const USAGE: &str = "usage: rbx-golden <corpus|baseline|compare|reference|agree> [flags]
  corpus   [--force]
  baseline [--set default|rbxport|library] [--force]
  compare  [--set default|rbxport|library] [--baseline <upstream-tag>] [--baseline-file <path>]
           [--results-out <path>] [--label <name>]
  reference            (needs the `reference` feature)
  agree    [--label <name>]";

#[cfg(feature = "reference")]
fn reference(args: &args::Args) -> Result<u8, String> {
    reference::run(args)
}

#[cfg(not(feature = "reference"))]
fn reference(_args: &args::Args) -> Result<u8, String> {
    Err(
        "this build has no `reference` command: build with --features reference \
         (make golden-reference)"
            .into(),
    )
}

fn dispatch(command: &str, parsed: &args::Args) -> Result<u8, String> {
    match command {
        "corpus" => corpus::run(parsed),
        "baseline" => baseline::run(parsed),
        "compare" => compare::run(parsed),
        "reference" => reference(parsed),
        _ => agree::run(parsed),
    }
}

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let Some(command) = argv.first() else {
        println!("{USAGE}");
        return ExitCode::from(exit::CONFIG);
    };
    if !COMMANDS.contains(&command.as_str()) {
        eprintln!("rbx-golden: unknown command `{command}`\n{USAGE}");
        return ExitCode::from(exit::CONFIG);
    }
    let result = args::parse(command, &argv[1..]).and_then(|a| dispatch(command, &a));
    match result {
        Ok(code) => ExitCode::from(code),
        Err(message) => {
            eprintln!("rbx-golden {command}: {message}");
            ExitCode::from(exit::CONFIG)
        }
    }
}
