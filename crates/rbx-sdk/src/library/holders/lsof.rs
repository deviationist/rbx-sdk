//! The holders on macOS: `/usr/sbin/lsof`, which ships with macOS.
//!
//! `/usr/sbin/lsof +c 0 -w -n -P -F pc -- <file>…`: the absolute path, no
//! shell, fixed arguments with the files after `--`, the environment
//! cleared but `LC_ALL=C`, stdin closed. Killed when it has not answered
//! within [`LIMIT`] (the whole look, a retry included): the holders are
//! then not known. Its `-F` output is meant for programs: a `p<pid>` line
//! starts a process and a `c<name>` line names it; every other field is
//! passed over. Its stderr is read only to see whether it said anything
//! (`-w` keeps warnings off it, so what is left is an error); the text is
//! never shown.
//!
//! lsof exits 1 both when a file named is not open and when it meets an
//! error, such as a file that vanished between the look's listing and the
//! run. So:
//!
//! - exit 0 with output, or exit 1 with output and nothing on stderr: the
//!   holders it names;
//! - exit 1 with no output and no error: none, once the files are seen
//!   unchanged (same device and inode) after the run;
//! - exit 1 with an error on stderr: not known, unless the files changed
//!   during the run;
//! - when they changed (one gone, or replaced), lsof runs once more on the
//!   files there now; a second change is not known either;
//! - any other exit, a signal, or output the parser cannot read is an
//!   error, never a guess.
//!
//! Why `lsof` and not the `libproc` crate: that crate builds its bindings
//! with `bindgen` at build time (libclang on every Mac that builds the SDK),
//! and the workspace denies `unsafe`, which rules out calling `proc_pidinfo`
//! directly (`docs/plans/write-checks.md`, *Holders*). lsof sees this
//! user's processes only.
//!
//! The run and the parser are compiled on every unix, so the Linux gate
//! builds, lints and tests them (the run with stand-in programs, the parser
//! on recorded output); only the call with lsof's path is macOS's.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use std::ffi::OsString;
use std::fs;
use std::io::{self, Read};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, ChildStdout, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use super::LIMIT;
use crate::error::{ErrorInfo, LibraryError};
use crate::library::model::Holder;

/// Where macOS keeps `lsof`.
const LSOF: &str = "/usr/sbin/lsof";

/// How often the run looks whether the program has ended.
const POLL: Duration = Duration::from_millis(10);

/// How long a killed program is waited for before it is left to a thread
/// of its own to reap.
const REAP: Duration = Duration::from_secs(1);

/// More output than this is not an answer for a few files.
const MAX_OUTPUT: u64 = 1 << 20;

/// stderr is only looked at for whether it is empty.
const MAX_ERRORS: u64 = 1 << 16;

/// The processes that hold one of `files` open, as `lsof` names them.
pub(super) fn holders(files: &[PathBuf]) -> Result<Vec<Holder>, ErrorInfo> {
    holders_with(Path::new(LSOF), files, LIMIT)
}

/// A file looked for, and its device and inode when the look began.
type Seen = Vec<(PathBuf, (u64, u64))>;

/// `files` that are a regular file now, with their device and inode.
fn seen(files: &[PathBuf]) -> Seen {
    files
        .iter()
        .filter_map(|file| {
            let meta = fs::metadata(file).ok().filter(fs::Metadata::is_file)?;
            Some((file.clone(), (meta.dev(), meta.ino())))
        })
        .collect()
}

