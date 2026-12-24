//! The four commands, over a registry, the records and the caller's
//! environment.

use std::path::Path;
use std::time::Duration;

use rdm_kernel::Timestamp;
use serde::{Deserialize, Serialize};

use crate::agent::{LaunchOption, LaunchRequest};
use crate::place::{Located, Place, Start, State};
use crate::registry::Registry;
use crate::state::{RECORD_VERSION, Record, Skipped, StateDirectory};
use crate::{Environment, Error, Result};

/// How long a launch or a stop waits for another one to end.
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
    /// The directory it was started in.
    pub directory: String,
    /// Its name.
    pub name: Option<String>,
    /// Its label.
    pub label: Option<String>,
    /// `alive`, `gone` or `unknown`.
    pub state: String,
    /// When it was launched.
    pub started_at: Timestamp,
}

impl Session {
    fn new(record: &Record, state: &State) -> Session {
        Session {
            id: record.id.clone(),
            agent: record.agent.clone(),
            place: record.place.clone(),
            directory: record.directory.clone(),
            name: record.name.clone(),
            label: record.label.clone(),
            state: state.name().to_string(),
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
    /// The agent's name.
    pub agent: String,
    /// The place's name.
    pub place: String,
}

/// Something the caller should know although the command went on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    /// A code, unique in this extension.
    pub code: &'static str,
    /// What to tell the caller.
    pub message: String,
}

/// The launched sessions, for one command.
pub struct Sessions<'a> {
    registry: &'a Registry,
    state: &'a StateDirectory,
    environment: &'a Environment,
    lock_wait: Duration,
    notices: Vec<Notice>,
}

