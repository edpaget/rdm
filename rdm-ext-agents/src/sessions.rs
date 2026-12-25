//! The commands, over a registry, the records and the caller's environment.

use std::path::Path;
use std::time::Duration;

use rdm_core::root::GlobalConfigText;
use rdm_kernel::Timestamp;
use serde::{Deserialize, Serialize};

use crate::agent::claude::Claude;
use crate::agent::{self, Activity, LaunchOption, LaunchRequest};
use crate::config::{Defaults, unusable_command};
use crate::place::background::Background;
use crate::place::editor::Editor;
use crate::place::tmux::Tmux;
use crate::place::{
    CommandLine, Handle, Located, Place, Start, StartError, Started, State, Stopped,
};
use crate::registry::Registry;
use crate::reports::Listings;
use crate::state::{RECORD_VERSION, Record, Skipped, StateDirectory};
use crate::{Environment, Error, Result};

/// How long a command that changes the records waits for another one to end.
pub const LOCK_WAIT: Duration = Duration::from_secs(30);

/// A session as the commands report it: its record, and the state its place
/// gives now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    /// The session's id.
    pub id: String,
    /// The agent's name.
    pub agent: String,
    /// The place's name.
    pub place: String,
    /// The directory it was started in, as the launch or the editor said.
    pub directory: String,
    /// Its name.
    pub name: Option<String>,
    /// Its label.
    pub label: Option<String>,
    /// `alive`, `gone` or `unknown`.
    pub state: String,
    /// `busy`, `waiting`, `idle` or `unknown`: what an alive session is doing,
    /// as far as its agent was asked and says so.
    pub activity: String,
    /// When it was launched or registered.
    pub started_at: Timestamp,
}

impl Session {
    fn new(record: &Record, state: &State, activity: Activity) -> Session {
        Session {
            id: record.id.clone(),
            agent: record.agent.clone(),
            place: record.place.clone(),
            directory: record.directory.clone(),
            name: record.name.clone(),
            label: record.label.clone(),
            state: state.name().to_string(),
            activity: activity.name().to_string(),
            started_at: record.started_at,
        }
    }
}

/// What a launch asks for.
#[derive(Debug, Clone, Default)]
pub struct Launch {
    /// The directory to run in, relative to the caller's.
    pub directory: String,
    /// The prompt.
    pub prompt: String,
    /// A name to show.
    pub name: Option<String>,
    /// What makes a second launch answer the first one's session.
    pub label: Option<String>,
    /// The model to use.
    pub model: Option<String>,
    /// The permission mode to start in.
    pub permission_mode: Option<String>,
    /// The agent's name; the default one when `None`.
    pub agent: Option<String>,
    /// The place's name; the default one when `None`.
    pub place: Option<String>,
}

/// A session that an editor started by itself.
#[derive(Debug, Clone, Default)]
pub struct Register {
    /// The directory it runs in, relative to the caller's.
    pub directory: String,
    /// The agent's name. rdm starts nothing, so it may be one it does not
    /// know.
    pub agent: String,
    /// A name to show.
    pub name: Option<String>,
    /// What it is for. No other session on the list may hold the same.
    pub label: Option<String>,
    /// The program that shows it, and its arguments; empty when there is none.
    pub focus: Vec<String>,
}

/// Something the caller should know although the command went on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    /// A code, unique in this extension.
    pub code: &'static str,
    /// What to tell the caller.
    pub message: String,
}

/// The launched and registered sessions, for one command.
pub struct Sessions<'a> {
    registry: &'a Registry,
    state: &'a StateDirectory,
    environment: &'a Environment,
    config: &'a dyn Fn() -> GlobalConfigText,
    lock_wait: Duration,
    notices: Vec<Notice>,
}

