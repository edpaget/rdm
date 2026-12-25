//! tmux as a [`Place`]: a session is a window of a tmux server.
//!
//! The pane of a session carries the user option `@rdm_agent_session`: the
//! session's id and the process id of the pane when it was opened. A pane is
//! the session's while that option has the id, that process is still the
//! pane's, and the pane is not dead. tmux numbers windows and panes anew after
//! a restart, so their ids are read and used at once, never stored.

use std::ffi::{OsStr, OsString};
use std::io::ErrorKind;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use super::{
    Focused, Handle, Located, Place, Start, StartError, Started, State, Stopped, foreign_handle,
    other_places,
};
use crate::agent::Agent;
use crate::reports::Listings;
use crate::{Environment, Error, Result};

/// The pane option that marks a session's pane: `<id> <process id>`.
const TAG: &str = "@rdm_agent_session";

/// What [`Row::parse`] reads of each pane. The window's name comes last, since
/// it may hold anything.
const ROW_FORMAT: &str = "#{pane_id} #{pane_dead} #{pane_pid} #{session_id} #{window_id} \
                          [#{@rdm_agent_session}] #{window_name}";

/// How long [`Place::stop`] waits for a killed pane to leave the list.
const STOP_WAIT: Duration = Duration::from_secs(5);
/// How often it looks.
const STOP_POLL: Duration = Duration::from_millis(50);

/// tmux, for a caller with a given environment.
#[derive(Debug, Clone)]
pub struct Tmux {
    path: Option<OsString>,
    variable: Option<OsString>,
    pane: Option<OsString>,
}

/// Why a server's panes cannot be listed.
enum Unlisted {
    /// The server is not running, and so none of its panes.
    Gone,
    /// It cannot be asked, for this reason.
    Unknown(String),
}

impl Tmux {
    /// The name `--place` takes.
    pub const NAME: &'static str = "tmux";

    /// tmux as seen by a caller with `environment`: found on its `PATH`,
    /// launching into the server its `TMUX` names.
    #[must_use]
    pub fn new(environment: &Environment) -> Tmux {
        Tmux {
            path: environment.path.clone(),
            variable: environment.tmux.clone().filter(|value| !value.is_empty()),
            pane: environment.tmux_pane.clone(),
        }
    }

    /// The socket of the server the caller is in; `None` outside tmux.
    fn own_socket(&self) -> Result<Option<&str>> {
        let Some(variable) = self.variable.as_deref() else {
            return Ok(None);
        };
        match variable.to_str().and_then(socket_of) {
            Some(socket) => Ok(Some(socket)),
            None => Err(Error::UnreadableTmuxVariable {
                value: variable.to_string_lossy().into_owned(),
            }),
        }
    }

    fn is_in(&self, socket: &str) -> bool {
        matches!(self.own_socket(), Ok(Some(own)) if same_file(own, socket))
    }

    fn program(&self) -> Result<PathBuf> {
        crate::path::find("tmux", self.path.as_deref()).ok_or_else(|| Error::ProgramMissing {
            program: "tmux".to_string(),
            fault: crate::path::fault("tmux"),
        })
    }

    /// Runs one tmux invocation on the server at `socket`: its output, or
    /// what went wrong.
    fn run<A: AsRef<OsStr>>(
        &self,
        socket: &str,
        arguments: impl IntoIterator<Item = A>,
    ) -> std::result::Result<String, String> {
        let program = self.program().map_err(|err| err.to_string())?;
        let mut command = Command::new(program);
        command
            .args(["-S", socket])
            .args(arguments)
            .stdin(Stdio::null())
            .env_remove("TMUX")
            .env_remove("TMUX_PANE");
        // tmux takes "the current session" and "this client" from the
        // caller's pane, which means nothing on another server.
        if self.is_in(socket) {
            command.envs(self.variable.as_ref().map(|value| ("TMUX", value)));
            command.envs(self.pane.as_ref().map(|value| ("TMUX_PANE", value)));
        }
        let output = command.output().map_err(|err| match err.kind() {
            ErrorKind::ArgumentListTooLong => TOO_LONG.to_string(),
            _ => format!("tmux could not be run: {err}"),
        })?;
        if output.status.success() {
            return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
        }
        let said = String::from_utf8_lossy(&output.stderr);
        Err(match said.trim() {
            "" => format!("tmux failed with {}", output.status),
            said => format!("tmux said: {said}"),
        })
    }

