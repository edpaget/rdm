//! The launcher's errors: one variant for each refusal, and what each is as
//! an extension's error.

use std::fmt;
use std::path::{Path, PathBuf};

use rdm_extkit::{Kit, kebab};
use rdm_host::{ErrorClass, ExtensionError};

use crate::agent::Misreading;
use crate::place::tmux::Tmux;

/// Errors the launcher returns.
#[derive(Debug)]
pub enum Error {
    /// The prompt is empty, or blank.
    EmptyPrompt,
    /// The agent would take the prompt for something else, such as one of its
    /// subcommands.
    MisreadPrompt {
        /// The agent asked for.
        agent: String,
        /// What it would take the prompt for, and what to do about it.
        misreading: Misreading,
    },
    /// A value that may not be empty is.
    EmptyValue {
        /// The option it was given with.
        option: &'static str,
    },
    /// The prompt holds a NUL byte, or another value a control character.
    ControlCharacter {
        /// The option it was given with.
        option: &'static str,
    },
    /// The agent has no such permission mode.
    UnknownPermissionMode {
        /// The agent asked for.
        agent: String,
        /// The mode asked for.
        mode: String,
        /// The modes it has.
        modes: Vec<String>,
    },
    /// There is no agent of that name.
    UnknownAgent {
        /// The name asked for.
        agent: String,
        /// The pairs that work.
        pairs: Vec<String>,
    },
    /// There is no place of that name.
    UnknownPlace {
        /// The name asked for.
        place: String,
        /// The pairs that work.
        pairs: Vec<String>,
    },
    /// The agent cannot run in that place.
    UnsupportedPair {
        /// The agent asked for.
        agent: String,
        /// The place asked for.
        place: String,
        /// The places it can run in.
        places: Vec<String>,
    },
    /// The user's configuration file cannot be read.
    UnreadableConfig {
        /// The file.
        path: PathBuf,
        /// Why not.
        reason: String,
        /// Whether a launch that names its agent and its place needs nothing
        /// from it.
        flags_suffice: bool,
    },
    /// The user's configuration names a default that cannot be used.
    UnusableDefault {
        /// The file.
        path: PathBuf,
        /// The key, with its table.
        key: String,
        /// Why not.
        reason: String,
    },
    /// The user's configuration has no command that opens a session in an
    /// editor.
    EditorCommandNotSet {
        /// The file, or where it would be.
        path: PathBuf,
        /// The key, with its table.
        key: String,
    },
    /// The user's configuration has an editor command that cannot be run.
    UnusableEditorCommand {
        /// The file.
        path: PathBuf,
        /// The key, with its table.
        key: String,
        /// Why not.
        reason: String,
    },
    /// The plan repo sets an editor command, which only the user may.
    EditorCommandInPlanRepo {
        /// The keys it sets, with their table.
        keys: Vec<String>,
        /// The user's configuration file, where they belong.
        path: PathBuf,
    },
    /// The agent does not take an option that was given.
    UnsupportedOption {
        /// The agent asked for.
        agent: String,
        /// The option, as it is written on the command line.
        option: &'static str,
    },
    /// The place cannot pass on an option that was given.
    OptionNotCarried {
        /// The place asked for.
        place: String,
        /// The option, as it is written on the command line.
        option: &'static str,
    },
    /// The directory cannot be used.
    UnusableDirectory {
        /// The directory, as it was given.
        directory: String,
        /// Why not.
        reason: String,
    },
    /// A program a launch needs is not on `PATH`, or, when it is given by its
    /// absolute path, is no executable file there.
    ProgramMissing {
        /// The program, by its name or its absolute path.
        program: String,
        /// Why there is none, as what follows the program in a sentence.
        fault: String,
    },
    /// The caller is not in a tmux window.
    OutsideTmux {
        /// The agent asked for.
        agent: String,
        /// The other places it can run in.
        places: Vec<String>,
    },
    /// `TMUX` is set to something tmux does not write.
    UnreadableTmuxVariable {
        /// Its value.
        value: String,
    },
    /// A place was asked to start a program without arguments.
    NoArguments,
    /// The prompt, with the rest of the command, is longer than the place
    /// takes.
    PromptTooLong {
        /// What the place said.
        reason: String,
    },
    /// The place did not start the session.
    StartFailed {
        /// What the place said.
        reason: String,
    },
    /// The agent starts nothing in a directory the user has not trusted.
    DirectoryNotTrusted {
        /// The directory.
        directory: String,
        /// The agent's program, which asks for the trust.
        program: String,
        /// Whether trust in this directory would be remembered, so that
        /// accepting it once helps.
        remembered: bool,
    },
    /// The session may or may not have been started. Its record stays.
    StartUndecided {
        /// Its id.
        id: String,
        /// What is known.
        reason: String,
        /// How to clear its record, as the end of a sentence.
        clear: String,
    },
    /// Neither variable names a state directory.
    NoStateDirectory,
    /// The state directory cannot be read or written.
    State {
        /// The file or directory.
        path: PathBuf,
        /// What failed.
        source: std::io::Error,
    },
    /// Another command that changes the records holds the lock.
    Busy,
    /// The command that is to show a registered session cannot be run.
    UnusableFocusCommand {
        /// Why not.
        reason: String,
    },
    /// The label's session is running, so another one cannot be registered
    /// under it.
    LabelTaken {
        /// The label.
        label: String,
        /// The session that has it.
        id: String,
    },
    /// The label's session is in an editor, so nobody can say whether it has
    /// ended.
    LabelHeldInEditor {
        /// The label.
        label: String,
        /// The session that has it.
        id: String,
    },
    /// The label's session cannot be asked about, so a launch could make a
    /// second.
    LabelUndecided {
        /// The label.
        label: String,
        /// The session that has it.
        id: String,
        /// Why its state is not known.
        reason: String,
    },
    /// A record that cannot be read may hold the label.
    UnreadableRecord {
        /// The label.
        label: String,
        /// The record.
        path: PathBuf,
        /// Why it cannot be read.
        reason: String,
    },
    /// No recorded session has that id, label or name.
    SessionNotFound {
        /// What was asked for.
        session: String,
    },
    /// No recorded session has that id, label or name, so it is not the
    /// launcher's to stop.
    NotLaunched {
        /// What was asked for.
        session: String,
    },
    /// More than one session answers to that label or name.
    AmbiguousSession {
        /// What was asked for.
        session: String,
        /// The ids of those that match.
        ids: Vec<String>,
    },
    /// The session has ended.
    SessionGone {
        /// Its id.
        id: String,
    },
    /// The session's place cannot say whether it is alive.
    SessionUnknown {
        /// Its id.
        id: String,
        /// Why not.
        reason: String,
    },
    /// The session could not be brought to the front.
    FocusFailed {
        /// Its id.
        id: String,
        /// What the place said.
        reason: String,
    },
    /// An editor shows the session, and no command that has it do so was
    /// recorded.
    NoFocusCommand {
        /// Its id.
        id: String,
    },
    /// An editor shows the session, so it is not rdm's to stop.
    EditorOwned {
        /// Its id.
        id: String,
    },
    /// The session is not in an editor, so its record is not to be removed
    /// without ending it.
    NotEditorSession {
        /// Its id.
        id: String,
        /// The place it is in.
        place: String,
    },
    /// The session did not end.
    StopFailed {
        /// Its id.
        id: String,
        /// What the place said.
        reason: String,
    },
}

