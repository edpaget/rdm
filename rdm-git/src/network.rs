//! Running the `git` commands that talk to a remote, or that must end in
//! time.
//!
//! [`Runner`] runs them for a person at a terminal as every other command of
//! this crate runs. For a store that is
//! [`Unattended`] nothing may ask for anything, and the command ends at its
//! limit or when the process is ending, with every program it started. What
//! such a command prints is passed on only without the credentials of the
//! repository's remotes ([`Redactor`]).

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use rdm_kernel::error::{Result, SyncError, SyncStep};
use rdm_kernel::store::repo::Unattended;

use crate::process;
use crate::redact::Redactor;

/// How often a running command is looked at.
const POLL: Duration = Duration::from_millis(20);

/// How long a command that is told to end may take to clean up, before it is
/// killed.
const END_GRACE: Duration = Duration::from_secs(2);

/// Runs `git` for one step of a synchronisation with one remote.
pub struct Runner<'a> {
    /// Where it runs; `None` for a clone, whose repository is still to be
    /// made.
    pub cwd: Option<&'a Path>,
    /// How to run it when nobody is at a terminal.
    pub unattended: Option<&'a Unattended>,
    /// What takes the credentials out of what it prints.
    pub redactor: &'a Redactor,
    /// The step, for errors.
    pub step: SyncStep,
    /// The remote's name, for errors.
    pub remote: &'a str,
}

/// What a command that ended by itself printed.
#[derive(Debug)]
pub struct Printed {
    /// Its exit status.
    pub status: ExitStatus,
    /// Its standard output, as it is: nothing has been taken out of it, so
    /// only a command that prints nothing of a remote's configuration may
    /// pass it on.
    pub raw_stdout: Vec<u8>,
    /// Its standard output, without credentials.
    pub stdout: String,
    /// Its error output, without credentials and trimmed.
    pub stderr: String,
}

impl Runner<'_> {
    /// Runs `git` with `args`. A command that fails is no error here: its
    /// status says so.
    ///
    /// # Errors
    ///
    /// [`rdm_kernel::Error::Git`] when git is not installed or cannot be
    /// run. When [unattended](Unattended), a [`SyncError::TimedOut`] at the
    /// limit and a [`SyncError::Stopped`] when the process is ending; the
    /// command and what it started have ended then.
    pub fn run(&self, args: &[&str]) -> Result<Printed> {
        let mut command = process::command(self.cwd, args);
        let output = match self.unattended {
            None => {
                let output = command.output().map_err(|err| crate::spawn_failure(&err))?;
                (output.status, output.stdout, output.stderr)
            }
            Some(unattended) => {
                ask_nobody(&mut command);
                match run_bounded(command, unattended).map_err(|err| crate::spawn_failure(&err))? {
                    Bounded::Ended {
                        status,
                        stdout,
                        stderr,
                    } => (status, stdout, stderr),
                    Bounded::TimedOut => {
                        return Err(SyncError::TimedOut {
                            step: self.step,
                            remote: self.remote.to_string(),
                            limit_secs: unattended.limit.as_secs(),
                        }
                        .into());
                    }
                    Bounded::Stopped => {
                        return Err(SyncError::Stopped {
                            step: self.step,
                            remote: self.remote.to_string(),
                        }
                        .into());
                    }
                }
            }
        };
        let (status, stdout, stderr) = output;
        let clean = |bytes: &[u8]| self.redactor.clean(&String::from_utf8_lossy(bytes));
        Ok(Printed {
            status,
            stdout: clean(&stdout),
            stderr: clean(&stderr).trim().to_string(),
            raw_stdout: stdout,
        })
    }

    /// The error of a command that ended by itself, and failed.
    #[must_use]
    pub fn failed(&self, printed: &Printed) -> SyncError {
        SyncError::Failed {
            step: self.step,
            remote: self.remote.to_string(),
            detail: if printed.stderr.is_empty() {
                format!("git ended with {}", printed.status)
            } else {
                printed.stderr.clone()
            },
            unattended: self.unattended.is_some(),
        }
    }
}

/// Makes every program `command` may start fail where it would ask a person
/// for something, and write no trace, which could name a credential in a form
/// nothing here knows.
///
/// git's own questions are off for every command
/// ([`process::git_command`]). `ssh` asks at the terminal of its process
/// even when git does not, unless it is told to use a helper; the one it is
/// given answers nothing. The user's `core.sshCommand`, agent and credential
/// helpers are used as they are.
fn ask_nobody(command: &mut Command) {
    command
        .env("SSH_ASKPASS", "true")
        .env("SSH_ASKPASS_REQUIRE", "force")
        .env("GCM_INTERACTIVE", "never")
        .env_remove("GIT_CURL_VERBOSE");
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("GIT_TRACE") {
            command.env_remove(name);
        }
    }
}