/// [`holders`] with the program and the limit given, so a test can stand
/// in for lsof.
fn holders_with(
    program: &Path,
    files: &[PathBuf],
    limit: Duration,
) -> Result<Vec<Holder>, ErrorInfo> {
    let started = Instant::now();
    let mut before = seen(files);
    for attempt in 0..2 {
        if before.is_empty() {
            // Nothing there to hold.
            return Ok(Vec::new());
        }
        let left = limit.saturating_sub(started.elapsed());
        if left.is_zero() {
            return Err(unreadable(over_time(program, limit)));
        }
        let paths: Vec<PathBuf> = before.iter().map(|(path, _)| path.clone()).collect();
        let ran = run(program, &arguments(&paths), left).map_err(|e| match e {
            Stopped::Error(info) => info,
            Stopped::OverTime => unreadable(over_time(program, limit)),
        })?;
        let said = said(ran.code, &ran.stdout, ran.errors).map_err(|e| e.info())?;
        let nothing = match said {
            Said::Holders(found) => return Ok(found),
            Said::NoneOpen => true,
            Said::Failed => false,
        };
        let after = seen(&paths);
        if after == before {
            return if nothing {
                Ok(Vec::new())
            } else {
                Err(unreadable(format!(
                    "lsof's answer cannot be read: {} reported an error",
                    program.display()
                )))
            };
        }
        if attempt == 1 {
            break;
        }
        // A file went or was replaced during the run: once more, on the
        // files there now.
        before = after;
    }
    Err(unreadable(
        "lsof's answer cannot be read: the files changed while it looked, twice".into(),
    ))
}

fn over_time(program: &Path, limit: Duration) -> String {
    format!(
        "{} did not answer within {} s and was stopped",
        program.display(),
        limit.as_secs_f32()
    )
}

/// lsof's fixed arguments, then the files: `+c 0` the whole command name,
/// `-w` no warnings, `-n -P` no name lookups, `-F pc` the pid and the
/// command name for programs to read, `--` the end of the options.
fn arguments(files: &[PathBuf]) -> Vec<OsString> {
    ["+c", "0", "-w", "-n", "-P", "-F", "pc", "--"]
        .into_iter()
        .map(OsString::from)
        .chain(files.iter().map(|file| file.as_os_str().to_owned()))
        .collect()
}

/// What a program run gave: its exit code (`None` when a signal ended it),
/// its stdout, and whether it wrote anything on stderr.
struct Ran {
    code: Option<i32>,
    stdout: Vec<u8>,
    errors: bool,
}

/// Why a run gave no [`Ran`].
#[derive(Debug)]
enum Stopped {
    /// It did not answer within the limit, and was killed.
    OverTime,
    /// It could not be started, waited for or read.
    Error(ErrorInfo),
}

/// Runs `program` with `args`: no shell, the environment cleared but
/// `LC_ALL=C`, stdin closed, stdout and stderr read (each up to a bound).
/// Not answered within `limit` (ended and both read): killed, and
/// [`Stopped::OverTime`].
fn run(program: &Path, args: &[OsString], limit: Duration) -> Result<Ran, Stopped> {
    let shown = program.display();
    let started = Instant::now();
    let mut child = Command::new(program)
        .args(args)
        .env_clear()
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| {
            let message = format!("cannot run {shown}: {e}");
            Stopped::Error(if e.kind() == io::ErrorKind::NotFound {
                LibraryError::NotFound(message).info()
            } else {
                LibraryError::Unreadable(message).info()
            })
        })?;
    // Both pipes are read beside the wait, so a full pipe never stalls the
    // program, and the wait for them is bounded too (a program that leaves
    // a child holding a pipe).
    let readers = match (child.stdout.take(), child.stderr.take()) {
        (Some(stdout), Some(stderr)) => read_out(stdout, stderr),
        _ => None,
    };
    let Some((stdout, stderr)) = readers else {
        stop(child);
        return Err(Stopped::Error(unreadable(format!(
            "cannot read the output of {shown}"
        ))));
    };
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() < limit => thread::sleep(POLL),
            Ok(None) => {
                stop(child);
                return Err(Stopped::OverTime);
            }
            Err(e) => {
                stop(child);
                return Err(Stopped::Error(unreadable(format!(
                    "cannot wait for {shown}: {e}"
                ))));
            }
        }
    };
    let read = |output: &Receiver<io::Result<Vec<u8>>>| {
        let left = limit
            .saturating_sub(started.elapsed())
            .max(Duration::from_millis(100));
        match output.recv_timeout(left) {
            Ok(Ok(bytes)) => Ok(bytes),
            Ok(Err(e)) => Err(Stopped::Error(unreadable(format!(
                "cannot read the output of {shown}: {e}"
            )))),
            Err(_) => Err(Stopped::OverTime),
        }
    };
    let out = read(&stdout)?;
    let errors = read(&stderr)?;
    if u64::try_from(out.len()).unwrap_or(u64::MAX) > MAX_OUTPUT {
        return Err(Stopped::Error(unreadable(format!(
            "{shown} gave more than {MAX_OUTPUT} bytes"
        ))));
    }
    Ok(Ran {
        code: status.code(),
        stdout: out,
        errors: !errors.is_empty(),
    })
}