    /// The panes of the server at `socket`.
    fn rows(&self, socket: &str) -> std::result::Result<Vec<Row>, Unlisted> {
        reach(socket)?;
        match self.run(socket, ["list-panes", "-a", "-F", ROW_FORMAT]) {
            Ok(listing) => Ok(listing.lines().filter_map(Row::parse).collect()),
            // The server may have ended since it was reached.
            Err(reason) => Err(match reach(socket) {
                Err(Unlisted::Gone) => Unlisted::Gone,
                _ => Unlisted::Unknown(reason),
            }),
        }
    }

    /// The tmux session the caller is in, if its pane is one of `rows`, those
    /// of the server at `socket`. That pane can be in several as well, and
    /// tmux then says which of them was used last.
    fn callers_session<'r>(&self, socket: &str, rows: &'r [Row]) -> Option<&'r str> {
        let pane = self.pane.as_deref().filter(|_| self.is_in(socket))?;
        let ask = ["display-message", "-p", "-t"].map(OsStr::new);
        let answer = self
            .run(
                socket,
                ask.into_iter().chain([pane, OsStr::new("#{session_id}")]),
            )
            .ok()?;
        rows.iter()
            .find(|row| pane == OsStr::new(&row.pane) && row.session == answer.trim_end())
            .map(|row| row.session.as_str())
    }

    /// The panes of `session`'s server, or the error of a session that is not
    /// there to act on.
    fn rows_for(&self, session: Located<'_>, socket: &str) -> Result<Vec<Row>> {
        self.rows(socket).map_err(|unlisted| match unlisted {
            Unlisted::Gone => Error::SessionGone {
                id: session.id.to_string(),
            },
            Unlisted::Unknown(reason) => Error::SessionUnknown {
                id: session.id.to_string(),
                reason,
            },
        })
    }

    /// Ends whatever a failed launch of `id` left on the server at `socket`,
    /// and says whether nothing is left. Its window is tagged, or still has
    /// the id for its name.
    fn discard(&self, socket: &str, id: &str) -> bool {
        let left = || match self.rows(socket) {
            Ok(rows) => Some(
                rows.into_iter()
                    .filter(|row| row.is_tagged(id) || row.window_name == id)
                    .map(|row| row.pane)
                    .collect::<Vec<_>>(),
            ),
            Err(Unlisted::Gone) => Some(Vec::new()),
            Err(Unlisted::Unknown(_)) => None,
        };
        let Some(panes) = left() else { return false };
        for pane in &panes {
            // Whether it worked is what the second look says.
            let _ = self.run(socket, ["kill-pane", "-t", pane]);
        }
        panes.is_empty() || left().is_some_and(|panes| panes.is_empty())
    }
}

/// The socket of the server `session` is on.
fn socket_in(session: Located<'_>) -> Result<&str> {
    match session.handle {
        Handle::Tmux { socket } => Ok(socket),
        Handle::Background { .. } | Handle::Editor { .. } => Err(Error::SessionUnknown {
            id: session.id.to_string(),
            reason: foreign_handle(Tmux::NAME),
        }),
    }
}

/// What tmux says of a command that does not fit in one message, and what is
/// reported when the system refuses the arguments before tmux sees them.
const TOO_LONG: &str = "command too long";

impl Place for Tmux {
    fn name(&self) -> &str {
        Tmux::NAME
    }

    fn check(&self, agent: &dyn Agent, _id: &str) -> Result<Handle> {
        self.program()?;
        let socket = self.own_socket()?.ok_or_else(|| Error::OutsideTmux {
            agent: agent.name().to_string(),
            places: other_places(agent, Tmux::NAME),
        })?;
        Ok(Handle::Tmux {
            socket: socket.to_string(),
        })
    }

    fn start(
        &self,
        start: &Start<'_>,
        _listings: &Listings<'_>,
    ) -> std::result::Result<Started, StartError> {
        let open = || {
            let socket = socket_in(start.session)?;
            let arguments = launch_arguments(start, self.path.as_deref().unwrap_or_default())?;
            self.run(socket, arguments).map(drop).map_err(|reason| {
                if !self.discard(socket, start.session.id) {
                    return Error::StartFailed {
                        reason: format!(
                            "{reason}, and its window, called `{}` or `{}`, may still be open: \
                             close it",
                            start.window_name, start.session.id
                        ),
                    };
                }
                if reason.contains(TOO_LONG) {
                    Error::PromptTooLong { reason }
                } else {
                    Error::StartFailed { reason }
                }
            })
        };
        open().map_err(StartError::NotStarted)?;
        Ok(Started {
            handle: start.session.handle.clone(),
            state: State::Alive,
        })
    }