impl<'a> Sessions<'a> {
    /// The sessions recorded in `state`, in the places of `registry`.
    #[must_use]
    pub fn new(
        registry: &'a Registry,
        state: &'a StateDirectory,
        environment: &'a Environment,
        lock_wait: Duration,
    ) -> Sessions<'a> {
        Sessions {
            registry,
            state,
            environment,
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
    /// Everything that can be refused is, before anything starts. The record
    /// is written before the session and removed when that fails, so a
    /// launcher that is killed in between leaves no session `list` cannot
    /// find.
    ///
    /// # Errors
    ///
    /// No session is left running or recorded then, unless the message of
    /// [`Error::StartFailed`] or a notice says that one may be.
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
    /// - [`Error::UnsupportedOption`] when the agent does not take an option
    ///   that was given;
    /// - [`Error::SingleWordPrompt`] when the prompt is one lowercase word,
    ///   which the agent could take for one of its subcommands;
    /// - [`Error::UnknownPermissionMode`] when the agent has no such mode.
    ///
    /// Of the records:
    ///
    /// - [`Error::Busy`] when another launch or stop held the lock for as long
    ///   as this one was to wait;
    /// - [`Error::State`] when the lock cannot be taken, the records cannot be
    ///   listed or the new one cannot be written;
    /// - [`Error::LabelUndecided`] when no session with the label is known to
    ///   run, but one may;
    /// - [`Error::UnreadableRecord`] when every session with the label has
    ///   ended, but a record that cannot be read may hold it too.
    ///
    /// Of the place:
    ///
    /// - [`Error::ProgramMissing`] when the agent's program or one the place
    ///   needs is not on `PATH`;
    /// - [`Error::OutsideTmux`] when the place is tmux and the caller is not in
    ///   a tmux window;
    /// - [`Error::UnreadableTmuxVariable`] when the place is tmux and `TMUX`
    ///   names no socket;
    /// - [`Error::NoArguments`] when the agent gave no arguments, and the
    ///   place would run it through a shell;
    /// - [`Error::PromptTooLong`] when the command, with the prompt in it, is
    ///   longer than the place takes;
    /// - [`Error::StartFailed`] when the place could not be asked, or did not
    ///   start the session for another reason.
    pub fn launch(&mut self, cwd: &Path, launch: &Launch) -> Result<(Session, bool)> {
        check_input(launch)?;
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
        let (agent, place) = self.registry.pair(&launch.agent, &launch.place, &options)?;
        let id = uuid::Uuid::new_v4().to_string();
        let arguments = agent.arguments(&LaunchRequest {
            id: &id,
            prompt: &launch.prompt,
            name: launch.name.as_deref(),
            model: launch.model.as_deref(),
            permission_mode: launch.permission_mode.as_deref(),
        })?;

        let _lock = self.state.lock(self.lock_wait)?;
        let ended = match &launch.label {
            Some(label) => match self.holders(label)? {
                Holders::Running(session) => return Ok((session, false)),
                Holders::Ended(records) => records,
            },
            None => Vec::new(),
        };
        let handle = place.check()?;
        let program = crate::path::find(agent.program(), self.environment.path.as_deref())
            .ok_or_else(|| Error::ProgramMissing {
                program: agent.program().to_string(),
            })?;
        let record = Record {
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
        let started = place.start(&Start {
            session: located(&record),
            directory: &record.directory,
            program: &program,
            arguments: &arguments,
            window_name: record.name.as_deref().unwrap_or(agent.name()),
        });
        if let Err(err) = started {
            self.forget(&record.id);
            return Err(err);
        }
        for old in ended {
            self.forget(&old.id);
        }
        Ok((Session::new(&record, &State::Alive), true))
    }

    /// Every recorded session, oldest first, each asked about now.
    ///
    /// # Errors
    ///
    /// [`Error::State`] when the directory of the records exists but cannot be
    /// listed. A record that cannot be read is left out, and a state that
    /// cannot be found out is `unknown`; either is a notice, not an error.
    pub fn list(&mut self) -> Result<Vec<Session>> {
        let records = self.records()?;
        let states = self.states(&records);
        let mut told: Vec<&String> = Vec::new();
        for (record, state) in records.iter().zip(&states) {
            if let State::Unknown(reason) = state
                && !told.contains(&reason)
            {
                told.push(reason);
                self.notices.push(Notice {
                    code: "state-unknown",
                    message: format!(
                        "cannot tell whether session {} is running: {reason}",
                        record.id
                    ),
                });
            }
        }
        Ok(records
            .iter()
            .zip(&states)
            .map(|(record, state)| Session::new(record, state))
            .collect())
    }

    /// Brings the session `selector` names to the front.
    ///
    /// # Errors
    ///
    /// - [`Error::State`] when the directory of the records exists but cannot
    ///   be listed;
    /// - [`Error::SessionNotFound`] when no session answers to `selector`;
    /// - [`Error::AmbiguousSession`] when more than one does, and not exactly
    ///   one of them is running;
    /// - [`Error::SessionGone`] when the session has ended;
    /// - [`Error::SessionUnknown`] when its place cannot say whether it is
    ///   running, or the registry has no such place;
    /// - [`Error::FocusFailed`] when it is running, but its place could not
    ///   bring it to the front.
    pub fn focus(&mut self, selector: &str) -> Result<Session> {
        let (record, state) = self.select(selector)?.ok_or(Error::SessionNotFound {
            session: selector.to_string(),
        })?;
        match &state {
            State::Alive => {}
            State::Gone => return Err(Error::SessionGone { id: record.id }),
            State::Unknown(reason) => {
                return Err(Error::SessionUnknown {
                    id: record.id,
                    reason: reason.clone(),
                });
            }
        }
        if let Some(message) = self.place_of(&record)?.focus(located(&record))? {
            self.notices.push(Notice {
                code: "partly-focused",
                message,
            });
        }
        Ok(Session::new(&record, &state))
    }

    /// Ends the session `selector` names and removes its record, never its
    /// directory: `false` when it had ended before.
    ///
    /// # Errors
    ///
    /// The record is kept, so the session can be stopped again.
    ///
    /// - [`Error::Busy`] when another launch or stop held the lock for as long
    ///   as this one was to wait;
    /// - [`Error::NotLaunched`] when no session answers to `selector`;
    /// - [`Error::AmbiguousSession`] when more than one does, and not exactly
    ///   one of them is running;
    /// - [`Error::SessionUnknown`] when its place cannot say whether the
    ///   session is running, or the registry has no such place;
    /// - [`Error::StopFailed`] when it is still running after its place tried
    ///   to end it, or the place cannot say that it is not;
    /// - [`Error::State`] when the lock cannot be taken or the records cannot
    ///   be listed, and also when the record cannot be removed: the session
    ///   **has ended** by then.
    pub fn stop(&mut self, selector: &str) -> Result<(Session, bool)> {
        let _lock = self.state.lock(self.lock_wait)?;
        let (record, state) = self.select(selector)?.ok_or(Error::NotLaunched {
            session: selector.to_string(),
        })?;
        let stopped = match state {
            State::Alive => self.place_of(&record)?.stop(located(&record))?,
            State::Gone => false,
            State::Unknown(reason) => {
                return Err(Error::SessionUnknown {
                    id: record.id,
                    reason,
                });
            }
        };
        self.state.remove(&record.id)?;
        Ok((Session::new(&record, &State::Gone), stopped))
    }

    /// The sessions with `label`: the one that is running, or the records of
    /// those that have all ended.
    fn holders(&self, label: &str) -> Result<Holders> {
        let (records, skipped) = self.state.read()?;
        let records: Vec<Record> = records
            .into_iter()
            .filter(|record| record.label.as_deref() == Some(label))
            .collect();
        let states = self.states(&records);
        if let Some(index) = states.iter().position(|state| *state == State::Alive) {
            return Ok(Holders::Running(Session::new(
                &records[index],
                &State::Alive,
            )));
        }
        for (record, state) in records.iter().zip(states) {
            if let State::Unknown(reason) = state {
                return Err(Error::LabelUndecided {
                    label: label.to_string(),
                    id: record.id.clone(),
                    reason,
                });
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
    /// is alive is meant.
    fn select(&mut self, selector: &str) -> Result<Option<(Record, State)>> {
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
        let states = self.states(&matches);
        let mut found: Vec<(Record, State)> = matches.into_iter().zip(states).collect();
        if found.iter().any(|(_, state)| *state == State::Alive) {
            found.retain(|(_, state)| *state == State::Alive);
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
    fn states(&self, records: &[Record]) -> Vec<State> {
        let mut states: Vec<Option<State>> = vec![None; records.len()];
        for index in 0..records.len() {
            if states[index].is_some() {
                continue;
            }
            let name = &records[index].place;
            let here: Vec<usize> = (index..records.len())
                .filter(|other| records[*other].place == *name)
                .collect();
            let asked: Vec<Located<'_>> = here.iter().map(|i| located(&records[*i])).collect();
            let answers = match self.registry.place(name) {
                Some(place) => place.states(&asked),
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

fn located(record: &Record) -> Located<'_> {
    Located {
        id: &record.id,
        handle: &record.handle,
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
    for (option, value) in [
        ("--name", &launch.name),
        ("--label", &launch.label),
        ("--model", &launch.model),
        ("--permission-mode", &launch.permission_mode),
    ] {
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
    use crate::agent::Agent;
    use crate::place::Handle;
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
    }

    struct FakePlace {
        name: &'static str,
        world: Rc<RefCell<World>>,
    }

    impl Place for FakePlace {
        fn name(&self) -> &str {
            self.name
        }

        fn check(&self) -> Result<Handle> {
            Ok(Handle::Tmux {
                socket: "the same for all".to_string(),
            })
        }

        fn start(&self, start: &Start<'_>) -> Result<()> {
            let mut world = self.world.borrow_mut();
            world.calls.push(format!("start {}", start.window_name));
            if world.fails {
                return Err(Error::StartFailed {
                    reason: "no".to_string(),
                });
            }
            world
                .states
                .push((start.session.id.to_string(), State::Alive));
            Ok(())
        }

        fn states(&self, sessions: &[Located<'_>]) -> Vec<State> {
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

        fn focus(&self, session: Located<'_>) -> Result<Option<String>> {
            let mut world = self.world.borrow_mut();
            world.calls.push(format!("focus {}", session.id));
            Ok(Some("only in part".to_string()))
        }

        fn stop(&self, session: Located<'_>) -> Result<bool> {
            let mut world = self.world.borrow_mut();
            world.calls.push(format!("stop {}", session.id));
            world.states.retain(|(id, _)| id != session.id);
            Ok(true)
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
        fn permission_modes(&self) -> &[&str] {
            &[]
        }
        fn places(&self) -> &[&str] {
            &self.places
        }
        fn arguments(&self, request: &LaunchRequest<'_>) -> Result<Vec<OsString>> {
            Ok(vec![request.id.into(), request.prompt.into()])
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
    }

    impl Fixture {
        fn new() -> Fixture {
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
                        agent("near", vec![LaunchOption::Model], "here"),
                        agent("far", vec![], "there"),
                    ],
                    vec![place("here"), place("there")],
                ),
                state: StateDirectory::locate(&environment).unwrap(),
                environment,
                world,
                dir,
            }
        }

        fn sessions(&self) -> Sessions<'_> {
            Sessions::new(
                &self.registry,
                &self.state,
                &self.environment,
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
            agent: "near".to_string(),
            place: "here".to_string(),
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
                agent: agent.to_string(),
                place: place.to_string(),
                ..plain()
            })
            .unwrap_err()
        };
        let pairs = ["near in here", "far in there"];
        assert!(matches!(
            ask("near", "there"),
            Error::UnsupportedPair { agent, place, pairs: listed }
                if agent == "near" && place == "there" && listed == pairs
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

    #[test]
    fn an_option_the_agent_does_not_take_is_named_and_starts_nothing() {
        let fx = Fixture::new();
        let model = Launch {
            model: Some("m".to_string()),
            ..plain()
        };
        let err = fx
            .launch(&Launch {
                agent: "far".to_string(),
                place: "there".to_string(),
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
            Err(Error::ProgramMissing { program }) if program == "agent"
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
        assert_eq!(sessions.focus("second").unwrap(), second);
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
        assert_eq!(fx.sessions().focus("fix").unwrap().id, by_name.id);
        let by_label = fx.started(&labelled("fix"));
        assert_eq!(fx.sessions().focus("fix").unwrap().id, by_label.id);
        let by_id = fx.started(&named(&by_label.id));
        assert_eq!(fx.sessions().focus(&by_label.id).unwrap().id, by_label.id);
        assert_eq!(fx.sessions().focus(&by_id.id).unwrap().id, by_id.id);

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
        assert_eq!(fx.sessions().focus("fix").unwrap().id, first.id);
        fx.set(&first.id, State::Gone);
        assert_eq!(ambiguous(fx.sessions().stop("fix")), both);
        assert_eq!(fx.calls(), [format!("focus {}", first.id)]);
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