type Output = Receiver<io::Result<Vec<u8>>>;

/// A thread for each pipe, reading it to its end (up to its bound) and
/// sending what it read; `None` when a thread cannot start.
fn read_out(stdout: ChildStdout, stderr: ChildStderr) -> Option<(Output, Output)> {
    Some((
        read_in_thread(stdout, MAX_OUTPUT + 1, "rbx-sdk-lsof-out")?,
        read_in_thread(stderr, MAX_ERRORS, "rbx-sdk-lsof-err")?,
    ))
}

fn read_in_thread(pipe: impl Read + Send + 'static, bound: u64, name: &str) -> Option<Output> {
    let (sender, output) = mpsc::channel();
    thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            let mut buf = Vec::new();
            let read = pipe.take(bound).read_to_end(&mut buf).map(|_| buf);
            let _ = sender.send(read);
        })
        .ok()?;
    Some(output)
}

/// Kills a child that is still running and waits up to [`REAP`] for it to
/// end; one that has not by then (stuck in the kernel) is reaped by a
/// thread of its own, so the call returns all the same.
fn stop(mut child: Child) {
    let _ = child.kill();
    let until = Instant::now() + REAP;
    while Instant::now() < until {
        match child.try_wait() {
            Ok(Some(_)) => return,
            Ok(None) => thread::sleep(POLL),
            Err(_) => break,
        }
    }
    let _ = thread::Builder::new()
        .name("rbx-sdk-lsof-reap".into())
        .spawn(move || {
            let _ = child.wait();
        });
}

fn unreadable(message: String) -> ErrorInfo {
    LibraryError::Unreadable(message).info()
}

/// What one run of lsof said.
#[derive(Debug, PartialEq, Eq)]
enum Said {
    /// These processes hold the files: exit 0 with output, or exit 1 with
    /// output and no error (one of the files named is not open).
    Holders(Vec<Holder>),
    /// Exit 1 with no output and no error: none, if the files did not
    /// change during the run.
    NoneOpen,
    /// Exit 1 with an error on stderr: not known, unless the files changed
    /// during the run (lsof reports a file that vanished).
    Failed,
}

/// What lsof's exit, output and stderr say. Exit 0 with nothing named,
/// another exit, a signal, or output the parser cannot read is an error.
fn said(code: Option<i32>, stdout: &[u8], errors: bool) -> Result<Said, LibraryError> {
    let cannot =
        |why: String| LibraryError::Unreadable(format!("lsof's answer cannot be read: {why}"));
    match code {
        Some(0) if stdout.is_empty() => Err(cannot(
            "it found the files open but named no program".into(),
        )),
        Some(1) if errors => Ok(Said::Failed),
        Some(1) if stdout.is_empty() => Ok(Said::NoneOpen),
        // Exit 0, or exit 1 naming some with no error.
        Some(0 | 1) => parse(stdout).map(Said::Holders).map_err(cannot),
        Some(code) => Err(cannot(format!("it exited with {code}"))),
        None => Err(cannot("a signal ended it".into())),
    }
}

