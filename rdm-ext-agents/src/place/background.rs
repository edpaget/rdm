//! A session without a terminal, which the agent runs by itself.
//!
//! The place knows no agent: the command lines, and what the output means,
//! come from the agent's [`BackgroundMode`] and [`Reports`](crate::agent::Reports).

use std::path::Path;
use std::time::{Duration, Instant};

use rdm_process::{End, Run};

use super::{
    CommandLine, Focused, Handle, Located, Place, Start, StartError, Started, State, Stopped,
    foreign_handle, other_places,
};
use crate::agent::{Agent, BackgroundMode, Entry, LaunchRequest, ListedState, StartAnswer};
use crate::program::{self, Invocation};
use crate::reports::Listings;
use crate::{Environment, Error, Result};

/// How long the place waits for an agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Waits {
    /// For the program that starts a session to end.
    pub start: Duration,
    /// For a session that was started to be listed.
    pub listed: Duration,
    /// For the program that stops a session to end, and then for the session.
    pub stopped: Duration,
    /// Between two listings.
    pub poll: Duration,
}

impl Default for Waits {
    fn default() -> Waits {
        Waits {
            start: Duration::from_secs(150),
            listed: Duration::from_secs(10),
            stopped: Duration::from_secs(10),
            poll: Duration::from_millis(200),
        }
    }
}

/// The background, for a caller with one environment.
pub struct Background {
    environment: Environment,
    waits: Waits,
}

impl Background {
    /// The place's name.
    pub const NAME: &'static str = "background";

    /// The background, as a caller with `environment` reaches it.
    #[must_use]
    pub fn new(environment: &Environment) -> Background {
        Background::with_waits(environment, Waits::default())
    }

    /// [`new`](Self::new), with other `waits`.
    #[must_use]
    pub fn with_waits(environment: &Environment, waits: Waits) -> Background {
        Background {
            environment: environment.clone(),
            waits,
        }
    }

    /// Why the agent, run by this caller, would answer for other sessions
    /// than those `store` was recorded with; `None` when it would not.
    fn other_store(&self, mode: &dyn BackgroundMode, store: Option<&str>) -> Option<String> {
        let selects = mode.store(&self.environment)?;
        let now = selects.recorded();
        if now.as_deref() == store {
            return None;
        }
        let shown =
            |value: Option<&str>| value.map_or("not set".to_string(), |value| format!("`{value}`"));
        Some(format!(
            "{} was {} when it was launched and is {} here, so the agent answers for other \
             sessions; use the same value",
            selects.variable,
            shown(store),
            shown(now.as_deref())
        ))
    }

    /// The state of `session`. Another [`store`](Self::other_store) comes
    /// before the listing, which would not show the session.
    fn state(&self, session: Located<'_>, listings: &Listings<'_>) -> State {
        let Handle::Background { id, listed, store } = session.handle else {
            return State::Unknown(foreign_handle(Background::NAME));
        };
        let Some((agent, mode)) = session.agent.and_then(|a| Some((a, a.background()?))) else {
            return State::Unknown("this rdm does not know how its agent runs it".to_string());
        };
        let Some(id) = id else {
            return State::Unconfirmed(format!(
                "its start was never confirmed, so it may be running: look in `{}`, and clear it \
                 with `rdm agent stop {}`",
                mode.lookup_command(),
                session.id
            ));
        };
        if let Some(reason) = self.other_store(mode, store.as_deref()) {
            return State::Unknown(reason);
        }
        match listings.of(agent).as_deref() {
            None => State::Unknown(format!("{} does not list its sessions", agent.name())),
            Some(Err(reason)) => State::Unknown(reason.clone()),
            Some(Ok(entries)) => match session.handle.entry(session.id, entries) {
                Some(entry) => state_of(entry),
                None if *listed => State::Gone,
                None => State::Unconfirmed(format!(
                    "{} started it as {id} but has not listed it, so it may be running: look in \
                     `{}`, and clear it with `rdm agent stop {}`",
                    agent.name(),
                    mode.lookup_command(),
                    session.id
                )),
            },
        }
    }

