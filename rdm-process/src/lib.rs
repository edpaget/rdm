//! Running a program that must end in time.
//!
//! [`run`] starts a command that nobody is at a terminal for, waits until it
//! ends, its limit is over or it is told to stop, and gives what it printed.
//! At the limit it ends the command, alone or with every program the command
//! started ([`Ends`]).
//!
//! ```
//! use std::process::Command;
//! use std::time::Duration;
//!
//! use rdm_process::{Bounds, End, Ends, run};
//!
//! let mut command = Command::new("rustc");
//! command.arg("--version");
//! let bounds = Bounds {
//!     limit: Duration::from_secs(60),
//!     stop: None,
//!     ends: Ends::Command,
//! };
//! let run = run(command, &bounds)?;
//! assert!(matches!(run.end, End::Exited(status) if status.success()));
//! assert!(run.stdout.starts_with(b"rustc"));
//! # Ok::<(), rdm_process::Error>(())
//! ```

#![warn(missing_docs)]

use std::fmt;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// How often a running command is looked at.
const POLL: Duration = Duration::from_millis(20);

/// How long a command that is told to end may take to clean up, before it is
/// killed.
const END_GRACE: Duration = Duration::from_secs(2);

/// When a command is ended, and what ends with it.
#[derive(Debug, Clone, Copy)]
pub struct Bounds<'a> {
    /// How long it may run.
    pub limit: Duration,
    /// Ends it as soon as this is set; `None` when only the limit does.
    pub stop: Option<&'a AtomicBool>,
    /// What ends.
    pub ends: Ends,
}

/// What ends when a command has to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ends {
    /// The command and every process it started: it runs in a process group of
    /// its own. Without process groups (anywhere but on unix) only the command
    /// ends.
    Group,
    /// The command alone. What it started runs on: for a command that starts a
    /// service which has to outlive it.
    Command,
}

/// What came of a command that was started.
#[derive(Debug)]
pub struct Run {
    /// How it ended.
    pub end: End,
    /// Its standard output, up to its end.
    pub stdout: Vec<u8>,
    /// Its error output, up to its end.
    pub stderr: Vec<u8>,
}

/// How a command ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// By itself.
    Exited(ExitStatus),
    /// It was ended at the limit.
    TimedOut,
    /// It was ended because [`Bounds::stop`] was set.
    Stopped,
}

/// Why nothing can be said of a command. Its text is the system's own.
#[derive(Debug)]
pub enum Error {
    /// It did not start, so it did nothing.
    Start(io::Error),
    /// It started, and then could not be watched, ended or read. What it did
    /// is not known.
    Watch(io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Start(err) | Error::Watch(err) => err.fmt(f),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Start(err) | Error::Watch(err) => Some(err),
        }
    }
}

/// Runs `command` until it ends by itself or one of `bounds` ends it.
///
/// Only its standard input, which is empty, its output, and for
/// [`Ends::Group`] its process group are set here; everything else is as the
/// caller made it. Its output goes to files, not pipes: a helper that outlives
/// it and keeps its output open cannot make this wait.
///
/// A command that has to end is asked to first, so that it can clean up, and
/// killed two seconds later if it is still there. Anywhere but on unix it is
/// killed at once.
///
/// # Errors
///
/// [`Error::Start`] when it did not start, and [`Error::Watch`] when it did but
/// could not be waited for or ended, or when it ended by itself and what it
/// printed could not be read.
pub fn run(mut command: Command, bounds: &Bounds<'_>) -> Result<Run, Error> {
    let mut stdout = tempfile::tempfile().map_err(Error::Start)?;
    let mut stderr = tempfile::tempfile().map_err(Error::Start)?;
    command
        .stdin(Stdio::null())
        .stdout(stdout.try_clone().map_err(Error::Start)?)
        .stderr(stderr.try_clone().map_err(Error::Start)?);
    #[cfg(unix)]
    if bounds.ends == Ends::Group {
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
    }
    let mut child = command.spawn().map_err(Error::Start)?;
    let started = Instant::now();
    loop {
        let ended = match child.try_wait() {
            Ok(Some(status)) => {
                return Ok(Run {
                    end: End::Exited(status),
                    stdout: written(&mut stdout).map_err(Error::Watch)?,
                    stderr: written(&mut stderr).map_err(Error::Watch)?,
                });
            }
            Ok(None) if bounds.stop.is_some_and(|stop| stop.load(Ordering::Relaxed)) => {
                Ok(End::Stopped)
            }
            Ok(None) if started.elapsed() >= bounds.limit => Ok(End::TimedOut),
            Ok(None) => {
                std::thread::sleep(POLL);
                continue;
            }
            Err(err) => Err(err),
        };
        end(&mut child, bounds.ends).map_err(Error::Watch)?;
        return Ok(Run {
            end: ended.map_err(Error::Watch)?,
            // That it was ended is what matters now; its output only helps.
            stdout: written(&mut stdout).unwrap_or_default(),
            stderr: written(&mut stderr).unwrap_or_default(),
        });
    }
}

