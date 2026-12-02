//! Exit codes. The canary reads these.
#![allow(dead_code)]

/// Done; for `compare`, every comparable file within tolerance (CLEAN).
pub const OK: u8 = 0;
/// `compare`: at least one file outside tolerance (CHANGED).
pub const CHANGED: u8 = 10;
/// Configuration: a variable, the corpus, the baseline or the reference is
/// missing, or no corpus file is comparable. Also what the contract release
/// returns for every command.
pub const CONFIG: u8 = 30;
