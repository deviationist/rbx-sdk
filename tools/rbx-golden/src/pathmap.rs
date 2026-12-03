//! The library environment: `RBX_GOLDEN_MASTER_DB` and `RBX_GOLDEN_PATH_MAP`.
//! The map itself is the SDK's `PathMap`; this adds the variable name to its
//! errors.

use std::path::PathBuf;

use rbx_sdk::PathMap;

pub const MASTER_DB: &str = "RBX_GOLDEN_MASTER_DB";
pub const PATH_MAP: &str = "RBX_GOLDEN_PATH_MAP";
pub const PASSPHRASE: &str = "RBX_GOLDEN_PASSPHRASE";

/// `RBX_GOLDEN_PASSPHRASE`: only for a library not encrypted with
/// rekordbox's own passphrase (the SDK's fixture libraries). Unset: rekordbox's.
pub fn passphrase() -> Option<String> {
    std::env::var(PASSPHRASE).ok().filter(|v| !v.is_empty())
}

/// True when `RBX_GOLDEN_MASTER_DB` is set (and not empty).
pub fn master_db_set() -> bool {
    std::env::var_os(MASTER_DB).is_some_and(|v| !v.is_empty())
}

/// The `master.db` **copy** to read; it must exist.
pub fn master_db() -> Result<PathBuf, String> {
    let master = std::env::var_os(MASTER_DB)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .ok_or(format!("{MASTER_DB} is not set"))?;
    if master.is_file() {
        Ok(master)
    } else {
        Err(format!("{MASTER_DB} is not a file: {}", master.display()))
    }
}

/// Parses a path map spec; an error names `RBX_GOLDEN_PATH_MAP`.
pub fn parse(spec: &str) -> Result<PathMap, String> {
    PathMap::parse(spec).map_err(|e| format!("{PATH_MAP}: {e}"))
}

/// `RBX_GOLDEN_PATH_MAP`, or the empty map when it is not set.
pub fn from_env() -> Result<PathMap, String> {
    match std::env::var(PATH_MAP) {
        Ok(spec) => parse(&spec),
        Err(_) => Ok(PathMap::default()),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn errors_name_the_variable() {
        let e = parse("nope").unwrap_err();
        assert!(e.starts_with("RBX_GOLDEN_PATH_MAP: path map: "), "{e}");
        assert!(parse("=/x").unwrap_err().starts_with("RBX_GOLDEN_PATH_MAP"));
        assert!(parse("").unwrap().is_empty());
        assert_eq!(parse("/a=/b;/c=/d").unwrap().to_string(), "/a=/b;/c=/d");
    }
}