    fn states(&self, sessions: &[Located<'_>], _listings: &Listings<'_>) -> Vec<State> {
        let mut servers: Vec<(&str, std::result::Result<Vec<Row>, Unlisted>)> = Vec::new();
        sessions
            .iter()
            .map(|session| {
                let Handle::Tmux { socket } = session.handle else {
                    return State::Unknown(foreign_handle(Tmux::NAME));
                };
                let known = servers.iter().position(|(asked, _)| asked == socket);
                let index = known.unwrap_or_else(|| {
                    servers.push((socket, self.rows(socket)));
                    servers.len() - 1
                });
                match &servers[index].1 {
                    Ok(rows) if rows.iter().any(|row| row.holds(session.id)) => State::Alive,
                    Ok(_) | Err(Unlisted::Gone) => State::Gone,
                    Err(Unlisted::Unknown(reason)) => State::Unknown(reason.clone()),
                }
            })
            .collect()
    }

    fn focus(&self, session: Located<'_>) -> Result<Focused> {
        let socket = socket_in(session)?;
        let rows = self.rows_for(session, socket)?;
        // A window can be linked into several tmux sessions, and the caller's
        // own is then the one to select it in.
        let here = self.callers_session(socket, &rows);
        let row = rows
            .iter()
            .filter(|row| row.holds(session.id))
            .min_by_key(|row| Some(row.session.as_str()) != here)
            .ok_or_else(|| Error::SessionGone {
                id: session.id.to_string(),
            })?;
        let window = format!("{}:{}", row.session, row.window);
        self.run(
            socket,
            [
                "select-window",
                "-t",
                &window,
                ";",
                "select-pane",
                "-t",
                &row.pane,
            ],
        )
        .map_err(|reason| Error::FocusFailed {
            id: session.id.to_string(),
            reason,
        })?;
        if here.is_none_or(|here| here == row.session) {
            return Ok(Focused::default());
        }
        let message = self
            .run(socket, ["switch-client", "-t", &row.session])
            .err()
            .map(|reason| {
                format!(
                    "the session's window is selected, but it is in another tmux session, and \
                     this client could not be switched to that: {reason}"
                )
            });
        Ok(Focused {
            command: None,
            message,
        })
    }

    fn stop(&self, session: Located<'_>, _listings: &Listings<'_>) -> Result<Stopped> {
        let socket = socket_in(session)?;
        let rows = match self.rows_for(session, socket) {
            Ok(rows) => rows,
            Err(Error::SessionGone { .. }) => return Ok(Stopped::AlreadyEnded),
            Err(err) => return Err(err),
        };
        let Some(row) = rows.iter().find(|row| row.holds(session.id)) else {
            return Ok(Stopped::AlreadyEnded);
        };
        let killed = self.run(socket, ["kill-pane", "-t", &row.pane]);
        let deadline = Instant::now() + STOP_WAIT;
        loop {
            let reason = match self.rows(socket) {
                Err(Unlisted::Gone) => return Ok(Stopped::Ended),
                Ok(rows) if !rows.iter().any(|row| row.holds(session.id)) => {
                    return Ok(Stopped::Ended);
                }
                Ok(_) => "its pane is still there".to_string(),
                // A server that is ending with its last pane answers nothing
                // for a moment.
                Err(Unlisted::Unknown(reason)) => reason,
            };
            if Instant::now() >= deadline {
                return Err(Error::StopFailed {
                    id: session.id.to_string(),
                    reason: killed.err().unwrap_or(reason),
                });
            }
            std::thread::sleep(STOP_POLL);
        }
    }
}

/// The socket in a value of `TMUX`, `<socket>,<pid>,<session>`. The path may
/// hold commas, so the two last fields are cut off.
fn socket_of(variable: &str) -> Option<&str> {
    variable
        .rsplitn(3, ',')
        .nth(2)
        .filter(|socket| !socket.is_empty())
}

fn same_file(a: &str, b: &str) -> bool {
    a == b
        || matches!(
            (std::fs::canonicalize(a), std::fs::canonicalize(b)),
            (Ok(a), Ok(b)) if a == b
        )
}

/// Whether a server listens at `socket`. Only an answer that rules one out,
/// no such socket or nobody behind it, says that it is gone.
fn reach(socket: &str) -> std::result::Result<(), Unlisted> {
    match UnixStream::connect(socket) {
        Ok(_) => Ok(()),
        Err(err)
            if matches!(
                err.kind(),
                ErrorKind::NotFound | ErrorKind::ConnectionRefused
            ) =>
        {
            Err(Unlisted::Gone)
        }
        Err(err) => Err(Unlisted::Unknown(format!(
            "the tmux server at {socket} cannot be reached: {err}"
        ))),
    }
}

/// One pane, from a line of [`ROW_FORMAT`].
#[derive(Debug, PartialEq, Eq)]
struct Row {
    pane: String,
    dead: bool,
    pid: String,
    session: String,
    window: String,
    /// The two words of [`TAG`], when the pane has it.
    tag: Option<(String, String)>,
    window_name: String,
}

impl Row {
    fn parse(line: &str) -> Option<Row> {
        let mut words = line.splitn(6, ' ');
        let mut word = || words.next().map(str::to_string);
        let (pane, dead, pid, session, window) = (word()?, word()?, word()?, word()?, word()?);
        let (tag, window_name) = words.next()?.strip_prefix('[')?.split_once(']')?;
        Some(Row {
            pane,
            dead: dead == "1",
            pid,
            session,
            window,
            tag: tag
                .split_once(' ')
                .map(|(id, pid)| (id.to_string(), pid.to_string())),
            window_name: window_name.strip_prefix(' ')?.to_string(),
        })
    }

