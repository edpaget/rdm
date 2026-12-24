//! Running the `git` commands that talk to a remote, or that must end in
//! time.
//!
//! [`Runner`] runs them for a person at a terminal as every other command of
//! this crate runs. For a store that is
//! [`Unattended`] nothing may ask for anything, and the command ends at its
//! limit or when the process is ending, with every program it started. What
//! such a command prints is passed on only without the credentials of the
//! repository's remotes ([`Redactor`]).

use std::path::Path;
use std::process::{Command, ExitStatus};

use rdm_kernel::error::{Result, SyncError, SyncStep};
use rdm_kernel::store::repo::Unattended;
use rdm_process::{Bounds, End, Ends};

use crate::process;
use crate::redact::Redactor;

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
                let bounds = Bounds {
                    limit: unattended.limit,
                    stop: Some(&unattended.stop),
                    ends: Ends::Group,
                };
                let run = rdm_process::run(command, &bounds).map_err(|err| match err {
                    rdm_process::Error::Start(err) | rdm_process::Error::Watch(err) => {
                        crate::spawn_failure(&err)
                    }
                })?;
                match run.end {
                    End::Exited(status) => (status, run.stdout, run.stderr),
                    End::TimedOut => {
                        return Err(SyncError::TimedOut {
                            step: self.step,
                            remote: self.remote.to_string(),
                            limit_secs: unattended.limit.as_secs(),
                        }
                        .into());
                    }
                    End::Stopped => {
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

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use rdm_kernel::Error;
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;
    use std::time::Duration;
    use tempfile::TempDir;

    /// A limit that only a broken run reaches.
    fn unattended() -> Unattended {
        Unattended {
            limit: Duration::from_secs(60),
            stop: Arc::new(AtomicBool::new(false)),
        }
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
        let given = unattended();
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
        let given = unattended();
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
