//! `rbx-tagprobe`: a read-only probe of how real files fare under a tag
//! rewrite. Slice S0 fills it in; until then it exits 30.

use std::process::ExitCode;

/// Exit code for "not implemented in the contract release".
const NOT_IMPLEMENTED: u8 = 30;

fn main() -> ExitCode {
    eprintln!("rbx-tagprobe: not implemented in the contract release");
    ExitCode::from(NOT_IMPLEMENTED)
}
