//! Running a program for its answer: an agent's, for a start in the
//! background, a listing or a stop, or the user's editor command, which opens
//! or shows a session. This is the crate's one caller of
//! [`rdm_process::run`].

use std::ffi::OsString;
use std::io::ErrorKind;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use rdm_process::{Bounds, End, Ends, Run};

use crate::Error;
use crate::agent::Store;

/// One run of an agent's program or of an editor command, without a shell and
/// without a terminal.
pub(crate) struct Invocation<'a> {
    /// The program's path.
    pub program: &'a Path,
    /// Its arguments.
    pub arguments: &'a [OsString],
    /// Where it runs; the caller's own directory when `None`.
    pub directory: Option<&'a Path>,
    /// The caller's variables it does not get.
    pub removed_variables: &'a [&'a str],
    /// The variable that selects the agent's sessions, which it gets as given
    /// here and not as the caller has it.
    pub store: Option<Store>,
    /// How long it may take.
    pub limit: Duration,
}

/// Runs `invocation`. At the limit only the program itself ends, not what it
/// started: that may be the service that runs all of the user's sessions.
pub(crate) fn run(invocation: &Invocation<'_>) -> Result<Run, rdm_process::Error> {
    let mut command = Command::new(invocation.program);
    command.args(invocation.arguments);
    if let Some(directory) = invocation.directory {
        command.current_dir(directory);
    }
    for variable in invocation.removed_variables {
        command.env_remove(variable);
    }
    if let Some(store) = &invocation.store {
        match &store.value {
            Some(value) => command.env(store.variable, value),
            None => command.env_remove(store.variable),
        };
    }
    let bounds = Bounds {
        limit: invocation.limit,
        stop: None,
        ends: Ends::Command,
    };
    rdm_process::run(command, &bounds)
}

/// The error of a launch whose program could not be run at all.
pub(crate) fn not_started(program: &str, err: &std::io::Error) -> Error {
    let reason = format!("{program} could not be run: {err}");
    match err.kind() {
        ErrorKind::ArgumentListTooLong => Error::PromptTooLong { reason },
        _ => Error::StartFailed { reason },
    }
}

/// Everything `run` printed, on one output and then the other.
pub(crate) fn printed(run: &Run) -> String {
    [&run.stdout, &run.stderr]
        .map(|bytes| String::from_utf8_lossy(bytes).trim().to_string())
        .into_iter()
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// What `program` said in `run`, and how it ended unless that was a success.
pub(crate) fn said(program: &str, run: &Run) -> String {
    let end = match run.end {
        End::Exited(status) if status.success() => None,
        End::Exited(status) => Some(format!("ended with {status}")),
        End::TimedOut | End::Stopped => Some("did not answer in time".to_string()),
    };
    match (printed(run), end) {
        (text, None) if text.is_empty() => format!("{program} said nothing"),
        (text, None) => format!("{program} said: {text}"),
        (text, Some(end)) if text.is_empty() => format!("{program} {end}"),
        (text, Some(end)) => format!("{program} {end} and said: {text}"),
    }
}
