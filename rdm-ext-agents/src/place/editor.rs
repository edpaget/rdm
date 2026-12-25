//! The user's editor: a command of theirs opens a session there, and only the
//! editor knows what becomes of it.

use std::ffi::OsString;
use std::path::Path;
use std::time::Duration;

use rdm_process::End;

use super::{
    CommandLine, Focused, Handle, Located, Place, Start, StartError, Started, State, Stopped,
    foreign_handle,
};
use crate::agent::{Agent, LaunchOption, LaunchRequest};
use crate::config::EditorSettings;
use crate::program::{self, Invocation};
use crate::reports::Listings;
use crate::sessions::LOCK_WAIT;
use crate::{Environment, Error, Result};

/// How long to wait for the user's commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Waits {
    /// For the one that opens a session. A launch holds the lock of the
    /// records meanwhile, so the default is a part of [`LOCK_WAIT`]: another
    /// command then still gets its turn.
    pub open: Duration,
    /// For the one that shows a session.
    pub focus: Duration,
}

impl Default for Waits {
    fn default() -> Waits {
        Waits {
            // docs/specs/agents/editors.md#opening-a-session: 20 seconds.
            open: LOCK_WAIT * 2 / 3,
            focus: Duration::from_secs(10),
        }
    }
}

/// The user's editor, for one caller.
///
/// docs/specs/agents/editors.md#opening-a-session is the contract between rdm
/// and the editor. This place is rdm's side of it: it builds the command's
/// arguments, runs it without a shell, and reads its exit status.
pub struct Editor {
    environment: Environment,
    settings: EditorSettings,
    waits: Waits,
}

impl Editor {
    /// The place's name.
    pub const NAME: &'static str = "editor";

    /// The place for a caller with `environment`. `settings` are looked at
    /// only when a session is to start here.
    #[must_use]
    pub fn new(environment: &Environment, settings: EditorSettings) -> Editor {
        Editor {
            environment: environment.clone(),
            settings,
            waits: Waits::default(),
        }
    }

    /// The same place, waiting for as long as `waits` says.
    #[must_use]
    pub fn with_waits(mut self, waits: Waits) -> Editor {
        self.waits = waits;
        self
    }
}

impl Place for Editor {
    fn name(&self) -> &str {
        Editor::NAME
    }

    fn refused_options(&self) -> &[LaunchOption] {
        &[LaunchOption::Model, LaunchOption::PermissionMode]
    }

    /// The user's command and its own arguments, followed by the directory,
    /// the agent's name, the session's name, the prompt and the session's id.
    /// The agent's program is the editor's to find.
    ///
    /// # Errors
    ///
    /// - [`Error::EditorCommandInPlanRepo`] when the plan repo sets an editor
    ///   command;
    /// - [`Error::UnreadableConfig`] when the user's configuration file cannot
    ///   be read or parsed, or its `agents` is no table;
    /// - [`Error::EditorCommandNotSet`] when it does not say how to open a
    ///   session;
    /// - [`Error::UnusableEditorCommand`] when a command in it cannot be run
    ///   as it stands.
    fn command_line(
        &self,
        agent: &dyn Agent,
        request: &LaunchRequest<'_>,
        directory: &str,
    ) -> Result<CommandLine> {
        let mut words = self.settings.commands()?.open.into_iter();
        let program = words.next().unwrap_or_default();
        // docs/specs/agents/editors.md#opening-a-session: always five more,
        // in this order. They are told apart by position, so a missing name is
        // passed as an empty argument, not left out.
        let values = [
            directory,
            agent.name(),
            request.name.unwrap_or_default(),
            request.prompt,
            request.id,
        ];
        Ok(CommandLine {
            program,
            arguments: words
                .map(OsString::from)
                .chain(values.into_iter().map(OsString::from))
                .collect(),
        })
    }