/// How a command that was watched ended.
#[derive(Debug)]
enum Bounded {
    /// By itself.
    Ended {
        status: ExitStatus,
        stdout: Vec<u8>,
        stderr: Vec<u8>,
    },
    /// It was ended at the limit.
    TimedOut,
    /// It was ended because `stop` was set.
    Stopped,
}

/// Runs `command` in a process group of its own until it ends, the limit is
/// over or `stop` is set.
///
/// Its output goes to files, not pipes: a helper that outlives it and keeps
/// a pipe open cannot make this wait.
fn run_bounded(mut command: Command, unattended: &Unattended) -> io::Result<Bounded> {
    let mut stdout = tempfile::tempfile()?;
    let mut stderr = tempfile::tempfile()?;
    command
        .stdin(Stdio::null())
        .stdout(stdout.try_clone()?)
        .stderr(stderr.try_clone()?);
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = command.spawn()?;
    let started = Instant::now();
    loop {
        let ended = match child.try_wait() {
            Ok(Some(status)) => {
                return Ok(Bounded::Ended {
                    status,
                    stdout: written(&mut stdout)?,
                    stderr: written(&mut stderr)?,
                });
            }
            Ok(None) if unattended.stop.load(Ordering::Relaxed) => Ok(Bounded::Stopped),
            Ok(None) if started.elapsed() >= unattended.limit => Ok(Bounded::TimedOut),
            Ok(None) => {
                std::thread::sleep(POLL);
                continue;
            }
            Err(err) => Err(err),
        };
        end(&mut child)?;
        return ended;
    }
}

/// Everything that was written to `file`, whose position the writer moved.
fn written(file: &mut File) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.seek(SeekFrom::Start(0))?;
    file.read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Ends `child`, which has not been waited for, and every process of its
