//! The target guard every library edit shares (feature `write`): the copy
//! a write may go to, and the write checks, checked before anything is
//! written (`docs/library-edits.md`, *The target and the write checks*). It
//! only lists, stats, compares paths and reads the process list; it writes
//! nothing.
//!
//! Tier 1, the listing behind `not_at_rest`, is `library/in_use.rs`, built
//! with `rekordbox`: the public reads `library_in_use` and `write_checks`
//! run the same code, so the refusal and the reads can never disagree.
//! Tier 2, the process check behind `app_running`, is `library/apps.rs`
//! (rekordbox's part is upstream's own rule), given by the caller so a test
//! names the programs it wants. The override lifts those two refusals and
//! nothing else. When a tier finds something, the programs that have the
//! file open are looked for (`library/holders`): the refusal's message
//! names them, and so does what the guard gives; they refuse nothing by
//! themselves.
//!
//! `add_track` adds its own share-folder checks after it; `edit_track`,
//! `delete_tracks` and `edit_playlist` write no share folder and take the
//! guard as it is.

use std::fs;
use std::path::{Path, PathBuf};

use crate::library::holders;
use crate::library::in_use::PROCESS_CHECK;
pub(super) use crate::library::in_use::{folder_of, sidecar_names};
use crate::library::model::{Holder, RunningApp, WriteChecks};
use crate::library::open::{self, guard};

/// The refusal message of a read-only call (`docs/access.md`).
pub(super) const READ_ONLY_MESSAGE: &str =
    "read-only mode: the caller did not allow writes (AccessMode::ReadOnly)";

/// Why a target is refused. Each edit gives it its own refusal reason of
/// the same name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Problem {
    /// `not_at_rest`: the folder holds the database's sidecar files.
    NotAtRest,
    /// `target_unsafe`: not a plain copy the caller owns.
    Unsafe,
    /// `app_running`: rekordbox, its agent or rbxport runs on this machine.
    AppRunning,
    /// Not a refusal: the process check panicked. The write fails closed
    /// (`failed`, `internal`, `library_changed: false`); nothing was
    /// written.
    CheckFailed,
}

/// A target refused (or, for [`Problem::CheckFailed`], a check that
/// failed), and why in words.
#[derive(Debug)]
pub(super) struct Refusal {
    pub problem: Problem,
    pub message: String,
}

fn unsafe_target(message: impl Into<String>) -> Refusal {
    Refusal {
        problem: Problem::Unsafe,
        message: message.into(),
    }
}

/// What a write call checks its target with: the installed library's paths
/// (as the library reads find them), the process check (the real one, or a
/// test's), and whether the caller overrides the write checks.
pub(super) struct Checks<'a> {
    pub installed: &'a [PathBuf],
    pub apps: &'a dyn Fn() -> Vec<RunningApp>,
    pub overriding: bool,
}

/// The guard, in this order:
///
/// 1. Tier 1: the folder's listing, taken before any stat (a network file
///    system can answer a stat from a stale cache). The database's own
///    sidecar files are `not_at_rest`, unless the caller overrides the
///    write checks; the message names the programs that have the file
///    open. A folder that cannot be listed is `target_unsafe`.
/// 2. `master_db` is there, not a symlink, a regular file with one hard
///    link, and not the installed library: else `target_unsafe`, with or
///    without the override.
/// 3. Tier 2: rekordbox, its agent or rbxport running is `app_running`,
///    unless the caller overrides the write checks; the message names the
///    programs that have the file open. A panic in the process check is
///    caught: [`Problem::CheckFailed`], with or without the override.
///
/// Gives what the two tiers found (clear, or what the override let
/// through), with the holders when they found something. A holder, or a
/// look for them that fails, refuses nothing by itself.
pub(super) fn check(master_db: &Path, checks: &Checks<'_>) -> Result<WriteChecks, Refusal> {
    let shown = master_db.display();
    let sidecars = sidecar_names(master_db)
        .map_err(|e| unsafe_target(format!("cannot list the folder of {shown}: {e}")))?;
    if !sidecars.is_empty() && !checks.overriding {
        let holders = holders::look(master_db, &sidecars).ok();
        return Err(Refusal {
            problem: Problem::NotAtRest,
            message: not_at_rest_message(master_db, &sidecars, holders.as_deref()),
        });
    }
    let meta = fs::symlink_metadata(master_db)
        .map_err(|e| unsafe_target(format!("{shown} cannot be read: {e}")))?;
    if meta.file_type().is_symlink() {
        return Err(unsafe_target(format!(
            "{shown} is a symlink: pass the copy itself"
        )));
    }
    if !meta.is_file() {
        return Err(unsafe_target(format!("{shown} is not a regular file")));
    }
    one_link(&meta, master_db)?;
    open::refuse_installed(master_db, checks.installed)
        .map_err(|e| unsafe_target(e.to_string()))?;
    let apps_running = guard(PROCESS_CHECK, || (checks.apps)()).map_err(|e| Refusal {
        problem: Problem::CheckFailed,
        message: e.to_string(),
    })?;
    let mut found = WriteChecks {
        sidecars,
        apps_running,
        ..WriteChecks::default()
    };
    holders::fill(&mut found, master_db);
    if !found.apps_running.is_empty() && !checks.overriding {
        return Err(Refusal {
            problem: Problem::AppRunning,
            message: app_running_message(&found.apps_running, found.holders.as_deref()),
        });
    }
    Ok(found)
}