/// A `Result` whose error is the launcher's [`Error`].
pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::EmptyPrompt => {
                f.write_str("the prompt is empty: say what the session is to do with `--prompt`")
            }
            Error::MisreadPrompt {
                agent,
                misreading:
                    Misreading {
                        form,
                        taken_for,
                        remedy,
                    },
            } => write!(
                f,
                "the prompt {form}, which {agent} would take for {taken_for}: {remedy}"
            ),
            Error::EmptyValue { option } => {
                write!(f, "`{option}` is empty: give it a value")
            }
            Error::ControlCharacter { option } => {
                write!(
                    f,
                    "`{option}` holds a control character that cannot be passed on: remove it"
                )
            }
            Error::UnknownPermissionMode { agent, mode, modes } => write!(
                f,
                "{agent} has no permission mode `{mode}`: use one of {}",
                modes.join(", ")
            ),
            Error::UnknownAgent { agent, pairs } => {
                write!(f, "there is no agent `{agent}`: {}", working(pairs))
            }
            Error::UnknownPlace { place, pairs } => {
                write!(f, "there is no place `{place}`: {}", working(pairs))
            }
            Error::UnsupportedPair {
                agent,
                place,
                places,
            } => {
                write!(f, "{agent} cannot run in {place}, so nothing was started: ")?;
                if places.is_empty() {
                    f.write_str("this rdm has no place for it, so use another agent")
                } else {
                    write!(
                        f,
                        "give `--place` one of the places it can run in ({})",
                        places.join(", ")
                    )?;
                    // `--place tmux` alone is refused outside tmux.
                    if places.iter().any(|place| place == Tmux::NAME) {
                        f.write_str(
                            "; with `--place tmux`, run `rdm agent launch` from inside tmux",
                        )?;
                    }
                    Ok(())
                }
            }
            Error::UnreadableConfig {
                path,
                reason,
                flags_suffice: true,
            } => write!(
                f,
                "cannot read the default agent and place from {}: {reason}; nothing was started: \
                 repair that file, or give both `--agent` and `--place`",
                path.display()
            ),
            Error::UnreadableConfig {
                path,
                reason,
                flags_suffice: false,
            } => write!(
                f,
                "cannot read the command that opens a session in your editor from {}: {reason}; \
                 nothing was started: repair that file",
                path.display()
            ),
            Error::EditorCommandNotSet { path, key } => write!(
                f,
                "`{key}` is not set in {}, so rdm does not know how to open a session in your \
                 editor and nothing was started: set it there to the command that does, as an \
                 array of a program and its arguments",
                path.display()
            ),
            Error::UnusableEditorCommand { path, key, reason } => write!(
                f,
                "cannot use `{key}` in {}: {reason}; nothing was started: make it an array of \
                 strings, a program (a name on PATH or an absolute path) and then its arguments",
                path.display()
            ),
            Error::EditorCommandInPlanRepo { keys, path } => {
                let keys = keys
                    .iter()
                    .map(|key| format!("`{key}`"))
                    .collect::<Vec<_>>()
                    .join(" and ");
                write!(
                    f,
                    "the plan repo's `rdm.toml` sets {keys}, so nothing was started: such a \
                     command runs a program, so it belongs to a person and a machine, not to a \
                     repo that is shared; move it to {}",
                    path.display()
                )
            }
            Error::UnusableDefault { path, key, reason } => write!(
                f,
                "cannot use `{key}` in {}: {reason}; nothing was started: change or remove that \
                 key, or give both `--agent` and `--place`",
                path.display()
            ),
            Error::UnsupportedOption { agent, option } => {
                write!(f, "{agent} does not take `{option}`: leave it out")
            }
            Error::OptionNotCarried { place, option } => write!(
                f,
                "the place `{place}` cannot pass on `{option}`, so nothing was started: leave it \
                 out, and have the editor choose it"
            ),
            Error::UnusableDirectory { directory, reason } => {
                write!(
                    f,
                    "no session can run in `{directory}`: {reason}; use a directory that \
                     exists and that you can enter, with a path in UTF-8"
                )
            }
            Error::ProgramMissing { program, fault } => {
                write!(f, "`{program}` {fault}: ")?;
                f.write_str(if Path::new(program).is_absolute() {
                    "correct the path, or put an executable file there"
                } else {
                    "install it, or add its directory to PATH"
                })
            }
            Error::OutsideTmux { agent, places } => {
                f.write_str(
                    "this is not a tmux window, so nothing was started: run `rdm agent launch` \
                     from inside tmux, ",
                )?;
                if places.is_empty() {
                    write!(f, "the only place {agent} can run in")
                } else {
                    write!(
                        f,
                        "or give `--place` another place {agent} can run in ({})",
                        places.join(", ")
                    )
                }
            }
            Error::UnreadableTmuxVariable { value } => write!(
                f,
                "TMUX is `{value}`, which names no tmux server, so nothing was started: run `rdm \
                 agent launch` from a tmux window"
            ),
            Error::NoArguments => f.write_str(
                "the agent gave no arguments, and tmux would run it through a shell, so nothing \
                 was started: this is a bug in rdm, please report it",
            ),
            Error::PromptTooLong { reason } => write!(
                f,
                "the prompt is too long to pass on ({reason}), so nothing was started: put the \
                 text in a file and name that file in the prompt"
            ),
            Error::StartFailed { reason } => write!(
                f,
                "the session was not started: {reason}; launch it again when that is solved"
            ),
            Error::DirectoryNotTrusted {
                directory,
                program,
                remembered: true,
            } => write!(
                f,
                "{program} does not trust `{directory}`, so nothing was started: run `{program}` \
                 there once and accept the trust prompt, then launch it again"
            ),
            Error::DirectoryNotTrusted {
                directory,
                program,
                remembered: false,
            } => write!(
                f,
                "{program} does not trust `{directory}` and would not remember it if you accepted \
                 the trust prompt there, because it is your home directory; nothing was started: \
                 launch it in a project's directory, or with `--place tmux`, where {program} can \
                 ask you"
            ),
            Error::StartUndecided { id, reason, clear } => write!(
                f,
                "it is not certain whether session {id} was started: {reason}. `rdm agent list` \
                 shows what is known; {clear}"
            ),
            Error::NoStateDirectory => f.write_str(
                "there is nowhere to record sessions: set XDG_STATE_HOME or HOME to an absolute \
                 path",
            ),
            Error::State { path, source } => write!(
                f,
                "cannot use {}: {source}; rdm records sessions there, so make sure that you can \
                 read and write it, then try again",
                path.display()
            ),
            Error::Busy => f.write_str(
                "another `rdm agent` command that changes the list of sessions is still running: \
                 try again when it is done",
            ),
            Error::UnusableFocusCommand { reason } => write!(
                f,
                "cannot use the command that is to show the session: {reason}; nothing was \
                 recorded: give a program (a name on PATH or an absolute path) and then its \
                 arguments, or none"
            ),
            Error::LabelTaken { label, id } => write!(
                f,
                "session {id} is running under the label `{label}`, so nothing was recorded: \
                 register with another label, or end that session first"
            ),
            Error::LabelHeldInEditor { label, id } => write!(
                f,
                "session {id} has the label `{label}` and is in an editor, where rdm cannot tell \
                 whether it still runs, so nothing was started or recorded: go to it with `rdm \
                 agent focus {id}`, or take it off the list with `rdm agent unregister {id}` if \
                 it has ended"
            ),
            Error::LabelUndecided { label, id, reason } => write!(
                f,
                "session {id} has the label `{label}` and may still be running ({reason}), so \
                 nothing was started or recorded: solve that and try again, or use another label"
            ),
            Error::UnreadableRecord {
                label,
                path,
                reason,
            } => write!(
                f,
                "{} cannot be read ({reason}) and may hold the label `{label}`, so nothing was \
                 started or recorded: remove that file if its session has ended",
                path.display()
            ),
            Error::SessionNotFound { session } => write!(
                f,
                "no session on the list has the id, label or name `{session}`: `rdm agent list` \
                 shows them"
            ),
            Error::NotLaunched { session } => write!(
                f,
                "no launched session has the id, label or name `{session}`, and `rdm agent stop` \
                 ends only sessions that `rdm agent launch` started: `rdm agent list` shows them"
            ),
            Error::AmbiguousSession { session, ids } => write!(
                f,
                "`{session}` names more than one session; give one of these ids: {}",
                ids.join(", ")
            ),
            Error::SessionGone { id } => write!(
                f,
                "session {id} has ended: launch it again, or remove it from the list with `rdm \
                 agent stop {id}`"
            ),
            Error::SessionUnknown { id, reason } => write!(
                f,
                "cannot tell whether session {id} is running: {reason}; try again when that is \
                 solved"
            ),
            Error::FocusFailed { id, reason } => write!(
                f,
                "cannot bring session {id} to the front: {reason}; go to it yourself, or try \
                 again when that is solved"
            ),
            Error::NoFocusCommand { id } => write!(
                f,
                "session {id} is in an editor, and no command that shows it was recorded: go to \
                 it in the editor yourself"
            ),
            Error::EditorOwned { id } => write!(
                f,
                "session {id} belongs to the editor that shows it, so rdm does not stop it: end \
                 it there. If it has ended, `rdm agent unregister {id}` takes it off the list"
            ),
            Error::NotEditorSession { id, place } => write!(
                f,
                "session {id} is in {place}, not in an editor, so it stays on the list: `rdm \
                 agent stop {id}` ends it and takes it off"
            ),
            Error::StopFailed { id, reason } => write!(
                f,
                "session {id} did not end: {reason}; try again when that is solved, or end the \
                 agent yourself"
            ),
        }
    }
}