    /// What became of `session`, which `agent` says it started as `id`: the
    /// first listing that shows it decides, or else the last one.
    fn confirm(
        &self,
        session: &str,
        agent: &dyn Agent,
        mode: &dyn BackgroundMode,
        id: &str,
        store: Option<String>,
        listings: &Listings<'_>,
    ) -> std::result::Result<Started, StartError> {
        let handle = |listed| Handle::Background {
            id: Some(id.to_string()),
            listed,
            store: store.clone(),
        };
        let deadline = Instant::now() + self.waits.listed;
        loop {
            let listing = listings.afresh(agent);
            if let Some(Ok(entries)) = listing.as_deref()
                && let Some(entry) = handle(true).entry(session, entries)
            {
                if entry.state == ListedState::Failed {
                    return Err(StartError::NotStarted(Error::StartFailed {
                        reason: format!(
                            "{} started it as {id}, and it ended at once; `{}` shows why",
                            agent.name(),
                            mode.log_command(id)
                        ),
                    }));
                }
                return Ok(Started {
                    handle: handle(true),
                    state: state_of(entry),
                });
            }
            if Instant::now() < deadline {
                std::thread::sleep(self.waits.poll);
                continue;
            }
            let unknown = match listing.as_deref() {
                Some(Ok(_)) => {
                    return Err(StartError::Undecided {
                        handle: handle(false),
                        reason: format!(
                            "{} says that it started {id}, but does not list it; look in `{}`",
                            agent.name(),
                            mode.lookup_command()
                        ),
                    });
                }
                Some(Err(reason)) => reason.clone(),
                None => format!("{} does not list its sessions", agent.name()),
            };
            return Ok(Started {
                handle: handle(false),
                state: State::Unknown(unknown),
            });
        }
    }
}

fn state_of(entry: &Entry) -> State {
    match &entry.state {
        ListedState::Alive => State::Alive,
        ListedState::Finished | ListedState::Failed => State::Gone,
        ListedState::Unrecognised(what) => State::Unknown(format!(
            "the agent lists it with {what}, which this rdm does not know"
        )),
    }
}