/// lsof's `-F` output, one field per line, each line a field letter and
/// its value and a newline: `p<pid>` starts a process, `c<name>` names it
/// (once), and every other field (the `f<fd>` lines lsof gives for each
/// file, and any other) is passed over. Empty output is no process. A line
/// cut short (no newline at the end, an empty line, a field with no
/// value), a pid that is not a number, a name before any process or a
/// process with no name is an error: the holders are then not known,
/// rather than guessed. A process listed twice is given twice (the caller
/// keeps each pid once).
fn parse(stdout: &[u8]) -> Result<Vec<Holder>, String> {
    let Some(body) = stdout.strip_suffix(b"\n") else {
        return if stdout.is_empty() {
            Ok(Vec::new())
        } else {
            Err("the last line is cut short".into())
        };
    };
    let mut found = Vec::new();
    let mut current: Option<(u32, Option<String>)> = None;
    for line in body.split(|&byte| byte == b'\n') {
        let Some((&field, value)) = line.split_first() else {
            return Err("an empty line".into());
        };
        match field {
            b'p' => {
                finish(current.take(), &mut found)?;
                current = Some((pid(value)?, None));
            }
            b'c' => {
                let Some((pid, name)) = current.as_mut() else {
                    return Err("a name before any process".into());
                };
                if name.is_some() {
                    return Err(format!("process {pid} is named twice"));
                }
                if value.is_empty() {
                    return Err(format!("process {pid} has an empty name"));
                }
                *name = Some(String::from_utf8_lossy(value).into_owned());
            }
            _ => {}
        }
    }
    finish(current, &mut found)?;
    Ok(found)
}

/// A `p` field's value: digits only, not 0.
fn pid(value: &[u8]) -> Result<u32, String> {
    std::str::from_utf8(value)
        .ok()
        .filter(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|digits| digits.parse::<u32>().ok())
        .filter(|&pid| pid > 0)
        .ok_or_else(|| format!("`{}` is not a process id", String::from_utf8_lossy(value)))
}

