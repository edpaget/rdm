//! The places a session can be shown in.

pub mod background;
pub mod editor;
pub mod tmux;

use std::ffi::OsString;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::agent::{Agent, Entry, LaunchOption, LaunchRequest};
use crate::reports::Listings;
use crate::{Error, Result};

/// Whether a session is running, as its place answers when it is asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// It is running.
    Alive,
    /// It has ended.
    Gone,
    /// The place cannot say, for this reason.
    Unknown(String),
    /// Whether it ever started was never confirmed, for this reason. It is
    /// unknown like the others, but [`Place::stop`] can clear it.
    Unconfirmed(String),
    /// Another program shows it, and only that one knows whether it runs. It
    /// is called unknown like the two before, but nothing went wrong: there
    /// is no reason to give.
    Hosted,
}

impl State {
    /// The state's name in the commands' output.
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            State::Alive => "alive",
            State::Gone => "gone",
            State::Unknown(_) | State::Unconfirmed(_) | State::Hosted => "unknown",
        }
    }

    /// Why the state could not be found out, when that failed.
    #[must_use]
    pub fn unknown(&self) -> Option<&str> {
        match self {
            State::Alive | State::Gone | State::Hosted => None,
            State::Unknown(reason) | State::Unconfirmed(reason) => Some(reason),
        }
    }
}

/// What a place needs, next to a session's id, to find the session again. It
/// is stored in the session's record, tagged by place.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "place", rename_all = "kebab-case")]
pub enum Handle {
    /// A tmux server. It names no window or pane: tmux gives those ids out
    /// again, so the pane is found by the session's id.
    Tmux {
        /// The path of the server's socket.
        socket: String,
    },
    /// A session the agent runs by itself, among those its own listing shows.
    Background {
        /// The id the agent gave it; `None` until it has printed one.
        id: Option<String>,
        /// Whether the launch saw that id in the listing. Only then does one
        /// that is missing there mean that the session has ended.
        listed: bool,
        /// The value of the variable that selects the agent's sessions
        /// ([`BackgroundMode::store`](crate::agent::BackgroundMode::store)),
        /// if it was set.
        store: Option<String>,
    },
    /// A session an editor shows.
    Editor {
        /// The program and arguments that have the editor show it, if any
        /// were given.
        focus: Option<Vec<String>>,
    },
}

impl Handle {
    /// The id the agent itself gave the session, if it gave one.
    #[must_use]
    pub fn agents_id(&self) -> Option<&str> {
        match self {
            Handle::Tmux { .. } | Handle::Editor { .. } => None,
            Handle::Background { id, .. } => id.as_deref(),
        }
    }

    /// The entry of the session `id`, which has this handle, among `entries`,
    /// its agent's listing. There is none for a session in an editor, which
    /// starts the agent without rdm's id.
    #[must_use]
    pub fn entry<'e>(&self, id: &str, entries: &'e [Entry]) -> Option<&'e Entry> {
        entries.iter().find(|entry| match self {
            Handle::Tmux { .. } => entry.session_id.as_deref() == Some(id),
            Handle::Background { id, .. } => id.is_some() && entry.background_id == *id,
            Handle::Editor { .. } => false,
        })
    }
}

/// One session, as a place is asked about it.
#[derive(Clone, Copy)]
pub struct Located<'a> {
    /// The session's id.
    pub id: &'a str,
    /// The handle [`Place::check`] or [`Place::start`] gave it.
    pub handle: &'a Handle,
    /// Its agent, unless this rdm has none of that name any more.
    pub agent: Option<&'a dyn Agent>,
}

/// What starts a session: a program, and what it is given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandLine {
    /// The program: a name on `PATH`, or an absolute path.
    pub program: String,
    /// Its arguments.
    pub arguments: Vec<OsString>,
}

/// A session to start.
#[derive(Clone, Copy)]
pub struct Start<'a> {
    /// The session's id and handle.
    pub session: Located<'a>,
    /// The directory to run in: an absolute path that exists.
    pub directory: &'a str,
    /// The absolute path of the program.
    pub program: &'a Path,
    /// Its arguments, each of which must arrive unchanged.
    pub arguments: &'a [OsString],
    /// What to call the window.
    pub window_name: &'a str,
}

/// A session that a place started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Started {
    /// What the place finds it by from now on.
    pub handle: Handle,
    /// Its state.
    pub state: State,
}

/// A start that did not end in a session the place can vouch for.
#[derive(Debug)]
pub enum StartError {
    /// Nothing runs, unless the error's message says that something may.
    NotStarted(Error),
    /// A session may be running.
    Undecided {
        /// What the place would find it by.
        handle: Handle,
        /// What is known.
        reason: String,
    },
}

/// What came of bringing a session to the front.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Focused {
    /// The command that attaches to the session, for the caller to run, when
    /// the place has no front to bring it to.
    pub command: Option<String>,
    /// A message for the caller when it worked only in part.
    pub message: Option<String>,
}

/// What came of ending a session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stopped {
    /// This call ended it.
    Ended,
    /// It had ended before.
    AlreadyEnded,
    /// Nobody can say that it ended, or that it ever ran, for this reason;
    /// but there is nothing left to do with its record.
    Unconfirmed(String),
}

/// Where a session is shown, and how one is started, asked about, brought to
/// the front and ended there.
pub trait Place {
    /// The name `--place` takes.
    fn name(&self) -> &str;

    /// The launch options that cannot be passed on here, whatever the agent
    /// takes: none, unless the place says otherwise.
    fn refused_options(&self) -> &[LaunchOption] {
        &[]
    }

