//! The agents that can be launched.
//!
//! An [`Agent`] says how its command lines are written and what the program's
//! output means; it runs nothing. Two parts are optional: a
//! [`BackgroundMode`] for a program that can run a session by itself, without
//! a terminal, and [`Reports`] for one that can list its sessions.

pub mod claude;
pub mod codex;
pub mod pi;

use std::ffi::OsString;

use crate::{Environment, Error, Result};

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
    /// The id rdm gave the session. It is rdm's own: an agent passes it on
    /// only if its program can be told which id to use, and must do so if its
    /// [`Reports`] cover the sessions started with [`Agent::arguments`].
    pub id: &'a str,
    /// The prompt, which must reach the agent as one unchanged argument.
    pub prompt: &'a str,
    /// The session's name. rdm finds the session by it and calls the window
    /// so; an agent passes it on only if its program can be told a name.
    pub name: Option<&'a str>,
    /// The model to use.
    pub model: Option<&'a str>,
    /// The permission mode to start in.
    pub permission_mode: Option<&'a str>,
}

/// Why an agent cannot be given a prompt: its program would take it for
/// something else. The parts make one sentence, "the prompt `form`, which …
/// would take for `taken_for`: `remedy`".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Misreading {
    /// What is special about the prompt, in words that follow "the prompt".
    pub form: &'static str,
    /// What the program would take it for.
    pub taken_for: &'static str,
    /// What to do about it.
    pub remedy: &'static str,
}

/// Refuses a `request` that `agent` would not take as it is meant, by what the
/// agent declares. Nobody writes a command line for a request before it has
/// passed.
///
/// That the agent takes the option at all is not checked here, but by
/// [`Registry::pair`](crate::registry::Registry::pair).
///
/// # Errors
///
/// - [`Error::MisreadPrompt`] when the agent [`misreads`](Agent::misreads) the
///   prompt;
/// - [`Error::UnknownPermissionMode`] when the permission mode is none of the
///   agent's [`permission_modes`](Agent::permission_modes).
pub fn check(agent: &dyn Agent, request: &LaunchRequest<'_>) -> Result<()> {
    if let Some(misreading) = agent.misreads(request.prompt) {
        return Err(Error::MisreadPrompt {
            agent: agent.name().to_string(),
            misreading,
        });
    }
    let modes = agent.permission_modes();
    if let Some(mode) = request.permission_mode
        && !modes.contains(&mode)
    {
        return Err(Error::UnknownPermissionMode {
            agent: agent.name().to_string(),
            mode: mode.to_string(),
            modes: modes.iter().map(ToString::to_string).collect(),
        });
    }
    Ok(())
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

    /// The permission modes it has. An agent whose [`options`](Self::options)
    /// include [`LaunchOption::PermissionMode`] must override this: without a
    /// mode here, [`check`] refuses every one.
    fn permission_modes(&self) -> &[&str] {
        &[]
    }

    /// The names of the places it can run in.
    fn places(&self) -> &[&str];

    /// Why its program would take `prompt` for something else, in the
    /// arguments of any place; `None` when it would not.
    fn misreads(&self, _prompt: &str) -> Option<Misreading> {
        None
    }

    /// The arguments that start it on `request`, without the program.
    ///
    /// The request must have passed [`check`]. This checks nothing: a prompt
    /// the agent misreads, or a mode it does not have, would just be written.
    ///
    /// rdm's id is among them only if the program can be told which id to use.
    fn arguments(&self, request: &LaunchRequest<'_>) -> Vec<OsString>;

    /// How it runs a session without a terminal, if it can. An agent that
    /// names [`Background`](crate::place::background::Background) among its
    /// [`places`](Self::places) has this.
    fn background(&self) -> Option<&dyn BackgroundMode> {
        None
    }

    /// How it lists its sessions, if it can.
    fn reports(&self) -> Option<&dyn Reports> {
        None
    }
}

/// How an agent's program runs a session by itself: it starts one, prints the
/// id it gave it, and ends; the session goes on under the agent's own service.
pub trait BackgroundMode {
    /// The arguments that start a session on `request`, without the program.
    ///
    /// As for [`Agent::arguments`], the request must have passed [`check`].
    fn arguments(&self, request: &LaunchRequest<'_>) -> Vec<OsString>;

    /// The variables of the caller that a start must not inherit.
    fn removed_variables(&self) -> &[&str];

    /// What `printed`, all that a start printed, says of it.
    fn read_start(&self, printed: &str) -> StartAnswer;

    /// The arguments that stop the session `id`, without the program.
    fn stop_arguments(&self, id: &str) -> Vec<OsString>;

    /// The command a person runs to attach to the session `id`.
    fn attach_command(&self, id: &str) -> String;

    /// The command a person runs to see what became of the session `id`.
    fn log_command(&self, id: &str) -> String;

    /// The command a person runs to look for a session whose id is not known.
    fn lookup_command(&self) -> &str;

    /// The variable that selects which sessions the agent knows of, with its
    /// value in `environment`; `None` for an agent without one. Every run of
    /// the program gets this value, whichever directory it runs in, so it must
    /// mean the same in all of them.
    fn store(&self, environment: &Environment) -> Option<Store>;
}

/// The variable that selects an agent's sessions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Store {
    /// Its name.
    pub variable: &'static str,
    /// Its value, if it is set.
    pub value: Option<OsString>,
}

impl Store {
    /// The value as a session's record holds it.
    #[must_use]
    pub fn recorded(&self) -> Option<String> {
        let value = self.value.as_ref()?;
        Some(value.to_string_lossy().into_owned())
    }
}

/// What an agent's program said when it was to start a session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartAnswer {
    /// It started one, with this id.
    Started(String),
    /// It refused, because the user has not said that the directory can be
    /// trusted.
    NotTrusted {
        /// Whether trust in this directory would be remembered, so that
        /// accepting it once helps.
        remembered: bool,
    },
    /// It refused, because the directory is not there any more.
    DirectoryMissing,
    /// None of these.
    Other,
}