/// group: asks first, so that git removes its lock files, and kills whatever
/// is left once the child has ended or the grace is over.
#[cfg(unix)]
fn end(child: &mut Child) -> io::Result<()> {
    use rustix::process::{Pid, Signal, kill_process_group};
    let Some(group) = i32::try_from(child.id()).ok().and_then(Pid::from_raw) else {
        child.kill()?;
        return child.wait().map(drop);
    };
    // The child is not reaped before the last signal, so its number, which is
    // the group's too, cannot belong to anything else. A signal fails only
    // when there is nobody left to get it.
    let _ = kill_process_group(group, Signal::TERM);
    // One that stopped at a question it asked on a terminal gets it now.
    let _ = kill_process_group(group, Signal::CONT);
    let asked = Instant::now();
    while asked.elapsed() < END_GRACE && !ended_unreaped(group) {
        std::thread::sleep(POLL);
    }
    let _ = kill_process_group(group, Signal::KILL);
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
fn end(child: &mut Child) -> io::Result<()> {
    child.kill()?;
    child.wait().map(drop)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use rdm_kernel::Error;
    use rustix::process::{Pid, Signal, kill_process, test_kill_process};
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;
    use tempfile::TempDir;

    fn sh(script: &str) -> Command {
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        command
    }

    fn unattended(limit: Duration) -> Unattended {
        Unattended {
            limit,
            stop: Arc::new(AtomicBool::new(false)),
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
        let script = "echo out; echo err >&2; exit 3";
        let Bounded::Ended {
            status,
            stdout,
            stderr,
        } = run_bounded(sh(script), &unattended(LONG)).unwrap()
        else {
            panic!("it ends at once");
        };
        assert_eq!(status.code(), Some(3));
        assert_eq!(
            (stdout.as_slice(), stderr.as_slice()),
            (&b"out\n"[..], &b"err\n"[..])
        );
    }

    /// The helper holds the output it inherited for as long as it runs.
    #[test]
    fn a_helper_that_outlives_the_command_does_not_hold_it_up() {
        let dir = TempDir::new().unwrap();
        let helper = dir.path().join("helper");
        let script = format!("sleep 60 & echo $! > '{}'; echo out", helper.display());
        let started = Instant::now();
        let ended = run_bounded(sh(&script), &unattended(LONG)).unwrap();
        let helper = Pids::of(&helper);
        assert!(test_kill_process(helper.0[0]).is_ok(), "it still runs");
        kill_process(helper.0[0], Signal::KILL).unwrap();
        assert!(matches!(ended, Bounded::Ended { stdout, .. } if stdout == b"out\n"));
        assert!(started.elapsed() < Duration::from_secs(50));
    }

    #[test]
    fn at_the_limit_the_command_and_its_helper_end() {
        let dir = TempDir::new().unwrap();
        let file = dir.path().join("pids");
        let started = Instant::now();
        let ended = run_bounded(sh(&waiting(&file, "")), &unattended(SHORT)).unwrap();
        assert!(matches!(ended, Bounded::TimedOut), "{ended:?}");
        assert!(started.elapsed() >= SHORT);
        assert!(Pids::of(&file).all_gone());
    }

    #[test]
    fn a_command_that_ignores_the_request_to_end_is_killed_with_its_helper() {
        let dir = TempDir::new().unwrap();
        let file = dir.path().join("pids");
        let started = Instant::now();
        let script = waiting(&file, "trap \"\" TERM;");
        let ended = run_bounded(sh(&script), &unattended(SHORT)).unwrap();
        assert!(matches!(ended, Bounded::TimedOut), "{ended:?}");
        assert!(started.elapsed() >= SHORT + END_GRACE, "it was asked first");
        assert!(Pids::of(&file).all_gone());
    }

    #[test]
    fn a_command_ends_long_before_its_limit_when_the_process_does() {
        let dir = TempDir::new().unwrap();
        let file = dir.path().join("pids");
        let unattended = unattended(LONG);
        let stop = Arc::clone(&unattended.stop);
        let stopper = std::thread::spawn({
            let file: PathBuf = file.clone();
            move || {
                let running = Pids::of(&file);
                stop.store(true, Ordering::Relaxed);
                running
            }
        });
        let ended = run_bounded(sh(&waiting(&file, "")), &unattended).unwrap();
        assert!(matches!(ended, Bounded::Stopped), "{ended:?}");
        assert!(stopper.join().unwrap().all_gone());
    }

    /// The environment the child gets, from an `ssh` command that prints it.
    #[test]
    fn nobody_is_asked_and_nothing_is_traced() {
        let dir = TempDir::new().unwrap();
        // SAFETY: nextest runs each test in a process of its own.
        unsafe {
            std::env::set_var("GIT_TRACE_CURL", dir.path().join("trace"));
            std::env::set_var("GIT_CURL_VERBOSE", "1");
            std::env::set_var("GIT_SSH_COMMAND", "env >&2; exit 1; true");
        }
        let redactor = Redactor::new([]);
        let given = unattended(LONG);
        let runner = Runner {
            cwd: Some(dir.path()),
            unattended: Some(&given),
            redactor: &redactor,
            step: SyncStep::Fetch,
            remote: "origin",
        };
        let printed = runner
            .run(&["ls-remote", "ssh://host.invalid/x.git"])
            .unwrap();
        assert!(!printed.status.success());
        let has = |line: &str| printed.stderr.lines().any(|found| found == line);
        for line in [
            "SSH_ASKPASS=true",
            "SSH_ASKPASS_REQUIRE=force",
            "GCM_INTERACTIVE=never",
            "GIT_TERMINAL_PROMPT=0",
            "GIT_ASKPASS=true",
        ] {
            assert!(has(line), "{line} in {}", printed.stderr);
        }
        assert!(!printed.stderr.contains("GIT_TRACE"), "{}", printed.stderr);
        assert!(!printed.stderr.contains("GIT_CURL"), "{}", printed.stderr);
    }

    #[test]
    fn a_failure_names_the_step_the_remote_and_the_command_to_try() {
        let dir = TempDir::new().unwrap();
        let url = "https://T0K3N@host.invalid/x.git";
        let redactor = Redactor::new([url]);
        let given = unattended(LONG);
        let runner = Runner {
            cwd: Some(dir.path()),
            unattended: Some(&given),
            redactor: &redactor,
            step: SyncStep::Push,
            remote: "origin",
        };
        // git takes this for a command, and says its name.
        let printed = runner.run(&[url]).unwrap();
        let text = Error::from(runner.failed(&printed)).to_string();
        assert!(text.contains("host.invalid"), "{text}");
        assert!(text.contains("rdm remote push origin"), "{text}");
        assert!(!text.contains("T0K3N"), "{text}");
    }
}
