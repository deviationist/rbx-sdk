//! The read-only probe's API: a diagnostic outside the schema promise
//! (`#[doc(hidden)]`). Owned by slice S0 from here on (`src/tags/probe/**`);
//! the types below are placeholders S0 replaces with its own.

use std::path::Path;

use serde::{Deserialize, Serialize};

/// Who is running: the user and groups the owner rule compares a file's owner
/// and group with.
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Runner {
    pub uid: u32,
    pub groups: Vec<u32>,
}

impl Runner {
    /// The current process's user, its supplementary groups and its
    /// effective group.
    #[doc(hidden)]
    #[must_use]
    #[cfg(unix)]
    pub fn current() -> Self {
        // The effective group too: `getgroups` need not list it, and it is
        // the group a new file gets.
        let mut groups: Vec<u32> = rustix::process::getgroups()
            .unwrap_or_default()
            .iter()
            .map(|g| g.as_raw())
            .collect();
        let egid = rustix::process::getegid().as_raw();
        if !groups.contains(&egid) {
            groups.push(egid);
        }
        Self {
            uid: rustix::process::getuid().as_raw(),
            groups,
        }
    }

    /// Not unix: no user, no groups.
    #[doc(hidden)]
    #[must_use]
    #[cfg(not(unix))]
    pub fn current() -> Self {
        Self {
            uid: 0,
            groups: Vec::new(),
        }
    }
}

/// What the probe found out about one file. A stub: S0 defines the fields.
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProbeFile {
    pub path: String,
    /// `Some` while the probe is a stub, or when the file could not be probed.
    pub error: Option<String>,
}

/// What the probe found out about one folder. A stub: S0 defines the fields.
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProbeFolder {
    pub path: String,
    /// `Some` while the probe is a stub, or when the folder could not be probed.
    pub error: Option<String>,
}

const NOT_IMPLEMENTED: &str = "not implemented in the contract release";

/// Probes one file, read-only.
#[doc(hidden)]
#[must_use]
pub fn probe_file(path: &Path, runner: &Runner) -> ProbeFile {
    let _ = runner;
    ProbeFile {
        path: path.to_string_lossy().into_owned(),
        error: Some(NOT_IMPLEMENTED.into()),
    }
}

/// Probes one folder, read-only.
#[doc(hidden)]
#[must_use]
pub fn probe_folder(path: &Path) -> ProbeFolder {
    ProbeFolder {
        path: path.to_string_lossy().into_owned(),
        error: Some(NOT_IMPLEMENTED.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_runner_is_the_current_user() {
        let runner = Runner::current();
        #[cfg(unix)]
        assert_eq!(runner.uid, rustix::process::getuid().as_raw());
        #[cfg(unix)]
        assert!(runner.groups.contains(&rustix::process::getegid().as_raw()));
        let _ = runner;
    }

    #[test]
    fn the_stubs_say_so() {
        let runner = Runner::current();
        assert!(probe_file(Path::new("a.mp3"), &runner).error.is_some());
        assert!(probe_folder(Path::new("d")).error.is_some());
    }
}