    /// The handle keeps the focus command of now, with `id` as its last
    /// argument: a later change of the configuration does not reach a session
    /// that was opened before it.
    ///
    /// # Errors
    ///
    /// - [`Error::EditorCommandInPlanRepo`] when the plan repo sets an editor
    ///   command;
    /// - [`Error::UnreadableConfig`] when the user's configuration file cannot
    ///   be read or parsed, or its `agents` is no table;
    /// - [`Error::EditorCommandNotSet`] when it does not say how to open a
    ///   session;
    /// - [`Error::UnusableEditorCommand`] when a command in it cannot be run
    ///   as it stands.
    fn check(&self, _agent: &dyn Agent, id: &str) -> Result<Handle> {
        let focus = self.settings.commands()?.focus.map(|mut words| {
            words.push(id.to_string());
            words
        });
        Ok(Handle::Editor { focus })
    }

    fn start(
        &self,
        start: &Start<'_>,
        _listings: &Listings<'_>,
    ) -> std::result::Result<Started, StartError> {
        own(&start.session).map_err(StartError::NotStarted)?;
        let program = start.program.display().to_string();
        let undecided = |reason: String| StartError::Undecided {
            handle: start.session.handle.clone(),
            reason,
        };
        let run = program::run(&Invocation {
            program: start.program,
            arguments: start.arguments,
            directory: Some(Path::new(start.directory)),
            removed_variables: &[],
            store: None,
            limit: self.waits.open,
        })
        .map_err(|err| match err {
            rdm_process::Error::Start(err) => {
                StartError::NotStarted(program::not_started(&program, &err))
            }
            rdm_process::Error::Watch(err) => undecided(format!(
                "{program} was started, but how it ended could not be found out: {err}"
            )),
        })?;
        // docs/specs/agents/editors.md#opening-a-session: a success means
        // that the editor has opened the session, a failure that it has not,
        // and no end within the limit means neither.
        match run.end {
            End::Exited(status) if status.success() => Ok(Started {
                handle: start.session.handle.clone(),
                state: State::Hosted,
            }),
            End::Exited(_) => Err(StartError::NotStarted(Error::StartFailed {
                reason: program::said(&program, &run),
            })),
            End::TimedOut | End::Stopped => Err(undecided(format!(
                "{program} was still running after {} s",
                self.waits.open.as_secs()
            ))),
        }
    }

