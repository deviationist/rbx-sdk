//! The holders on macOS: `/usr/sbin/lsof`, which ships with macOS.
//!
//! `/usr/sbin/lsof +c 0 -w -n -P -F pc -- <file>…`: the absolute path, no
//! shell, fixed arguments with the files after `--`, the environment
//! cleared but `LC_ALL=C`, stdin and stderr closed. Killed and reaped when
//! it has not answered within [`LIMIT`]: the holders are then not known.
//! Its `-F` output is meant for programs: a `p<pid>` line starts a process
//! and a `c<name>` line names it; every other field is passed over. Exit 0
//! or 1 with that output is the answer (lsof exits 1 when one of the files
//! named is not open, so 1 with no output is no holder); any other exit, a
//! signal, or output the parser cannot read is an error, never a guess.
//!
//! Why `lsof` and not the `libproc` crate: that crate builds its bindings
//! with `bindgen` at build time (libclang on every Mac that builds the SDK),
//! and the workspace denies `unsafe`, which rules out calling `proc_pidinfo`
//! directly (`docs/plans/write-checks.md`, *Holders*). lsof sees this
//! user's processes only.
//!
//! The run and the parser are compiled on every OS, so the Linux gate
//! builds, lints and tests them (the run with stand-in programs, the parser
//! on recorded output); only the call with lsof's path is macOS's.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use std::ffi::OsString;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use crate::error::{ErrorInfo, LibraryError};
use crate::library::model::Holder;

/// Where macOS keeps `lsof`.
const LSOF: &str = "/usr/sbin/lsof";

/// How long `lsof` may take: it looks at every process, so it is slower
/// than an in-process call, and a file system that hangs can hold it.
const LIMIT: Duration = Duration::from_secs(5);

/// How often the run looks whether the program has ended.
const POLL: Duration = Duration::from_millis(10);

/// More output than this is not an answer for a few files.
const MAX_OUTPUT: u64 = 1 << 20;

/// The processes that hold one of `files` open, as `lsof` names them.
pub(super) fn holders(files: &[PathBuf]) -> Result<Vec<Holder>, ErrorInfo> {
    let ran = run(Path::new(LSOF), &arguments(files), LIMIT)?;
    answer(ran.code, &ran.stdout).map_err(|e| e.info())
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

/// What a program run gave: its exit code (`None` when a signal ended it)
/// and its stdout.
struct Ran {
    code: Option<i32>,
    stdout: Vec<u8>,
}

/// Runs `program` with `args`: no shell, the environment cleared but
/// `LC_ALL=C`, stdin and stderr closed. Not answered within `limit` (ended
/// and its output read): killed, reaped, and an error.
fn run(program: &Path, args: &[OsString], limit: Duration) -> Result<Ran, ErrorInfo> {
    let shown = program.display();
    let started = Instant::now();
    let mut child = Command::new(program)
        .args(args)
        .env_clear()
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| {
            let message = format!("cannot run {shown}: {e}");
            if e.kind() == io::ErrorKind::NotFound {
                LibraryError::NotFound(message).info()
            } else {
                LibraryError::Unreadable(message).info()
            }
        })?;
    // The output is read beside the wait, so a full pipe never stalls the
    // program, and the wait for it is bounded too (a program that leaves a
    // child holding the pipe).
    let (sender, output) = mpsc::channel();
    let reader = child.stdout.take().map(|mut stdout| {
        thread::Builder::new()
            .name("rbx-sdk-lsof".into())
            .spawn(move || {
                let mut buf = Vec::new();
                let read = (&mut stdout)
                    .take(MAX_OUTPUT + 1)
                    .read_to_end(&mut buf)
                    .map(|_| buf);
                let _ = sender.send(read);
            })
    });
    if !matches!(reader, Some(Ok(_))) {
        stop(&mut child);
        return Err(unreadable(format!("cannot read the output of {shown}")));
    }
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() < limit => thread::sleep(POLL),
            Ok(None) => {
                stop(&mut child);
                return Err(unreadable(format!(
                    "{shown} did not answer within {} s and was stopped",
                    limit.as_secs_f32()
                )));
            }
            Err(e) => {
                stop(&mut child);
                return Err(unreadable(format!("cannot wait for {shown}: {e}")));
            }
        }
    };
    let left = limit
        .saturating_sub(started.elapsed())
        .max(Duration::from_millis(100));
    let stdout = match output.recv_timeout(left) {
        Ok(Ok(stdout)) => stdout,
        Ok(Err(e)) => {
            return Err(unreadable(format!(
                "cannot read the output of {shown}: {e}"
            )))
        }
        Err(_) => {
            return Err(unreadable(format!(
                "the output of {shown} did not end within {} s",
                limit.as_secs_f32()
            )))
        }
    };
    if u64::try_from(stdout.len()).unwrap_or(u64::MAX) > MAX_OUTPUT {
        return Err(unreadable(format!(
            "{shown} gave more than {MAX_OUTPUT} bytes"
        )));
    }
    Ok(Ran {
        code: status.code(),
        stdout,
    })
}