    fn is_tagged(&self, id: &str) -> bool {
        self.tag.as_ref().is_some_and(|(tagged, _)| tagged == id)
    }

    /// Whether the session `id` is running in this pane. A pane respawned
    /// with another program keeps its tag, but not its process.
    fn holds(&self, id: &str) -> bool {
        !self.dead
            && self
                .tag
                .as_ref()
                .is_some_and(|(tagged, pid)| tagged == id && *pid == self.pid)
    }
}

/// The arguments of the one invocation that opens a session's window, tags
/// its pane and gives it its name.
///
/// The window is opened under the session's id, so that the two commands
/// after it reach that window and no other. `PATH` is passed on because the
/// window otherwise has the server's.
fn launch_arguments(start: &Start<'_>, path: &OsStr) -> Result<Vec<OsString>> {
    // tmux runs a command of a single word through a shell.
    if start.arguments.is_empty() {
        return Err(Error::NoArguments);
    }
    let id = start.session.id;
    let window = format!(":={id}");
    let mut variable = OsString::from("PATH=");
    variable.push(path);

    let mut arguments: Vec<OsString> = ["new-window", "-d", "-n", id, "-c"]
        .map(OsString::from)
        .to_vec();
    arguments.push(word(literal(start.directory)));
    arguments.push("-e".into());
    arguments.push(word(variable));
    arguments.push("--".into());
    arguments.push(word(start.program));
    arguments.extend(start.arguments.iter().map(word));
    arguments.extend(
        [
            ";",
            "set-option",
            "-p",
            "-F",
            "-t",
            &window,
            TAG,
            &format!("{id} #{{pane_pid}}"),
            ";",
            "rename-window",
            "-t",
            &window,
            "--",
        ]
        .map(OsString::from),
    );
    arguments.push(word(literal(start.window_name)));
    Ok(arguments)
}

/// `argument` as tmux must be given it to read it unchanged: tmux takes a `;`
/// at the end of an argument for the end of a command, unless a `\` is before
/// it.
fn word(argument: impl AsRef<OsStr>) -> OsString {
    let mut bytes = argument.as_ref().as_bytes().to_vec();
    if bytes.last() == Some(&b';') {
        bytes.insert(bytes.len() - 1, b'\\');
    }
    OsString::from_vec(bytes)
}

/// `text` as a tmux format that expands to it, so that a directory called
/// `#(…)` runs nothing. A `#` is written `##`, except where a `[` follows the
/// run of `#` it is in: tmux keeps such a run as it is, for a style like
/// `#[bold]`, and would keep the doubled one too.
fn literal(text: &str) -> String {
    let mut format = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('#') {
        let (before, run) = rest.split_at(start);
        let after = run.trim_start_matches('#');
        let hashes = &run[..run.len() - after.len()];
        format.push_str(before);
        format.push_str(hashes);
        if !after.starts_with('[') {
            format.push_str(hashes);
        }
        rest = after;
    }
    format.push_str(rest);
    format
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixListener;
    use std::path::Path;

    fn tmux_handle(socket: &Path) -> Handle {
        Handle::Tmux {
            socket: socket.to_str().unwrap().to_string(),
        }
    }

    fn arguments_of(directory: &str, arguments: &[&str], window_name: &str) -> Result<Vec<String>> {
        let handle = tmux_handle(Path::new("/s"));
        let arguments: Vec<OsString> = arguments.iter().map(OsString::from).collect();
        let start = Start {
            session: Located {
                id: "the-id",
                handle: &handle,
                agent: None,
            },
            directory,
            program: Path::new("/bin/agent"),
            arguments: &arguments,
            window_name,
        };
        Ok(launch_arguments(&start, OsStr::new("/bin:/usr/bin"))?
            .into_iter()
            .map(|argument| argument.into_string().unwrap())
            .collect())
    }

    #[test]
    fn one_invocation_opens_tags_and_names_the_window() {
        assert_eq!(
            arguments_of("/work", &["--session-id", "the-id"], "Fixer").unwrap(),
            [
                "new-window",
                "-d",
                "-n",
                "the-id",
                "-c",
                "/work",
                "-e",
                "PATH=/bin:/usr/bin",
                "--",
                "/bin/agent",
                "--session-id",
                "the-id",
                ";",
                "set-option",
                "-p",
                "-F",
                "-t",
                ":=the-id",
                "@rdm_agent_session",
                "the-id #{pane_pid}",
                ";",
                "rename-window",
                "-t",
                ":=the-id",
                "--",
                "Fixer",
            ]
        );
    }

    #[test]
    fn a_program_without_arguments_is_refused() {
        assert!(matches!(
            arguments_of("/work", &[], "Fixer"),
            Err(Error::NoArguments)
        ));
    }

    #[test]
    fn a_semicolon_at_the_end_of_any_argument_is_kept_from_tmux() {
        for (given, passed) in [
            ("end;", "end\\;"),
            ("end\\;", "end\\\\;"),
            (";", "\\;"),
            (";;", ";\\;"),
            ("a;b", "a;b"),
        ] {
            let arguments = arguments_of("/work;", &["--", given], "name;").unwrap();
            assert_eq!(arguments[5], "/work\\;");
            assert_eq!(arguments[11], passed);
            assert_eq!(arguments.last().unwrap(), "name\\;");
        }
    }

    #[test]
    fn a_directory_and_a_name_are_no_tmux_formats() {
        for (given, passed) in [
            ("/w/#(touch x)", "/w/##(touch x)"),
            ("/w/#{pid}", "/w/##{pid}"),
            ("/w/a#", "/w/a##"),
            ("/w/a##b", "/w/a####b"),
            // tmux keeps every `#` that stands before a `[`.
            ("/w/a#[b", "/w/a#[b"),
            ("/w/a##[b", "/w/a##[b"),
            ("/w/#[#{pid}]", "/w/#[##{pid}]"),
        ] {
            let arguments = arguments_of(given, &["--", "#{pid}"], given).unwrap();
            assert_eq!(arguments[5], passed);
            assert_eq!(arguments[11], "#{pid}", "the prompt is no format");
            assert_eq!(arguments.last().unwrap(), passed);
        }
    }

    #[test]
    fn the_socket_is_all_but_the_last_two_fields() {
        assert_eq!(socket_of("/tmp/s,12,0"), Some("/tmp/s"));
        assert_eq!(socket_of("/tmp/a,b/s,12,0"), Some("/tmp/a,b/s"));
        assert_eq!(socket_of("/tmp/s"), None);
        assert_eq!(socket_of(",12,0"), None);
    }

    #[test]
    fn a_pane_holds_a_session_only_while_its_first_process_runs() {
        let listing = "%0 0 10 $0 @0 [] a [shell] window\n\
                       %1 0 11 $0 @1 [one 11] claude\n\
                       %2 0 12 $1 @2 [two 12] two words\n\
                       %3 0 99 $1 @3 [respawned 13] x\n\
                       %4 1 14 $1 @4 [dead 14] x\n";
        let rows: Vec<Row> = listing.lines().map(|l| Row::parse(l).unwrap()).collect();
        let holding = |id: &str| -> Vec<&str> {
            rows.iter()
                .filter(|row| row.holds(id))
                .map(|row| row.pane.as_str())
                .collect()
        };
        assert_eq!(holding("one"), ["%1"]);
        assert_eq!(holding("two"), ["%2"]);
        assert!(holding("respawned").is_empty() && rows[3].is_tagged("respawned"));
        assert!(holding("dead").is_empty());
        assert_eq!(rows[0].tag, None);
        assert_eq!(rows[0].window_name, "a [shell] window");
        assert_eq!(
            (rows[2].session.as_str(), rows[2].window.as_str()),
            ("$1", "@2")
        );
    }

    /// The state of a session on the server at `socket`, asked with `path` as
    /// `PATH`.
    fn state(socket: &Path, path: &Path) -> State {
        let environment = Environment {
            path: Some(path.into()),
            ..Environment::default()
        };
        let tmux = Tmux::new(&environment);
        let handle = tmux_handle(socket);
        let located = Located {
            id: "the-id",
            handle: &handle,
            agent: None,
        };
        tmux.states(&[located], &Listings::new(&environment))
            .remove(0)
    }

    #[test]
    fn a_session_is_gone_only_when_nobody_can_be_behind_its_socket() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("s");
        assert_eq!(state(&socket, dir.path()), State::Gone);

        // The file outlives the server that made it.
        drop(UnixListener::bind(&socket).unwrap());
        assert!(socket.exists());
        assert_eq!(state(&socket, dir.path()), State::Gone);
    }