/// The process read so far, kept once it has its name.
fn finish(current: Option<(u32, Option<String>)>, found: &mut Vec<Holder>) -> Result<(), String> {
    let Some((pid, name)) = current else {
        return Ok(());
    };
    let name = name.ok_or_else(|| format!("process {pid} has no name"))?;
    found.push(Holder { pid, name });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorKind;

    fn holder(pid: u32, name: &str) -> Holder {
        Holder {
            pid,
            name: name.into(),
        }
    }

    /// `lsof +c 0 -w -n -P -F pc -- <master.db> <master.db-wal>` with one
    /// program holding both: macOS gives a `p` and a `c` line per process,
    /// and an `f` line per file it holds.
    const ONE: &[u8] = b"p4121\ncsqlitebrowser\nf5\nf6\n";

    /// Several programs, one of them rekordbox with three of the files,
    /// another with a name that has spaces (`+c 0` gives it whole).
    const SEVERAL: &[u8] = b"p612\ncrekordbox\nf23\nf24\nf25\n\
        p4121\ncDB Browser for SQLite\nf9\n\
        p77\ncpython3\nf3\n";

    /// Without `f` lines (as Linux's lsof gives `-F pc`), and fields of
    /// other letters lsof may add: passed over.
    const OTHER_FIELDS: &[u8] = b"p90\ng90\nR1\ncsqlite3\nu501\nL\x5fuser\nftxt\nn/x\n";

    #[test]
    fn the_programs_and_their_pids() {
        assert_eq!(parse(ONE).unwrap(), [holder(4121, "sqlitebrowser")]);
        assert_eq!(
            parse(SEVERAL).unwrap(),
            [
                holder(612, "rekordbox"),
                holder(4121, "DB Browser for SQLite"),
                holder(77, "python3"),
            ]
        );
        assert_eq!(parse(OTHER_FIELDS).unwrap(), [holder(90, "sqlite3")]);
    }

    /// The caller's own pid is named like any other: the SDK's caller may
    /// hold the file itself.
    #[test]
    fn the_callers_own_pid_counts() {
        let me = std::process::id();
        let out = format!("p{me}\ncrb\nf7\np88\ncsqlite3\nf3\n");
        assert_eq!(
            parse(out.as_bytes()).unwrap(),
            [holder(me, "rb"), holder(88, "sqlite3")]
        );
    }

    /// Exit 1 with no output and no error is none (once the files are seen
    /// unchanged); with an error on stderr it is a failure, output or not;
    /// with output and no error, the holders it names.
    #[test]
    fn exit_1_is_none_only_without_an_error() {
        assert_eq!(said(Some(1), b"", false).unwrap(), Said::NoneOpen);
        assert_eq!(said(Some(1), b"", true).unwrap(), Said::Failed);
        assert_eq!(said(Some(1), ONE, true).unwrap(), Said::Failed);
        assert_eq!(parse(b"").unwrap(), []);
        // Exit 1 with output: one file named is not open, the others are.
        assert_eq!(
            said(Some(1), ONE, false).unwrap(),
            Said::Holders(vec![holder(4121, "sqlitebrowser")])
        );
        match said(Some(0), SEVERAL, false).unwrap() {
            Said::Holders(found) => assert_eq!(found.len(), 3),
            other => panic!("{other:?}"),
        }
    }

    /// Anything the parser cannot read is an error, never a guess: the
    /// holders are then not known.
    #[test]
    fn what_cannot_be_read_is_not_guessed() {
        for (out, says) in [
            (&b"p4121\ncsqlitebrowser"[..], "cut short"),
            (b"p4121\ncsqlite", "cut short"),
            (b"p41", "cut short"),
            (b"p\ncsqlite3\n", "not a process id"),
            (b"p4x21\ncsqlite3\n", "not a process id"),
            (b"p-1\ncsqlite3\n", "not a process id"),
            (b"p+5\ncsqlite3\n", "not a process id"),
            (b"p0\ncsqlite3\n", "not a process id"),
            (b"p99999999999\ncsqlite3\n", "not a process id"),
            (b"csqlite3\np5\ncx\n", "before any process"),
            (b"p5\n\ncx\n", "empty line"),
            (b"p5\nf3\n", "has no name"),
            (b"p5\ncx\np6\n", "has no name"),
            (b"p5\nc\n", "empty name"),
            (b"p5\ncx\ncy\n", "named twice"),
        ] {
            let why = parse(out).unwrap_err();
            assert!(why.contains(says), "{out:?}: {why}");
            for code in [0, 1] {
                let error = said(Some(code), out, false).unwrap_err();
                assert_eq!(error.info().kind, ErrorKind::Unreadable);
            }
        }
        // An exit lsof does not give for an answer, or a signal.
        for code in [Some(2), Some(127), None] {
            let error = said(code, ONE, false).unwrap_err();
            assert!(error.to_string().contains("cannot be read"), "{error}");
        }
        // Exit 0 with nothing named.
        assert!(said(Some(0), b"", false).is_err());
    }

    /// A name that is not UTF-8 is read lossily, not refused.
    #[test]
    fn a_name_that_is_not_utf8_is_kept() {
        assert_eq!(
            parse(b"p7\ncca\xfffe\n").unwrap(),
            [holder(7, "ca\u{fffd}fe")]
        );
    }

    #[test]
    fn the_arguments_are_fixed_and_the_files_come_last() {
        let files = [
            PathBuf::from("/work/library/master.db"),
            PathBuf::from("-odd name.db-wal"),
        ];
        assert_eq!(
            arguments(&files),
            [
                "+c",
                "0",
                "-w",
                "-n",
                "-P",
                "-F",
                "pc",
                "--",
                "/work/library/master.db",
                "-odd name.db-wal"
            ]
            .map(OsString::from)
        );
    }

    /// The run on stand-in programs (`/bin/sh`, `/bin/sleep`): its exit,
    /// output and whether it wrote on stderr reach the answer; a program
    /// that does not answer is killed at the limit and reaped; a program
    /// that is not there is `not_found`.
    #[test]
    fn the_run_answers_or_is_stopped_at_its_limit() {
        let sh = |script: &str| -> Ran {
            match run(
                Path::new("/bin/sh"),
                &["-c".into(), script.into()],
                Duration::from_secs(20),
            ) {
                Ok(ran) => ran,
                Err(e) => panic!("{e:?}"),
            }
        };
        let ran = sh("printf 'p4121\\ncsqlitebrowser\\nf5\\n'; exit 1");
        assert_eq!((ran.code, ran.errors), (Some(1), false));
        assert_eq!(
            said(ran.code, &ran.stdout, ran.errors).unwrap(),
            Said::Holders(vec![holder(4121, "sqlitebrowser")])
        );
        let ran = sh("exit 1");
        assert_eq!(
            said(ran.code, &ran.stdout, ran.errors).unwrap(),
            Said::NoneOpen
        );
        let ran = sh("echo 'lsof: status error on /x: No such file or directory' >&2; exit 1");
        assert!(ran.errors);
        assert_eq!(
            said(ran.code, &ran.stdout, ran.errors).unwrap(),
            Said::Failed
        );
        // The environment is cleared but for LC_ALL=C.
        let ran = sh("printf 'p1\\nc%s:%s\\n' \"$LC_ALL\" \"${HOME:-none}\"");
        assert_eq!(
            said(ran.code, &ran.stdout, ran.errors).unwrap(),
            Said::Holders(vec![holder(1, "C:none")])
        );
        let ran = sh("kill -9 $$");
        assert_eq!(ran.code, None);
        assert!(said(ran.code, &ran.stdout, ran.errors).is_err());

        // A stand-in that hangs: stopped at the limit, and reaped (on
        // Linux its `/proc` entry, a zombie's included, is gone).
        let dir = tempfile::tempdir().unwrap();
        let pid_file = dir.path().join("pid");
        let script = format!("echo $$ > '{}'; exec /bin/sleep 30", pid_file.display());
        let started = Instant::now();
        let stopped = run(
            Path::new("/bin/sh"),
            &["-c".into(), script.into()],
            Duration::from_secs(1),
        )
        .map(|_| ())
        .unwrap_err();
        assert!(matches!(stopped, Stopped::OverTime), "{stopped:?}");
        assert!(
            started.elapsed() < Duration::from_secs(1) + REAP + Duration::from_secs(1),
            "stopped at the limit"
        );
        let pid = std::fs::read_to_string(&pid_file).unwrap();
        assert_ne!(pid.trim(), "");
        #[cfg(target_os = "linux")]
        assert!(
            !Path::new("/proc").join(pid.trim()).exists(),
            "the stand-in {pid} is still there"
        );

        match run(Path::new("/nonexistent/lsof"), &[], LIMIT) {
            Err(Stopped::Error(error)) => {
                assert_eq!(error.kind, ErrorKind::NotFound, "{}", error.message);
            }
            other => panic!("{:?}", other.map(|_| ())),
        }
    }

    /// A stand-in for lsof: a shell script in `dir`, run as lsof is (the
    /// files are its last arguments). Written by a shell of its own, so
    /// this process never holds the file open for writing: a test thread
    /// that forks meanwhile would otherwise inherit that descriptor, and
    /// running the script would fail with "text file busy".
    fn stand_in(dir: &Path, name: &str, script: &str) -> PathBuf {
        use std::io::Write as _;
        let path = dir.join(name);
        let mut writer = Command::new("/bin/sh")
            .args(["-c", "cat > \"$1\" && chmod 700 \"$1\"", "sh"])
            .arg(&path)
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdin = writer.stdin.take().unwrap();
        stdin
            .write_all(format!("#!/bin/sh\n{script}\n").as_bytes())
            .unwrap();
        drop(stdin);
        assert!(writer.wait().unwrap().success());
        path
    }

    /// The library's files in a folder of their own: `master.db` and its
    /// `-wal`.
    fn files(dir: &Path) -> Vec<PathBuf> {
        let library = dir.join("library");
        std::fs::create_dir(&library).unwrap();
        let files = vec![library.join("master.db"), library.join("master.db-wal")];
        for file in &files {
            std::fs::write(file, b"").unwrap();
        }
        files
    }

    /// Exit 1 with no output: none when lsof wrote nothing on stderr; not
    /// known when it reported an error and the files did not change.
    #[test]
    fn an_error_with_no_output_is_not_none() {
        let dir = tempfile::tempdir().unwrap();
        let files = files(dir.path());
        let limit = Duration::from_secs(20);
        let quiet = stand_in(dir.path(), "quiet", "exit 1");
        assert_eq!(holders_with(&quiet, &files, limit).unwrap(), []);
        let failing = stand_in(
            dir.path(),
            "failing",
            "echo 'lsof: WARNING: can not read the kernel' >&2; exit 1",
        );
        let error = holders_with(&failing, &files, limit).unwrap_err();
        assert_eq!(error.kind, ErrorKind::Unreadable);
        assert!(
            error.message.contains("reported an error"),
            "{}",
            error.message
        );
        // Its text is not shown.
        assert!(!error.message.contains("kernel"), "{}", error.message);
        // With output too: an error is not a full answer.
        let partial = stand_in(
            dir.path(),
            "partial",
            "printf 'p42\\ncsqlite3\\n'; echo 'lsof: error' >&2; exit 1",
        );
        assert!(holders_with(&partial, &files, limit).is_err());
        // Nothing there to look for: lsof is not run.
        let never = stand_in(dir.path(), "never", "exit 3");
        assert_eq!(
            holders_with(&never, &[dir.path().join("gone.db")], limit).unwrap(),
            []
        );
    }

    /// A file that vanishes, or is replaced, during the run (lsof exits 1,
    /// with no output, and reports it): lsof runs once more on the files
    /// there now, and its second answer stands. Files that change again:
    /// not known.
    #[test]
    fn a_file_that_changes_during_the_run_is_looked_at_again() {
        let dir = tempfile::tempdir().unwrap();
        let files = files(dir.path());
        let limit = Duration::from_secs(20);
        let runs = dir.path().join("runs");
        // First run: the `-wal` (the last argument) vanishes, and lsof says
        // so. Second run: the database alone, and who holds it.
        let script = format!(
            "if [ -e '{runs}' ]; then\n\
               for f in \"$@\"; do last=\"$f\"; done\n\
               echo \"$last\" >> '{runs}'\n\
               printf 'p42\\ncsqlite3\\n'; exit 0\n\
             fi\n\
             for f in \"$@\"; do last=\"$f\"; done\n\
             echo \"$last\" > '{runs}'\n\
             /bin/rm -f \"$last\"\n\
             echo \"lsof: status error on $last: No such file or directory\" >&2\n\
             exit 1",
            runs = runs.display()
        );
        let vanishes = stand_in(dir.path(), "vanishes", &script);
        assert_eq!(
            holders_with(&vanishes, &files, limit).unwrap(),
            [holder(42, "sqlite3")]
        );
        let ran = std::fs::read_to_string(&runs).unwrap();
        assert_eq!(
            ran.lines().collect::<Vec<_>>(),
            [
                files[1].display().to_string(),
                files[0].display().to_string()
            ],
            "twice, the second time on the database alone"
        );

        // Replaced (a new inode at the same name), with no error and no
        // output: looked at again, and none.
        std::fs::write(&files[1], b"").unwrap();
        std::fs::remove_file(&runs).unwrap();
        let script = format!(
            "if [ -e '{runs}' ]; then exit 1; fi\n\
             : > '{runs}'\n\
             for f in \"$@\"; do last=\"$f\"; done\n\
             /bin/rm -f \"$last\"; : > \"$last\"\n\
             exit 1",
            runs = runs.display()
        );
        let replaced = stand_in(dir.path(), "replaced", &script);
        assert_eq!(holders_with(&replaced, &files, limit).unwrap(), []);

        // Each run takes the last file away: changed twice, not known.
        std::fs::write(&files[1], b"").unwrap();
        let always = stand_in(
            dir.path(),
            "always",
            "for f in \"$@\"; do last=\"$f\"; done\n/bin/rm -f \"$last\"\nexit 1",
        );
        let error = holders_with(&always, &files, limit).unwrap_err();
        assert_eq!(error.kind, ErrorKind::Unreadable);
        assert!(error.message.contains("changed"), "{}", error.message);
    }

    /// The limit covers the whole look, a second run included.
    #[test]
    fn the_limit_covers_both_runs() {
        let dir = tempfile::tempdir().unwrap();
        let files = files(dir.path());
        let slow = stand_in(
            dir.path(),
            "slow",
            "for f in \"$@\"; do last=\"$f\"; done\n/bin/rm -f \"$last\"\n/bin/sleep 0.6\nexit 1",
        );
        let started = Instant::now();
        let error = holders_with(&slow, &files, Duration::from_millis(900)).unwrap_err();
        assert!(
            error.message.contains("did not answer within"),
            "{}",
            error.message
        );
        assert!(started.elapsed() < Duration::from_millis(900) + REAP + Duration::from_secs(1));
    }
}