impl<'a> Sessions<'a> {
    /// The sessions recorded in `state`, in the places of `registry`. `config`
    /// reads the user's configuration file, which only a launch without an
    /// agent or a place needs.
    #[must_use]
    pub fn new(
        registry: &'a Registry,
        state: &'a StateDirectory,
        environment: &'a Environment,
        config: &'a dyn Fn() -> GlobalConfigText,
        lock_wait: Duration,
    ) -> Sessions<'a> {
        Sessions {
            registry,
            state,
            environment,
            config,
            lock_wait,
            notices: Vec::new(),
        }
    }

    /// What the caller should be told of the commands run so far.
    #[must_use]
    pub fn into_notices(self) -> Vec<Notice> {
        self.notices
    }

    /// Starts a session, unless a running one has the same label: that one is
    /// then the answer, with `false`.
    ///
    /// Everything that rdm itself can refuse is, before anything starts. The
    /// record is written before the session and removed when that fails, so a
    /// launcher that is killed in between leaves no session `list` cannot
    /// find. The lock is held until the place has answered, which another
    /// launch may see as [`Error::Busy`].
    ///
    /// # Errors
    ///
    /// No session is left running or recorded then, unless the error is
    /// [`Error::StartUndecided`], or the message of [`Error::StartFailed`] or a
    /// notice says that one may be.
    ///
    /// Of the input:
    ///
    /// - [`Error::EmptyPrompt`] when the prompt is empty or blank;
    /// - [`Error::ControlCharacter`] when the prompt holds a NUL byte, or
    ///   another value a control character;
    /// - [`Error::EmptyValue`] when the directory is empty, or an option that
    ///   was given is empty or blank;
    /// - [`Error::UnusableDirectory`] when the directory does not exist, is no
    ///   directory, cannot be entered or has a path that is not UTF-8;
    /// - [`Error::UnknownAgent`] when there is no such agent;
    /// - [`Error::UnknownPlace`] when there is no such place;
    /// - [`Error::UnsupportedPair`] when the agent cannot run in the place;
    /// - [`Error::OptionNotCarried`] when the place cannot pass on an option
    ///   that was given;
    /// - [`Error::UnsupportedOption`] when the agent does not take an option
    ///   that was given;
    /// - [`Error::MisreadPrompt`] when the agent would take the prompt for
    ///   something else, such as one of its subcommands;
    /// - [`Error::UnknownPermissionMode`] when the agent has no such mode.
    ///
    /// Of the defaults, when no agent or no place was given:
    ///
    /// - [`Error::UnreadableConfig`] when the user's configuration file exists
    ///   but cannot be read or parsed, or its `agents` is no table;
    /// - [`Error::UnusableDefault`] when it names no agent or place there is.
    ///
    /// Of the editor commands, when the place is
    /// [`Editor`](crate::place::editor::Editor):
    ///
    /// - [`Error::EditorCommandInPlanRepo`] when the plan repo sets one;
    /// - [`Error::UnreadableConfig`] when the user's configuration file exists
    ///   but cannot be read or parsed, or its `agents` is no table;
    /// - [`Error::EditorCommandNotSet`] when it does not say how to open a
    ///   session;
    /// - [`Error::UnusableEditorCommand`] when a command in it cannot be run
    ///   as it stands.
    ///
    /// Of the records:
    ///
    /// - [`Error::Busy`] when another command held the lock for as long as
    ///   this one was to wait;
    /// - [`Error::State`] when the lock cannot be taken, the records cannot be
    ///   listed or the new one cannot be written;
    /// - [`Error::LabelHeldInEditor`] when no session with the label is known
    ///   to run, but an editor has one;
    /// - [`Error::LabelUndecided`] when no session with the label is known to
    ///   run, but one may;
    /// - [`Error::UnreadableRecord`] when every session with the label has
    ///   ended, but a record that cannot be read may hold it too.
    ///
    /// Of the place:
    ///
    /// - [`Error::ProgramMissing`] when the program that starts the session, or
    ///   one the place needs, is not on `PATH`, or is given by an absolute path
    ///   where no executable file is;
    /// - [`Error::OutsideTmux`] when the place is tmux and the caller is not in
    ///   a tmux window;
    /// - [`Error::UnreadableTmuxVariable`] when the place is tmux and `TMUX`
    ///   names no socket;
    /// - [`Error::NoArguments`] when the agent gave no arguments, and the
    ///   place would run it through a shell;
    /// - [`Error::PromptTooLong`] when the command, with the prompt in it, is
    ///   longer than the place takes;
    /// - [`Error::DirectoryNotTrusted`] when the agent refused because the
    ///   user has not trusted the directory;
    /// - [`Error::StartFailed`] when the place could not be asked, or did not
    ///   start the session for another reason;
    /// - [`Error::StartUndecided`] when the session may be running, but nobody
    ///   can say so: its record stays.
    pub fn launch(&mut self, cwd: &Path, launch: &Launch) -> Result<(Session, bool)> {
        check_input(launch)?;
        let (agent, place) = self.chosen(launch)?;
        let directory = resolve_directory(cwd, &launch.directory)?;
        let options: Vec<LaunchOption> = [
            (LaunchOption::Model, launch.model.is_some()),
            (
                LaunchOption::PermissionMode,
                launch.permission_mode.is_some(),
            ),
        ]
        .into_iter()
        .filter_map(|(option, given)| given.then_some(option))
        .collect();
        let (agent, place) = self.registry.pair(&agent, &place, &options)?;
        let id = uuid::Uuid::new_v4().to_string();
        let request = LaunchRequest {
            id: &id,
            prompt: &launch.prompt,
            name: launch.name.as_deref(),
            model: launch.model.as_deref(),
            permission_mode: launch.permission_mode.as_deref(),
        };
        // docs/specs/agents/launching.md#refusals: a prompt or a mode the
        // agent cannot take is refused here, for every place, before the
        // arguments are written and anything is recorded or opened. That holds
        // in an editor too: rdm cannot know that the editor does not pass the
        // prompt on the agent's command line.
        agent::check(agent, &request)?;
        let CommandLine { program, arguments } = place.command_line(agent, &request, &directory)?;

        let listings = Listings::new(self.environment);
        let _lock = self.state.lock(self.lock_wait)?;
        let ended = match &launch.label {
            Some(label) => match self.holders(label, &listings)? {
                Holders::Running(session) => return Ok((session, false)),
                Holders::Ended(records) => records,
            },
            None => Vec::new(),
        };
        let handle = place.check(agent, &id)?;
        let program =
            crate::path::find(&program, self.environment.path.as_deref()).ok_or_else(|| {
                Error::ProgramMissing {
                    fault: crate::path::fault(&program),
                    program,
                }
            })?;
        let mut record = Record {
            version: RECORD_VERSION,
            id,
            agent: agent.name().to_string(),
            place: place.name().to_string(),
            directory,
            name: launch.name.clone(),
            label: launch.label.clone(),
            started_at: Timestamp::now(),
            handle,
        };
        self.state.write(&record)?;
        let start = Start {
            session: self.located(&record),
            directory: &record.directory,
            program: &program,
            arguments: &arguments,
            window_name: record.name.as_deref().unwrap_or(agent.name()),
        };
        let (handle, outcome) = match place.start(&start, &listings) {
            Ok(Started { handle, state }) => (handle, Ok(state)),
            Err(StartError::Undecided { handle, reason }) => (handle, Err(reason)),
            Err(StartError::NotStarted(err)) => {
                self.forget(&record.id);
                return Err(err);
            }
        };
        if handle != record.handle {
            record.handle = handle;
            self.complete(&record);
        }
        for old in ended {
            self.forget(&old.id);
        }
        let state = outcome.map_err(|reason| Error::StartUndecided {
            clear: how_to_clear(&record),
            id: record.id.clone(),
            reason,
        })?;
        if let Some(reason) = state.unknown() {
            self.notices.push(state_unknown(&record.id, reason));
        }
        let activity = self.activity_at_hand(&record, &state, &listings);
        Ok((Session::new(&record, &state, activity), true))
    }

    /// The agent and the place of `launch`: what it names, or else what the
    /// user's configuration does, or else Claude, in tmux when the caller is
    /// in it and in the background when not.
    fn chosen(&mut self, launch: &Launch) -> Result<(String, String)> {
        let defaults = if launch.agent.is_some() && launch.place.is_some() {
            Defaults::default()
        } else {
            // A launch in the editor needs its command from the same file, so
            // naming the agent as well does not get round a broken one.
            let flags_suffice = launch.place.as_deref() != Some(Editor::NAME);
            Defaults::read(
                &(self.config)(),
                flags_suffice,
                &self.registry.agent_names(),
                &self.registry.place_names(),
            )?
        };
        for key in defaults.unknown_keys {
            self.notices.push(Notice {
                code: "unknown-config-key",
                message: format!(
                    "ignored `{key}` in the global configuration: rdm has no such key"
                ),
            });
        }
        let in_tmux = self
            .environment
            .tmux
            .as_ref()
            .is_some_and(|tmux| !tmux.is_empty());
        let place = if in_tmux {
            Tmux::NAME
        } else {
            Background::NAME
        };
        Ok((
            (launch.agent.clone())
                .or(defaults.agent)
                .unwrap_or_else(|| Claude::NAME.to_string()),
            (launch.place.clone())
                .or(defaults.place)
                .unwrap_or_else(|| place.to_string()),
        ))
    }

    /// Every recorded session, oldest first, each asked about now.
    ///
    /// # Errors
    ///
    /// [`Error::State`] when the directory of the records exists but cannot be
    /// listed. A record that cannot be read is left out, and a state that
    /// cannot be found out is `unknown`, as is an activity; each is a notice,
    /// not an error.
    pub fn list(&mut self) -> Result<Vec<Session>> {
        let records = self.records()?;
        let listings = Listings::new(self.environment);
        let states = self.states(&records, &listings);
        let mut told: Vec<String> = Vec::new();
        for (record, state) in records.iter().zip(&states) {
            if let Some(reason) = state.unknown()
                && !told.iter().any(|known| known == reason)
            {
                told.push(reason.to_string());
                self.notices.push(state_unknown(&record.id, reason));
            }
        }
        let mut sessions = Vec::new();
        for (record, state) in records.iter().zip(&states) {
            let activity = self
                .activity(record, state, &listings)
                .unwrap_or_else(|reason| {
                    if !told.contains(&reason) {
                        self.notices.push(Notice {
                            code: "activity-unknown",
                            message: format!("cannot tell what the sessions are doing: {reason}"),
                        });
                        told.push(reason);
                    }
                    Activity::Unknown
                });
            sessions.push(Session::new(record, state, activity));
        }
        Ok(sessions)
    }

    /// Brings the session `selector` names to the front. One in a place
    /// without a front stays where it is, and the answer has the command that
    /// attaches to it, which is not run. For one in an editor its focus command
    /// is run, although nobody can say that the session is still there.
    ///
    /// # Errors
    ///
    /// - [`Error::State`] when the directory of the records exists but cannot
    ///   be listed;
    /// - [`Error::SessionNotFound`] when no session answers to `selector`;
    /// - [`Error::AmbiguousSession`] when more than one does, and not exactly
    ///   one of them is, or may be, running;
    /// - [`Error::SessionGone`] when the session has ended;
    /// - [`Error::SessionUnknown`] when its place cannot say whether it is
    ///   running, or the registry has no such place;
    /// - [`Error::NoFocusCommand`] when it is in an editor, and its record has
    ///   no focus command;
    /// - [`Error::FocusFailed`] when its place could not bring it to the
    ///   front.
    pub fn focus(&mut self, selector: &str) -> Result<(Session, Option<String>)> {
        let listings = Listings::new(self.environment);
        let (record, state) = self
            .select(selector, &listings)?
            .ok_or(Error::SessionNotFound {
                session: selector.to_string(),
            })?;
        match &state {
            State::Alive | State::Hosted => {}
            State::Gone => return Err(Error::SessionGone { id: record.id }),
            State::Unknown(reason) | State::Unconfirmed(reason) => {
                return Err(Error::SessionUnknown {
                    id: record.id,
                    reason: reason.clone(),
                });
            }
        }
        let focused = self.place_of(&record)?.focus(self.located(&record))?;
        if let Some(message) = focused.message {
            self.notices.push(Notice {
                code: "partly-focused",
                message,
            });
        }
        let activity = self.activity_at_hand(&record, &state, &listings);
        Ok((Session::new(&record, &state, activity), focused.command))
    }

    /// Ends the session `selector` names and removes its record, never its
    /// directory: `false` when it had ended before.
    ///
    /// A session whose start was never confirmed can be cleared this way. When
    /// nobody can say that it ended either, the answer is `false` with the
    /// state `unknown`, and a notice says where to look for it.
    ///
    /// # Errors
    ///
    /// The record is kept, so the session can be stopped again.
    ///
    /// - [`Error::Busy`] when another command held the lock for as long as
    ///   this one was to wait;
    /// - [`Error::NotLaunched`] when no session answers to `selector`;
    /// - [`Error::AmbiguousSession`] when more than one does, and not exactly
    ///   one of them is, or may be, running;
    /// - [`Error::SessionUnknown`] when its place cannot say whether the
    ///   session is running, or the registry has no such place;
    /// - [`Error::EditorOwned`] when it is in an editor, which alone can end
    ///   it;
    /// - [`Error::StopFailed`] when the program that ends it could not be run,
    ///   when it is still running after its place tried to end it, or when the
    ///   place cannot say that it is not;
    /// - [`Error::State`] when the lock cannot be taken or the records cannot
    ///   be listed, and also when the record cannot be removed: the session
    ///   **has ended** by then, unless its start was never confirmed.
    pub fn stop(&mut self, selector: &str) -> Result<(Session, bool)> {
        let _lock = self.state.lock(self.lock_wait)?;
        let listings = Listings::new(self.environment);
        let (record, state) = self
            .select(selector, &listings)?
            .ok_or(Error::NotLaunched {
                session: selector.to_string(),
            })?;
        let stopped = match state {
            State::Alive | State::Unconfirmed(_) | State::Hosted => self
                .place_of(&record)?
                .stop(self.located(&record), &listings)?,
            State::Gone => Stopped::AlreadyEnded,
            State::Unknown(reason) => {
                return Err(Error::SessionUnknown {
                    id: record.id,
                    reason,
                });
            }
        };
        self.state.remove(&record.id)?;
        let state = match &stopped {
            Stopped::Ended | Stopped::AlreadyEnded => State::Gone,
            Stopped::Unconfirmed(reason) => {
                self.notices.push(Notice {
                    code: "stop-unconfirmed",
                    message: format!("{reason}. Its record is removed"),
                });
                State::Unconfirmed(reason.clone())
            }
        };
        Ok((
            Session::new(&record, &state, Activity::Unknown),
            stopped == Stopped::Ended,
        ))
    }

    /// Puts a session that an editor started on the list. Nothing is run, and
    /// nobody is asked whether the session is there.
    ///
    /// # Errors
    ///
    /// Nothing is recorded then.
    ///
    /// - [`Error::EmptyValue`] when the directory is empty, or the agent, the
    ///   name or the label is empty or blank;
    /// - [`Error::ControlCharacter`] when one of those three holds a control
    ///   character;
    /// - [`Error::UnusableFocusCommand`] when the focus command cannot be run
    ///   as it stands;
    /// - [`Error::UnusableDirectory`] when the directory does not exist, is no
    ///   directory, cannot be entered or has a path that is not UTF-8;
    /// - [`Error::Busy`] when another command held the lock for as long as
    ///   this one was to wait;
    /// - [`Error::State`] when the lock cannot be taken, the records cannot be
    ///   listed or the new one cannot be written;
    /// - [`Error::LabelTaken`] when a session with the label is running;
    /// - [`Error::LabelHeldInEditor`], [`Error::LabelUndecided`] and
    ///   [`Error::UnreadableRecord`] when one may be, as for a
    ///   [`launch`](Self::launch).
    pub fn register(&mut self, cwd: &Path, register: &Register) -> Result<Session> {
        check_values(&[
            ("--agent", Some(&register.agent)),
            ("--name", register.name.as_ref()),
            ("--label", register.label.as_ref()),
        ])?;
        let focus = (!register.focus.is_empty()).then(|| register.focus.clone());
        if let Some(reason) = focus.as_deref().and_then(unusable_command) {
            return Err(Error::UnusableFocusCommand { reason });
        }
        let directory = resolve_directory(cwd, &register.directory)?;

        let listings = Listings::new(self.environment);
        let _lock = self.state.lock(self.lock_wait)?;
        let ended = match &register.label {
            Some(label) => match self.holders(label, &listings)? {
                // docs/specs/agents/labels.md#when-a-label-is-free: a launch
                // is answered with this one, but the editor's session exists
                // beside it, and the label can mean only one of them.
                Holders::Running(session) => {
                    return Err(Error::LabelTaken {
                        label: label.clone(),
                        id: session.id,
                    });
                }
                Holders::Ended(records) => records,
            },
            None => Vec::new(),
        };
        let record = Record {
            version: RECORD_VERSION,
            id: uuid::Uuid::new_v4().to_string(),
            agent: register.agent.clone(),
            place: Editor::NAME.to_string(),
            directory,
            name: register.name.clone(),
            label: register.label.clone(),
            started_at: Timestamp::now(),
            handle: Handle::Editor { focus },
        };
        self.state.write(&record)?;
        for old in ended {
            self.forget(&old.id);
        }
        Ok(Session::new(&record, &State::Hosted, Activity::Unknown))
    }

    /// Takes the session `selector` names off the list. It must be in an
    /// editor, which says this way that the session has ended: rdm cannot find
    /// that out, and does not ask.
    ///
    /// # Errors
    ///
    /// The record is kept.
    ///
    /// - [`Error::Busy`] when another command held the lock for as long as
    ///   this one was to wait;
    /// - [`Error::State`] when the lock cannot be taken, the records cannot be
    ///   listed or the record cannot be removed;
    /// - [`Error::SessionNotFound`] when no session answers to `selector`;
    /// - [`Error::AmbiguousSession`] when more than one does, and not exactly
    ///   one of them is, or may be, running;
    /// - [`Error::NotEditorSession`] when the session is in another place.
    pub fn unregister(&mut self, selector: &str) -> Result<Session> {
        let _lock = self.state.lock(self.lock_wait)?;
        let listings = Listings::new(self.environment);
        let (record, state) = self
            .select(selector, &listings)?
            .ok_or(Error::SessionNotFound {
                session: selector.to_string(),
            })?;
        if !matches!(record.handle, Handle::Editor { .. }) {
            return Err(Error::NotEditorSession {
                id: record.id,
                place: record.place,
            });
        }
        self.state.remove(&record.id)?;
        Ok(Session::new(&record, &state, Activity::Unknown))
    }

    /// The sessions with `label`: the one that is running, or the records of
    /// those that have all ended. It is an error when neither is certain.
    fn holders(&self, label: &str, listings: &Listings<'_>) -> Result<Holders> {
        let (records, skipped) = self.state.read()?;
        let records: Vec<Record> = records
            .into_iter()
            .filter(|record| record.label.as_deref() == Some(label))
            .collect();
        let states = self.states(&records, listings);
        if let Some(index) = states.iter().position(|state| *state == State::Alive) {
            let activity = self.activity_at_hand(&records[index], &State::Alive, listings);
            return Ok(Holders::Running(Session::new(
                &records[index],
                &State::Alive,
                activity,
            )));
        }
        for (record, state) in records.iter().zip(states) {
            let (label, id) = (label.to_string(), record.id.clone());
            match state {
                State::Alive | State::Gone => {}
                State::Unknown(reason) | State::Unconfirmed(reason) => {
                    return Err(Error::LabelUndecided { label, id, reason });
                }
                // docs/specs/agents/labels.md#when-a-label-is-free: such a
                // session may run or not, so it is neither the answer nor
                // replaced.
                State::Hosted => return Err(Error::LabelHeldInEditor { label, id }),
            }
        }
        if let Some(Skipped { path, reason }) = skipped.into_iter().next() {
            return Err(Error::UnreadableRecord {
                label: label.to_string(),
                path,
                reason,
            });
        }
        Ok(Holders::Ended(records))
    }

    /// The session `selector` names, and its state. It is matched with the
    /// ids, then the labels, then the names; of several matches the one that
    /// is alive is meant. One in an editor may be alive, so it counts as such
    /// here: the user is asked rather than taken to the wrong session.
    fn select(
        &mut self,
        selector: &str,
        listings: &Listings<'_>,
    ) -> Result<Option<(Record, State)>> {
        let records = self.records()?;
        let by: [fn(&Record) -> Option<&str>; 3] = [
            |record| Some(&record.id),
            |record| record.label.as_deref(),
            |record| record.name.as_deref(),
        ];
        let Some(matches) = by.iter().find_map(|field| {
            let matches: Vec<Record> = records
                .iter()
                .filter(|record| field(record) == Some(selector))
                .cloned()
                .collect();
            (!matches.is_empty()).then_some(matches)
        }) else {
            return Ok(None);
        };
        let states = self.states(&matches, listings);
        let mut found: Vec<(Record, State)> = matches.into_iter().zip(states).collect();
        let meant = |state: &State| matches!(state, State::Alive | State::Hosted);
        if found.iter().any(|(_, state)| meant(state)) {
            found.retain(|(_, state)| meant(state));
        }
        if found.len() > 1 {
            return Err(Error::AmbiguousSession {
                session: selector.to_string(),
                ids: found.into_iter().map(|(record, _)| record.id).collect(),
            });
        }
        Ok(found.pop())
    }

    /// The records, with a notice for each file that is none.
    fn records(&mut self) -> Result<Vec<Record>> {
        let (records, skipped) = self.state.read()?;
        self.notices
            .extend(skipped.into_iter().map(|Skipped { path, reason }| Notice {
                code: "unreadable-record",
                message: format!("left out {}: {reason}", path.display()),
            }));
        Ok(records)
    }

    /// The state of each of `records`, asking each place once.
    fn states(&self, records: &[Record], listings: &Listings<'_>) -> Vec<State> {
        let mut states: Vec<Option<State>> = vec![None; records.len()];
        for index in 0..records.len() {
            if states[index].is_some() {
                continue;
            }
            let name = &records[index].place;
            let here: Vec<usize> = (index..records.len())
                .filter(|other| records[*other].place == *name)
                .collect();
            let asked: Vec<Located<'_>> = here.iter().map(|i| self.located(&records[*i])).collect();
            let answers = match self.registry.place(name) {
                Some(place) => place.states(&asked, listings),
                None => vec![State::Unknown(no_place(name)); asked.len()],
            };
            for (index, answer) in here.into_iter().zip(answers) {
                states[index] = Some(answer);
            }
        }
        states
            .into_iter()
            .map(|state| state.unwrap_or_else(|| State::Unknown("its place did not say".into())))
            .collect()
    }

    /// What the session of `record` is doing, or why its agent's listing
    /// cannot be had. It is asked for only when the session is alive.
    fn activity(
        &self,
        record: &Record,
        state: &State,
        listings: &Listings<'_>,
    ) -> std::result::Result<Activity, String> {
        let agent = self.registry.agent(&record.agent);
        let Some(agent) = agent.filter(|_| *state == State::Alive) else {
            return Ok(Activity::Unknown);
        };
        let Some(listing) = listings.of(agent) else {
            return Ok(Activity::Unknown);
        };
        let entries = listing.as_ref().as_ref().map_err(String::clone)?;
        let entry = record.handle.entry(&record.id, entries);
        Ok(entry.map_or(Activity::Unknown, |entry| entry.activity))
    }

    /// The [`activity`](Self::activity) of a session whose state came from the
    /// listing. A launch and a focus do not wait for the listing only to
    /// report it, so it is unknown for any other.
    fn activity_at_hand(
        &self,
        record: &Record,
        state: &State,
        listings: &Listings<'_>,
    ) -> Activity {
        match record.handle {
            Handle::Background { .. } => self
                .activity(record, state, listings)
                .unwrap_or(Activity::Unknown),
            Handle::Tmux { .. } | Handle::Editor { .. } => Activity::Unknown,
        }
    }

    fn located<'r>(&self, record: &'r Record) -> Located<'r>
    where
        'a: 'r,
    {
        Located {
            id: &record.id,
            handle: &record.handle,
            agent: self.registry.agent(&record.agent),
        }
    }

    /// Stores what the start added to `record`. The session stands when that
    /// fails, so the caller is told what the agent calls it.
    fn complete(&mut self, record: &Record) {
        if let Err(err) = self.state.write(record) {
            self.notices.push(Notice {
                code: "record-incomplete",
                message: format!(
                    "the record of session {} could not be completed, so `rdm agent` will not \
                     find what runs; the agent calls it `{}`: {err}",
                    record.id,
                    record.handle.agents_id().unwrap_or("unknown")
                ),
            });
        }
    }

    fn place_of(&self, record: &Record) -> Result<&'a dyn Place> {
        self.registry
            .place(&record.place)
            .ok_or_else(|| Error::SessionUnknown {
                id: record.id.clone(),
                reason: no_place(&record.place),
            })
    }

    /// Removes a record that is no longer needed. What the command did
    /// stands when that fails, so the caller is only told.
    fn forget(&mut self, id: &str) {
        if let Err(err) = self.state.remove(id) {
            self.notices.push(Notice {
                code: "record-kept",
                message: format!("the record of session {id} could not be removed: {err}"),
            });
        }
    }
}