/// Whether `id` is safe as an argument, and in a command a person copies.
fn is_plain(id: &str) -> bool {
    !id.is_empty()
        && !id.starts_with('-')
        && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// The error of a start that printed no id, or `None` when a session may be
/// running for all that `run` says.
fn refusal(agent: &dyn Agent, answer: &StartAnswer, directory: &str, run: &Run) -> Option<Error> {
    let failed = || Error::StartFailed {
        reason: program::said(agent.program(), run),
    };
    match (answer, run.end) {
        (StartAnswer::NotTrusted { remembered }, _) => Some(Error::DirectoryNotTrusted {
            directory: directory.to_string(),
            program: agent.program().to_string(),
            remembered: *remembered,
        }),
        (StartAnswer::DirectoryMissing, _) => Some(failed()),
        // The agent itself reports a failure. A signal's end has no code.
        (_, End::Exited(status)) if status.code().is_some_and(|code| code != 0) => Some(failed()),
        _ => None,
    }
}

impl Place for Background {
    fn name(&self) -> &str {
        Background::NAME
    }

    fn command_line(
        &self,
        agent: &dyn Agent,
        request: &LaunchRequest<'_>,
        _directory: &str,
    ) -> Result<CommandLine> {
        Ok(CommandLine {
            program: agent.program().to_string(),
            arguments: mode_of(agent)?.arguments(request),
        })
    }

    fn check(&self, agent: &dyn Agent, _id: &str) -> Result<Handle> {
        let store = mode_of(agent)?.store(&self.environment);
        Ok(Handle::Background {
            id: None,
            listed: false,
            store: store.and_then(|store| store.recorded()),
        })
    }

    fn start(
        &self,
        start: &Start<'_>,
        listings: &Listings<'_>,
    ) -> std::result::Result<Started, StartError> {
        let (Handle::Background { store, .. }, Some(agent)) =
            (start.session.handle, start.session.agent)
        else {
            return Err(StartError::NotStarted(Error::SessionUnknown {
                id: start.session.id.to_string(),
                reason: foreign_handle(Background::NAME),
            }));
        };
        let mode = mode_of(agent).map_err(StartError::NotStarted)?;
        let undecided = |said: &str| StartError::Undecided {
            handle: start.session.handle.clone(),
            reason: format!("{said}; look in `{}`", mode.lookup_command()),
        };
        let run = program::run(&Invocation {
            program: start.program,
            arguments: start.arguments,
            directory: Some(Path::new(start.directory)),
            removed_variables: mode.removed_variables(),
            store: mode.store(&self.environment),
            limit: self.waits.start,
        })
        .map_err(|err| match err {
            rdm_process::Error::Start(err) => {
                StartError::NotStarted(program::not_started(agent.program(), &err))
            }
            rdm_process::Error::Watch(err) => undecided(&format!(
                "{} was started, but its answer could not be read: {err}",
                agent.program()
            )),
        })?;
        let answer = mode.read_start(&program::printed(&run));
        if let StartAnswer::Started(id) = &answer
            && is_plain(id)
        {
            return self.confirm(start.session.id, agent, mode, id, store.clone(), listings);
        }
        Err(match refusal(agent, &answer, start.directory, &run) {
            Some(err) => StartError::NotStarted(err),
            None => undecided(&program::said(agent.program(), &run)),
        })
    }

    fn states(&self, sessions: &[Located<'_>], listings: &Listings<'_>) -> Vec<State> {
        sessions
            .iter()
            .map(|session| self.state(*session, listings))
            .collect()
    }

    /// It has no front, so the answer is the agent's own command to attach.
    fn focus(&self, session: Located<'_>) -> Result<Focused> {
        let mode = session.agent.and_then(Agent::background);
        match (session.handle, mode) {
            (Handle::Background { id: Some(id), .. }, Some(mode)) => Ok(Focused {
                command: Some(mode.attach_command(id)),
                message: None,
            }),
            _ => Err(Error::SessionUnknown {
                id: session.id.to_string(),
                reason: foreign_handle(Background::NAME),
            }),
        }
    }

    fn stop(&self, session: Located<'_>, listings: &Listings<'_>) -> Result<Stopped> {
        let mut state = self.state(session, listings);
        match state {
            State::Gone => return Ok(Stopped::AlreadyEnded),
            State::Unknown(reason) => {
                return Err(Error::SessionUnknown {
                    id: session.id.to_string(),
                    reason,
                });
            }
            State::Alive | State::Unconfirmed(_) | State::Hosted => {}
        }
        let (
            Handle::Background {
                id, listed, store, ..
            },
            Some((agent, mode)),
        ) = (
            session.handle,
            session.agent.and_then(|a| Some((a, a.background()?))),
        )
        else {
            return Err(Error::SessionUnknown {
                id: session.id.to_string(),
                reason: foreign_handle(Background::NAME),
            });
        };
        let Some(id) = id else {
            return Ok(Stopped::Unconfirmed(format!(
                "nothing was stopped: the start of session {} was never confirmed, so it may \
                 still be running; look in `{}`",
                session.id,
                mode.lookup_command()
            )));
        };
        let failed = |reason: String| Error::StopFailed {
            id: session.id.to_string(),
            reason,
        };
        let name = agent.program();
        let path = crate::path::find(name, self.environment.path.as_deref())
            .ok_or_else(|| failed(format!("`{name}` was not found on PATH")))?;
        let said = match program::run(&Invocation {
            program: &path,
            arguments: &mode.stop_arguments(id),
            directory: None,
            removed_variables: &[],
            store: mode.store(&self.environment),
            limit: self.waits.stopped,
        }) {
            Ok(run) => program::said(name, &run),
            Err(rdm_process::Error::Start(err)) => {
                return Err(failed(format!("{name} could not be run: {err}")));
            }
            Err(rdm_process::Error::Watch(err)) => {
                format!("the answer of {name} could not be read: {err}")
            }
        };
        // Once it was seen, missing from the listing means that it ended.
        let mut listed = *listed || state == State::Alive;
        let deadline = Instant::now() + self.waits.stopped;
        loop {
            drop(listings.afresh(agent));
            let handle = Handle::Background {
                id: Some(id.clone()),
                listed,
                store: store.clone(),
            };
            state = self.state(
                Located {
                    handle: &handle,
                    ..session
                },
                listings,
            );
            match state {
                State::Gone => return Ok(Stopped::Ended),
                State::Alive => listed = true,
                State::Unknown(_) | State::Unconfirmed(_) | State::Hosted => {}
            }
            if Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(self.waits.poll);
        }
        match state {
            State::Unconfirmed(_) => Ok(Stopped::Unconfirmed(format!(
                "nobody can say whether session {} ran or still does: {} never listed it as {id}. \
                 {said}; look in `{}`",
                session.id,
                agent.name(),
                mode.lookup_command()
            ))),
            State::Unknown(reason) => Err(failed(format!("{said}; {reason}"))),
            State::Alive | State::Gone | State::Hosted => {
                Err(failed(format!("{said}, and it is still running as {id}")))
            }
        }
    }
}

/// The background mode of `agent`, which a launch in this place needs.
fn mode_of(agent: &dyn Agent) -> Result<&dyn BackgroundMode> {
    agent.background().ok_or_else(|| Error::UnsupportedPair {
        agent: agent.name().to_string(),
        place: Background::NAME.to_string(),
        places: other_places(agent, Background::NAME),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::claude::Claude;
    use crate::agent::{LaunchOption, Store};
    use std::ffi::OsString;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    const STARTED: &str = "echo 'backgrounded · 0a1b · Fix it'";

    /// A program `claude` whose answers are the shell commands in the files
    /// `start`, `listing` and `stop`, and which writes its calls down.
    struct Fixture {
        dir: tempfile::TempDir,
        environment: Environment,
        waits: Waits,
    }

    impl Fixture {
        fn new() -> Fixture {
            let dir = tempfile::tempdir().unwrap();
            let program = dir.path().join("claude");
            let script = format!(
                "#!/bin/sh\nd='{}'\necho \"$*\" >> \"$d/calls\"\ncase $1 in\n--bg) . \"$d/start\" \
                 ;;\nagents) . \"$d/listing\" ;;\nstop) . \"$d/stop\" ;;\nesac\n",
                dir.path().display()
            );
            std::fs::write(&program, script).unwrap();
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
            let fx = Fixture {
                environment: Environment {
                    path: Some(dir.path().into()),
                    ..Environment::default()
                },
                dir,
                waits: Waits {
                    start: Duration::from_secs(20),
                    listed: Duration::from_millis(100),
                    stopped: Duration::from_millis(500),
                    poll: Duration::from_millis(10),
                },
            };
            fx.answers("start", STARTED);
            fx.answers("listing", "echo '[]'");
            fx.answers("stop", ":");
            fx
        }

        fn answers(&self, to: &str, script: &str) {
            std::fs::write(self.dir.path().join(to), script).unwrap();
        }

        /// The listing has the session `0a1b` with `fields`.
        fn lists(&self, fields: &str) {
            self.answers("listing", &format!(r#"echo '[{{"id":"0a1b",{fields}}}]'"#));
        }

        fn calls(&self) -> Vec<String> {
            let path = self.dir.path().join("calls");
            let calls = std::fs::read_to_string(&path).unwrap_or_default();
            let _ = std::fs::remove_file(path);
            calls.lines().map(str::to_string).collect()
        }

        fn place(&self) -> Background {
            Background::with_waits(&self.environment, self.waits)
        }

        fn start(&self) -> std::result::Result<Started, StartError> {
            self.start_with(&["--bg".into(), "--".into(), "fix it".into()])
        }

        fn start_with(&self, arguments: &[OsString]) -> std::result::Result<Started, StartError> {
            let program: PathBuf = self.dir.path().join("claude");
            self.place().start(
                &Start {
                    session: located(&handle(None, false)),
                    directory: self.dir.path().to_str().unwrap(),
                    program: &program,
                    arguments,
                    window_name: "",
                },
                &Listings::new(&self.environment),
            )
        }

        fn state(&self, handle: &Handle) -> State {
            self.place()
                .states(&[located(handle)], &Listings::new(&self.environment))
                .remove(0)
        }

        fn stop(&self, handle: &Handle) -> Result<Stopped> {
            self.place()
                .stop(located(handle), &Listings::new(&self.environment))
        }
    }

    fn located(handle: &Handle) -> Located<'_> {
        Located {
            id: "the-id",
            handle,
            agent: Some(&Claude),
        }
    }

    fn handle(id: Option<&str>, listed: bool) -> Handle {
        Handle::Background {
            id: id.map(str::to_string),
            listed,
            store: None,
        }
    }

    fn not_started(outcome: std::result::Result<Started, StartError>) -> Error {
        match outcome {
            Err(StartError::NotStarted(err)) => err,
            other => panic!("{other:?}"),
        }
    }

    fn undecided(outcome: std::result::Result<Started, StartError>) -> (Handle, String) {
        match outcome {
            Err(StartError::Undecided { handle, reason }) => (handle, reason),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_printed_id_is_what_the_listing_says() {
        let fx = Fixture::new();
        for (fields, state) in [
            (r#""state":"working""#, State::Alive),
            (r#""state":"blocked""#, State::Alive),
            (r#""state":"done","pid":7"#, State::Alive),
            (r#""state":"done""#, State::Gone),
        ] {
            fx.lists(fields);
            let started = fx.start().unwrap();
            assert_eq!(started.state, state, "{fields}");
            assert_eq!(started.handle, handle(Some("0a1b"), true));
        }
        for state in ["failed", "stopped"] {
            fx.lists(&format!(r#""state":"{state}""#));
            let err = not_started(fx.start());
            assert!(matches!(err, Error::StartFailed { .. }));
            assert!(err.to_string().contains("claude logs 0a1b"), "{err}");
        }
    }

    #[test]
    fn a_printed_id_stands_when_the_listing_does_not_help() {
        let fx = Fixture::new();
        fx.lists(r#""state":"dreaming""#);
        let started = fx.start().unwrap();
        assert!(started.state.unknown().unwrap().contains("dreaming"));
        assert_eq!(started.handle, handle(Some("0a1b"), true));

        for (broken, why) in [
            ("echo nonsense", "JSON"),
            ("echo sorry >&2; exit 3", "sorry"),
        ] {
            fx.answers("listing", broken);
            let started = fx.start().unwrap();
            let State::Unknown(reason) = &started.state else {
                panic!("{:?}", started.state);
            };
            assert!(reason.contains(why), "{reason}");
            assert_eq!(started.handle, handle(Some("0a1b"), false));
        }

        fx.answers("listing", "echo '[]'");
        let (kept, reason) = undecided(fx.start());
        assert_eq!(kept, handle(Some("0a1b"), false));
        assert!(reason.contains("0a1b") && reason.contains("claude agents"));
    }

    #[test]
    fn an_id_may_be_listed_only_after_a_while() {
        let mut fx = Fixture::new();
        fx.waits.listed = Duration::from_secs(20);
        fx.answers(
            "listing",
            r#"if [ -e "$d/asked" ]; then echo '[{"id":"0a1b","state":"working"}]'; else : > "$d/asked"; echo '[]'; fi"#,
        );
        assert_eq!(fx.start().unwrap().state, State::Alive);
    }

    #[test]
    fn a_refusal_for_trust_or_a_missing_directory_does_not_depend_on_status_or_stream() {
        let fx = Fixture::new();
        for status in [0, 1] {
            for stream in ["", ">&2"] {
                let answers = |text: &str| {
                    fx.answers("start", &format!("echo '{text}' {stream}; exit {status}"));
                    not_started(fx.start())
                };
                let directory = fx.dir.path().to_str().unwrap();
                for (text, home) in [
                    ("Workspace not trusted.", false),
                    ("The home directory is trusted one session at a time", true),
                ] {
                    let err = answers(text);
                    assert!(matches!(
                        &err,
                        Error::DirectoryNotTrusted { directory: named, remembered, .. }
                            if named == directory && *remembered != home
                    ));
                }
                let err = answers("Workspace not trusted: /w could not be resolved on disk");
                assert!(matches!(&err, Error::StartFailed { reason }
                    if reason.contains("/w could not be resolved on disk")));
            }
        }
        assert!(fx.calls().iter().all(|call| call.starts_with("--bg")));
    }

    #[test]
    fn without_an_id_only_a_failure_the_agent_reports_means_that_nothing_runs() {
        let mut fx = Fixture::new();
        fx.answers("start", "echo what now; exit 1");
        let err = not_started(fx.start());
        assert!(matches!(&err, Error::StartFailed { reason } if reason.contains("what now")));

        for script in [
            "echo what now",
            "echo what now; kill -KILL $$",
            "echo 'backgrounded · --what now · x'",
        ] {
            fx.answers("start", script);
            let (kept, reason) = undecided(fx.start());
            assert_eq!(kept, handle(None, false));
            assert!(reason.contains("what now"), "{reason}");
            assert!(reason.contains("claude agents"), "{reason}");
        }

        fx.waits.start = Duration::from_millis(300);
        fx.answers("start", "echo what now; exec /bin/sleep 60");
        let (kept, reason) = undecided(fx.start());
        assert_eq!(kept, handle(None, false));
        assert!(reason.contains("in time"), "{reason}");
    }

    /// Ends the process of its id when dropped.
    struct Helper(rustix::process::Pid);

    impl Drop for Helper {
        fn drop(&mut self) {
            // It may have ended already.
            let _ = rustix::process::kill_process(self.0, rustix::process::Signal::KILL);
        }
    }

    #[test]
    fn a_start_that_runs_out_of_time_leaves_what_the_agent_started() {
        let mut fx = Fixture::new();
        fx.waits.start = Duration::from_secs(2);
        fx.answers(
            "start",
            "/bin/sleep 60 & echo $! > \"$d/helper\"; exec /bin/sleep 60",
        );
        let outcome = fx.start();
        let pid = std::fs::read_to_string(fx.dir.path().join("helper")).unwrap();
        let pid = pid.trim().parse().unwrap();
        let helper = Helper(rustix::process::Pid::from_raw(pid).unwrap());
        let (_, reason) = undecided(outcome);
        assert!(reason.contains("in time"), "{reason}");
        // One that got a signal may take a moment to end.
        std::thread::sleep(Duration::from_millis(200));
        assert!(
            rustix::process::test_kill_process(helper.0).is_ok(),
            "the helper was ended with the program"
        );
    }

    #[test]
    fn a_program_that_cannot_be_run_starts_nothing() {
        let fx = Fixture::new();
        let long = OsString::from("x".repeat(8 << 20));
        assert!(matches!(
            not_started(fx.start_with(&["--bg".into(), long])),
            Error::PromptTooLong { .. }
        ));
        std::fs::remove_file(fx.dir.path().join("claude")).unwrap();
        assert!(matches!(not_started(fx.start()), Error::StartFailed { .. }));
    }

    #[test]
    fn a_child_that_holds_the_output_open_does_not_delay_the_start() {
        let fx = Fixture::new();
        fx.lists(r#""state":"working""#);
        fx.answers("start", &format!("/bin/sleep 15 & {STARTED}"));
        let began = Instant::now();
        assert_eq!(fx.start().unwrap().state, State::Alive);
        assert!(began.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn a_session_missing_from_the_listing_is_gone_only_if_it_was_there() {
        let fx = Fixture::new();
        assert_eq!(fx.state(&handle(Some("0a1b"), true)), State::Gone);
        for never in [handle(Some("0a1b"), false), handle(None, false)] {
            let State::Unconfirmed(reason) = fx.state(&never) else {
                panic!("{never:?}");
            };
            assert!(reason.contains("rdm agent stop the-id"), "{reason}");
        }
        fx.lists(r#""state":"working""#);
        assert_eq!(fx.state(&handle(Some("0a1b"), false)), State::Alive);
        assert_eq!(fx.state(&handle(Some("0a1"), true)), State::Gone);
    }

    #[test]
    fn a_session_of_another_store_is_unknown_and_never_stopped() {
        let fx = Fixture::new();
        for (store, shown) in [(Some("/other"), "`/other`"), (None, "not set")] {
            let handle = Handle::Background {
                id: Some("0a1b".to_string()),
                listed: true,
                store: store.map(str::to_string),
            };
            let mut environment = fx.environment.clone();
            environment.claude_config_dir = store.is_none().then(|| "/mine".into());
            let place = Background::with_waits(&environment, fx.waits);
            let listings = Listings::new(&environment);
            let state = place.states(&[located(&handle)], &listings).remove(0);
            let State::Unknown(reason) = state else {
                panic!("{state:?}");
            };
            assert!(reason.contains("CLAUDE_CONFIG_DIR") && reason.contains(shown));
            assert!(matches!(
                place.stop(located(&handle), &listings),
                Err(Error::SessionUnknown { .. })
            ));
        }
        assert!(fx.calls().is_empty());
    }

    #[test]
    fn a_stop_waits_until_the_listing_says_that_it_ended() {
        let fx = Fixture::new();
        for ended in [r#"echo '[{"id":"0a1b","state":"stopped"}]'"#, "echo '[]'"] {
            fx.lists(r#""state":"working""#);
            fx.answers(
                "stop",
                &format!("/bin/cat > \"$d/listing\" <<'END'\n{ended}\nEND"),
            );
            // Also one that was first listed after its launch.
            let stopped = fx.stop(&handle(Some("0a1b"), false)).unwrap();
            assert_eq!(stopped, Stopped::Ended);
            assert!(fx.calls().contains(&"stop 0a1b".to_string()));
        }
        assert_eq!(
            fx.stop(&handle(Some("0a1b"), true)).unwrap(),
            Stopped::AlreadyEnded
        );
    }

    #[test]
    fn a_stop_that_does_not_end_the_session_fails() {
        let fx = Fixture::new();
        let failed = |reason: &str| {
            let err = fx.stop(&handle(Some("0a1b"), true)).unwrap_err();
            assert!(matches!(err, Error::StopFailed { .. }), "{err}");
            assert!(err.to_string().contains(reason), "{err}");
        };
        fx.lists(r#""state":"working""#);
        fx.answers("stop", "echo will not; exit 1");
        failed("will not");
        fx.answers("stop", "echo 'echo nonsense' > \"$d/listing\"");
        failed("cannot be listed");
    }

    #[test]
    fn a_start_never_confirmed_is_cleared_unless_the_listing_cannot_be_read() {
        let fx = Fixture::new();
        let cleared = |handle: &Handle| match fx.stop(handle).unwrap() {
            Stopped::Unconfirmed(reason) => reason,
            other => panic!("{other:?}"),
        };
        let reason = cleared(&handle(None, false));
        assert!(reason.contains("claude agents"), "{reason}");
        assert!(fx.calls().is_empty());

        fx.answers("stop", "echo no such session; exit 1");
        let reason = cleared(&handle(Some("0a1b"), false));
        assert!(reason.contains("0a1b") && reason.contains("no such session"));
        assert!(fx.calls().contains(&"stop 0a1b".to_string()));

        fx.answers("stop", "echo 'echo nonsense' > \"$d/listing\"");
        assert!(matches!(
            fx.stop(&handle(Some("0a1b"), false)),
            Err(Error::StopFailed { .. })
        ));
    }

    #[test]
    fn focus_answers_the_command_and_runs_nothing() {
        let fx = Fixture::new();
        let focused = fx.place().focus(located(&handle(Some("0a1b"), true)));
        assert_eq!(
            focused.unwrap().command.as_deref(),
            Some("claude attach 0a1b")
        );
        assert!(fx.calls().is_empty());
    }

    /// An agent that has a background mode with a variable of its own, or
    /// neither that nor a listing.
    struct Other {
        background: bool,
    }

    impl Agent for Other {
        fn name(&self) -> &str {
            "other"
        }
        fn program(&self) -> &str {
            "other"
        }
        fn options(&self) -> &[LaunchOption] {
            &[]
        }
        fn places(&self) -> &[&str] {
            &["tmux"]
        }
        fn arguments(&self, _request: &LaunchRequest<'_>) -> Vec<OsString> {
            Vec::new()
        }
        fn background(&self) -> Option<&dyn BackgroundMode> {
            self.background.then_some(self)
        }
    }

    impl BackgroundMode for Other {
        fn arguments(&self, _request: &LaunchRequest<'_>) -> Vec<OsString> {
            vec!["detach".into()]
        }
        fn removed_variables(&self) -> &[&str] {
            &[]
        }
        fn read_start(&self, _printed: &str) -> StartAnswer {
            StartAnswer::Other
        }
        fn stop_arguments(&self, id: &str) -> Vec<OsString> {
            vec![id.into()]
        }
        fn attach_command(&self, id: &str) -> String {
            format!("other resume {id}")
        }
        fn log_command(&self, id: &str) -> String {
            format!("other show {id}")
        }
        fn lookup_command(&self) -> &str {
            "other list"
        }
        fn store(&self, environment: &Environment) -> Option<Store> {
            Some(Store {
                variable: "OTHER_HOME",
                value: environment.xdg_state_home.clone(),
            })
        }
    }

    #[test]
    fn the_place_takes_everything_from_the_agent() {
        let with = |home: &str| {
            Background::new(&Environment {
                xdg_state_home: Some(home.into()),
                ..Environment::default()
            })
        };
        let environment = Environment::default();
        let listings = Listings::new(&environment);
        let agent = Other { background: true };
        let request = LaunchRequest {
            id: "the-id",
            prompt: "fix it",
            name: None,
            model: None,
            permission_mode: None,
        };
        assert_eq!(
            with("/a").command_line(&agent, &request, "/w").unwrap(),
            CommandLine {
                program: "other".to_string(),
                arguments: vec!["detach".into()],
            }
        );
        let mut handle = with("/a").check(&agent, "the-id").unwrap();
        let Handle::Background { id, store, .. } = &mut handle else {
            panic!("{handle:?}");
        };
        assert_eq!(store.as_deref(), Some("/a"));
        *id = Some("1".to_string());
        let session = Located {
            agent: Some(&agent),
            ..located(&handle)
        };
        assert_eq!(
            with("/a").focus(session).unwrap().command.as_deref(),
            Some("other resume 1")
        );
        let reason = |home: &str| {
            let state = with(home).states(&[session], &listings).remove(0);
            state.unknown().unwrap().to_string()
        };
        assert!(reason("/b").contains("OTHER_HOME"));
        assert!(reason("/a").contains("does not list"));
    }

    #[test]
    fn an_agent_without_a_background_mode_is_refused() {
        let environment = Environment::default();
        assert!(matches!(
            Background::new(&environment).check(&Other { background: false }, "the-id"),
            Err(Error::UnsupportedPair { places, .. }) if places == ["tmux"]
        ));
        let tmux = Handle::Tmux {
            socket: "/s".to_string(),
        };
        let place = Background::new(&environment);
        let listings = Listings::new(&environment);
        assert!(
            place.states(&[located(&tmux)], &listings)[0]
                .unknown()
                .is_some()
        );
        assert!(place.focus(located(&tmux)).is_err());
        assert!(place.stop(located(&tmux), &listings).is_err());
    }
}
