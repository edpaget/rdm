//! The agents that can be launched.

pub mod claude;

use std::ffi::OsString;

use crate::Result;

/// An option of `rdm agent launch` that not every agent takes. A session's
/// name and label are not among them: they are the launcher's own, whatever
/// the agent makes of the name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchOption {
    /// `--model`
    Model,
    /// `--permission-mode`
    PermissionMode,
}

impl LaunchOption {
    /// The option as it is written on the command line.
    #[must_use]
    pub fn flag(self) -> &'static str {
        match self {
            LaunchOption::Model => "--model",
            LaunchOption::PermissionMode => "--permission-mode",
        }
    }
}

/// What a session is launched with.
#[derive(Debug, Clone, Copy)]
pub struct LaunchRequest<'a> {
    /// The id rdm gave the session.
    pub id: &'a str,
    /// The prompt, which must reach the agent as one unchanged argument.
    pub prompt: &'a str,
    /// The session's name.
    pub name: Option<&'a str>,
    /// The model to use.
    pub model: Option<&'a str>,
    /// The permission mode to start in.
    pub permission_mode: Option<&'a str>,
}

/// A coding agent: a program a session runs, and how its command line is
/// written.
pub trait Agent {
    /// The name `--agent` takes.
    fn name(&self) -> &str;

    /// The program to look for on `PATH`.
    fn program(&self) -> &str;

    /// The options it takes. Any other is refused before a launch.
    fn options(&self) -> &[LaunchOption];

    /// The permission modes it has.
    fn permission_modes(&self) -> &[&str];

    /// The names of the places it can run in.
    fn places(&self) -> &[&str];

    /// The arguments that start it on `request`, without the program.
    ///
    /// # Errors
    ///
    /// A value the agent would not take as it is meant:
    ///
    /// - [`Error::SingleWordPrompt`](crate::Error::SingleWordPrompt) when the
    ///   prompt is one lowercase word, which the agent could take for one of
    ///   its subcommands;
    /// - [`Error::UnknownPermissionMode`](crate::Error::UnknownPermissionMode)
    ///   when the permission mode is none of
    ///   [`permission_modes`](Self::permission_modes).
    fn arguments(&self, request: &LaunchRequest<'_>) -> Result<Vec<OsString>>;
}