/// Who holds a label.
enum Holders {
    /// A session that is running.
    Running(Session),
    /// Sessions that have all ended, perhaps none.
    Ended(Vec<Record>),
}

/// How to clear the record of a session whose start is undecided, as the end
/// of a sentence.
fn how_to_clear(record: &Record) -> String {
    let id = &record.id;
    match record.handle {
        Handle::Editor { .. } => format!(
            "look for it in your editor, and if it is not there, take it off the list with `rdm \
             agent unregister {id}`"
        ),
        Handle::Tmux { .. } | Handle::Background { .. } => format!(
            "`rdm agent stop {id}` clears its record, and stops the session if the agent gave it \
             an id"
        ),
    }
}

fn state_unknown(id: &str, reason: &str) -> Notice {
    Notice {
        code: "state-unknown",
        message: format!("cannot tell whether session {id} is running: {reason}"),
    }
}

fn no_place(name: &str) -> String {
    format!("this rdm has no place `{name}`")
}

/// Refuses what no agent and no place could pass on, or show, as it was
/// meant.
fn check_input(launch: &Launch) -> Result<()> {
    if launch.prompt.trim().is_empty() {
        return Err(Error::EmptyPrompt);
    }
    if launch.prompt.contains('\0') {
        return Err(Error::ControlCharacter { option: "--prompt" });
    }
    check_values(&[
        ("--name", launch.name.as_ref()),
        ("--label", launch.label.as_ref()),
        ("--model", launch.model.as_ref()),
        ("--permission-mode", launch.permission_mode.as_ref()),
    ])
}

