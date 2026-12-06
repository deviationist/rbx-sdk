//! The write checks' second tier: rekordbox, its agent or rbxport running on
//! this machine (`docs/library.md`, *Write checks*). Read only: one process
//! list per question, names only.
//!
//! **Which part is whose.** rekordbox and its agent are upstream's own rule,
//! called as it is: `rbl_db::is_rekordbox_running` (the app or its agent,
//! the rule upstream applies before it writes the installed library) and
//! `rbl_db::is_rekordbox_app_running` (the app alone), which together name
//! which one runs. Upstream has no rbxport check, so that one is the SDK's
//! own, on the same `sysinfo` call upstream's checks make, and with the same
//! kind of name rule: `rbxport` or `rbxport.exe`, compared lowercased, and
//! nothing else (`rbxport-helper` is not rbxport). If upstream adds one, the
//! SDK wraps it and drops its own.
//!
//! The same code on every OS: neither rekordbox program runs on Linux, so
//! there the check finds nothing unless a process has one of those names.

use super::model::RunningApp;

/// rekordbox, its agent or rbxport running on this machine, sorted; empty
/// for none.
///
/// rekordbox through upstream's library rule: `is_rekordbox_running` (the
/// app or its agent) first; only when it is true, `is_rekordbox_app_running`
/// tells them apart. The app running is [`RunningApp::Rekordbox`] (also
/// when the agent runs beside it: upstream gives no agent-only check, and
/// the SDK does not copy its name rule); the rule true while the app is not
/// is [`RunningApp::RekordboxAgent`]. rbxport through the SDK's own scan
/// ([`RunningApp::Rbxport`]). So Linux pays two scans, one per rule.
///
/// A running program does not say which library it has open: the answer is
/// about the machine, not about any library. Only this machine's processes
/// are seen. On Linux the process list also has each thread under its own
/// name, so a thread named `rbxport` or `rekordbox` counts: the safe
/// direction.
///
/// A panic in the process list unwinds out of this call; `write_checks`,
/// `check_library` and the write calls catch it.
#[must_use]
pub fn apps_running() -> Vec<RunningApp> {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(apps) = stand_in::current() {
        return apps;
    }
    let rekordbox = rbl_db::is_rekordbox_running();
    let app = rekordbox && rbl_db::is_rekordbox_app_running();
    let mut found: Vec<RunningApp> = rekordbox_named(rekordbox, app).into_iter().collect();
    if rbxport_running() {
        found.push(RunningApp::Rbxport);
    }
    found.sort();
    found
}

/// Which rekordbox program upstream's two answers name: `any` is
/// `is_rekordbox_running`, `app` is `is_rekordbox_app_running`.
fn rekordbox_named(any: bool, app: bool) -> Option<RunningApp> {
    match (any, app) {
        (false, _) => None,
        (true, true) => Some(RunningApp::Rekordbox),
        (true, false) => Some(RunningApp::RekordboxAgent),
    }
}

/// A process name that is rbxport's app: `rbxport`, or `rbxport.exe` on
/// Windows, compared lowercased (the SDK's own rule; upstream has none).
fn is_rbxport(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name == "rbxport" || name == "rbxport.exe"
}

/// rbxport is running: one process list with no details, the call
/// upstream's `process_running` makes (`rbl-db`, `lib.rs`).
fn rbxport_running() -> bool {
    use sysinfo::{ProcessRefreshKind, RefreshKind, System};
    let system =
        System::new_with_specifics(RefreshKind::new().with_processes(ProcessRefreshKind::new()));
    system
        .processes()
        .values()
        .any(|process| is_rbxport(&process.name().to_string_lossy()))
}

/// The process check's stand-in for tests (feature `test-support`):
/// `testing::with_apps_running` sets it for the calling thread only. Unset,
/// the real check runs.
#[cfg(any(test, feature = "test-support"))]
pub(crate) mod stand_in {
    use std::cell::RefCell;

    use super::RunningApp;

    thread_local! {
        static APPS: RefCell<Option<Vec<RunningApp>>> = const { RefCell::new(None) };
    }

    /// What this thread's stand-in answers, if one is set.
    pub(crate) fn current() -> Option<Vec<RunningApp>> {
        APPS.with(|apps| apps.borrow().clone())
    }

    /// Sets (or with `None` clears) this thread's stand-in; gives the one
    /// it replaces.
    pub(crate) fn replace(apps: Option<Vec<RunningApp>>) -> Option<Vec<RunningApp>> {
        APPS.with(|stored| stored.replace(apps))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rbxport_is_its_name_exactly() {
        for name in ["rbxport", "RBXPORT.EXE", "Rbxport", "rbxport.exe"] {
            assert!(is_rbxport(name), "{name}");
        }
        for name in [
            "rbxport-helper",
            "xrbxport",
            "rbxport.app",
            "rbxpor",
            "rekordbox",
            "",
        ] {
            assert!(!is_rbxport(name), "{name}");
        }
    }

    /// The app is named when it runs, the agent only when upstream's rule
    /// holds while the app does not.
    #[test]
    fn the_app_and_the_agent_from_upstreams_two_answers() {
        assert_eq!(rekordbox_named(false, false), None);
        // The app check runs only when the first is true; a stray answer
        // without it names nothing.
        assert_eq!(rekordbox_named(false, true), None);
        assert_eq!(rekordbox_named(true, true), Some(RunningApp::Rekordbox));
        assert_eq!(
            rekordbox_named(true, false),
            Some(RunningApp::RekordboxAgent)
        );
    }

    /// The stand-in answers on its own thread only, and clears.
    #[test]
    fn the_stand_in_is_per_thread() {
        let before = stand_in::replace(Some(vec![RunningApp::Rbxport]));
        assert_eq!(before, None);
        assert_eq!(apps_running(), [RunningApp::Rbxport]);
        let other = std::thread::spawn(stand_in::current).join().unwrap();
        assert_eq!(other, None);
        assert_eq!(stand_in::replace(None), Some(vec![RunningApp::Rbxport]));
        assert_eq!(stand_in::current(), None);
    }

    #[test]
    fn names_in_json_and_in_words() {
        for (app, json, words) in [
            (RunningApp::Rekordbox, "rekordbox", "rekordbox"),
            (
                RunningApp::RekordboxAgent,
                "rekordbox_agent",
                "rekordbox's agent",
            ),
            (RunningApp::Rbxport, "rbxport", "rbxport"),
        ] {
            assert_eq!(serde_json::to_value(app).unwrap(), json);
            assert_eq!(app.as_str(), json);
            assert_eq!(app.to_string(), json);
            assert_eq!(app.label(), words);
        }
        let mut sorted = vec![
            RunningApp::Rbxport,
            RunningApp::RekordboxAgent,
            RunningApp::Rekordbox,
        ];
        sorted.sort();
        assert_eq!(
            sorted,
            [
                RunningApp::Rekordbox,
                RunningApp::RekordboxAgent,
                RunningApp::Rbxport
            ]
        );
    }
}
