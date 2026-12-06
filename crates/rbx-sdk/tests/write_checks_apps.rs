//! The real process check (the write checks' second tier), on Linux, where
//! neither rekordbox program runs: a harmless stand-in started under each
//! name the check looks for is found while it runs, by `apps_running`,
//! `write_checks` and a write call's own check.
//!
//! The stand-in is a copy of `/bin/sh` (a POSIX shell: dash on Debian and
//! Ubuntu) in a temp folder, renamed `rbxport`, `rekordbox` or
//! `rekordboxAgent` (Linux names a process by its file name), running
//! `read -r line`: it waits on its stdin, a pipe this test holds, and starts
//! nothing. Every one is killed and reaped when its guard drops, a failed
//! assert included, and should this test process itself be killed, its
//! stdin closes and it ends on its own. Nothing is left running.
//!
//! The tests assert only presence, so a machine where one of the programs
//! really runs cannot fail them. Feature `write`; libraries in temp folders
//! only.
#![cfg(all(feature = "write", target_os = "linux"))]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod edit_common;

use std::fs;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use edit_common::{click_wav, delete_granted, edit_granted, ids, library, row_only, set};
use rbx_sdk::testing::LibrarySpec;
use rbx_sdk::{
    apps_running, write_checks, AddOutcome, AddTrackOptions, DeleteOutcome, DeleteTracksOptions,
    EditField, EditOutcome, EditTrackOptions, RunningApp,
};

/// One test at a time starts a stand-in: a second one starting under
/// another name could change what the first reads (`rekordbox` beside
/// `rekordboxAgent` names the app only), and a copy being written while
/// another thread starts a process could make the start fail (`ETXTBSY`).
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// A stand-in process, killed and reaped on drop.
struct StandIn {
    child: Child,
    _dir: tempfile::TempDir,
}

impl Drop for StandIn {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The shell to copy.
fn shell() -> PathBuf {
    let shell = fs::canonicalize("/bin/sh").expect("this test needs /bin/sh");
    assert!(shell.is_file(), "{}", shell.display());
    shell
}

/// Starts a copy of `/bin/sh` named `name`, waiting on its stdin.
fn start_as(name: &str) -> StandIn {
    let dir = tempfile::tempdir().unwrap();
    let program = dir.path().join(name);
    fs::copy(shell(), &program).unwrap();
    let mut tries = 0;
    let child = loop {
        match Command::new(&program)
            .args(["-c", "read -r line"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(child) => break child,
            // The copy still open for writing elsewhere: try again shortly.
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy && tries < 20 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => panic!("cannot start {}: {e}", program.display()),
        }
    };
    let mut started = StandIn { child, _dir: dir };
    // A shell that cannot run under another name (a multi-call binary)
    // would end at once.
    std::thread::sleep(Duration::from_millis(100));
    assert!(
        started.child.try_wait().unwrap().is_none(),
        "the copy of /bin/sh named {name} ended at once"
    );
    started
}

/// Waits (up to 5 s) until the process check finds `app`.
fn found(app: RunningApp) -> bool {
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        if apps_running().contains(&app) {
            return true;
        }
        if Instant::now() > until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn each_program_is_found_while_it_runs() {
    let _one = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let t = Instant::now();
    let before = apps_running();
    eprintln!("one apps_running() took {:?}: {before:?}", t.elapsed());
    let dir = tempfile::tempdir().unwrap();
    let master = dir.path().join("master.db");
    for (name, app) in [
        ("rbxport", RunningApp::Rbxport),
        ("rekordbox", RunningApp::Rekordbox),
        ("rekordboxAgent", RunningApp::RekordboxAgent),
    ] {
        let stand_in = start_as(name);
        assert!(found(app), "{name} not found: {:?}", apps_running());
        assert!(
            write_checks(&master).unwrap().apps_running.contains(&app),
            "{name}"
        );
        drop(stand_in);
    }
}

/// The write calls run the real check: with `rbxport` running, each is
/// refused `app_running` naming it, with nothing written; with the override
/// each writes and records it.
#[test]
fn a_write_is_refused_while_rbxport_runs() {
    let _one = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let lib = library(&LibrarySpec::default());
    let local = click_wav(&lib.audio.join("r.wav"), 120.0, 4.0);
    let stand_in = start_as("rbxport");
    assert!(found(RunningApp::Rbxport));
    let before = fs::read(&lib.master).unwrap();

    let add = |override_write_checks| {
        rbx_sdk::add_track(
            &lib.master,
            &local,
            &AddTrackOptions {
                override_write_checks,
                ..row_only(None)
            },
        )
    };
    let edit = |override_write_checks| {
        rbx_sdk::edit_track(
            &lib.master,
            "10001",
            &set(EditField::Genre, "Techno"),
            &EditTrackOptions {
                override_write_checks,
                ..edit_granted(None)
            },
        )
    };
    let delete = |override_write_checks| {
        rbx_sdk::delete_tracks(
            &lib.master,
            &ids(&["10000"]),
            &DeleteTracksOptions {
                override_write_checks,
                ..delete_granted(None)
            },
        )
    };
    let refused = |reason: String, message: &str| {
        assert_eq!(reason, "app_running", "{message}");
        assert!(message.contains("rbxport"), "{message}");
    };
    match add(false) {
        AddOutcome::Refused(r) => refused(r.reason.to_string(), &r.message),
        other => panic!("{other:#?}"),
    }
    match edit(false) {
        EditOutcome::Refused(r) => refused(r.reason.to_string(), &r.message),
        other => panic!("{other:#?}"),
    }
    match delete(false) {
        DeleteOutcome::Refused(r) => refused(r.reason.to_string(), &r.message),
        other => panic!("{other:#?}"),
    }
    assert_eq!(fs::read(&lib.master).unwrap(), before, "nothing written");

    let recorded = |found: Option<rbx_sdk::WriteChecks>| {
        assert!(
            found.is_some_and(|f| f.apps_running.contains(&RunningApp::Rbxport)),
            "rbxport not recorded"
        );
    };
    match add(true) {
        AddOutcome::Added(a) => recorded(a.overridden_checks),
        other => panic!("{other:#?}"),
    }
    match edit(true) {
        EditOutcome::Edited(e) => recorded(e.overridden_checks),
        other => panic!("{other:#?}"),
    }
    match delete(true) {
        DeleteOutcome::Deleted(d) => recorded(d.overridden_checks),
        other => panic!("{other:#?}"),
    }
    drop(stand_in);
}