/// How an agent's program lists its sessions.
///
/// A session that was started with [`Agent::arguments`] is looked for under
/// rdm's id, so an agent whose listing covers such sessions must have passed
/// that id on.
pub trait Reports {
    /// The arguments that print the listing, without the program.
    fn arguments(&self) -> Vec<OsString>;

    /// The sessions in `printed`, the program's standard output.
    ///
    /// # Errors
    ///
    /// Why it is no listing.
    fn read(&self, printed: &str) -> std::result::Result<Vec<Entry>, String>;
}

/// One session in an agent's listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The session's id. It is rdm's own for a session that was started with
    /// [`Agent::arguments`], if the agent put it among them.
    pub session_id: Option<String>,
    /// The id the agent gave a session that runs without a terminal.
    pub background_id: Option<String>,
    /// What the agent says of such a session.
    pub state: ListedState,
    /// What the session is doing, if it is running.
    pub activity: Activity,
}

/// The state an agent's listing gives a session that runs without a terminal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ListedState {
    /// Its work is not over, or its process still runs.
    Alive,
    /// Its work is over, and so is its process.
    Finished,
    /// It failed, or was stopped.
    Failed,
    /// Something this rdm does not know, in words that follow "has".
    Unrecognised(String),
}

/// What a running session is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Activity {
    /// It is working.
    Busy,
    /// It waits for an answer.
    Waiting,
    /// It has nothing to do.
    Idle,
    /// Nobody can say.
    Unknown,
}

impl Activity {
    /// The activity's name in the commands' output.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Activity::Busy => "busy",
            Activity::Waiting => "waiting",
            Activity::Idle => "idle",
            Activity::Unknown => "unknown",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MISREADING: Misreading = Misreading {
        form: "begins with `+`",
        taken_for: "a number",
        remedy: "leave the `+` out",
    };

    /// An agent with two permission modes that takes a prompt with a `+`
    /// before it for something else.
    struct Fussy;

    impl Agent for Fussy {
        fn name(&self) -> &str {
            "fussy"
        }
        fn program(&self) -> &str {
            "fussy"
        }
        fn options(&self) -> &[LaunchOption] {
            &[LaunchOption::PermissionMode]
        }
        fn permission_modes(&self) -> &[&str] {
            &["ask", "never"]
        }
        fn places(&self) -> &[&str] {
            &[]
        }
        fn misreads(&self, prompt: &str) -> Option<Misreading> {
            prompt.starts_with('+').then_some(MISREADING)
        }
        fn arguments(&self, _request: &LaunchRequest<'_>) -> Vec<OsString> {
            Vec::new()
        }
    }

    fn request(prompt: &str) -> LaunchRequest<'_> {
        LaunchRequest {
            id: "the-id",
            prompt,
            name: None,
            model: None,
            permission_mode: None,
        }
    }

    #[test]
    fn a_prompt_the_agent_misreads_is_refused_with_its_reason() {
        let err = check(&Fussy, &request("+1")).unwrap_err();
        assert_eq!(
            err.to_string(),
            "the prompt begins with `+`, which fussy would take for a number: leave the `+` out"
        );
        assert!(matches!(
            err,
            Error::MisreadPrompt { agent, misreading } if agent == "fussy" && misreading == MISREADING
        ));
    }

    #[test]
    fn a_permission_mode_the_agent_does_not_have_is_refused_with_those_it_has() {
        let refused = check(
            &Fussy,
            &LaunchRequest {
                permission_mode: Some("yolo"),
                ..request("fix it")
            },
        );
        assert!(matches!(
            refused,
            Err(Error::UnknownPermissionMode { agent, mode, modes })
                if agent == "fussy" && mode == "yolo" && modes == ["ask", "never"]
        ));
    }

    #[test]
    fn a_request_the_agent_can_take_passes() {
        check(&Fussy, &request("1 + 1")).unwrap();
        check(
            &Fussy,
            &LaunchRequest {
                permission_mode: Some("never"),
                ..request("fix it")
            },
        )
        .unwrap();
    }
}
