//! `rdm agent launch`, `list`, `focus` and `stop`, against a real tmux and a
//! stand-in for the agent.
//!
//! Every test has a tmux server of its own, on a socket inside its `TempDir`,
//! which it ends with that socket; none touches the machine's default server.
//! The stand-in `claude` records how it was started and then sleeps.
//!
//! Without a `tmux` on `PATH` a test that needs one prints a skip notice and
//! passes, unless `RDM_TMUX_REQUIRED` is set (CI), when it fails.

#[path = "common/sandbox.rs"]
mod sandbox;

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use sandbox::Sandbox;
use serde_json::{Value, json};
use tempfile::TempDir;

/// How long anything may take that a test waits for.
const DEADLINE: Duration = Duration::from_secs(30);

/// Waits until `probe` answers, for at most [`DEADLINE`].
fn wait_for<T>(what: &str, mut probe: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + DEADLINE;
    loop {
        if let Some(found) = probe() {
            return found;
        }
        assert!(Instant::now() < deadline, "gave up waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The machine's `tmux`, or `None` after a skip notice.
fn find_tmux() -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let found = std::env::split_paths(&path)
        .map(|dir| dir.join("tmux"))
        .find(|candidate| candidate.is_file());
    if found.is_none() {
        let required = std::env::var_os("RDM_TMUX_REQUIRED").is_some_and(|v| !v.is_empty());
        assert!(
            !required,
            "RDM_TMUX_REQUIRED is set but tmux is not on PATH"
        );
        eprintln!("SKIP cli_agent: tmux is not on PATH");
    }
    found
}

fn is_running(pid: &str) -> bool {
    let pid = rustix::process::Pid::from_raw(pid.trim().parse().unwrap()).unwrap();
    rustix::process::test_kill_process(pid).is_ok()
}

/// Writes the program `path`, a `/bin/sh` script.
fn write_script(path: &Path, body: &str) {
    std::fs::write(path, format!("#!/bin/sh\n{body}")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// A private tmux server, ended when dropped.
struct Server {
    tmux: PathBuf,
    socket: PathBuf,
    /// The file a directory's `#(...)` would create, as `$MARK` in the
    /// server's environment.
    mark: PathBuf,
}

impl Server {
    /// Starts a server on `socket` whose session `main` has one window,
    /// `operator`. Its `PATH` has nothing in it.
    fn start(tmux: &Path, socket: PathBuf) -> Server {
        let server = Server {
            tmux: tmux.to_path_buf(),
            mark: socket.with_extension("mark"),
            socket,
        };
        server.new_main_session();
        server
    }

    fn new_main_session(&self) {
        self.run(&[
            "new-session",
            "-d",
            "-s",
            "main",
            "-n",
            "operator",
            "-x",
            "80",
            "-y",
            "24",
            "--",
            "/bin/sleep",
            "1000",
        ]);
    }

    fn output(&self, args: &[&str]) -> Output {
        Command::new(&self.tmux)
            .env_clear()
            .env("PATH", "/nonexistent")
            .env("HOME", self.socket.parent().unwrap())
            .env("MARK", &self.mark)
            .args(["-f", "/dev/null", "-S"])
            .arg(&self.socket)
            .args(args)
            .stdin(Stdio::null())
            .output()
            .unwrap()
    }

    /// Runs one tmux command, which must succeed.
    fn run(&self, args: &[&str]) -> String {
        let out = self.output(args);
        assert!(out.status.success(), "tmux {args:?}: {}", text(&out.stderr));
        text(&out.stdout).trim_end().to_string()
    }

    /// The names of all windows, in order.
    fn windows(&self) -> Vec<String> {
        self.run(&["list-windows", "-a", "-F", "#{window_name}"])
            .lines()
            .map(str::to_string)
            .collect()
    }

    /// The window called `name`.
    fn window(&self, name: &str) -> String {
        self.run(&["list-windows", "-a", "-F", "#{window_id} #{window_name}"])
            .lines()
            .find_map(|line| {
                let (id, found) = line.split_once(' ')?;
                (found == name).then(|| id.to_string())
            })
            .unwrap_or_else(|| panic!("no window {name} in {:?}", self.windows()))
    }

    /// The name of the current window of the session `session`.
    fn current_window(&self, session: &str) -> String {
        self.run(&["display-message", "-p", "-t", session, "#{window_name}"])
    }

    /// Starts the session `other` with one window, `sleep`.
    fn new_other_session(&self) {
        self.run(&[
            "new-session",
            "-d",
            "-s",
            "other",
            "-x",
            "80",
            "-y",
            "24",
            "--",
            "/bin/sleep",
            "1000",
        ]);
    }

    /// `TMUX` and `TMUX_PANE` as a program in `session`'s pane has them.
    fn inside(&self, session: &str) -> [(&'static str, OsString); 2] {
        let format = "#{pid},0 #{pane_id}";
        let answer = self.run(&["display-message", "-p", "-t", session, format]);
        let (rest, pane) = answer.split_once(' ').unwrap();
        let mut variable = self.socket.clone().into_os_string();
        variable.push(format!(",{rest}"));
        [("TMUX", variable), ("TMUX_PANE", pane.into())]
    }

    /// Ends the server and waits until its process is gone.
    fn kill(&self) {
        let pid = self.run(&["display-message", "-p", "#{pid}"]);
        self.run(&["kill-server"]);
        wait_for("the server to end", || (!is_running(&pid)).then_some(()));
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        // It may have ended already.
        let _ = self.output(&["kill-server"]);
    }
}

/// How the stand-in was started.
struct Started {
    arguments: Vec<String>,
    directory: String,
    path: String,
    pid: String,
}

/// User directories, and a `bin` that is the whole `PATH` of the caller.
struct User {
    dir: TempDir,
    sandbox: Sandbox,
}

impl User {
    /// A `bin` with the stand-in `claude` and no `tmux`.
    fn new() -> User {
        let dir = TempDir::new().unwrap();
        let sandbox = Sandbox::new(dir.path()).unwrap();
        let user = User { dir, sandbox };
        std::fs::create_dir(user.bin()).unwrap();
        std::fs::create_dir(user.dir.path().join("work")).unwrap();
        let started = user.dir.path().join("started");
        write_script(
            &user.bin().join("claude"),
            &format!(
                "out='{}'/\"$2\"\n\
                 /bin/mkdir -p \"$out\"\n\
                 printf '%s\\0' \"$@\" >\"$out/arguments\"\n\
                 pwd -P >\"$out/directory\"\n\
                 printf '%s' \"$PATH\" >\"$out/path\"\n\
                 printf '%s' \"$$\" >\"$out/pid.new\"\n\
                 /bin/mv \"$out/pid.new\" \"$out/pid\"\n\
                 exec /bin/sleep 1000\n",
                started.display()
            ),
        );
        user
    }

    fn bin(&self) -> PathBuf {
        self.dir.path().join("bin")
    }

    /// The directory the tests launch in unless they need another.
    fn work(&self) -> String {
        self.directory("work")
    }

    /// The canonical path of `name` in the fixture's directory.
    fn directory(&self, name: &str) -> String {
        let path = self.dir.path().canonicalize().unwrap().join(name);
        path.to_str().unwrap().to_string()
    }

    /// `rdm agent <args>`, from outside tmux.
    fn agent(&self, args: &[&str]) -> Command {
        let mut command = self.sandbox.rdm();
        command
            .env("PATH", self.bin())
            .env_remove("TMUX")
            .env_remove("TMUX_PANE")
            .current_dir(self.dir.path())
            .stdin(Stdio::null())
            .arg("agent")
            .args(args);
        command
    }

    /// The files of the recorded sessions.
    fn records(&self) -> Vec<PathBuf> {
        let Ok(entries) = std::fs::read_dir(self.sandbox.xdg_state.join("rdm/agents")) else {
            return Vec::new();
        };
        entries
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|e| e == "json"))
            .collect()
    }

    /// How the stand-in that has `id` was started, once it was.
    fn started(&self, id: &str) -> Started {
        let dir = self.dir.path().join("started").join(id);
        let read = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap();
        let pid = wait_for("the agent to start", || {
            std::fs::read_to_string(dir.join("pid")).ok()
        });
        let arguments = read("arguments");
        Started {
            arguments: arguments
                .strip_suffix('\0')
                .unwrap()
                .split('\0')
                .map(str::to_string)
                .collect(),
            directory: read("directory").trim_end_matches('\n').to_string(),
            path: read("path"),
            pid,
        }
    }
}

/// Runs `command`, which must succeed, and reads its JSON.
fn json_of(mut command: Command) -> Value {
    let out = command.args(["--format", "json"]).output().unwrap();
    assert!(out.status.success(), "{command:?}: {}", text(&out.stderr));
    serde_json::from_slice(&out.stdout).unwrap()
}

/// Runs `command`, which must fail, and returns what it says.
fn refusal_of(mut command: Command) -> String {
    let out = command.output().unwrap();
    let said = text(&out.stderr);
    assert!(!out.status.success(), "{command:?}: {}", text(&out.stdout));
    assert!(!said.trim().is_empty(), "{command:?} failed without a word");
    said
}

/// A user inside the session `main` of a private tmux server.
struct Fixture {
    // Dropped before the directory its socket is in.
    server: Server,
    user: User,
}

impl Fixture {
    /// `None`, after a skip notice, on a machine without tmux.
    fn new() -> Option<Fixture> {
        let tmux = find_tmux()?;
        let user = User::new();
        symlink(&tmux, user.bin().join("tmux")).unwrap();
        let server = Server::start(&tmux, user.dir.path().join("s"));
        Some(Fixture { server, user })
    }

    /// `rdm agent <args>`, from the operator's window.
    fn agent(&self, args: &[&str]) -> Command {
        let mut command = self.user.agent(args);
        command.envs(self.server.inside("main"));
        command
    }

    /// `rdm agent launch` of `prompt` in the work directory.
    fn launch_command(&self, prompt: &str, more: &[&str]) -> Command {
        let work = self.user.work();
        let mut command = self.agent(&["launch", "--dir", &work, "--prompt", prompt]);
        command.args(more);
        command
    }

    /// Launches a session and returns it.
    fn launch(&self, more: &[&str]) -> Value {
        let launched = json_of(self.launch_command("fix it", more));
        assert_eq!(launched["started"], true, "{launched}");
        launched["session"].clone()
    }

    /// The sessions `rdm agent list` gives, asked outside tmux.
    fn list(&self) -> Vec<Value> {
        let listed = json_of(self.user.agent(&["list"]));
        listed["sessions"].as_array().unwrap().clone()
    }

    /// The state of the session `id` in [`Fixture::list`].
    fn state(&self, id: &str) -> String {
        let sessions = self.list();
        let session = sessions.iter().find(|session| session["id"] == id);
        let session = session.unwrap_or_else(|| panic!("{id} is not in {sessions:?}"));
        session["state"].as_str().unwrap().to_string()
    }

    /// Asserts that a refused launch opened no window and left no record.
    fn assert_nothing_started(&self) {
        assert_eq!(self.server.windows(), ["operator"]);
        assert_eq!(self.user.records(), Vec::<PathBuf>::new());
    }
}

fn id_of(session: &Value) -> &str {
    session["id"].as_str().unwrap()
}

#[test]
fn launch_opens_a_window_in_the_directory_with_the_prompt_unchanged() {
    let Some(fx) = Fixture::new() else { return };
    let prompt = "say \"it's\"\n\n\t$HOME `id` #{pid} \\ é %s;";
    let launched = json_of(fx.launch_command(prompt, &[]));
    assert_eq!(launched["started"], true);
    let session = &launched["session"];
    assert_eq!(session["state"], "alive");
    assert_eq!(session["directory"], fx.user.work());

    let started = fx.user.started(id_of(session));
    assert_eq!(
        started.arguments,
        ["--session-id", id_of(session), "--", prompt]
    );
    assert_eq!(started.directory, fx.user.work());
    assert_eq!(Path::new(&started.path), fx.user.bin());
    assert_eq!(fx.server.windows(), ["operator", "claude"]);
    assert_eq!(fx.server.current_window("main"), "operator");
}

#[test]
fn launch_passes_name_model_and_permission_mode_when_given() {
    let Some(fx) = Fixture::new() else { return };
    let session = fx.launch(&[
        "--name",
        "The fixer",
        "--model",
        "opus",
        "--permission-mode",
        "plan",
    ]);
    assert_eq!(
        fx.user.started(id_of(&session)).arguments,
        [
            "--session-id",
            id_of(&session),
            "--name",
            "The fixer",
            "--model",
            "opus",
            "--permission-mode",
            "plan",
            "--",
            "fix it",
        ]
    );
    assert_eq!(fx.server.windows(), ["operator", "The fixer"]);

    let said = refusal_of(fx.launch_command("fix it", &["--permission-mode", "yolo"]));
    assert!(said.contains("acceptEdits"), "{said}");
    assert_eq!(fx.server.windows().len(), 2);
}

#[test]
fn launch_takes_a_prompt_that_begins_with_a_dash() {
    let Some(fx) = Fixture::new() else { return };
    let launched = json_of(fx.launch_command("--help me with this", &[]));
    let started = fx.user.started(id_of(&launched["session"]));
    assert_eq!(started.arguments[2..], ["--", "--help me with this"]);
}

#[test]
fn launch_in_a_directory_named_like_a_tmux_format_runs_nothing() {
    let Some(fx) = Fixture::new() else { return };
    for name in [
        "a#(: >$MARK)b",
        "a#{pid}b",
        "a#[b",
        "a##[b",
        "a##b",
        "a#",
        "a;",
    ] {
        let directory = fx.user.directory(name);
        std::fs::create_dir(&directory).unwrap();
        // tmux 3.4 puts a `\` before the `$` of a variable in any window's name.
        let window = &name.replace('$', "");
        let launch = [
            "launch", "--prompt", "fix it", "--name", window, "--dir", name,
        ];
        let launched = json_of(fx.agent(&launch));
        let started = fx.user.started(id_of(&launched["session"]));
        assert_eq!(started.directory, directory);
        assert_eq!(fx.server.windows().last().unwrap(), window);
    }
    assert!(!fx.server.mark.exists(), "a directory's name was run");
}

#[test]
fn launch_with_a_live_label_returns_that_session() {
    let Some(fx) = Fixture::new() else { return };
    let first = fx.launch(&["--label", "fix"]);
    let again = json_of(fx.launch_command("something else", &["--label", "fix"]));
    assert_eq!(again, json!({ "session": first, "started": false }));

    let work = fx.user.work();
    let outside = [
        "launch", "--dir", &work, "--prompt", "x y", "--label", "fix",
    ];
    let again = json_of(fx.user.agent(&outside));
    assert_eq!(again, json!({ "session": first, "started": false }));
    assert_eq!(fx.server.windows().len(), 2);

    fx.launch(&["--label", "other"]);
    assert_eq!(fx.server.windows().len(), 3);
}

#[test]
fn launches_at_once_with_one_label_start_one_session() {
    let Some(fx) = Fixture::new() else { return };
    let running: Vec<_> = (0..4)
        .map(|_| {
            fx.launch_command("fix it", &["--label", "fix", "--format", "json"])
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap()
        })
        .collect();
    let answers: Vec<Value> = running
        .into_iter()
        .map(|child| {
            let out = child.wait_with_output().unwrap();
            assert!(out.status.success(), "{}", text(&out.stderr));
            serde_json::from_slice(&out.stdout).unwrap()
        })
        .collect();
    let started = answers.iter().filter(|a| a["started"] == true).count();
    let ids: BTreeSet<&str> = answers.iter().map(|a| id_of(&a["session"])).collect();
    assert_eq!((started, ids.len()), (1, 1), "{answers:?}");
    assert_eq!(fx.server.windows().len(), 2);
}

#[test]
fn launch_replaces_a_session_that_is_gone_under_its_label() {
    let Some(fx) = Fixture::new() else { return };
    let first = fx.launch(&["--label", "fix"]);
    let window = fx.server.window("claude");
    fx.server.run(&["kill-window", "-t", &window]);
    let second = fx.launch(&["--label", "fix"]);
    assert_ne!(first["id"], second["id"]);
    assert_eq!(fx.list(), [second]);
}

#[test]
fn list_reports_every_field_and_a_closed_window_as_gone() {
    let Some(fx) = Fixture::new() else { return };
    assert_eq!(fx.list(), Vec::<Value>::new());
    assert!(
        !fx.user.sandbox.xdg_state.join("rdm/agents").exists(),
        "a list writes nothing"
    );

    let first = fx.launch(&["--name", "Fixer", "--label", "fix"]);
    let second = fx.launch(&[]);
    let started_at = |session: &Value| {
        let given = session["started_at"].as_str().unwrap();
        given.parse::<jiff::Timestamp>().unwrap()
    };
    let expected = |session: &Value, name: Value, label: Value, state: &str| {
        json!({
            "id": session["id"], "agent": "claude", "place": "tmux",
            "directory": fx.user.work(), "name": name, "label": label, "state": state,
            "started_at": session["started_at"],
        })
    };
    let listed = fx.list();
    assert_eq!(
        listed,
        [
            expected(&first, json!("Fixer"), json!("fix"), "alive"),
            expected(&second, Value::Null, Value::Null, "alive"),
        ]
    );
    assert!(started_at(&listed[0]) <= started_at(&listed[1]));
    assert!(started_at(&listed[1]) <= jiff::Timestamp::now());
    // The stand-in was given that id, so it is the agent's own.
    fx.user.started(id_of(&second));

    let window = fx.server.window("Fixer");
    fx.server.run(&["kill-window", "-t", &window]);
    assert_eq!(
        fx.list(),
        [
            expected(&first, json!("Fixer"), json!("fix"), "gone"),
            expected(&second, Value::Null, Value::Null, "alive"),
        ]
    );
}

#[test]
fn a_restarted_server_or_a_respawned_pane_is_gone() {
    let Some(fx) = Fixture::new() else { return };
    let first = fx.launch(&[]);
    fx.server.kill();
    assert_eq!(fx.state(id_of(&first)), "gone");
    fx.server.new_main_session();
    fx.server.run(&[
        "new-window",
        "-d",
        "-n",
        "claude",
        "--",
        "/bin/sleep",
        "1000",
    ]);
    assert_eq!(fx.state(id_of(&first)), "gone");

    let second = fx.launch(&["--name", "Fixer"]);
    assert_eq!(fx.state(id_of(&second)), "alive");
    let window = fx.server.window("Fixer");
    fx.server.run(&[
        "respawn-pane",
        "-k",
        "-t",
        &window,
        "--",
        "/bin/sleep",
        "1000",
    ]);
    assert_eq!(fx.state(id_of(&second)), "gone");
    let said = refusal_of(fx.agent(&["focus", "Fixer"]));
    let remedy = format!("rdm agent stop {}", id_of(&second));
    assert!(said.contains(&remedy), "{said}");
}

#[test]
fn focus_selects_the_window() {
    let Some(fx) = Fixture::new() else { return };
    let first = fx.launch(&["--name", "One"]);
    fx.launch(&["--name", "Two", "--label", "second"]);
    assert_eq!(fx.server.current_window("main"), "operator");
    // Focus goes to the agent's pane, not to one split off beside it.
    let window = fx.server.window("One");
    fx.server
        .run(&["split-window", "-t", &window, "--", "/bin/sleep", "1000"]);

    assert_eq!(json_of(fx.agent(&["focus", id_of(&first)])), first);
    assert_eq!(fx.server.current_window("main"), "One");
    let shown = ["display-message", "-p", "-t", "main", "#{pane_pid}"];
    assert_eq!(fx.server.run(&shown), fx.user.started(id_of(&first)).pid);
    json_of(fx.agent(&["focus", "second"]));
    assert_eq!(fx.server.current_window("main"), "Two");
    json_of(fx.user.agent(&["focus", "One"]));
    assert_eq!(fx.server.current_window("main"), "One");

    // A caller whose pane is gone is in no session, and has no client.
    let mut command = fx.agent(&["focus", "Two"]);
    let out = command.env("TMUX_PANE", "%999").output().unwrap();
    assert_eq!(text(&out.stderr), "");
    assert_eq!(fx.server.current_window("main"), "Two");

    let said = refusal_of(fx.agent(&["focus", "Three"]));
    assert!(said.contains("Three"), "{said}");
}

#[test]
fn focus_brings_a_client_of_another_session_along() {
    let Some(fx) = Fixture::new() else { return };
    fx.launch(&["--name", "Fixer"]);
    fx.server.new_other_session();
    let focus = || {
        let mut command = fx.user.agent(&["focus", "Fixer"]);
        command.envs(fx.server.inside("other"));
        let out = command.output().unwrap();
        assert!(out.status.success(), "{}", text(&out.stderr));
        assert_eq!(fx.server.current_window("main"), "Fixer");
        text(&out.stderr)
    };
    // Nobody looks at the server, so there is no client to bring along.
    assert!(focus().contains("another tmux session"));

    // A client needs a terminal: a pane of a second private server is one.
    let screen = Server::start(&fx.server.tmux, fx.user.dir.path().join("screen"));
    screen.run(&[
        "new-window",
        "-d",
        "--",
        "/usr/bin/env",
        "-u",
        "TMUX",
        "TERM=screen",
        fx.server.tmux.to_str().unwrap(),
        "-S",
        fx.server.socket.to_str().unwrap(),
        "attach-session",
        "-t",
        "other",
    ]);
    let clients = || fx.server.run(&["list-clients", "-F", "#{client_session}"]);
    wait_for("the client", || (clients() == "other").then_some(()));
    assert_eq!(focus(), "");
    assert_eq!(clients(), "main");
}

/// tmux lists the windows of `main` first, so the caller's own session is not
/// the first one that has the agent's window.
#[test]
fn focus_selects_a_window_of_several_sessions_in_the_callers() {
    let linked = |server: &Server| {
        server.new_other_session();
        server.run(&["link-window", "-d", "-s", "main:Fixer", "-t", "other:"]);
    };
    // The caller's own window is in both sessions too.
    let grouped = |server: &Server| {
        server.run(&["new-session", "-d", "-s", "other", "-t", "main"]);
        server.run(&["select-window", "-t", "other:operator"]);
    };
    for share in [&linked as &dyn Fn(&Server), &grouped] {
        let Some(fx) = Fixture::new() else { return };
        fx.launch(&["--name", "Fixer"]);
        share(&fx.server);
        assert_ne!(fx.server.current_window("other"), "Fixer");

        let mut command = fx.user.agent(&["focus", "Fixer"]);
        command.envs(fx.server.inside("other"));
        let out = command.output().unwrap();
        assert!(out.status.success(), "{}", text(&out.stderr));
        assert_eq!(fx.server.current_window("other"), "Fixer");
        assert_eq!(fx.server.current_window("main"), "operator");
        // It is the caller's session, so there is no client to bring along.
        assert_eq!(text(&out.stderr), "");
    }
}

/// Every server numbers its panes from `%0`, so the caller's pane has the id
/// of one on the session's server, in another tmux session than the agent's.
#[test]
fn a_caller_on_another_server_is_not_taken_for_a_pane_of_this_one() {
    let Some(fx) = Fixture::new() else { return };
    fx.server.new_other_session();
    let mut launch = fx.launch_command("fix it", &["--name", "Fixer"]);
    launch.envs(fx.server.inside("other"));
    let session = json_of(launch)["session"].clone();
    let elsewhere = Server::start(&fx.server.tmux, fx.user.dir.path().join("elsewhere"));
    let caller = elsewhere.inside("main");
    assert_eq!(caller[1], fx.server.inside("main")[1]);

    // tmux reads the two variables itself, so they must not reach it.
    let program = fx.user.bin().join("tmux");
    let seen = fx.user.dir.path().join("seen");
    std::fs::remove_file(&program).unwrap();
    write_script(
        &program,
        &format!(
            "echo \"$TMUX$TMUX_PANE\" >>'{}'\n\
             exec '{}' \"$@\"\n",
            seen.display(),
            fx.server.tmux.display()
        ),
    );
    let agent = |args: &[&str]| {
        let mut command = fx.user.agent(args);
        command.envs(caller.clone());
        command
    };

    let out = agent(&["focus", "Fixer"]).output().unwrap();
    assert_eq!(text(&out.stderr), "");
    assert!(out.status.success());
    assert_eq!(fx.server.current_window("other"), "Fixer");
    assert_eq!(fx.server.current_window("main"), "operator");
    assert_eq!(json_of(agent(&["list"]))["sessions"], json!([session]));
    assert_eq!(json_of(agent(&["stop", "Fixer"]))["stopped"], true);
    assert_eq!(fx.list(), Vec::<Value>::new());
    assert_eq!(elsewhere.windows(), ["operator"]);

    let seen = std::fs::read_to_string(&seen).unwrap();
    assert!(!seen.is_empty() && seen.trim().is_empty(), "{seen}");
}

#[test]
fn stop_ends_the_session_and_leaves_its_directory() {
    let Some(fx) = Fixture::new() else { return };
    let kept = Path::new(&fx.user.work()).join("kept");
    std::fs::write(&kept, "x").unwrap();
    let first = fx.launch(&["--name", "One"]);
    let second = fx.launch(&["--name", "Two"]);
    let pid = fx.user.started(id_of(&first)).pid;
    assert!(is_running(&pid));
    let window = fx.server.window("One");
    let split = fx.server.run(&[
        "split-window",
        "-t",
        &window,
        "-P",
        "-F",
        "#{pane_id}",
        "--",
        "/bin/sleep",
        "1000",
    ]);

    let mut expected = first.clone();
    expected["state"] = json!("gone");
    expected["stopped"] = json!(true);
    assert_eq!(json_of(fx.user.agent(&["stop", "One"])), expected);
    wait_for("the agent to end", || (!is_running(&pid)).then_some(()));
    assert_eq!(std::fs::read_to_string(&kept).unwrap(), "x");
    assert_eq!(
        fx.server
            .run(&["list-panes", "-t", &window, "-F", "#{pane_id}"]),
        split
    );
    assert_eq!(fx.list(), std::slice::from_ref(&second));

    // One that has ended is only forgotten.
    let window = fx.server.window("Two");
    fx.server.run(&["kill-window", "-t", &window]);
    assert_eq!(
        json_of(fx.user.agent(&["stop", id_of(&second)]))["stopped"],
        false
    );
    assert_eq!(fx.list(), Vec::<Value>::new());
}

/// Waits as long as `stop` does for a pane to go.
#[test]
fn stop_keeps_the_record_of_a_session_that_does_not_end() {
    let Some(fx) = Fixture::new() else { return };
    let session = fx.launch(&["--name", "Fixer"]);
    let pid = fx.user.started(id_of(&session)).pid;
    let program = fx.user.bin().join("tmux");
    std::fs::remove_file(&program).unwrap();
    write_script(
        &program,
        &format!(
            "[ \"$3\" = kill-pane ] || exec '{}' \"$@\"\n\
             echo 'it broke' >&2\n\
             exit 1\n",
            fx.server.tmux.display()
        ),
    );
    let said = refusal_of(fx.agent(&["stop", "Fixer"]));
    assert!(said.contains(id_of(&session)), "{said}");
    assert!(said.contains("it broke"), "{said}");
    assert!(is_running(&pid));
    assert_eq!(fx.list(), std::slice::from_ref(&session));

    // So it can be stopped when tmux works again.
    std::fs::remove_file(&program).unwrap();
    symlink(&fx.server.tmux, &program).unwrap();
    assert_eq!(json_of(fx.agent(&["stop", "Fixer"]))["stopped"], true);
    assert_eq!(fx.list(), Vec::<Value>::new());
}

#[test]
fn stop_refuses_a_session_it_did_not_start() {
    let Some(fx) = Fixture::new() else { return };
    let claude = fx.user.bin().join("claude");
    let window = fx.server.run(&[
        "new-window",
        "-d",
        "-n",
        "mine",
        "-P",
        "-F",
        "#{window_id}",
        "--",
        claude.to_str().unwrap(),
        "--session-id",
        "by-hand",
    ]);
    let pid = fx.user.started("by-hand").pid;
    for selector in ["mine", "by-hand", &window] {
        let said = refusal_of(fx.agent(&["stop", selector]));
        assert!(said.contains("rdm agent launch"), "{said}");
        assert!(said.contains(selector), "{said}");
    }
    assert!(is_running(&pid));
    assert_eq!(fx.server.windows(), ["operator", "mine"]);
}

#[test]
fn launch_without_tmux_names_it() {
    let user = User::new();
    let mut command = user.agent(&["launch", "--dir", "work", "--prompt", "fix it"]);
    command.env("TMUX", user.dir.path().join("s,1,0"));
    let said = refusal_of(command);
    assert!(said.contains("`tmux` was not found on PATH"), "{said}");
    assert_eq!(user.records(), Vec::<PathBuf>::new());
}

#[test]
fn launch_outside_tmux_is_refused() {
    let user = User::new();
    let called = user.dir.path().join("called");
    write_script(
        &user.bin().join("tmux"),
        &format!(": >'{}'\n", called.display()),
    );
    let said = refusal_of(user.agent(&["launch", "--dir", "work", "--prompt", "fix it"]));
    assert!(said.contains("tmux window"), "{said}");
    assert!(!called.exists(), "tmux was run");
    assert_eq!(user.records(), Vec::<PathBuf>::new());
}

#[test]
fn launch_without_the_agent_names_it() {
    let Some(fx) = Fixture::new() else { return };
    std::fs::remove_file(fx.user.bin().join("claude")).unwrap();
    let said = refusal_of(fx.launch_command("fix it", &[]));
    assert!(said.contains("`claude` was not found on PATH"), "{said}");
    fx.assert_nothing_started();
}

#[test]
fn launch_with_a_missing_directory_is_refused() {
    let Some(fx) = Fixture::new() else { return };
    let launch = ["launch", "--prompt", "fix it", "--dir", "nowhere"];
    let said = refusal_of(fx.agent(&launch));
    assert!(said.contains("nowhere"), "{said}");
    fx.assert_nothing_started();
}

/// tmux would open the window in the server's home directory and say nothing.
#[test]
fn launch_in_a_directory_that_cannot_be_entered_is_refused() {
    let Some(fx) = Fixture::new() else { return };
    if rustix::process::geteuid().is_root() {
        eprintln!("SKIP: root may enter every directory");
        return;
    }
    let locked = fx.user.directory("locked");
    std::fs::create_dir(&locked).unwrap();
    let mode = |bits| {
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(bits)).unwrap();
    };
    // The second can be listed, but not entered.
    for bits in [0o000, 0o600] {
        mode(bits);
        let launch = ["launch", "--prompt", "fix it", "--dir", "locked"];
        let said = refusal_of(fx.agent(&launch));
        mode(0o700);
        assert!(said.contains("`locked`"), "{said}");
        assert!(said.contains("cannot be entered"), "{said}");
        fx.assert_nothing_started();
    }
}

#[test]
fn launch_with_too_long_a_prompt_is_refused() {
    let Some(fx) = Fixture::new() else { return };
    let said = refusal_of(fx.launch_command(&"word ".repeat(5_000), &[]));
    assert!(said.contains("too long") && said.contains("file"), "{said}");
    fx.assert_nothing_started();
}

#[test]
fn launch_that_fails_after_its_window_opened_leaves_nothing() {
    let Some(fx) = Fixture::new() else { return };
    let real = fx.server.tmux.display();
    let program = fx.user.bin().join("tmux");
    // Of the launch's commands, separated by `;`: only the first, then all.
    let only_the_first = "n=0\n\
         for a in \"$@\"; do [ \"$a\" = ';' ] && break; n=$((n + 1)); done\n\
         for a in \"$@\"; do\n\
         shift; [ \"$n\" -gt 0 ] && set -- \"$@\" \"$a\"; n=$((n - 1))\n\
         done\n";
    for cut in [only_the_first, ""] {
        std::fs::remove_file(&program).unwrap();
        let opened = fx.user.dir.path().join("opened");
        write_script(
            &program,
            &format!(
                "[ \"$3\" = new-window ] || exec '{real}' \"$@\"\n\
                 {cut}'{real}' \"$@\" && '{real}' -S \"$2\" list-windows >'{}'\n\
                 echo 'it broke' >&2\n\
                 exit 1\n",
                opened.display()
            ),
        );
        let said = refusal_of(fx.launch_command("fix it", &["--name", "Fixer"]));
        assert!(said.contains("it broke"), "{said}");
        assert!(!said.contains("still be open"), "{said}");
        let opened = std::fs::read_to_string(&opened).unwrap();
        assert_eq!(opened.lines().count(), 2, "{opened}");
        assert_eq!(opened.contains("Fixer"), cut.is_empty(), "{opened}");
        fx.assert_nothing_started();
    }
}

/// The record is gone then, so the message is all that tells of the window.
#[test]
fn launch_that_cannot_close_the_window_it_opened_says_so() {
    let Some(fx) = Fixture::new() else { return };
    let real = fx.server.tmux.display();
    let program = fx.user.bin().join("tmux");
    // The window cannot be closed, or nobody can say whether it is.
    for (broken, name) in [("kill-pane", "First"), ("list-panes", "Second")] {
        std::fs::remove_file(&program).unwrap();
        write_script(
            &program,
            &format!(
                "case \"$3\" in\n\
                 new-window) '{real}' \"$@\" ;;\n\
                 {broken}) ;;\n\
                 *) exec '{real}' \"$@\" ;;\n\
                 esac\n\
                 echo 'it broke' >&2\n\
                 exit 1\n"
            ),
        );
        let said = refusal_of(fx.launch_command("fix it", &["--name", name]));
        assert!(said.contains("it broke"), "{said}");
        assert!(said.contains("still be open"), "{said}");
        assert!(said.contains(&format!("`{name}`")), "{said}");
        assert_eq!(fx.server.windows().last().unwrap(), name);
        assert_eq!(fx.user.records(), Vec::<PathBuf>::new());
    }
}

#[test]
fn a_session_is_unknown_while_tmux_cannot_be_asked() {
    let Some(fx) = Fixture::new() else { return };
    let session = fx.launch(&["--label", "fix"]);
    let program = fx.user.bin().join("tmux");
    std::fs::remove_file(&program).unwrap();

    let out = fx.agent(&["list", "--format", "json"]).output().unwrap();
    let listed: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(listed["sessions"][0]["state"], "unknown");
    let warning = text(&out.stderr);
    assert!(warning.contains("`tmux` was not found"), "{warning}");
    for refused in [
        fx.agent(&["focus", "fix"]),
        fx.agent(&["stop", "fix"]),
        fx.launch_command("fix it", &["--label", "fix"]),
    ] {
        let said = refusal_of(refused);
        assert!(said.contains(id_of(&session)), "{said}");
    }

    symlink(&fx.server.tmux, &program).unwrap();
    assert_eq!(fx.list(), [session]);
    assert_eq!(fx.server.windows().len(), 2);
}