/// Everything that was written to `file`, whose position the writer moved.
fn written(file: &mut File) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.seek(SeekFrom::Start(0))?;
    file.read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Ends `child`, which has not been waited for, and for [`Ends::Group`] every
/// process of its group: asks first, so that it can remove its lock files, and
/// kills whatever is left once the child has ended or the grace is over.
#[cfg(unix)]
fn end(child: &mut Child, ends: Ends) -> io::Result<()> {
    use rustix::process::{Pid, Signal, kill_process, kill_process_group};
    let Some(pid) = i32::try_from(child.id()).ok().and_then(Pid::from_raw) else {
        child.kill()?;
        return child.wait().map(drop);
    };
    // The child is not reaped before the last signal, so its number, which is
    // the group's too, cannot belong to anything else. A signal fails only
    // when there is nobody left to get it.
    let send = |signal| {
        let _ = match ends {
            Ends::Group => kill_process_group(pid, signal),
            Ends::Command => kill_process(pid, signal),
        };
    };
    send(Signal::TERM);
    // One that stopped at a question it asked on a terminal gets it now.
    send(Signal::CONT);
    let asked = Instant::now();
    while asked.elapsed() < END_GRACE && !ended_unreaped(pid) {
        std::thread::sleep(POLL);
    }
    send(Signal::KILL);
    child.wait().map(drop)
}

/// Whether the child `pid` has ended, without reaping it.
#[cfg(unix)]
fn ended_unreaped(pid: rustix::process::Pid) -> bool {
    use rustix::process::{WaitId, WaitIdOptions, waitid};
    let options = WaitIdOptions::EXITED | WaitIdOptions::NOWAIT | WaitIdOptions::NOHANG;
    matches!(waitid(WaitId::Pid(pid), options), Ok(Some(_)))
}