    /// What starts `agent` on `request` in `directory` here: the agent's own
    /// program and arguments, unless the place needs others. The request must
    /// have passed [`agent::check`](crate::agent::check), which no place
    /// repeats.
    ///
    /// # Errors
    ///
    /// - [`Error::UnsupportedPair`](crate::Error::UnsupportedPair) when the
    ///   place is [`Background`](background::Background) and the agent has no
    ///   [`BackgroundMode`](crate::agent::BackgroundMode);
    /// - when the place is [`Editor`](editor::Editor), what
    ///   [`Editor::command_line`](editor::Editor#method.command_line) lists.
    fn command_line(
        &self,
        agent: &dyn Agent,
        request: &LaunchRequest<'_>,
        _directory: &str,
    ) -> Result<CommandLine> {
        Ok(CommandLine {
            program: agent.program().to_string(),
            arguments: agent.arguments(request),
        })
    }

    /// Whether the session `id` of `agent` can start from here, and the handle
    /// it would get. Nothing is started, so the session can be recorded first.
    ///
    /// # Errors
    ///
    /// - [`Error::ProgramMissing`](crate::Error::ProgramMissing) when a
    ///   program the place needs is not on `PATH`;
    /// - [`Error::OutsideTmux`](crate::Error::OutsideTmux) when the place is
    ///   [`Tmux`](tmux::Tmux) and the caller is not in a tmux window, with the
    ///   other places the agent can run in;
    /// - [`Error::UnreadableTmuxVariable`](crate::Error::UnreadableTmuxVariable)
    ///   when the place is [`Tmux`](tmux::Tmux) and `TMUX` names no socket;
    /// - [`Error::UnsupportedPair`](crate::Error::UnsupportedPair) when the
    ///   place is [`Background`](background::Background) and the agent has no
    ///   [`BackgroundMode`](crate::agent::BackgroundMode);
    /// - the errors of [`command_line`](Self::command_line) about the user's
    ///   settings, when the place is [`Editor`](editor::Editor).
    fn check(&self, agent: &dyn Agent, id: &str) -> Result<Handle>;

    /// Starts `start`, without a shell and without moving the caller.
    /// `listings` are what the agents say of their sessions.
    ///
    /// # Errors
    ///
    /// [`StartError::Undecided`] when a session may be running, but nobody can
    /// say so. Otherwise [`StartError::NotStarted`], and nothing of the
    /// session is left running unless the message of
    /// [`Error::StartFailed`](crate::Error::StartFailed) says that something
    /// may be:
    ///
    /// - [`Error::SessionUnknown`](crate::Error::SessionUnknown) when the
    ///   session's handle is another place's, or the place is
    ///   [`Background`](background::Background) and the session has no agent;
    /// - [`Error::UnsupportedPair`](crate::Error::UnsupportedPair) when the
    ///   place is [`Background`](background::Background) and the agent has no
    ///   [`BackgroundMode`](crate::agent::BackgroundMode);
    /// - [`Error::NoArguments`](crate::Error::NoArguments) when there are no
    ///   arguments, and the place would run the program through a shell;
    /// - [`Error::PromptTooLong`](crate::Error::PromptTooLong) when the command
    ///   is longer than the place takes;
    /// - [`Error::DirectoryNotTrusted`](crate::Error::DirectoryNotTrusted)
    ///   when the agent refused because the user has not trusted the
    ///   directory;
    /// - [`Error::StartFailed`](crate::Error::StartFailed) when the place could
    ///   not be asked, or did not start the session for another reason.
    fn start(
        &self,
        start: &Start<'_>,
        listings: &Listings<'_>,
    ) -> std::result::Result<Started, StartError>;

    /// The state of each of `sessions`, in their order. A session whose handle
    /// is another place's is [`State::Unknown`].
    fn states(&self, sessions: &[Located<'_>], listings: &Listings<'_>) -> Vec<State>;

    /// Brings `session` to the front, or says how the caller can.
    ///
    /// # Errors
    ///
    /// - [`Error::SessionGone`](crate::Error::SessionGone) when the session has
    ///   ended;
    /// - [`Error::SessionUnknown`](crate::Error::SessionUnknown) when the place
    ///   cannot say whether it is running, when its handle is another place's,
    ///   or when the place is [`Background`](background::Background) and the
    ///   agent gave the session no id or has no
    ///   [`BackgroundMode`](crate::agent::BackgroundMode);
    /// - [`Error::NoFocusCommand`](crate::Error::NoFocusCommand) when an
    ///   editor shows it, and no command that brings it to the front was
    ///   recorded;
    /// - [`Error::FocusFailed`](crate::Error::FocusFailed) when it may be
    ///   running, but the place could not bring it to the front.
    fn focus(&self, session: Located<'_>) -> Result<Focused>;

    /// Ends `session` and waits until it has.
    ///
    /// # Errors
    ///
    /// - [`Error::SessionUnknown`](crate::Error::SessionUnknown) when the place
    ///   cannot say whether the session is running, or when its handle is
    ///   another place's;
    /// - [`Error::EditorOwned`](crate::Error::EditorOwned) when an editor
    ///   shows it: only the editor can end it;
    /// - [`Error::StopFailed`](crate::Error::StopFailed) when the program that
    ///   ends it is not on `PATH` or could not be run, when it is still running
    ///   after the place tried to end it, or when the place cannot say that it
    ///   is not.
    fn stop(&self, session: Located<'_>, listings: &Listings<'_>) -> Result<Stopped>;
}

/// The names of the places `agent` can run in, without `place`.
fn other_places(agent: &dyn Agent, place: &str) -> Vec<String> {
    agent
        .places()
        .iter()
        .filter(|name| **name != place)
        .map(ToString::to_string)
        .collect()
}

/// The reason a place gives for a session whose handle is another place's.
fn foreign_handle(place: &str) -> String {
    format!("its record does not say where {place} finds it")
}