    #[test]
    fn a_session_is_unknown_when_its_server_cannot_be_asked() {
        let unknown = |state: State| match state {
            State::Unknown(reason) => reason,
            other => panic!("{other:?}"),
        };
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("file");
        std::fs::write(&file, "").unwrap();
        let reason = unknown(state(&file.join("s"), dir.path()));
        assert!(reason.contains("cannot be reached"), "{reason}");

        let socket = dir.path().join("s");
        let _listener = UnixListener::bind(&socket).unwrap();
        let reason = unknown(state(&socket, dir.path()));
        assert!(reason.contains("`tmux` was not found"), "{reason}");

        let program = dir.path().join("tmux");
        std::fs::write(&program, "#!/bin/sh\necho broken >&2\nexit 1\n").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let reason = unknown(state(&socket, dir.path()));
        assert!(reason.contains("broken"), "{reason}");
    }

    #[test]
    fn a_handle_of_another_place_is_unknown_or_refused() {
        let environment = Environment::default();
        let (tmux, listings) = (Tmux::new(&environment), Listings::new(&environment));
        let handle = Handle::Background {
            id: Some("1".to_string()),
            listed: true,
            store: None,
        };
        let session = Located {
            id: "the-id",
            handle: &handle,
            agent: None,
        };
        assert!(tmux.states(&[session], &listings)[0].unknown().is_some());
        for err in [
            tmux.focus(session).unwrap_err(),
            tmux.stop(session, &listings).unwrap_err(),
        ] {
            assert!(matches!(err, Error::SessionUnknown { .. }), "{err}");
        }
    }

    #[test]
    fn a_launch_needs_tmux_and_a_tmux_window() {
        let dir = tempfile::tempdir().unwrap();
        let check = |variable: Option<&str>| {
            Tmux::new(&Environment {
                path: Some(dir.path().into()),
                tmux: variable.map(Into::into),
                ..Environment::default()
            })
            .check(&crate::agent::claude::Claude, "the-id")
        };
        assert!(matches!(
            check(Some("/s,1,0")),
            Err(Error::ProgramMissing { program, .. }) if program == "tmux"
        ));
        let program = dir.path().join("tmux");
        std::fs::write(&program, "").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        for outside in [None, Some("")] {
            assert!(matches!(
                check(outside),
                Err(Error::OutsideTmux { agent, places })
                    if agent == "claude" && places == ["background", "editor"]
            ));
        }
        assert!(matches!(
            check(Some("on")),
            Err(Error::UnreadableTmuxVariable { .. })
        ));
        assert_eq!(
            check(Some("/s,1,0")).unwrap(),
            Handle::Tmux {
                socket: "/s".to_string()
            }
        );
    }
}