    fn states(&self, sessions: &[Located<'_>], _listings: &Listings<'_>) -> Vec<State> {
        sessions
            .iter()
            .map(|session| match session.handle {
                Handle::Editor { .. } => State::Hosted,
                _ => State::Unknown(foreign_handle(Editor::NAME)),
            })
            .collect()
    }

    /// Runs the recorded command as it stands. The editor is then asked to
    /// show the session; rdm cannot see whether it did.
    ///
    /// # Errors
    ///
    /// - [`Error::SessionUnknown`] when the session's handle is another
    ///   place's;
    /// - [`Error::NoFocusCommand`] when none was recorded for the session;
    /// - [`Error::FocusFailed`] when the command's program is not on `PATH`, or
    ///   its absolute path names no executable file, or when the command cannot
    ///   be run, fails or does not end in time.
    fn focus(&self, session: Located<'_>) -> Result<Focused> {
        let id = session.id.to_string();
        let Some((name, arguments)) = own(&session)?.and_then(|words| words.split_first()) else {
            return Err(Error::NoFocusCommand { id });
        };
        let failed = |reason: String| Error::FocusFailed {
            id: id.clone(),
            reason,
        };
        let program = crate::path::find(name, self.environment.path.as_deref())
            .ok_or_else(|| failed(format!("`{name}` {}", crate::path::fault(name))))?;
        let arguments: Vec<OsString> = arguments.iter().map(OsString::from).collect();
        let run = program::run(&Invocation {
            program: &program,
            arguments: &arguments,
            directory: None,
            removed_variables: &[],
            store: None,
            limit: self.waits.focus,
        })
        .map_err(|err| {
            failed(match err {
                rdm_process::Error::Start(err) => format!("{name} could not be run: {err}"),
                rdm_process::Error::Watch(err) => {
                    format!("how {name} ended could not be found out: {err}")
                }
            })
        })?;
        match run.end {
            End::Exited(status) if status.success() => Ok(Focused::default()),
            _ => Err(failed(program::said(name, &run))),
        }
    }

    fn stop(&self, session: Located<'_>, _listings: &Listings<'_>) -> Result<Stopped> {
        own(&session)?;
        // docs/specs/agents/focus-and-stop.md#ending-it: rdm neither knows the
        // process nor may close what the user has open, so it only says whose
        // the session is.
        Err(Error::EditorOwned {
            id: session.id.to_string(),
        })
    }
}

/// The focus command in the handle of `session`, unless the handle is another
/// place's.
fn own<'a>(session: &Located<'a>) -> Result<Option<&'a [String]>> {
    match session.handle {
        Handle::Editor { focus } => Ok(focus.as_deref()),
        _ => Err(Error::SessionUnknown {
            id: session.id.to_string(),
            reason: foreign_handle(Editor::NAME),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::pi::Pi;
    use rdm_core::root::GlobalConfigText;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    /// A directory with a program `ed`, which does what `script` says.
    struct Fixture {
        dir: tempfile::TempDir,
        editor: Editor,
    }

    impl Fixture {
        fn new(script: &str) -> Fixture {
            Fixture::with_config(
                script,
                "[agents]\neditor_command = [\"ed\", \"-n\"]\n\
                 editor_focus_command = [\"ed\", \"show\"]\n",
            )
        }

        fn with_config(script: &str, config: &'static str) -> Fixture {
            let dir = tempfile::tempdir().unwrap();
            let program = dir.path().join("ed");
            std::fs::write(&program, format!("#!/bin/sh\n{script}\n")).unwrap();
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
            let environment = Environment {
                path: Some(dir.path().into()),
                ..Environment::default()
            };
            let settings = EditorSettings {
                user: Box::new(move || GlobalConfigText::Read {
                    path: "/c/config.toml".into(),
                    text: config.to_string(),
                }),
                user_path: "/c/config.toml".into(),
                plan_repo: None,
            };
            let editor = Editor::new(&environment, settings).with_waits(Waits {
                open: Duration::from_secs(20),
                focus: Duration::from_secs(20),
            });
            Fixture { dir, editor }
        }

        fn program(&self) -> PathBuf {
            self.dir.path().join("ed")
        }

        fn start(&self, arguments: &[OsString]) -> std::result::Result<Started, StartError> {
            self.start_with(&Handle::Editor { focus: None }, arguments)
        }

        fn start_with(
            &self,
            handle: &Handle,
            arguments: &[OsString],
        ) -> std::result::Result<Started, StartError> {
            let environment = Environment::default();
            self.editor.start(
                &Start {
                    session: located(handle),
                    directory: self.dir.path().to_str().unwrap(),
                    program: &self.program(),
                    arguments,
                    window_name: "try",
                },
                &Listings::new(&environment),
            )
        }

        fn focus(&self, words: &[&str]) -> Result<Focused> {
            let focus = Some(words.iter().map(ToString::to_string).collect());
            self.editor.focus(located(&Handle::Editor { focus }))
        }
    }

    fn located(handle: &Handle) -> Located<'_> {
        Located {
            id: "the-id",
            handle,
            agent: None,
        }
    }

    #[test]
    fn the_command_gets_its_own_arguments_and_then_five_more() {
        let fx = Fixture::new("");
        let request = LaunchRequest {
            id: "the-id",
            prompt: "-x \"q\"\n$HOME",
            name: None,
            model: None,
            permission_mode: None,
        };
        let line = fx.editor.command_line(&Pi, &request, "/w d").unwrap();
        assert_eq!(line.program, "ed");
        let expected = ["-n", "/w d", "pi", "", request.prompt, "the-id"];
        assert_eq!(line.arguments, expected.map(OsString::from));
        assert_eq!(
            fx.editor.check(&Pi, "the-id").unwrap(),
            Handle::Editor {
                focus: Some(["ed", "show", "the-id"].map(str::to_string).to_vec())
            }
        );

        let fx = Fixture::with_config("", "[agents]\neditor_command = [\"ed\"]\n");
        assert_eq!(
            fx.editor.check(&Pi, "the-id").unwrap(),
            Handle::Editor { focus: None }
        );
    }

    #[test]
    fn the_exit_status_says_whether_a_session_was_opened() {
        let opened = Fixture::new("echo whatever").start(&[]).unwrap();
        assert_eq!(opened.state, State::Hosted);

        let Err(StartError::NotStarted(Error::StartFailed { reason })) =
            Fixture::new("echo 'no server' >&2; exit 3").start(&[])
        else {
            panic!("a failure means that nothing was opened");
        };
        assert!(reason.contains("no server"), "{reason}");
    }

    #[test]
    fn a_program_that_does_not_run_starts_nothing() {
        let fx = Fixture::new("");
        std::fs::write(fx.program(), "#!/no/such/interpreter\n").unwrap();
        assert!(matches!(
            fx.start(&[]),
            Err(StartError::NotStarted(Error::StartFailed { .. }))
        ));
        let fx = Fixture::new("");
        assert!(matches!(
            fx.start(&["x".repeat(8 << 20).into()]),
            Err(StartError::NotStarted(Error::PromptTooLong { .. }))
        ));
    }

    #[test]
    fn a_command_that_does_not_end_leaves_the_start_undecided() {
        let mut fx = Fixture::new("exec /bin/sleep 60");
        fx.editor = fx.editor.with_waits(Waits {
            open: Duration::from_millis(100),
            focus: Duration::from_millis(100),
        });
        let Err(StartError::Undecided { handle, reason }) = fx.start(&[]) else {
            panic!("nobody can say whether a session was opened");
        };
        assert_eq!(handle, Handle::Editor { focus: None });
        assert!(reason.contains("still running"), "{reason}");

        let Err(Error::FocusFailed { reason, .. }) = fx.focus(&["ed"]) else {
            panic!("the editor did not answer");
        };
        assert!(reason.contains("in time"), "{reason}");
    }

    #[test]
    fn focus_runs_the_recorded_command_and_says_why_it_failed() {
        let fx = Fixture::new("[ \"$*\" = 'show -a $HOME' ] || { echo \"got $*\"; exit 1; }");
        assert_eq!(
            fx.focus(&["ed", "show", "-a", "$HOME"]).unwrap(),
            Focused::default()
        );
        let failed = |words: &[&str]| match fx.focus(words) {
            Err(Error::FocusFailed { reason, .. }) => reason,
            other => panic!("{other:?}"),
        };
        assert!(failed(&["ed", "other"]).contains("got other"));
        assert!(failed(&["nosuch"]).contains("`nosuch` was not found on PATH"));
        assert!(matches!(
            fx.editor.focus(located(&Handle::Editor { focus: None })),
            Err(Error::NoFocusCommand { .. })
        ));
    }

    #[test]
    fn only_the_editor_knows_the_state_and_ends_the_session() {
        let fx = Fixture::new("");
        let environment = Environment::default();
        let listings = Listings::new(&environment);
        let own = Handle::Editor { focus: None };
        let foreign = Handle::Tmux {
            socket: "/s".to_string(),
        };
        let states = fx
            .editor
            .states(&[located(&own), located(&foreign)], &listings);
        assert_eq!(states[0], State::Hosted);
        assert!(matches!(states[1], State::Unknown(_)));
        assert!(matches!(
            fx.editor.focus(located(&foreign)),
            Err(Error::SessionUnknown { .. })
        ));
        assert!(matches!(
            fx.editor.stop(located(&own), &listings),
            Err(Error::EditorOwned { .. })
        ));
        assert!(matches!(
            fx.editor.stop(located(&foreign), &listings),
            Err(Error::SessionUnknown { .. })
        ));
    }

    #[test]
    fn a_session_of_another_place_is_not_opened() {
        let fx = Fixture::new("touch opened");
        let start = |handle: &Handle| fx.start_with(handle, &[]);
        let foreign = Handle::Tmux {
            socket: "/s".to_string(),
        };
        assert!(matches!(
            start(&foreign),
            Err(StartError::NotStarted(Error::SessionUnknown { .. }))
        ));
        assert!(!fx.dir.path().join("opened").exists());
        start(&Handle::Editor { focus: None }).unwrap();
        assert!(fx.dir.path().join("opened").exists());
    }
}