fn working(pairs: &[String]) -> String {
    format!(
        "use an agent and a place that work together ({})",
        pairs.join(", ")
    )
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::State { source, .. } => Some(source),
            _ => None,
        }
    }
}

impl Error {
    /// The class of this error.
    #[must_use]
    pub fn class(&self) -> ErrorClass {
        match self {
            Error::EmptyPrompt
            | Error::MisreadPrompt { .. }
            | Error::EmptyValue { .. }
            | Error::ControlCharacter { .. }
            | Error::UnknownPermissionMode { .. }
            | Error::UnknownAgent { .. }
            | Error::UnknownPlace { .. }
            | Error::UnsupportedPair { .. }
            | Error::UnsupportedOption { .. }
            | Error::OptionNotCarried { .. }
            | Error::UnusableDirectory { .. }
            | Error::UnusableFocusCommand { .. }
            | Error::PromptTooLong { .. } => ErrorClass::InvalidInput,
            Error::SessionNotFound { .. } => ErrorClass::NotFound,
            Error::Busy | Error::AmbiguousSession { .. } => ErrorClass::Conflict,
            Error::ProgramMissing { .. }
            | Error::UnreadableConfig { .. }
            | Error::UnusableDefault { .. }
            | Error::EditorCommandNotSet { .. }
            | Error::UnusableEditorCommand { .. }
            | Error::EditorCommandInPlanRepo { .. }
            | Error::LabelTaken { .. }
            | Error::LabelHeldInEditor { .. }
            | Error::NoFocusCommand { .. }
            | Error::EditorOwned { .. }
            | Error::NotEditorSession { .. }
            | Error::DirectoryNotTrusted { .. }
            | Error::OutsideTmux { .. }
            | Error::UnreadableTmuxVariable { .. }
            | Error::NoStateDirectory
            | Error::LabelUndecided { .. }
            | Error::UnreadableRecord { .. }
            | Error::NotLaunched { .. }
            | Error::SessionGone { .. }
            | Error::SessionUnknown { .. } => ErrorClass::Refused,
            Error::NoArguments
            | Error::StartFailed { .. }
            | Error::StartUndecided { .. }
            | Error::State { .. }
            | Error::FocusFailed { .. }
            | Error::StopFailed { .. } => ErrorClass::Internal,
        }
    }

    /// The error as the agents extension reports it from an operation: its
    /// message, its [`class`](Self::class) and the code `agents.<variant in
    /// kebab-case>` (`agents.outside-tmux`).
    #[must_use]
    pub fn into_extension_error(self) -> ExtensionError {
        let kit = Kit::new(crate::AgentsExtension::NAME);
        let variant: String = format!("{self:?}")
            .chars()
            .take_while(char::is_ascii_alphanumeric)
            .collect();
        ExtensionError::new(
            format!("{}.{}", kit.ns(), kebab(&variant)),
            self.to_string(),
            self.class(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_keeps_its_message_and_class_under_its_own_code() {
        let err = Error::ProgramMissing {
            program: "tmux".to_string(),
            fault: "was not found on PATH".to_string(),
        };
        let message = err.to_string();
        let ext = err.into_extension_error();
        assert_eq!(ext.code, "agents.program-missing");
        assert_eq!(ext.class, ErrorClass::Refused);
        assert_eq!(ext.message, message);
        assert_eq!(
            Error::EmptyPrompt.into_extension_error().code,
            "agents.empty-prompt"
        );
    }
}