/// Refuses an option that was given with nothing in it, or with what does not
/// fit on a line.
fn check_values(options: &[(&'static str, Option<&String>)]) -> Result<()> {
    for &(option, value) in options {
        let Some(value) = value else { continue };
        if value.trim().is_empty() {
            return Err(Error::EmptyValue { option });
        }
        if value.chars().any(char::is_control) {
            return Err(Error::ControlCharacter { option });
        }
    }
    Ok(())
}

/// The canonical path of `directory`, relative to `cwd`. A place may open a
/// session somewhere else when it cannot enter the directory, so it must be
/// one that this process can enter.
fn resolve_directory(cwd: &Path, directory: &str) -> Result<String> {
    let unusable = |reason: String| Error::UnusableDirectory {
        directory: directory.to_string(),
        reason,
    };
    if directory.is_empty() {
        return Err(Error::EmptyValue { option: "--dir" });
    }
    let path = std::fs::canonicalize(cwd.join(directory)).map_err(|e| unusable(e.to_string()))?;
    if !path.is_dir() {
        return Err(unusable("it is not a directory".to_string()));
    }
    // To look `.` up in a directory takes the same permission of the same,
    // effective, user as to enter it.
    std::fs::metadata(path.join("."))
        .map_err(|err| unusable(format!("it cannot be entered: {err}")))?;
    path.into_os_string()
        .into_string()
        .map_err(|_| unusable("its path is not valid UTF-8".to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::{Agent, Misreading};
    use crate::place::Focused;
    use std::cell::RefCell;
    use std::ffi::OsString;
    use std::os::unix::fs::PermissionsExt;
    use std::rc::Rc;

    /// What the fake place holds: the state of each session it started, and
    /// what it was asked to do.
    #[derive(Default)]
    struct World {
        states: Vec<(String, State)>,
        calls: Vec<String>,
        fails: bool,
        /// The answer to the next start.
        start: Option<Answer>,
        /// The answer to every stop, if not that it ended the session.
        stopped: Option<Stopped>,
    }

    type Answer = Box<dyn FnOnce() -> std::result::Result<Started, StartError>>;

    /// A handle that a place completed at the start.
    fn completed() -> Handle {
        Handle::Background {
            id: Some("0a1b".to_string()),
            listed: false,
            store: None,
        }
    }

    struct FakePlace {
        name: &'static str,
        world: Rc<RefCell<World>>,
    }

    impl Place for FakePlace {
        fn name(&self) -> &str {
            self.name
        }

        fn check(&self, _agent: &dyn Agent, _id: &str) -> Result<Handle> {
            Ok(Handle::Tmux {
                socket: "the same for all".to_string(),
            })
        }

        fn start(
            &self,
            start: &Start<'_>,
            _listings: &Listings<'_>,
        ) -> std::result::Result<Started, StartError> {
            let mut world = self.world.borrow_mut();
            world.calls.push(format!("start {}", start.window_name));
            if world.fails {
                return Err(StartError::NotStarted(Error::StartFailed {
                    reason: "no".to_string(),
                }));
            }
            if let Some(answer) = world.start.take() {
                return answer();
            }
            world
                .states
                .push((start.session.id.to_string(), State::Alive));
            Ok(Started {
                handle: start.session.handle.clone(),
                state: State::Alive,
            })
        }

        fn states(&self, sessions: &[Located<'_>], _listings: &Listings<'_>) -> Vec<State> {
            let world = self.world.borrow();
            sessions
                .iter()
                .map(|session| {
                    world
                        .states
                        .iter()
                        .find(|(id, _)| id == session.id)
                        .map_or(State::Gone, |(_, state)| state.clone())
                })
                .collect()
        }

        fn focus(&self, session: Located<'_>) -> Result<Focused> {
            let mut world = self.world.borrow_mut();
            world.calls.push(format!("focus {}", session.id));
            Ok(Focused {
                command: Some("go there".to_string()),
                message: Some("only in part".to_string()),
            })
        }

        fn stop(&self, session: Located<'_>, _listings: &Listings<'_>) -> Result<Stopped> {
            let mut world = self.world.borrow_mut();
            world.calls.push(format!("stop {}", session.id));
            world.states.retain(|(id, _)| id != session.id);
            Ok(world.stopped.clone().unwrap_or(Stopped::Ended))
        }
    }

    struct FakeAgent {
        name: &'static str,
        options: Vec<LaunchOption>,
        places: Vec<&'static str>,
    }

    impl Agent for FakeAgent {
        fn name(&self) -> &str {
            self.name
        }
        fn program(&self) -> &str {
            "agent"
        }
        fn options(&self) -> &[LaunchOption] {
            &self.options
        }
        fn places(&self) -> &[&str] {
            &self.places
        }
        fn misreads(&self, prompt: &str) -> Option<Misreading> {
            (prompt == "misread").then_some(Misreading {
                form: "is `misread`",
                taken_for: "something else",
                remedy: "write another",
            })
        }
        fn arguments(&self, request: &LaunchRequest<'_>) -> Vec<OsString> {
            vec![request.id.into(), request.prompt.into()]
        }
    }

    /// Two agents and two places, of which `near` runs in `here` only and
    /// `far` in `there` only; a state directory; and the program of both.
    struct Fixture {
        dir: tempfile::TempDir,
        world: Rc<RefCell<World>>,
        registry: Registry,
        state: StateDirectory,
        environment: Environment,
        /// Reads the user's configuration file.
        config: Box<dyn Fn() -> GlobalConfigText>,
    }

    impl Fixture {
        fn new() -> Fixture {
            Fixture::of(["near", "far"], ["here", "there"])
        }

        /// The same, with these names: the first agent runs in the first
        /// place only, and the second in the second.
        fn of(agents: [&'static str; 2], places: [&'static str; 2]) -> Fixture {
            let dir = tempfile::tempdir().unwrap();
            let program = dir.path().join("agent");
            std::fs::write(&program, "").unwrap();
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
            let environment = Environment {
                path: Some(dir.path().into()),
                xdg_state_home: Some(dir.path().join("state").into()),
                ..Environment::default()
            };
            let world = Rc::new(RefCell::new(World::default()));
            let agent = |name, options, place| {
                Box::new(FakeAgent {
                    name,
                    options,
                    places: vec![place],
                }) as Box<dyn Agent>
            };
            let place = |name| {
                Box::new(FakePlace {
                    name,
                    world: Rc::clone(&world),
                }) as Box<dyn Place>
            };
            Fixture {
                registry: Registry::new(
                    vec![
                        agent(agents[0], vec![LaunchOption::Model], places[0]),
                        agent(agents[1], vec![], places[1]),
                    ],
                    vec![place(places[0]), place(places[1])],
                ),
                state: StateDirectory::locate(&environment).unwrap(),
                environment,
                world,
                dir,
                config: Box::new(|| panic!("nobody may need the configuration")),
            }
        }

        fn configure(&mut self, text: &'static str) {
            self.config = Box::new(move || GlobalConfigText::Read {
                path: "/c/config.toml".into(),
                text: text.to_string(),
            });
        }

        fn sessions(&self) -> Sessions<'_> {
            Sessions::new(
                &self.registry,
                &self.state,
                &self.environment,
                &self.config,
                Duration::ZERO,
            )
        }

        fn launch(&self, launch: &Launch) -> Result<(Session, bool)> {
            self.sessions().launch(self.dir.path(), launch)
        }

        fn started(&self, launch: &Launch) -> Session {
            let (session, started) = self.launch(launch).unwrap();
            assert!(started);
            session
        }

        /// Records a session `id` in an editor, labelled and named `called`.
        fn hosted(&self, id: &str, called: &str) {
            let record = Record {
                version: RECORD_VERSION,
                id: id.to_string(),
                agent: "near".to_string(),
                place: "here".to_string(),
                directory: "/work".to_string(),
                name: Some(called.to_string()),
                label: Some(called.to_string()),
                started_at: Timestamp::now(),
                handle: Handle::Editor { focus: None },
            };
            self.state.write(&record).unwrap();
            let state = (id.to_string(), State::Hosted);
            self.world.borrow_mut().states.push(state);
        }

        fn set(&self, id: &str, state: State) {
            let mut world = self.world.borrow_mut();
            let entry = world.states.iter_mut().find(|(known, _)| known == id);
            entry.unwrap().1 = state;
        }

        fn calls(&self) -> Vec<String> {
            std::mem::take(&mut self.world.borrow_mut().calls)
        }

        fn recorded(&self) -> Vec<String> {
            let (records, _) = self.state.read().unwrap();
            records.into_iter().map(|record| record.id).collect()
        }
    }

    fn plain() -> Launch {
        Launch {
            directory: ".".to_string(),
            prompt: "do it".to_string(),
            agent: Some("near".to_string()),
            place: Some("here".to_string()),
            ..Launch::default()
        }
    }

    fn labelled(label: &str) -> Launch {
        Launch {
            label: Some(label.to_string()),
            ..plain()
        }
    }

    fn named(name: &str) -> Launch {
        Launch {
            name: Some(name.to_string()),
            ..plain()
        }
    }

    #[test]
    fn a_pair_that_does_not_work_starts_nothing_and_lists_those_that_do() {
        let fx = Fixture::new();
        let ask = |agent: &str, place: &str| {
            fx.launch(&Launch {
                agent: Some(agent.to_string()),
                place: Some(place.to_string()),
                ..plain()
            })
            .unwrap_err()
        };
        let pairs = ["near in here", "far in there"];
        assert!(matches!(
            ask("near", "there"),
            Error::UnsupportedPair { agent, place, places }
                if agent == "near" && place == "there" && places == ["here"]
        ));
        assert!(matches!(
            ask("nobody", "here"),
            Error::UnknownAgent { agent, pairs: listed } if agent == "nobody" && listed == pairs
        ));
        assert!(matches!(
            ask("near", "nowhere"),
            Error::UnknownPlace { place, pairs: listed } if place == "nowhere" && listed == pairs
        ));
        assert!(fx.calls().is_empty() && fx.recorded().is_empty());
    }

    /// What a launch without an agent and a place chooses.
    fn chosen(fx: &Fixture) -> Result<(String, String)> {
        let (session, _) = fx.launch(&Launch {
            agent: None,
            place: None,
            ..plain()
        })?;
        Ok((session.agent, session.place))
    }

    #[test]
    fn a_flag_wins_over_the_configuration_and_that_over_the_built_in_choice() {
        let pair = |agent: &str, place: &str| (agent.to_string(), place.to_string());
        let mut fx = Fixture::of(["claude", "other"], ["background", "tmux"]);
        fx.config = Box::new(|| GlobalConfigText::Missing);
        assert_eq!(chosen(&fx).unwrap(), pair("claude", "background"));
        fx.environment.tmux = Some("".into());
        assert_eq!(chosen(&fx).unwrap(), pair("claude", "background"));

        fx.configure("[agents]\ndefault_agent = \"other\"\ndefault_place = \"tmux\"\n");
        assert_eq!(chosen(&fx).unwrap(), pair("other", "tmux"));
        let (session, _) = fx
            .launch(&Launch {
                agent: Some("claude".to_string()),
                place: Some("background".to_string()),
                ..plain()
            })
            .unwrap();
        assert_eq!((session.agent, session.place), pair("claude", "background"));

        let mut fx = Fixture::of(["claude", "other"], ["tmux", "background"]);
        fx.environment.tmux = Some("/s,1,0".into());
        fx.configure("");
        assert_eq!(chosen(&fx).unwrap(), pair("claude", "tmux"));
        fx.configure("[agents]\ndefault_agent = \"other\"\ndefault_place = \"background\"\n");
        assert_eq!(chosen(&fx).unwrap(), pair("other", "background"));
    }

    #[test]
    fn a_default_place_the_agent_does_not_support_is_refused_like_a_given_one() {
        let mut fx = Fixture::new();
        fx.configure("[agents]\ndefault_agent = \"near\"\ndefault_place = \"there\"\n");
        assert!(matches!(
            chosen(&fx),
            Err(Error::UnsupportedPair { agent, place, places })
                if agent == "near" && place == "there" && places == ["here"]
        ));
        assert!(fx.calls().is_empty() && fx.recorded().is_empty());
    }

    #[test]
    fn a_broken_configuration_starts_nothing_and_does_not_matter_when_both_are_given() {
        let mut fx = Fixture::new();
        fx.configure("[agents]\ndefault_place = \"moon\"\n");
        assert!(matches!(
            chosen(&fx),
            Err(Error::UnusableDefault { key, .. }) if key == "agents.default_place"
        ));
        fx.configure("[agents");
        assert!(matches!(chosen(&fx), Err(Error::UnreadableConfig { .. })));
        assert!(fx.calls().is_empty() && fx.recorded().is_empty());
        fx.started(&plain());
    }

    #[test]
    fn a_broken_configuration_is_not_got_round_by_an_agent_for_the_editor() {
        let mut fx = Fixture::of(["near", "far"], [Editor::NAME, Tmux::NAME]);
        fx.configure("[agents");
        let launch = |agent: Option<&str>, place: &str| Launch {
            agent: agent.map(str::to_string),
            place: Some(place.to_string()),
            ..plain()
        };
        let both = "give both `--agent` and `--place`";
        let said = fx.launch(&launch(None, Editor::NAME)).unwrap_err();
        assert!(!said.to_string().contains(both), "{said}");
        let said = fx.launch(&launch(None, Tmux::NAME)).unwrap_err();
        assert!(said.to_string().contains(both), "{said}");
        assert!(fx.calls().is_empty() && fx.recorded().is_empty());
        fx.started(&launch(Some("far"), Tmux::NAME));
    }

    #[test]
    fn an_undecided_start_names_the_command_that_clears_its_record() {
        let editor = Handle::Editor { focus: None };
        for (handle, clears, does_not) in [
            (editor, "unregister", "stop"),
            (completed(), "stop", "unregister"),
        ] {
            let fx = Fixture::new();
            fx.world.borrow_mut().start = Some(Box::new(|| {
                Err(StartError::Undecided {
                    handle,
                    reason: "no answer".to_string(),
                })
            }));
            let said = fx.launch(&plain()).unwrap_err().to_string();
            let id = &fx.recorded()[0];
            assert!(
                said.contains(&format!("`rdm agent {clears} {id}`")),
                "{said}"
            );
            assert!(!said.contains(&format!("rdm agent {does_not}")), "{said}");
        }
    }

    #[test]
    fn an_unknown_key_of_the_table_is_told() {
        let mut fx = Fixture::new();
        fx.configure("[agents]\ndefault_agent = \"near\"\ndefault_place = \"here\"\nzeta = 1\n");
        let mut sessions = fx.sessions();
        let launch = Launch {
            agent: None,
            ..plain()
        };
        sessions.launch(fx.dir.path(), &launch).unwrap();
        let notices = sessions.into_notices();
        assert_eq!(notices.len(), 1);
        assert_eq!(notices[0].code, "unknown-config-key");
        assert!(notices[0].message.contains("agents.zeta"));
    }

    #[test]
    fn an_undecided_start_keeps_what_the_place_learned_and_blocks_the_label() {
        let fx = Fixture::new();
        fx.world.borrow_mut().start = Some(Box::new(|| {
            Err(StartError::Undecided {
                handle: completed(),
                reason: "no answer".to_string(),
            })
        }));
        let Err(Error::StartUndecided { id, reason, .. }) = fx.launch(&labelled("fix")) else {
            panic!("the start is undecided");
        };
        assert_eq!(reason, "no answer");
        let (records, _) = fx.state.read().unwrap();
        assert_eq!((&records[0].id, &records[0].handle), (&id, &completed()));

        let unconfirmed = State::Unconfirmed("never seen".to_string());
        fx.world.borrow_mut().states.push((id.clone(), unconfirmed));
        assert_eq!(fx.sessions().list().unwrap()[0].state, "unknown");
        assert!(matches!(
            fx.launch(&labelled("fix")),
            Err(Error::LabelUndecided { reason, .. }) if reason == "never seen"
        ));
        assert!(matches!(
            fx.sessions().focus(&id),
            Err(Error::SessionUnknown { .. })
        ));

        fx.world.borrow_mut().stopped = Some(Stopped::Unconfirmed("nobody knows".to_string()));
        let mut sessions = fx.sessions();
        let (session, stopped) = sessions.stop(&id).unwrap();
        assert!(!stopped);
        assert_eq!(session.state, "unknown");
        let notices = sessions.into_notices();
        assert_eq!(notices[0].code, "stop-unconfirmed");
        assert!(notices[0].message.contains("nobody knows"));
        assert!(fx.recorded().is_empty());
        fx.started(&labelled("fix"));
    }

    #[test]
    fn a_started_session_whose_state_is_unknown_is_told() {
        let fx = Fixture::new();
        fx.world.borrow_mut().start = Some(Box::new(|| {
            Ok(Started {
                handle: completed(),
                state: State::Unknown("no answer".to_string()),
            })
        }));
        let mut sessions = fx.sessions();
        let (session, started) = sessions.launch(fx.dir.path(), &plain()).unwrap();
        assert!(started);
        assert_eq!(session.state, "unknown");
        let notices = sessions.into_notices();
        assert_eq!(notices[0].code, "state-unknown");
        assert!(notices[0].message.contains("no answer"));
        assert_eq!(fx.state.read().unwrap().0[0].handle, completed());
    }

    #[test]
    fn a_handle_that_cannot_be_stored_leaves_the_outcome_and_is_told() {
        let undecided = || {
            Err(StartError::Undecided {
                handle: completed(),
                reason: "no answer".to_string(),
            })
        };
        let started = || {
            Ok(Started {
                handle: completed(),
                state: State::Alive,
            })
        };
        let answers: [fn() -> std::result::Result<Started, StartError>; 2] = [started, undecided];
        for (answer, is_started) in answers.into_iter().zip([true, false]) {
            let fx = Fixture::new();
            let records = fx.state.path().to_path_buf();
            fx.world.borrow_mut().start = Some(Box::new(move || {
                std::fs::remove_dir_all(&records).unwrap();
                std::fs::write(&records, "").unwrap();
                answer()
            }));
            let mut sessions = fx.sessions();
            match sessions.launch(fx.dir.path(), &plain()) {
                Ok((session, _)) => assert!(is_started && session.state == "alive"),
                Err(Error::StartUndecided { .. }) => assert!(!is_started),
                Err(err) => panic!("{err}"),
            }
            let notices = sessions.into_notices();
            assert_eq!(notices[0].code, "record-incomplete");
            assert!(notices[0].message.contains("`0a1b`"));
        }
    }

    #[test]
    fn an_option_the_agent_does_not_take_is_named_and_starts_nothing() {
        let fx = Fixture::new();
        let model = Launch {
            model: Some("m".to_string()),
            ..plain()
        };
        let err = fx
            .launch(&Launch {
                agent: Some("far".to_string()),
                place: Some("there".to_string()),
                ..model.clone()
            })
            .unwrap_err();
        assert!(matches!(
            err,
            Error::UnsupportedOption {
                option: "--model",
                ..
            }
        ));
        assert!(fx.calls().is_empty() && fx.recorded().is_empty());
        fx.started(&model);
    }

    #[test]
    fn a_value_that_cannot_be_passed_on_starts_nothing() {
        let fx = Fixture::new();
        let prompt = |prompt: &str| Launch {
            prompt: prompt.to_string(),
            ..plain()
        };
        for empty in ["", " \n"] {
            assert!(matches!(fx.launch(&prompt(empty)), Err(Error::EmptyPrompt)));
        }
        assert!(matches!(
            fx.launch(&prompt("a\0b")),
            Err(Error::ControlCharacter { option: "--prompt" })
        ));
        assert!(matches!(
            fx.launch(&named("")),
            Err(Error::EmptyValue { option: "--name" })
        ));
        assert!(matches!(
            fx.launch(&labelled("a\nb")),
            Err(Error::ControlCharacter { option: "--label" })
        ));
        assert!(fx.calls().is_empty() && fx.recorded().is_empty());
        fx.started(&prompt("several\n\tlines"));
    }

    #[test]
    fn a_prompt_the_agent_would_misread_starts_nothing() {
        let fx = Fixture::of(["one", "other"], ["tmux", "background"]);
        for (agent, place) in [("one", "tmux"), ("other", "background")] {
            let refused = fx.launch(&Launch {
                prompt: "misread".to_string(),
                agent: Some(agent.to_string()),
                place: Some(place.to_string()),
                ..plain()
            });
            assert!(matches!(
                refused,
                Err(Error::MisreadPrompt { agent: named, .. }) if named == agent
            ));
            assert!(fx.calls().is_empty() && fx.recorded().is_empty());
        }
    }

    #[test]
    fn a_session_runs_in_a_directory_that_exists() {
        let fx = Fixture::new();
        let within = |directory: &str| Launch {
            directory: directory.to_string(),
            ..plain()
        };
        for (directory, why) in [("missing", "missing"), ("agent", "not a directory")] {
            let err = fx.launch(&within(directory)).unwrap_err();
            assert!(matches!(err, Error::UnusableDirectory { .. }));
            assert!(err.to_string().contains(why), "{err}");
        }
        assert!(fx.calls().is_empty() && fx.recorded().is_empty());

        std::fs::create_dir(fx.dir.path().join("work")).unwrap();
        let expected = fx.dir.path().canonicalize().unwrap().join("work");
        let session = fx.started(&within("work/../work"));
        assert_eq!(Path::new(&session.directory), expected);
    }

    /// As root, which may enter every directory, the session just starts.
    #[test]
    fn a_session_runs_in_a_directory_that_can_be_entered() {
        let fx = Fixture::new();
        let locked = fx.dir.path().join("locked");
        std::fs::create_dir(&locked).unwrap();
        std::fs::write(locked.join("file"), "").unwrap();
        let mode = |bits| {
            std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(bits)).unwrap();
        };
        // The second can be listed, but not entered.
        for bits in [0o000, 0o600] {
            mode(bits);
            let may_enter = std::fs::metadata(locked.join("file")).is_ok();
            let launched = fx.launch(&Launch {
                directory: "locked".to_string(),
                ..plain()
            });
            mode(0o700);
            if may_enter {
                assert!(launched.unwrap().1);
                continue;
            }
            let err = launched.unwrap_err();
            assert!(matches!(err, Error::UnusableDirectory { .. }), "{err}");
            assert!(err.to_string().contains("cannot be entered"), "{err}");
            assert!(fx.calls().is_empty() && fx.recorded().is_empty());
        }
    }

    #[test]
    fn a_missing_program_is_named_and_starts_nothing() {
        let fx = Fixture::new();
        std::fs::remove_file(fx.dir.path().join("agent")).unwrap();
        assert!(matches!(
            fx.launch(&plain()),
            Err(Error::ProgramMissing { program, .. }) if program == "agent"
        ));
        assert!(fx.calls().is_empty() && fx.recorded().is_empty());
    }

    #[test]
    fn a_window_is_called_by_the_name_or_the_agent() {
        let fx = Fixture::new();
        fx.started(&plain());
        fx.started(&named("Fixer"));
        assert_eq!(fx.calls(), ["start near", "start Fixer"]);
    }

    #[test]
    fn sessions_with_one_handle_are_told_apart() {
        let fx = Fixture::new();
        let first = fx.started(&named("first"));
        let second = fx.started(&named("second"));
        fx.set(&first.id, State::Gone);
        fx.calls();

        let mut sessions = fx.sessions();
        let states: Vec<(String, String)> = sessions
            .list()
            .unwrap()
            .into_iter()
            .map(|session| (session.id, session.state))
            .collect();
        assert_eq!(
            states,
            [
                (first.id.clone(), "gone".to_string()),
                (second.id.clone(), "alive".to_string())
            ]
        );
        assert!(matches!(
            sessions.focus("first"),
            Err(Error::SessionGone { id }) if id == first.id
        ));
        assert_eq!(
            sessions.focus("second").unwrap(),
            (second.clone(), Some("go there".to_string()))
        );
        let (stopped, was_alive) = sessions.stop("second").unwrap();
        assert!(was_alive);
        assert_eq!((&stopped.id, stopped.state.as_str()), (&second.id, "gone"));
        assert_eq!(
            sessions
                .into_notices()
                .iter()
                .map(|notice| notice.message.as_str())
                .collect::<Vec<_>>(),
            ["only in part"]
        );
        assert_eq!(
            fx.calls(),
            [
                format!("focus {}", second.id),
                format!("stop {}", second.id)
            ]
        );
        assert_eq!(fx.recorded(), [first.id]);
    }

    #[test]
    fn a_label_answers_its_running_session_and_is_free_once_that_ended() {
        let fx = Fixture::new();
        let first = fx.started(&labelled("fix"));
        assert_eq!(fx.launch(&labelled("fix")).unwrap(), (first.clone(), false));
        assert_eq!(fx.calls(), ["start near"]);

        fx.set(&first.id, State::Gone);
        let second = fx.started(&labelled("fix"));
        assert_ne!(second.id, first.id);
        assert_eq!(fx.recorded(), [second.id]);
    }

    #[test]
    fn a_label_is_held_whatever_agent_and_place_the_next_launch_names() {
        let fx = Fixture::new();
        let first = fx.started(&labelled("fix"));
        let elsewhere = Launch {
            agent: Some("far".to_string()),
            place: Some("there".to_string()),
            ..labelled("fix")
        };
        assert_eq!(fx.launch(&elsewhere).unwrap(), (first.clone(), false));
        assert_eq!(fx.calls(), ["start near"]);
        assert_eq!(fx.recorded(), [first.id]);
    }

    #[test]
    fn a_label_in_use_does_not_excuse_a_prompt_the_agent_would_misread() {
        let fx = Fixture::new();
        let first = fx.started(&labelled("fix"));
        fx.calls();
        let recorded = fx.state.read().unwrap().0;
        assert!(matches!(
            fx.launch(&Launch {
                prompt: "misread".to_string(),
                ..labelled("fix")
            }),
            Err(Error::MisreadPrompt { agent, .. }) if agent == "near"
        ));
        assert_eq!(fx.calls(), Vec::<String>::new());
        assert_eq!(fx.state.read().unwrap().0, recorded);
        // The session is still the label's, for a launch that is a valid one.
        assert_eq!(fx.launch(&labelled("fix")).unwrap(), (first, false));
    }

    #[test]
    fn a_label_whose_session_may_be_running_starts_nothing() {
        let fx = Fixture::new();
        let first = fx.started(&labelled("fix"));
        fx.calls();
        fx.set(&first.id, State::Unknown("no answer".to_string()));
        assert!(matches!(
            fx.launch(&labelled("fix")),
            Err(Error::LabelUndecided { id, reason, .. })
                if id == first.id && reason == "no answer"
        ));

        let broken = fx.state.path().join("broken.json");
        std::fs::write(&broken, "{").unwrap();
        assert!(matches!(
            fx.launch(&labelled("other")),
            Err(Error::UnreadableRecord { path, .. }) if path == broken
        ));
        assert!(fx.calls().is_empty());
        fx.set(&first.id, State::Alive);
        assert_eq!(fx.launch(&labelled("fix")).unwrap(), (first, false));
        fx.started(&plain());
    }

    #[test]
    fn a_launch_that_fails_leaves_no_record_and_keeps_the_ended_one() {
        let fx = Fixture::new();
        let first = fx.started(&labelled("fix"));
        fx.set(&first.id, State::Gone);
        fx.world.borrow_mut().fails = true;
        assert!(matches!(
            fx.launch(&labelled("fix")),
            Err(Error::StartFailed { .. })
        ));
        assert_eq!(fx.recorded(), [first.id]);
    }

    #[test]
    fn a_session_is_selected_by_id_then_label_then_name() {
        let fx = Fixture::new();
        let by_name = fx.started(&named("fix"));
        assert_eq!(fx.sessions().focus("fix").unwrap().0.id, by_name.id);
        let by_label = fx.started(&labelled("fix"));
        assert_eq!(fx.sessions().focus("fix").unwrap().0.id, by_label.id);
        let by_id = fx.started(&named(&by_label.id));
        assert_eq!(fx.sessions().focus(&by_label.id).unwrap().0.id, by_label.id);
        assert_eq!(fx.sessions().focus(&by_id.id).unwrap().0.id, by_id.id);

        assert!(matches!(
            fx.sessions().focus("nothing"),
            Err(Error::SessionNotFound { session }) if session == "nothing"
        ));
        assert!(matches!(
            fx.sessions().stop("nothing"),
            Err(Error::NotLaunched { session }) if session == "nothing"
        ));
    }

    #[test]
    fn of_several_matches_only_a_single_live_one_is_meant() {
        let fx = Fixture::new();
        let first = fx.started(&named("fix"));
        let second = fx.started(&named("fix"));
        fx.calls();
        let ambiguous = |result: Result<(Session, bool)>| match result.unwrap_err() {
            Error::AmbiguousSession { ids, .. } => ids,
            other => panic!("{other:?}"),
        };
        let both = [first.id.clone(), second.id.clone()];
        assert_eq!(ambiguous(fx.sessions().stop("fix")), both);
        fx.set(&second.id, State::Gone);
        assert_eq!(fx.sessions().focus("fix").unwrap().0.id, first.id);
        fx.set(&first.id, State::Gone);
        assert_eq!(ambiguous(fx.sessions().stop("fix")), both);
        assert_eq!(fx.calls(), [format!("focus {}", first.id)]);
    }

    #[test]
    fn a_session_in_an_editor_is_unknown_without_a_notice() {
        let fx = Fixture::new();
        fx.hosted("e1", "fix");
        let mut sessions = fx.sessions();
        let listed = sessions.list().unwrap();
        assert_eq!(
            (listed[0].state.as_str(), listed[0].activity.as_str()),
            ("unknown", "unknown")
        );
        assert!(sessions.focus("fix").is_ok());
        assert!(
            sessions
                .into_notices()
                .iter()
                .all(|n| n.code != "state-unknown")
        );
    }

    #[test]
    fn a_label_held_in_an_editor_starts_nothing_until_it_is_unregistered() {
        let fx = Fixture::new();
        fx.hosted("e1", "fix");
        let err = fx.launch(&labelled("fix")).unwrap_err();
        assert!(matches!(&err, Error::LabelHeldInEditor { id, .. } if id == "e1"));
        for command in ["rdm agent focus e1", "rdm agent unregister e1"] {
            assert!(err.to_string().contains(command), "{err}");
        }
        assert!(fx.calls().is_empty());
        assert_eq!(fx.recorded(), ["e1"]);

        assert_eq!(fx.sessions().unregister("fix").unwrap().id, "e1");
        assert!(fx.recorded().is_empty());
        fx.started(&labelled("fix"));
    }

    #[test]
    fn a_registration_never_shares_a_label_with_a_session_that_may_run() {
        let fx = Fixture::new();
        let register = Register {
            directory: ".".to_string(),
            agent: "any".to_string(),
            label: Some("fix".to_string()),
            ..Register::default()
        };
        let ask = || fx.sessions().register(fx.dir.path(), &register);
        let running = fx.started(&labelled("fix"));
        let err = ask().unwrap_err();
        assert!(
            matches!(&err, Error::LabelTaken { id, .. } if *id == running.id),
            "{err:?}"
        );
        assert!(err.to_string().contains("is running"), "{err}");
        fx.set(&running.id, State::Unknown("no answer".to_string()));
        assert!(matches!(ask(), Err(Error::LabelUndecided { .. })));
        assert_eq!(fx.recorded(), [running.id.as_str()]);

        // One that has ended gives the label up, as for a launch.
        fx.set(&running.id, State::Gone);
        let registered = ask().unwrap();
        assert_eq!(registered.place, Editor::NAME);
        assert_eq!(fx.recorded(), [registered.id]);
    }

    #[test]
    fn only_a_session_in_an_editor_can_be_unregistered() {
        let fx = Fixture::new();
        let session = fx.started(&named("fix"));
        for state in [State::Alive, State::Gone] {
            fx.set(&session.id, state);
            let err = fx.sessions().unregister("fix").unwrap_err();
            assert!(
                matches!(&err, Error::NotEditorSession { place, .. } if place == "here"),
                "{err:?}"
            );
            assert!(err.to_string().contains("rdm agent stop"), "{err}");
        }
        assert_eq!(fx.recorded(), [session.id]);
        assert!(matches!(
            fx.sessions().unregister("nothing"),
            Err(Error::SessionNotFound { .. })
        ));
    }

    #[test]
    fn a_session_in_an_editor_may_be_the_one_meant() {
        let fx = Fixture::new();
        let other = fx.started(&named("fix"));
        fx.hosted("e1", "elsewhere");
        fx.hosted("e2", "fix");
        // `e2` has it as its label, and labels are looked at before names.
        assert_eq!(fx.sessions().focus("fix").unwrap().0.id, "e2");

        let mut record = fx.state.read().unwrap().0.pop().unwrap();
        record.label = None;
        fx.state.write(&record).unwrap();
        assert!(matches!(
            fx.sessions().focus("fix"),
            Err(Error::AmbiguousSession { ids, .. }) if ids.len() == 2
        ));
        fx.set(&other.id, State::Gone);
        assert_eq!(fx.sessions().focus("fix").unwrap().0.id, "e2");
    }

    #[test]
    fn stopping_an_ended_session_only_removes_its_record() {
        let fx = Fixture::new();
        let session = fx.started(&named("fix"));
        fx.calls();
        fx.set(&session.id, State::Unknown("no answer".to_string()));
        assert!(matches!(
            fx.sessions().stop("fix"),
            Err(Error::SessionUnknown { .. })
        ));
        assert!(matches!(
            fx.sessions().focus("fix"),
            Err(Error::SessionUnknown { .. })
        ));
        assert_eq!(fx.recorded(), [session.id.as_str()]);

        fx.set(&session.id, State::Gone);
        let (_, stopped) = fx.sessions().stop("fix").unwrap();
        assert!(!stopped);
        assert!(fx.calls().is_empty() && fx.recorded().is_empty());
    }

    #[test]
    fn a_list_says_what_it_left_out_and_why_a_state_is_unknown() {
        let fx = Fixture::new();
        let session = fx.started(&plain());
        fx.set(&session.id, State::Unknown("no answer".to_string()));
        std::fs::write(fx.state.path().join("newer.json"), r#"{"version": 9}"#).unwrap();
        let mut sessions = fx.sessions();
        let listed = sessions.list().unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].state, "unknown");
        let notices = sessions.into_notices();
        assert_eq!(
            notices.iter().map(|n| n.code).collect::<Vec<_>>(),
            ["unreadable-record", "state-unknown"]
        );
        assert!(notices[0].message.contains("newer.json"));
        assert!(notices[1].message.contains("no answer"));
    }

    #[test]
    fn a_launch_and_a_stop_wait_for_each_other() {
        let fx = Fixture::new();
        let session = fx.started(&plain());
        let _lock = fx.state.lock(Duration::ZERO).unwrap();
        assert!(matches!(fx.launch(&plain()), Err(Error::Busy)));
        assert!(matches!(fx.sessions().stop(&session.id), Err(Error::Busy)));
        assert_eq!(fx.sessions().list().unwrap(), [session]);
    }
}
