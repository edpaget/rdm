//! The places a session can be shown in.

pub mod tmux;

use std::ffi::OsString;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::Result;

/// Whether a session is running, as its place answers when it is asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// It is running.
    Alive,
    /// It has ended.
    Gone,
    /// The place cannot say, for this reason.
    Unknown(String),
}

impl State {
    /// The state's name in the commands' output.
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            State::Alive => "alive",
            State::Gone => "gone",
            State::Unknown(_) => "unknown",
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
}

/// One session, as a place is asked about it.
#[derive(Debug, Clone, Copy)]
pub struct Located<'a> {
    /// The session's id.
    pub id: &'a str,
    /// The handle [`Place::check`] gave it.
    pub handle: &'a Handle,
}

/// A session to start.
#[derive(Debug, Clone, Copy)]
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

/// Where a session is shown, and how one is started, asked about, brought to
/// the front and ended there.
pub trait Place {
    /// The name `--place` takes.
    fn name(&self) -> &str;

    /// Whether a session can start from here, and the handle one would get.
    /// Nothing is started, so the session can be recorded first.
    ///
    /// # Errors
    ///
    /// - [`Error::ProgramMissing`](crate::Error::ProgramMissing) when a
    ///   program the place needs is not on `PATH`;
    /// - [`Error::OutsideTmux`](crate::Error::OutsideTmux) when the place is
    ///   [`Tmux`](tmux::Tmux) and the caller is not in a tmux window;
    /// - [`Error::UnreadableTmuxVariable`](crate::Error::UnreadableTmuxVariable)
    ///   when the place is [`Tmux`](tmux::Tmux) and `TMUX` names no socket.
    fn check(&self) -> Result<Handle>;

    /// Starts `start`, without a shell and without moving the caller.
    ///
    /// # Errors
    ///
    /// Nothing of the session is left running, unless the message of
    /// [`Error::StartFailed`](crate::Error::StartFailed) says that something
    /// may be.
    ///
    /// - [`Error::NoArguments`](crate::Error::NoArguments) when there are no
    ///   arguments, and the place would run the program through a shell;
    /// - [`Error::PromptTooLong`](crate::Error::PromptTooLong) when the command
    ///   is longer than the place takes;
    /// - [`Error::StartFailed`](crate::Error::StartFailed) when the place could
    ///   not be asked, or did not start the session for another reason.
    fn start(&self, start: &Start<'_>) -> Result<()>;

    /// The state of each of `sessions`, in their order.
    fn states(&self, sessions: &[Located<'_>]) -> Vec<State>;

    /// Brings `session` to the front. The answer is a message for the caller
    /// when that worked only in part.
    ///
    /// # Errors
    ///
    /// - [`Error::SessionGone`](crate::Error::SessionGone) when the session has
    ///   ended;
    /// - [`Error::SessionUnknown`](crate::Error::SessionUnknown) when the place
    ///   cannot say whether it is running;
    /// - [`Error::FocusFailed`](crate::Error::FocusFailed) when it is running,
    ///   but the place could not bring it to the front.
    fn focus(&self, session: Located<'_>) -> Result<Option<String>>;

    /// Ends `session` and waits until it has: `false` when it had ended
    /// before.
    ///
    /// # Errors
    ///
    /// - [`Error::SessionUnknown`](crate::Error::SessionUnknown) when the place
    ///   cannot say whether the session is running;
    /// - [`Error::StopFailed`](crate::Error::StopFailed) when it is still
    ///   running after the place tried to end it, or the place cannot say that
    ///   it is not.
    fn stop(&self, session: Located<'_>) -> Result<bool>;
}
