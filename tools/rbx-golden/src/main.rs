//! Dev-only golden tool. The contract release only fixes the command line and
//! the exit codes; S3 fills in the commands.

mod exit;
mod files;

use std::process::ExitCode;

const COMMANDS: [&str; 5] = ["corpus", "baseline", "compare", "reference", "agree"];

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(command) = args.first() else {
        println!("usage: rbx-golden <corpus|baseline|compare|reference|agree> [flags]");
        return ExitCode::from(exit::CONFIG);
    };
    if !COMMANDS.contains(&command.as_str()) {
        eprintln!("rbx-golden: unknown command `{command}`");
        return ExitCode::from(exit::CONFIG);
    }
    eprintln!("rbx-golden {command}: not implemented in the contract release");
    ExitCode::from(exit::CONFIG)
}