/// Kills and reaps a child that is still running.
fn stop(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

fn unreadable(message: String) -> ErrorInfo {
    LibraryError::Unreadable(message).info()
}

/// What lsof's exit and output say. Exit 0: the files named are open, and
/// the output says by whom (none named is not a guess but an error). Exit
/// 1: one of them is not open, or lsof met an error; its output still names
/// who has the others open, and with none it is no holder. Anything else
/// is an error.
fn answer(code: Option<i32>, stdout: &[u8]) -> Result<Vec<Holder>, LibraryError> {
    let cannot =
        |why: String| LibraryError::Unreadable(format!("lsof's answer cannot be read: {why}"));
    match code {
        Some(0) if stdout.is_empty() => Err(cannot(
            "it found the files open but named no program".into(),
        )),
        Some(0 | 1) => parse(stdout).map_err(cannot),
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

    #[test]
    fn exit_1_with_no_output_is_no_holder() {
        assert_eq!(answer(Some(1), b"").unwrap(), []);
        assert_eq!(parse(b"").unwrap(), []);
        // Exit 1 with output: one file named is not open, the others are.
        assert_eq!(
            answer(Some(1), ONE).unwrap(),
            [holder(4121, "sqlitebrowser")]
        );
        assert_eq!(answer(Some(0), SEVERAL).unwrap().len(), 3);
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
            let error = answer(Some(0), out).unwrap_err();
            assert_eq!(error.info().kind, ErrorKind::Unreadable);
        }
        // An exit lsof does not give for an answer, or a signal.
        for code in [Some(2), Some(127), None] {
            let error = answer(code, ONE).unwrap_err();
            assert!(error.to_string().contains("cannot be read"), "{error}");
        }
        // Exit 0 with nothing named.
        assert!(answer(Some(0), b"").is_err());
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

    /// The run on stand-in programs (`/bin/sh`, `/bin/sleep`): its exit and
    /// output reach the answer; a program that does not answer is killed at
    /// the limit and reaped; a program that is not there is `not_found`.
    #[cfg(unix)]
    #[test]
    fn the_run_answers_or_is_stopped_at_its_limit() {
        let sh = |script: &str| -> Result<Ran, ErrorInfo> {
            run(
                Path::new("/bin/sh"),
                &["-c".into(), script.into()],
                Duration::from_secs(20),
            )
        };
        let ran = sh("printf 'p4121\\ncsqlitebrowser\\nf5\\n'; exit 1").unwrap();
        assert_eq!(ran.code, Some(1));
        assert_eq!(
            answer(ran.code, &ran.stdout).unwrap(),
            [holder(4121, "sqlitebrowser")]
        );
        let ran = sh("exit 1").unwrap();
        assert_eq!(answer(ran.code, &ran.stdout).unwrap(), []);
        // The environment is cleared but for LC_ALL=C.
        let ran = sh("printf 'p1\\nc%s:%s\\n' \"$LC_ALL\" \"${HOME:-none}\"").unwrap();
        assert_eq!(
            answer(ran.code, &ran.stdout).unwrap(),
            [holder(1, "C:none")]
        );
        let ran = sh("kill -9 $$").unwrap();
        assert_eq!(ran.code, None);
        assert!(answer(ran.code, &ran.stdout).is_err());

        // A stand-in that hangs: stopped at the limit, and reaped (on
        // Linux its `/proc` entry, a zombie's included, is gone).
        let dir = tempfile::tempdir().unwrap();
        let pid_file = dir.path().join("pid");
        let script = format!("echo $$ > '{}'; exec /bin/sleep 30", pid_file.display());
        let started = Instant::now();
        let error = run(
            Path::new("/bin/sh"),
            &["-c".into(), script.into()],
            Duration::from_secs(1),
        )
        .map(|_| ())
        .unwrap_err();
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "stopped at the limit"
        );
        assert_eq!(error.kind, ErrorKind::Unreadable);
        assert!(
            error.message.contains("did not answer within"),
            "{}",
            error.message
        );
        let pid = std::fs::read_to_string(&pid_file).unwrap();
        assert_ne!(pid.trim(), "");
        #[cfg(target_os = "linux")]
        assert!(
            !Path::new("/proc").join(pid.trim()).exists(),
            "the stand-in {pid} is still there"
        );

        let error = run(Path::new("/nonexistent/lsof"), &[], LIMIT)
            .map(|_| ())
            .unwrap_err();
        assert_eq!(error.kind, ErrorKind::NotFound, "{}", error.message);
    }
}