/// The `not_at_rest` message: what the listing found, the programs that
/// have the file open when they were looked up (`None`: the look failed),
/// and no more than those can show. With none found it never says nothing
/// has it open: only that no program of this user on this machine does.
fn not_at_rest_message(
    master_db: &Path,
    sidecars: &[String],
    holders: Option<&[Holder]>,
) -> String {
    let found = format!(
        "{} looks in use: its folder holds {}, the database's SQLite sidecar files",
        master_db.display(),
        sidecars.join(", ")
    );
    let who = match holders {
        None => " (something has it open, or stopped without closing it)".to_string(),
        Some([]) => ", and no program of yours on this machine has it open (the sidecar files \
                     may be orphaned, left by a program that stopped, or belong to a program \
                     on another machine)"
            .to_string(),
        Some(holders) => format!(", and it is open by {}", holders_named(holders)),
    };
    let close = match holders {
        Some([_, _, ..]) => "close the programs that have it open",
        _ => "close the program that has it open",
    };
    format!("{found}{who}: {close}, or override the write checks")
}

/// The `app_running` message, each program found named, and the programs
/// that have the file open when they were looked up (`None`: the look
/// failed).
fn app_running_message(apps: &[RunningApp], holders: Option<&[Holder]>) -> String {
    let names: Vec<String> = apps.iter().map(|app| app.label().to_string()).collect();
    let (verb, them) = if names.len() <= 1 {
        ("is", "it")
    } else {
        ("are", "them")
    };
    let who = match holders {
        None => String::new(),
        Some([]) => ", though no program of yours on this machine has it open now".to_string(),
        Some(holders) => format!("; it is open by {}", holders_named(holders)),
    };
    format!(
        "{} {verb} running on this machine and may have this library open{who}: quit {them}, or \
         override the write checks",
        in_words(&names)
    )
}

/// Holders in words: `sqlite3 (pid 4121) and python3 (pid 77)`.
fn holders_named(holders: &[Holder]) -> String {
    let named: Vec<String> = holders
        .iter()
        .map(|holder| format!("{} (pid {})", holder.name, holder.pid))
        .collect();
    in_words(&named)
}