/// Ends `child`. Processes it started are left to themselves.
#[cfg(not(unix))]
fn end(child: &mut Child, _ends: Ends) -> io::Result<()> {
    child.kill()?;
    child.wait().map(drop)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use rustix::process::{Pid, Signal, kill_process, test_kill_process};
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use tempfile::TempDir;

    fn sh(script: &str) -> Command {
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        command
    }

    fn group(limit: Duration) -> Bounds<'static> {
        Bounds {
            limit,
            stop: None,
            ends: Ends::Group,
        }
    }

    /// Long enough that only a broken run takes it.
    const LONG: Duration = Duration::from_secs(60);

    /// A limit that a script has started its helper well within.
    const SHORT: Duration = Duration::from_secs(2);

    /// A script that starts a helper, writes both process numbers to `pids`,
    /// and waits. `trap` is run by both first.
    fn waiting(pids: &Path, trap: &str) -> String {
        format!(
            "{trap} sh -c '{trap} while :; do sleep 0.05; done' & \
             echo \"$$ $!\" > '{0}.new'; mv '{0}.new' '{0}'; while :; do sleep 0.05; done",
            pids.display()
        )
    }

    /// The process numbers a script wrote, once it has. Whatever still runs
    /// of them when this is dropped is killed, so that a failing test leaves
    /// nothing behind.
    struct Pids(Vec<Pid>);

    impl Pids {
        fn of(path: &Path) -> Pids {
            let since = Instant::now();
            while since.elapsed() < LONG {
                if let Ok(text) = std::fs::read_to_string(path)
                    && text.ends_with('\n')
                {
                    let numbers = text.split_whitespace().map(|n| n.parse().unwrap());
                    return Pids(numbers.map(|n| Pid::from_raw(n).unwrap()).collect());
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            panic!("the script never wrote {}", path.display());
        }

        /// Whether every one of them has ended. One that was killed may stay
        /// for a moment until it is reaped.
        fn all_gone(&self) -> bool {
            let since = Instant::now();
            while since.elapsed() < Duration::from_secs(10) {
                if self.0.iter().all(|&pid| test_kill_process(pid).is_err()) {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            false
        }
    }

    impl Drop for Pids {
        fn drop(&mut self) {
            if !self.all_gone() {
                for &pid in &self.0 {
                    let _ = kill_process(pid, Signal::KILL);
                }
            }
        }
    }

    #[test]
    fn a_command_that_ends_by_itself_gives_its_status_and_output() {
        for ends in [Ends::Group, Ends::Command] {
            let bounds = Bounds {
                ends,
                ..group(LONG)
            };
            let run = run(sh("echo out; echo err >&2; exit 3"), &bounds).unwrap();
            let End::Exited(status) = run.end else {
                panic!("it ends at once: {run:?}");
            };
            assert_eq!(status.code(), Some(3));
            assert_eq!(
                (run.stdout.as_slice(), run.stderr.as_slice()),
                (&b"out\n"[..], &b"err\n"[..])
            );
        }
    }

    #[test]
    fn a_program_that_is_not_there_did_not_start() {
        let dir = TempDir::new().unwrap();
        let err = run(Command::new(dir.path().join("none")), &group(LONG)).unwrap_err();
        assert!(
            matches!(&err, Error::Start(err) if err.kind() == io::ErrorKind::NotFound),
            "{err:?}"
        );
    }

    /// The helper holds the output it inherited for as long as it runs.
    #[test]
    fn a_helper_that_outlives_the_command_does_not_hold_it_up() {
        let dir = TempDir::new().unwrap();
        let helper = dir.path().join("helper");
        let script = format!("sleep 60 & echo $! > '{}'; echo out", helper.display());
        let started = Instant::now();
        let run = run(sh(&script), &group(LONG)).unwrap();
        let helper = Pids::of(&helper);
        assert!(test_kill_process(helper.0[0]).is_ok(), "it still runs");
        kill_process(helper.0[0], Signal::KILL).unwrap();
        assert!(matches!(run.end, End::Exited(_)), "{run:?}");
        assert_eq!(run.stdout, b"out\n");
        assert!(started.elapsed() < Duration::from_secs(50));
    }

    #[test]
    fn at_the_limit_the_command_and_its_helper_end() {
        let dir = TempDir::new().unwrap();
        let file = dir.path().join("pids");
        let started = Instant::now();
        let run = run(sh(&waiting(&file, "")), &group(SHORT)).unwrap();
        assert_eq!(run.end, End::TimedOut);
        assert!(started.elapsed() >= SHORT);
        assert!(Pids::of(&file).all_gone());
    }

    #[test]
    fn what_was_printed_before_the_limit_is_returned() {
        let script = "echo out; echo err >&2; while :; do sleep 0.05; done";
        let run = run(sh(script), &group(SHORT)).unwrap();
        assert_eq!(run.end, End::TimedOut);
        assert_eq!(
            (run.stdout.as_slice(), run.stderr.as_slice()),
            (&b"out\n"[..], &b"err\n"[..])
        );
    }

    #[test]
    fn at_the_limit_of_a_lone_command_its_helper_runs_on() {
        let dir = TempDir::new().unwrap();
        let file = dir.path().join("pids");
        let bounds = Bounds {
            ends: Ends::Command,
            ..group(SHORT)
        };
        let run = run(sh(&waiting(&file, "")), &bounds).unwrap();
        assert_eq!(run.end, End::TimedOut);
        let pids = Pids::of(&file);
        let [command, helper] = pids.0[..] else {
            panic!("the script writes two numbers");
        };
        assert!(test_kill_process(command).is_err(), "it was waited for");
        assert!(test_kill_process(helper).is_ok(), "it still runs");
        kill_process(helper, Signal::KILL).unwrap();
    }

    #[test]
    fn a_command_that_ignores_the_request_to_end_is_killed_with_its_helper() {
        let dir = TempDir::new().unwrap();
        let file = dir.path().join("pids");
        let started = Instant::now();
        let script = waiting(&file, "trap \"\" TERM;");
        let run = run(sh(&script), &group(SHORT)).unwrap();
        assert_eq!(run.end, End::TimedOut);
        assert!(started.elapsed() >= SHORT + END_GRACE, "it was asked first");
        assert!(Pids::of(&file).all_gone());
    }

    #[test]
    fn a_command_ends_long_before_its_limit_when_it_is_told_to_stop() {
        let dir = TempDir::new().unwrap();
        let file = dir.path().join("pids");
        let stop = Arc::new(AtomicBool::new(false));
        let stopper = std::thread::spawn({
            let file: PathBuf = file.clone();
            let stop = Arc::clone(&stop);
            move || {
                let running = Pids::of(&file);
                stop.store(true, Ordering::Relaxed);
                running
            }
        });
        let bounds = Bounds {
            stop: Some(&stop),
            ..group(LONG)
        };
        let run = run(sh(&waiting(&file, "")), &bounds).unwrap();
        assert_eq!(run.end, End::Stopped);
        assert!(stopper.join().unwrap().all_gone());
    }
}