/// `a`, `a and b`, `a, b and c`; `nothing` for none.
fn in_words(items: &[String]) -> String {
    match items {
        [] => String::from("nothing"),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// What an outcome records as overridden: what the checks found, when the
/// caller overrode them and they found something; else `None`.
pub(super) fn overridden(found: WriteChecks, override_checks: bool) -> Option<WriteChecks> {
    (override_checks && !found.is_clear()).then_some(found)
}

/// The target has one hard link: a write through it would otherwise change
/// the file under its other names too.
#[cfg(unix)]
fn one_link(meta: &fs::Metadata, master_db: &Path) -> Result<(), Refusal> {
    use std::os::unix::fs::MetadataExt;
    if meta.nlink() == 1 {
        return Ok(());
    }
    Err(unsafe_target(format!(
        "{} has {} hard links: a write would change the other names too",
        master_db.display(),
        meta.nlink()
    )))
}

/// Where hard links cannot be counted, every target is refused.
#[cfg(not(unix))]
fn one_link(_meta: &fs::Metadata, _master_db: &Path) -> Result<(), Refusal> {
    Err(unsafe_target(
        "hard links cannot be checked on this platform",
    ))
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::library::library_in_use;

    fn none() -> Vec<RunningApp> {
        Vec::new()
    }

    fn checks(apps: &dyn Fn() -> Vec<RunningApp>, override_checks: bool) -> Checks<'_> {
        Checks {
            installed: &[],
            apps,
            overriding: override_checks,
        }
    }

    /// The refusal and the public read are one listing: for each folder the
    /// guard refuses `not_at_rest` exactly when the read says in use, and
    /// names the read's files, in its order. rekordbox's other files and
    /// another database's sidecar files are not in use.
    #[test]
    fn not_at_rest_is_the_in_use_read() {
        let dir = tempfile::tempdir().unwrap();
        let master = dir.path().join("master.db");
        fs::write(&master, b"db").unwrap();
        let sets: [(&[&str], bool); 6] = [
            (&[], false),
            (&["master.db-wal"], true),
            (&["MASTER.DB-SHM", "master.db-journal"], true),
            (
                &[
                    "networkRecommend.db",
                    "AUTOMIXPLAYLIST6.XML",
                    "masterPlaylists6.xml",
                    "networkAnalyze6.db",
                    "master.backup2.db",
                ],
                false,
            ),
            (&["other.db-wal", "copy.db-SHM", "x.db-journal"], false),
            (&["notes.xml", "copy.db", "wal"], false),
        ];
        for (names, in_use) in sets {
            for name in names {
                fs::write(dir.path().join(name), b"").unwrap();
            }
            let read = library_in_use(&master).unwrap();
            assert_eq!(read.in_use, in_use, "{names:?}");
            match check(&master, &checks(&none, false)) {
                Ok(found) => {
                    assert!(!read.in_use, "{names:?}");
                    assert!(found.is_clear(), "{names:?}");
                }
                Err(refusal) => {
                    assert!(read.in_use, "{names:?}");
                    assert_eq!(refusal.problem, Problem::NotAtRest);
                    assert!(
                        refusal.message.starts_with(&format!(
                            "{} looks in use: its folder holds {}, the database's SQLite sidecar \
                             files",
                            master.display(),
                            read.files.join(", ")
                        )),
                        "{}",
                        refusal.message
                    );
                    // Nothing holds them: looked for, and none found.
                    #[cfg(any(target_os = "linux", target_os = "macos"))]
                    assert!(
                        refusal.message.contains(
                            "and no program of yours on this machine has it open (the sidecar \
                             files may be orphaned"
                        ),
                        "{}",
                        refusal.message
                    );
                }
            }
            for name in names {
                fs::remove_file(dir.path().join(name)).unwrap();
            }
        }
    }

    /// The order: the listing first (so the programs are not asked when it
    /// refuses), the stats and the installed library next, the programs
    /// last. The override lifts the listing's and the programs' refusals,
    /// and nothing else.
    #[test]
    fn the_order_and_what_the_override_lifts() {
        let dir = tempfile::tempdir().unwrap();
        let master = dir.path().join("master.db");
        fs::write(&master, b"db").unwrap();
        let asked = Cell::new(0);
        let running = || {
            asked.set(asked.get() + 1);
            vec![RunningApp::Rbxport]
        };

        // Clear: the holders are not looked for.
        assert_eq!(
            check(&master, &checks(&none, false)).unwrap(),
            WriteChecks::default()
        );

        // A program running: refused, or let through and recorded, with
        // the holders looked for (none here).
        let refusal = check(&master, &checks(&running, false)).unwrap_err();
        assert_eq!(refusal.problem, Problem::AppRunning);
        assert!(
            refusal
                .message
                .starts_with("rbxport is running on this machine and may have this library open")
                && refusal
                    .message
                    .ends_with(": quit it, or override the write checks"),
            "{}",
            refusal.message
        );
        let found = check(&master, &checks(&running, true)).unwrap();
        assert_eq!(found.apps_running, [RunningApp::Rbxport]);
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        assert_eq!(found.holders, Some(vec![]));
        assert_eq!(asked.get(), 2);

        // Sidecar files and a program: the listing refuses first, and the
        // programs are not asked.
        fs::write(dir.path().join("master.db-wal"), b"").unwrap();
        fs::write(dir.path().join("master.db-shm"), b"").unwrap();
        let refusal = check(&master, &checks(&running, false)).unwrap_err();
        assert_eq!(refusal.problem, Problem::NotAtRest);
        assert_eq!(asked.get(), 2);
        // Overridden: both recorded.
        let found = check(&master, &checks(&running, true)).unwrap();
        assert_eq!(
            (found.sidecars.clone(), found.apps_running.clone()),
            (
                vec!["master.db-shm".into(), "master.db-wal".into()],
                vec![RunningApp::Rbxport]
            )
        );
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        assert_eq!(
            (found.holders.clone(), found.holders_error.clone()),
            (Some(vec![]), None)
        );
        assert_eq!(overridden(found.clone(), true), Some(found.clone()));
        assert_eq!(overridden(found, false), None);
        assert_eq!(overridden(WriteChecks::default(), true), None);

        // The override never lifts target_unsafe: a symlink, two hard
        // links, a folder, nothing there, the installed library. The
        // programs are not asked.
        let asked_before = asked.get();
        let link = dir.path().join("link.db");
        std::os::unix::fs::symlink(&master, &link).unwrap();
        let hard = dir.path().join("hard.db");
        fs::hard_link(&master, &hard).unwrap();
        let folder = dir.path().join("folder.db");
        fs::create_dir(&folder).unwrap();
        for (target, says) in [
            (link.clone(), "is a symlink"),
            (master.clone(), "2 hard links"),
            (folder, "not a regular file"),
            (dir.path().join("none.db"), "cannot be read"),
        ] {
            let refusal = check(&target, &checks(&running, true)).unwrap_err();
            assert_eq!(refusal.problem, Problem::Unsafe, "{says}");
            assert!(refusal.message.contains(says), "{}", refusal.message);
        }
        fs::remove_file(&hard).unwrap();
        let installed = [master.clone()];
        let refusal = check(
            &master,
            &Checks {
                installed: &installed,
                apps: &running,
                overriding: true,
            },
        )
        .unwrap_err();
        assert_eq!(refusal.problem, Problem::Unsafe);
        assert!(
            refusal.message.contains("installed library"),
            "{}",
            refusal.message
        );
        assert_eq!(asked.get(), asked_before, "not asked past a refusal");
    }

    /// A process check that panics fails the guard closed, with or without
    /// the override.
    #[test]
    fn a_panicking_process_check_fails_closed() {
        let dir = tempfile::tempdir().unwrap();
        let master = dir.path().join("master.db");
        fs::write(&master, b"db").unwrap();
        let panics = || -> Vec<RunningApp> { std::panic::panic_any("boom in the process list") };
        for overriding in [false, true] {
            let failure = check(&master, &checks(&panics, overriding)).unwrap_err();
            assert_eq!(failure.problem, Problem::CheckFailed);
            assert!(
                failure
                    .message
                    .contains("checking the programs running panicked")
                    && failure.message.contains("boom in the process list"),
                "{}",
                failure.message
            );
        }
    }

    #[test]
    fn each_program_found_is_named() {
        assert_eq!(
            app_running_message(&[RunningApp::RekordboxAgent], None),
            "rekordbox's agent is running on this machine and may have this library open: quit \
             it, or override the write checks"
        );
        assert_eq!(
            app_running_message(&[RunningApp::Rekordbox, RunningApp::Rbxport], None),
            "rekordbox and rbxport are running on this machine and may have this library open: \
             quit them, or override the write checks"
        );
        assert_eq!(
            app_running_message(
                &[
                    RunningApp::Rekordbox,
                    RunningApp::RekordboxAgent,
                    RunningApp::Rbxport
                ],
                None
            ),
            "rekordbox, rekordbox's agent and rbxport are running on this machine and may have \
             this library open: quit them, or override the write checks"
        );
    }

    fn holder(pid: u32, name: &str) -> Holder {
        Holder {
            pid,
            name: name.into(),
        }
    }

    /// The holders in the messages: each with its pid when found; "no
    /// program of yours on this machine" when none was (never "nothing has
    /// it open"); the message as before when the look failed.
    #[test]
    fn the_messages_name_the_holders() {
        let master = Path::new("/work/library/master.db");
        let sidecars = ["master.db-shm".to_string(), "master.db-wal".to_string()];
        let start = "/work/library/master.db looks in use: its folder holds master.db-shm, \
                     master.db-wal, the database's SQLite sidecar files";
        let end = ": close the program that has it open, or override the write checks";
        assert_eq!(
            not_at_rest_message(master, &sidecars, None),
            format!("{start} (something has it open, or stopped without closing it){end}")
        );
        assert_eq!(
            not_at_rest_message(master, &sidecars, Some(&[])),
            format!(
                "{start}, and no program of yours on this machine has it open (the sidecar files \
                 may be orphaned, left by a program that stopped, or belong to a program on \
                 another machine){end}"
            )
        );
        assert_eq!(
            not_at_rest_message(master, &sidecars, Some(&[holder(4121, "sqlitebrowser")])),
            format!("{start}, and it is open by sqlitebrowser (pid 4121){end}")
        );
        assert_eq!(
            not_at_rest_message(
                master,
                &sidecars,
                Some(&[
                    holder(77, "python3"),
                    holder(612, "rekordbox"),
                    holder(4121, "sqlite3")
                ])
            ),
            format!(
                "{start}, and it is open by python3 (pid 77), rekordbox (pid 612) and sqlite3 \
                 (pid 4121): close the programs that have it open, or override the write checks"
            )
        );

        let apps = [RunningApp::Rbxport];
        assert_eq!(
            app_running_message(&apps, Some(&[])),
            "rbxport is running on this machine and may have this library open, though no \
             program of yours on this machine has it open now: quit it, or override the write \
             checks"
        );
        assert_eq!(
            app_running_message(
                &[RunningApp::Rekordbox, RunningApp::Rbxport],
                Some(&[holder(812, "rbxport"), holder(900, "sqlite3")])
            ),
            "rekordbox and rbxport are running on this machine and may have this library open; \
             it is open by rbxport (pid 812) and sqlite3 (pid 900): quit them, or override the \
             write checks"
        );
    }
}
