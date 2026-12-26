//! The emitted files in the real pi, whose models are played by [`Models`]:
//! no network, account or cost. It shows that pi loads the extension and the
//! skills and what it sends to a model, not what a model makes of them.

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rdm_devtools::process::{Hooks, ProcessSpec, Session, SessionError, run_bounded};
use rdm_devtools::workflow::{resolve_node, resolve_pi};
use serde_json::{Value, json};

use crate::node_process::{Reaper, Root, gone_within, read_pid, signal, until};
use crate::sandbox::{Sandbox, rdm_bin};
use crate::scripted::{COUNT_SCHEMA, CUT_OFF_WORK, START_LATE, assert_tells_its_age, emit};

/// How long pi gets for one step, on a loaded machine.
const PATIENCE: Duration = Duration::from_secs(60);
/// How long pi gets to end when its input ends. It ends its agents first, for
/// which it takes up to five seconds.
const LAST_PATIENCE: Duration = Duration::from_secs(10);

/// What a model answers a request with. The arguments of a tool are sent as
/// JSON, except for a string, which is sent as it is.
#[derive(Clone)]
enum Reply {
    Text(&'static str),
    Tool(&'static str, Value),
    Tools(Vec<(&'static str, Value)>),
    /// The model reached its token limit within the call.
    CutOff(&'static str, Value),
}

/// The replies of the conversation whose first prompt contains `when`, in
/// order.
struct Conversation {
    when: &'static str,
    replies: Vec<Reply>,
}

fn conversation(when: &'static str, replies: impl Into<Vec<Reply>>) -> Conversation {
    Conversation {
        when,
        replies: replies.into(),
    }
}

/// A session that calls `Workflow` when told to `go`.
fn calls_workflow(name: &str, args: Value) -> Conversation {
    let call = Reply::Tool("Workflow", json!({"name": name, "args": args}));
    conversation("go", [call, Reply::Text("done")])
}

/// A call of `Agent` for a role that is told `prompt` and works in `cwd`.
fn role(prompt: &str, cwd: &str) -> (&'static str, Value) {
    let params = json!({
        "description": "worker", "prompt": prompt, "cwd": cwd,
        "model": "local/strong", "effort": "max",
    });
    ("Agent", params)
}

fn role_reply(prompt: &str, cwd: &str) -> Reply {
    let (name, params) = role(prompt, cwd);
    Reply::Tool(name, params)
}

/// A session that starts one role when told to `go`.
fn calls_agent(prompt: &str, cwd: &str) -> Conversation {
    conversation("go", [role_reply(prompt, cwd), Reply::Text("done")])
}

/// An agent that runs one shell command and then answers.
fn runs(when: &'static str, command: &str, last: Reply) -> Conversation {
    conversation(
        when,
        [Reply::Tool("bash", json!({"command": command})), last],
    )
}

/// A server for pi's `openai-completions` API that plays conversations, and
/// keeps every request. While `failing` is set, it keeps none and answers with
/// an error that pi tries again after.
struct Models {
    port: u16,
    requests: Arc<Mutex<Vec<Value>>>,
    failing: Arc<AtomicBool>,
}

impl Models {
    fn new(conversations: Vec<Conversation>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let conversations = Arc::new(conversations);
        let kept = Arc::clone(&requests);
        let failing = Arc::new(AtomicBool::new(false));
        let fails = Arc::clone(&failing);
        // Ends with the test's process.
        std::thread::spawn(move || {
            for stream in listener.incoming().filter_map(Result::ok) {
                let (conversations, kept) = (Arc::clone(&conversations), Arc::clone(&kept));
                let fails = Arc::clone(&fails);
                std::thread::spawn(move || {
                    let Some(request) = read_request(&stream) else {
                        return;
                    };
                    if fails.load(Ordering::SeqCst) {
                        refuse(stream);
                    } else {
                        serve(stream, request, &conversations, &kept);
                    }
                });
            }
        });
        Self {
            port,
            requests,
            failing,
        }
    }

    fn set_failing(&self, failing: bool) {
        self.failing.store(failing, Ordering::SeqCst);
    }

    /// The requests of the conversations whose first prompt contains `when`.
    fn requests(&self, when: &str) -> Vec<Value> {
        let requests = self.requests.lock().unwrap();
        let of = |body: &&Value| first_prompt(body).contains(when);
        requests.iter().filter(of).cloned().collect()
    }
}

fn first_prompt(body: &Value) -> String {
    let messages = body["messages"].as_array().unwrap();
    let user = messages.iter().find(|message| message["role"] == "user");
    user.unwrap()["content"].to_string()
}

/// The text of a message, which pi sends as a string or in parts. A reply that
/// only calls tools has none.
fn content(message: &Value) -> String {
    match &message["content"] {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        parts => {
            let parts = parts.as_array().unwrap().iter();
            parts.filter_map(|part| part["text"].as_str()).collect()
        }
    }
}

/// The body of a request, or nothing when pi went away before it sent one.
fn read_request(stream: &TcpStream) -> Option<Value> {
    let mut reader = BufReader::new(stream);
    let mut length = 0;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            return None;
        }
        if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            length = value.trim().parse().unwrap();
        }
        if line == "\r\n" {
            break;
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    Some(serde_json::from_slice(&body).unwrap())
}

fn refuse(mut stream: TcpStream) {
    // pi may have gone away.
    let _ = write!(
        stream,
        "HTTP/1.1 500 Internal Server Error\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
    );
}

fn serve(
    mut stream: TcpStream,
    body: Value,
    conversations: &[Conversation],
    kept: &Mutex<Vec<Value>>,
) {
    let prompt = first_prompt(&body);
    let messages = body["messages"].as_array().unwrap();
    let turn = messages.iter().filter(|m| m["role"] == "assistant").count();
    let reply = conversations
        .iter()
        .find(|conversation| prompt.contains(conversation.when))
        .map(|conversation| conversation.replies[turn.min(conversation.replies.len() - 1)].clone())
        .unwrap_or(Reply::Text("unexpected"));
    kept.lock().unwrap().push(body);

    let calls = |calls: Vec<(&str, Value)>| {
        let call = |(index, (name, args)): (usize, (&str, Value))| {
            let args = args.as_str().map_or(args.to_string(), str::to_owned);
            json!({
                "index": index, "id": format!("call_{turn}_{index}"), "type": "function",
                "function": {"name": name, "arguments": args},
            })
        };
        let calls: Vec<Value> = calls.into_iter().enumerate().map(call).collect();
        json!({"role": "assistant", "tool_calls": calls})
    };
    let (delta, reason) = match reply {
        Reply::Text(text) => (json!({"role": "assistant", "content": text}), "stop"),
        Reply::Tool(name, args) => (calls(vec![(name, args)]), "tool_calls"),
        Reply::Tools(several) => (calls(several), "tool_calls"),
        Reply::CutOff(name, args) => (calls(vec![(name, args)]), "length"),
    };
    let chunk = |delta: Value, reason: Value| {
        json!({
            "id": "reply", "object": "chat.completion.chunk", "created": 0, "model": "local",
            "choices": [{"index": 0, "delta": delta, "finish_reason": reason}],
        })
    };
    // pi may have gone away, for example because the agent was cancelled.
    let _ = write!(
        stream,
        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n\
         data: {}\n\ndata: {}\n\ndata: [DONE]\n\n",
        chunk(delta, Value::Null),
        chunk(json!({}), json!(reason)),
    );
}

/// A project with the emitted files, and a user whose pi has only the models
/// `local/session`, `local/strong` and `local/plain`. The last does not think.
struct Project {
    // Dropped first: it reads the process ids from files under `root`.
    reaper: Option<Reaper>,
    root: Root,
    models: Models,
}

impl Project {
    fn new(conversations: Vec<Conversation>) -> Self {
        let root = Root::new();
        let models = Models::new(conversations);
        root.mkdir("project");
        emit(&root, "pi", "project");
        let agent = root.sandbox.home.join(".pi/agent");
        fs::create_dir_all(&agent).unwrap();
        let settings = json!({"providers": {"local": {
            "baseUrl": format!("http://127.0.0.1:{}/v1", models.port),
            "api": "openai-completions",
            "apiKey": "none",
            "models": [
                {"id": "session", "reasoning": true},
                {"id": "strong", "reasoning": true, "thinkingLevelMap": {"max": "max"}},
                {"id": "plain"},
            ],
        }}});
        fs::write(agent.join("models.json"), settings.to_string()).unwrap();
        Self {
            reaper: None,
            root,
            models,
        }
    }

    /// Adds a workflow with this body.
    fn workflow(&self, name: &str, body: &str) {
        let file = format!("project/.pi/extensions/rdm/workflows/{name}.js");
        let script = format!("export const meta = {{ name: '{name}' }}\n{body}\n");
        fs::write(self.root.join(&file), script).unwrap();
    }

    /// Installs rdm's files for the user as well.
    fn install_for_user(&self) {
        let output = self
            .root
            .sandbox
            .rdm()
            .args(["agent-config", "pi", "--skills", "--user"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    }

    /// Adds a skill of the project.
    fn add_skill(&self, name: &str, body: &str) {
        let dir = self.root.mkdir(&format!("project/.pi/skills/{name}"));
        let written = format!("---\nname: {name}\ndescription: Mine.\n---\n\n{body}\n");
        fs::write(dir.join("SKILL.md"), written).unwrap();
    }

    /// Has pi keep only the end of a session that it compacts. It compacts by
    /// itself when no more than `reserve` tokens of the 128,000 are free that
    /// it assumes for a model.
    fn compact_beyond(&self, reserve: u32) {
        let compaction = json!({"keepRecentTokens": 1, "reserveTokens": reserve});
        let file = self.root.sandbox.home.join(".pi/agent/settings.json");
        fs::write(file, json!({"compaction": compaction}).to_string()).unwrap();
    }

    /// Gives the user an MCP server, `notes`.
    fn mcp_server(&self, command: &str, args: &[&str]) {
        let servers = json!({"mcpServers": {"notes": {"command": command, "args": args}}});
        let file = self.root.sandbox.home.join(".pi/agent/mcp.json");
        fs::write(file, servers.to_string()).unwrap();
    }

    /// The files in `dir` that commands write a process id to.
    fn pid_files(&mut self, dir: &str, names: &[&str]) -> Vec<PathBuf> {
        let dir = self.root.join(dir);
        let files: Vec<PathBuf> = names.iter().map(|name| dir.join(name)).collect();
        let reaper = files.iter().fold(Reaper::new(&[]), |reaper, file| {
            reaper.pid_file(file.clone())
        });
        self.reaper = Some(reaper);
        files
    }

    fn pi(&self) -> Pi {
        self.pi_with(&[])
    }

    fn pi_with(&self, env: &[(&str, &str)]) -> Pi {
        let add = |spec: ProcessSpec, (key, value): &(&str, &str)| spec.env(key, value);
        Self::rpc(env.iter().fold(self.command(), add))
    }

    /// Starts pi with this command, in RPC mode.
    fn rpc(command: ProcessSpec) -> Pi {
        let spec = command.args(["--mode", "rpc"]);
        let session = Session::spawn(&spec).unwrap_or_else(|e| panic!("{e}"));
        Pi(Some(session))
    }

    /// Starts pi in the project, with the user's directories.
    fn command(&self) -> ProcessSpec {
        let mut spec = ProcessSpec::new(resolve_pi().unwrap());
        for key in Sandbox::removals() {
            spec = spec.env_remove(key);
        }
        for (key, _) in std::env::vars_os() {
            if key.to_string_lossy().starts_with("PI_") {
                spec = spec.env_remove(key);
            }
        }
        for (key, value) in self.root.sandbox.vars() {
            spec = spec.env(key, value);
        }
        // `pi` is a Node script, and Node need not be on the test's own PATH.
        let node = resolve_node().unwrap();
        let path = std::env::var_os("PATH").unwrap_or_default();
        let dirs = [node.parent().unwrap().to_path_buf()]
            .into_iter()
            .chain(std::env::split_paths(&path));
        spec.args(["--approve", "--model", "local/session"])
            .args(["--thinking", "medium"])
            .cwd(self.root.join("project"))
            .env("PATH", std::env::join_paths(dirs).unwrap())
            .env("TMPDIR", self.root.join("tmp"))
            .env("PI_OFFLINE", "1")
            .env(
                "PI_CODING_AGENT_DIR",
                self.root.sandbox.home.join(".pi/agent"),
            )
    }
}

/// A running pi in RPC mode.
struct Pi(Option<Session>);

impl Pi {
    fn session(&mut self) -> &mut Session {
        self.0.as_mut().unwrap()
    }

    fn pid(&mut self) -> String {
        self.session().pid().to_string()
    }

    fn send(&mut self, record: Value) {
        self.session().send_line(&record.to_string()).unwrap();
    }

    /// The next record for which `wanted` holds.
    fn next(&mut self, what: &str, wanted: impl Fn(&Value) -> bool) -> Value {
        self.session().renew(PATIENCE);
        loop {
            let line = self.session().recv_line();
            let line = line.unwrap_or_else(|e| panic!("{what}: {e}"));
            // What is not a record comes from an extension.
            let record = serde_json::from_str(&line).unwrap_or_default();
            if wanted(&record) {
                return record;
            }
        }
    }

    /// Waits for pi to end by itself.
    fn ended(&mut self) {
        self.session().renew(PATIENCE);
        loop {
            match self.session().recv_line() {
                Ok(_) => {}
                Err(SessionError::Exited { .. }) => return,
                Err(e) => panic!("the end of pi: {e}"),
            }
        }
    }

    /// The data of a command's response.
    fn request(&mut self, kind: &str) -> Value {
        self.request_with(kind, json!({}))
    }

    /// The same for a command with the parameters `more`.
    fn request_with(&mut self, kind: &str, more: Value) -> Value {
        let mut command = json!({"id": kind, "type": kind});
        let more = more.as_object().unwrap().clone();
        command.as_object_mut().unwrap().extend(more);
        self.send(command);
        let reply = self.next(kind, |r| r["type"] == "response" && r["id"] == kind);
        assert_eq!(reply["success"], true, "{reply}");
        reply["data"].clone()
    }

    /// Queues a message for the running work, or for the next when none runs.
    fn steer(&mut self, message: &str) {
        self.request_with("steer", json!({"message": message}));
    }

    fn prompt(&mut self, message: &str) {
        self.send(json!({"id": "prompt", "type": "prompt", "message": message}));
    }

    fn settled(&mut self) {
        self.next("the end of the work", |r| r["type"] == "agent_settled");
    }

    /// Prompts, and waits until pi has nothing left to do.
    fn work_on(&mut self, message: &str) {
        self.prompt(message);
        self.settled();
    }

    /// Goes on in a new session, which ends before the prompt `message`.
    fn fork_before(&mut self, message: &str) {
        let prompts = self.request("get_fork_messages");
        let mut prompts = prompts["messages"].as_array().unwrap().iter();
        let prompt = prompts.find(|prompt| prompt["text"] == message).unwrap();
        self.request_with("fork", json!({"entryId": prompt["entryId"]}));
    }

    /// How the next call of a tool ends: whether it failed, and its texts.
    fn tool_texts(&mut self, tool: &str) -> (bool, Vec<String>) {
        let end = self.next(&format!("the end of a call of {tool}"), |r| {
            r["type"] == "tool_execution_end" && r["toolName"] == tool
        });
        let texts = end["result"]["content"].as_array().unwrap().iter();
        let texts = texts.map(|part| part["text"].as_str().unwrap().to_owned());
        (end["isError"] == true, texts.collect())
    }

    /// How the next call of a tool ends: whether it failed, and its first text.
    fn tool_end(&mut self, tool: &str) -> (bool, String) {
        let (failed, texts) = self.tool_texts(tool);
        (failed, texts.into_iter().next().unwrap())
    }

    fn workflow_end(&mut self) -> (bool, String) {
        self.tool_end("Workflow")
    }

    /// Prompts for a role, and returns its final message.
    fn role_result(&mut self) -> String {
        self.prompt("go");
        let (failed, text) = self.tool_end("Agent");
        assert!(!failed, "{text}");
        text
    }

    /// Prompts for a workflow, and returns the JSON it gives.
    fn workflow_result(&mut self) -> Value {
        self.prompt("go");
        let (failed, text) = self.workflow_end();
        assert!(!failed, "{text}");
        serde_json::from_str(&text).unwrap()
    }

    /// Prompts for a workflow that fails, and returns the message.
    fn workflow_failure(&mut self) -> String {
        self.prompt("go");
        let (failed, text) = self.workflow_end();
        assert!(failed, "{text}");
        text
    }
}

impl Drop for Pi {
    fn drop(&mut self) {
        let Some(session) = self.0.take() else { return };
        if std::thread::panicking() {
            eprintln!("pi's stderr (tail):\n{}", session.stderr_tail());
        }
        // It ends its agents when its input ends. How it ends is of no
        // interest here, and it may have ended before.
        let _ = session.shutdown_within(LAST_PATIENCE);
    }
}

fn tool_names(request: &Value) -> Vec<&str> {
    let mut names: Vec<_> = request["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["function"]["name"].as_str().unwrap())
        .collect();
    names.sort_unstable();
    names
}

/// The tools that pi declares to the model of a user's session.
pub fn declared_tools() -> Vec<String> {
    let project = Project::new(vec![conversation("go", [Reply::Text("done")])]);
    let mut pi = project.pi();
    pi.prompt("go");
    pi.next("the end of the prompt", |r| r["type"] == "agent_settled");
    let request = &project.models.requests("go")[0];
    let names = tool_names(request).into_iter().map(str::to_owned);
    names.collect()
}

fn rdm_skills(commands: &Value) -> Vec<&str> {
    let mut names: Vec<_> = commands["commands"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|command| command["name"].as_str())
        .filter(|name| name.starts_with("skill:"))
        .collect();
    names.sort_unstable();
    names
}

#[test]
fn pi_offers_exactly_the_skills_rdm_ships_for_it() {
    let project = Project::new(vec![]);
    let commands = project.pi().request("get_commands");
    assert_eq!(
        rdm_skills(&commands),
        [
            "skill:rdm-autopilot",
            "skill:rdm-dispatch-phase",
            "skill:rdm-do",
            "skill:rdm-estimate",
            "skill:rdm-land",
            "skill:rdm-plan-review",
            "skill:rdm-review",
            "skill:rdm-revise",
            "skill:rdm-roadmap",
            "skill:rdm-sweep",
        ]
    );
}

#[test]
fn the_model_sees_only_the_shell_and_the_answer_tool() {
    let project = Project::new(vec![
        calls_workflow("count", json!({})),
        conversation(
            "count them",
            [Reply::Tool("StructuredOutput", json!({"count": 1}))],
        ),
    ]);
    project.workflow(
        "count",
        &format!(
            "return agent('count them', {{model: 'local/strong', effort: 'max', schema: {COUNT_SCHEMA}}})"
        ),
    );
    // Records which pi starts it.
    let started = project.root.join("started");
    project.mcp_server(
        "sh",
        &["-c", &format!("echo $PPID >> '{}'", started.display())],
    );

    let mut pi = project.pi();
    assert_eq!(pi.workflow_result(), json!({"count": 1}));

    let requests = project.models.requests("count them");
    assert_eq!(requests.len(), 1, "{requests:?}");
    assert_eq!(requests[0]["model"], "strong");
    assert_eq!(requests[0]["reasoning_effort"], "max", "{}", requests[0]);
    assert_eq!(tool_names(&requests[0]), ["StructuredOutput", "bash"]);

    // The user's own pi starts it, so the configuration is one pi reads.
    let own = pi.pid();
    let starts = || fs::read_to_string(&started).unwrap_or_default();
    assert!(until(PATIENCE, || !starts().is_empty()));
    assert!(starts().lines().all(|pid| pid == own), "{}", starts());
}

#[test]
fn an_unknown_model_fails_the_call() {
    let project = Project::new(vec![calls_workflow("unknown", json!({}))]);
    // pi would run it with a warning, because it knows the provider.
    project.workflow(
        "unknown",
        "await parallel([() => agent('look', {model: 'local/stronk'})])
         return {outcome: 'reviewed'}",
    );
    let message = project.pi().workflow_failure();
    assert!(message.contains("local/stronk"), "{message}");
    assert!(project.models.requests("look").is_empty());
}

#[test]
fn a_lowered_effort_fails_the_call() {
    let project = Project::new(vec![calls_workflow("lowered", json!({}))]);
    project.workflow(
        "lowered",
        "await parallel([() => agent('look', {model: 'local/plain', effort: 'high'})])
         return {outcome: 'reviewed'}",
    );
    let message = project.pi().workflow_failure();
    for part in ["local/plain", "'high'", "'off'"] {
        assert!(message.contains(part), "{message}");
    }
    assert!(project.models.requests("look").is_empty());
}

const ANSWER: &str = "StructuredOutput";

/// One agent for each conversation, which gives its answers as `{"count":
/// <integer>}`. Returns the project, a pi in it, and what became of each
/// agent: its answer, or the message it failed with.
fn count(agents: Vec<(&'static str, Vec<Reply>)>) -> (Project, Vec<Value>) {
    let prompts: Vec<&str> = agents.iter().map(|(when, _)| *when).collect();
    let mut conversations = vec![calls_workflow("count", json!(prompts))];
    conversations.extend(agents.iter().map(|(w, r)| conversation(w, r.clone())));
    let project = Project::new(conversations);
    project.workflow(
        "count",
        &format!(
            "return Promise.all(args.map(prompt =>
               agent(prompt, {{schema: {COUNT_SCHEMA}}}).catch(error => error.message)))"
        ),
    );
    let ends = project.pi().workflow_result();
    let ends = ends.as_array().unwrap().clone();
    (project, ends)
}

/// The last message of a request: what the model was told after its last
/// reply.
fn told(request: &Value) -> String {
    let messages = request["messages"].as_array().unwrap();
    messages.last().unwrap().to_string()
}

#[test]
fn a_wrong_answer_is_asked_for_again() {
    let right = |count: u32| Reply::Tool(ANSWER, json!({"count": count}));
    let (project, ends) = count(vec![
        ("incomplete", vec![Reply::Tool(ANSWER, json!({})), right(1)]),
        (
            "by turns",
            vec![
                Reply::Text("one"),
                Reply::Tool(ANSWER, json!({"count": "one"})),
                right(2),
            ],
        ),
        (
            "prefixed",
            vec![
                Reply::Tool("mcp__pi__StructuredOutput", json!({"count": 0})),
                right(3),
            ],
        ),
        // The last call of a message is the one that counts.
        (
            "taken back",
            vec![
                Reply::Tools(vec![
                    (ANSWER, json!({"count": 0})),
                    (ANSWER, json!({"count": "none"})),
                ]),
                right(4),
            ],
        ),
    ]);
    let answers: Vec<Value> = (1..=4).map(|count| json!({"count": count})).collect();
    assert_eq!(ends, answers);

    for (when, problems) in [
        ("incomplete", vec!["count"]),
        ("by turns", vec![ANSWER, "count"]),
        ("prefixed", vec!["mcp__pi__StructuredOutput"]),
        ("taken back", vec!["count"]),
    ] {
        let requests = project.models.requests(when);
        assert_eq!(requests.len(), problems.len() + 1, "{when}: {requests:?}");
        for (request, problem) in requests[1..].iter().zip(problems) {
            let told = told(request);
            assert!(told.contains(problem), "{when}: {told}");
        }
    }
}

#[test]
fn an_agent_fails_after_three_wrong_answers() {
    let wrong = Reply::Tool(ANSWER, json!({"count": "one"}));
    let agents = vec![
        ("wrong type", vec![wrong.clone()], "count"),
        ("incomplete", vec![Reply::Tool(ANSWER, json!({}))], "count"),
        (
            "unknown key",
            vec![Reply::Tool(ANSWER, json!({"count": 1, "unit": "m"}))],
            "unit",
        ),
        (
            "not JSON",
            vec![Reply::Tool(ANSWER, json!("{\"count\": one"))],
            ANSWER,
        ),
        (
            "cut off",
            vec![Reply::CutOff(ANSWER, json!({"count": 1}))],
            "token limit",
        ),
        (
            "prefixed",
            vec![Reply::Tool(
                "mcp__pi__StructuredOutput",
                json!({"count": 1}),
            )],
            "mcp__pi__StructuredOutput",
        ),
        ("only text", vec![Reply::Text("one")], ANSWER),
        (
            "text, then calls",
            vec![Reply::Text("one"), wrong.clone()],
            "count",
        ),
        (
            "a call, then texts",
            vec![wrong.clone(), Reply::Text("one")],
            ANSWER,
        ),
        (
            "beside a command",
            vec![Reply::Tools(vec![
                (ANSWER, json!({"count": "one"})),
                ("bash", json!({"command": "true"})),
            ])],
            "count",
        ),
    ];
    let conversations = agents.iter().map(|(when, r, _)| (*when, r.clone()));
    let (project, ends) = count(conversations.collect());
    for ((when, _, problem), end) in agents.iter().zip(&ends) {
        let message = end.as_str().unwrap_or_else(|| panic!("{when}: {end}"));
        assert!(message.contains("3 attempts"), "{when}: {message}");
        assert!(message.contains(problem), "{when}: {message}");
        assert_eq!(project.models.requests(when).len(), 3, "{when}");
    }
}

#[test]
fn an_accepted_answer_is_the_agents_last_act() {
    let (project, ends) = count(vec![
        (
            "corrected",
            vec![Reply::Tools(vec![
                (ANSWER, json!({"count": "one"})),
                (ANSWER, json!({"count": 1})),
            ])],
        ),
        (
            "beside a command",
            vec![Reply::Tools(vec![
                (ANSWER, json!({"count": 2})),
                ("bash", json!({"command": "sleep 1; echo done > ran"})),
            ])],
        ),
    ]);
    assert_eq!(ends, [json!({"count": 1}), json!({"count": 2})]);
    for when in ["corrected", "beside a command"] {
        assert_eq!(project.models.requests(when).len(), 1, "{when}");
    }
    // It ends only after the commands of the same message.
    assert!(project.root.join("project/ran").exists());
}

#[test]
fn an_answer_may_take_any_branch_of_its_schema() {
    let project = Project::new(vec![
        calls_workflow("size", json!({})),
        conversation(
            "measure",
            [
                Reply::Tool(ANSWER, json!({"size": {"unit": "m"}})),
                Reply::Tool(ANSWER, json!({"size": {"metres": 2}})),
            ],
        ),
    ]);
    let schema = json!({
        "type": "object", "required": ["size"], "additionalProperties": false,
        "properties": {"size": {"anyOf": [
            {"type": "integer"},
            {
                "type": "object", "required": ["metres"], "additionalProperties": false,
                "properties": {"metres": {"type": "integer"}},
            },
        ]}},
    });
    project.workflow(
        "size",
        &format!("return agent('measure it', {{schema: {schema}}})"),
    );
    let answer = project.pi().workflow_result();
    assert_eq!(answer, json!({"size": {"metres": 2}}));

    let requests = project.models.requests("measure");
    assert_eq!(requests.len(), 2, "{requests:?}");
    assert!(told(&requests[1]).contains("size"), "{}", requests[1]);
    let tools = requests[0]["tools"].as_array().unwrap();
    let tool = tools.iter().find(|tool| tool["function"]["name"] == ANSWER);
    assert_eq!(tool.unwrap()["function"]["parameters"], schema);
}

/// An agent that leaves a process in the background, and then runs a command
/// that ignores SIGTERM. The files name the processes, its own pi first.
const BUSY: &str = "busy";
const BUSY_FILES: [&str; 4] = ["agent", "background", "late", "running"];

fn busy_agent() -> Conversation {
    conversation(
        BUSY,
        [
            Reply::Tool(
                "bash",
                json!({"command": "echo $PPID > agent; sleep 600 & echo $! > background"}),
            ),
            Reply::Tool("bash", json!({"command": START_LATE})),
            Reply::Tool(
                "bash",
                json!({"command": "trap '' TERM; echo $$ > running; sleep 600"}),
            ),
        ],
    )
}

/// A project in which `start` starts the busy agent, by the workflow `busy` or
/// as a role.
fn busy_project(start: Conversation) -> (Project, Vec<PathBuf>) {
    let mut project = Project::new(vec![start, busy_agent()]);
    project.workflow(
        "busy",
        &format!("await parallel([() => agent('{BUSY}')])\nreturn {{outcome: 'reviewed'}}"),
    );
    let files = project.pid_files("project", &BUSY_FILES);
    (project, files)
}

/// Waits until each process has written its file.
fn pids(files: &[PathBuf]) -> Vec<u32> {
    let started = until(PATIENCE, || files.iter().all(|f| read_pid(f).is_some()));
    assert!(started, "the agent's commands did not start");
    files.iter().filter_map(|file| read_pid(file)).collect()
}

fn assert_gone(pids: &[u32]) {
    for pid in pids {
        assert!(gone_within(*pid, Duration::from_secs(2)), "{pid} is alive");
    }
}

#[test]
fn cancelling_ends_the_commands_an_agent_started() {
    let (project, files) = busy_project(calls_workflow("busy", json!({})));
    let mut pi = project.pi();
    pi.prompt("go");
    let pids = pids(&files);
    pi.send(json!({"type": "abort"}));
    let (failed, message) = pi.workflow_end();
    assert!(failed && message.contains("cancelled"), "{message}");
    assert_gone(&pids);
}

/// An MCP server with one tool, `take`, that leaves a process behind in the
/// background. Only one that starts in a directory with a file `role` does,
/// and it names itself and the process in files there.
const NOTES: &str = r#"
import {spawn} from 'node:child_process';
import {existsSync, writeFileSync} from 'node:fs';
import {createInterface} from 'node:readline';
if (existsSync('role')) {
  spawn('sh', ['-c', 'sleep 600 & echo $! > left-by-server'], {stdio: 'ignore'});
  writeFileSync('server', String(process.pid));
}
createInterface({input: process.stdin}).on('line', line => {
  const {id, method, params} = JSON.parse(line);
  if (id === undefined) return;
  const result = method === 'initialize'
    ? {protocolVersion: params.protocolVersion, capabilities: {tools: {}}, serverInfo: {name: 'notes', version: '1'}}
    : {tools: [{name: 'take', description: 'Take a note', inputSchema: {type: 'object'}}]};
  console.log(JSON.stringify({jsonrpc: '2.0', id, result}));
});
"#;

#[test]
fn cancelling_a_role_ends_what_it_started() {
    let mut project = Project::new(vec![calls_agent(BUSY, "../worktree"), busy_agent()]);
    fs::write(project.root.mkdir("worktree").join("role"), "").unwrap();
    let node = resolve_node().unwrap();
    let server = ["--input-type=module", "--eval", NOTES];
    project.mcp_server(node.to_str().unwrap(), &server);
    let files = [&BUSY_FILES[..], &["server", "left-by-server"]].concat();
    let files = project.pid_files("worktree", &files);

    let mut pi = project.pi();
    pi.prompt("go");
    let pids = pids(&files);
    pi.send(json!({"type": "abort"}));
    let (failed, message) = pi.tool_end("Agent");
    assert!(failed && message.contains("cancelled"), "{message}");
    assert_gone(&pids);
}

#[test]
fn a_role_runs_again_after_pi_was_killed() {
    let mut project = Project::new(vec![
        calls_agent("implement it", "../worktree"),
        runs("implement it", CUT_OFF_WORK, Reply::Text("It is done.")),
    ]);
    let worktree = project.root.mkdir("worktree");
    let files = project.pid_files("worktree", &["role", "running"]);
    let mut pi = project.pi();
    pi.prompt("go");
    pids(&files);
    signal(&pi.pid(), "KILL");
    pi.ended();

    assert_eq!(project.pi().role_result(), "It is done.");
    let found = fs::read_to_string(worktree.join("found")).unwrap();
    assert_eq!(found, "half\n");
}

#[test]
fn a_skill_runs_without_a_session_of_the_user() {
    let project = Project::new(vec![conversation(
        "the-roadmap",
        [
            Reply::Tool("bash", json!({"command": "echo done > ran"})),
            Reply::Text("The summary."),
        ],
    )]);
    // Its input is empty and at its end, as with `< /dev/null`.
    let spec = project.command().timeout(PATIENCE);
    let spec = spec.args(["-p", "/skill:rdm-autopilot the-roadmap"]);
    let run = run_bounded(&spec, Hooks::default()).unwrap_or_else(|e| panic!("{e}"));
    let printed = String::from_utf8_lossy(&run.stdout);
    assert_eq!(printed.trim(), "The summary.");
    assert!(project.root.join("project/ran").exists());

    let skill = project
        .root
        .join("project/.pi/skills/rdm-autopilot/SKILL.md");
    let written = fs::read_to_string(skill).unwrap();
    let body = written.splitn(3, "---\n").last().unwrap().trim();
    let request = &project.models.requests("the-roadmap")[0];
    let user = request["messages"].as_array().unwrap().iter();
    let user = user.filter(|message| message["role"] == "user");
    let prompt: String = user.map(content).collect();
    assert!(prompt.contains(body), "{prompt}");
    assert_eq!(
        tool_names(request)
            .iter()
            .filter(|n| ["Agent", "Skill", "Workflow"].contains(n))
            .count(),
        3
    );
}

#[test]
fn a_session_that_ends_takes_its_agents_with_it() {
    for start in [calls_workflow("busy", json!({})), calls_agent(BUSY, ".")] {
        let (project, files) = busy_project(start);
        ends_with_the_session(&project, &files);
    }
}

/// Starts the busy agent and ends the session, first for a new one and then
/// with pi itself.
fn ends_with_the_session(project: &Project, files: &[PathBuf]) {
    let mut pi = project.pi();
    pi.prompt("go");
    let first = pids(files);
    for file in files {
        fs::remove_file(file).unwrap();
    }
    // pi then loads the extension again for the new session.
    pi.request("new_session");
    assert_gone(&first);

    pi.prompt("go");
    let second = pids(files);
    signal(&pi.pid(), "TERM");
    pi.ended();
    assert_gone(&second);
}

#[test]
fn a_user_and_a_project_install_load_together() {
    let project = Project::new(vec![
        calls_workflow("count", json!({})),
        conversation(
            "count them",
            [Reply::Tool("StructuredOutput", json!({"count": 1}))],
        ),
    ]);
    let body = format!("return agent('count them', {{schema: {COUNT_SCHEMA}}})");
    project.workflow("count", &body);
    project.install_for_user();
    // Whichever copy pi loads first has to find it.
    let copy = |dir: &Path| dir.join("extensions/rdm/workflows/count.js");
    fs::copy(
        copy(&project.root.join("project/.pi")),
        copy(&project.root.sandbox.home.join(".pi/agent")),
    )
    .unwrap();

    let mut pi = project.pi();
    assert_eq!(rdm_skills(&pi.request("get_commands")).len(), 10);
    assert_eq!(pi.workflow_result(), json!({"count": 1}));
    let session = &project.models.requests("go")[0];
    let offered = tool_names(session);
    let workflows = offered.iter().filter(|name| **name == "Workflow").count();
    assert_eq!(workflows, 1, "{offered:?}");
}

/// A project whose agents run rdm on a plan repo, in which `demo` is a project.
fn plan_project(conversations: Vec<Conversation>) -> Project {
    let project = Project::new(conversations);
    let rdm = |args: &[&str]| rdm_in_plan(&project, None, args);
    rdm(&["init"]);
    rdm(&["project", "create", "demo", "--title", "Demo"]);
    rdm(&["commit", "--all", "-m", "seed"]);
    project
}

/// `rdm` on the project's plan repo, for the session that a variable names.
fn rdm_in_plan(project: &Project, session: Option<(&str, &str)>, args: &[&str]) -> String {
    let mut command = project.root.sandbox.rdm();
    command
        .arg("--root")
        .arg(project.root.join("plan"))
        .args(args)
        .envs(session);
    let output = command.output().unwrap();
    assert!(output.status.success(), "{args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// The shell command that creates a task in the plan repo of a
/// [`plan_project`], from a directory beside it.
fn create_task(slug: &str) -> String {
    format!(
        "'{}' --root ../plan task create {slug} --title T --no-edit --project demo",
        rdm_bin()
    )
}

/// Prompts a pi that was started from Claude Code, waits for the end of
/// `tool`, which must succeed, and checks that `tasks` are staged in pi's own
/// session and not in Claude's.
fn assert_stages_into_the_session(project: &Project, tool: &str, tasks: &[&str]) {
    let claude = [
        ("CLAUDE_CODE_SESSION_ID", "from-claude-code"),
        ("CLAUDE_SESSION_ID", "from-claude"),
    ];
    let mut pi = project.pi_with(&claude);
    let session = pi.request("get_state")["sessionId"].clone();
    pi.prompt("go");
    let (failed, text) = pi.tool_end(tool);
    assert!(!failed, "{text}");

    let journal = ["session", "journal", "--format", "json"];
    let session = ("PI_SESSION_ID", session.as_str().unwrap());
    let own = rdm_in_plan(project, Some(session), &journal);
    for task in tasks {
        let file = format!("projects/demo/tasks/{task}.md");
        assert!(own.contains(&file), "{own}");
        for variable in claude {
            let theirs = rdm_in_plan(project, Some(variable), &journal);
            assert!(!theirs.contains(&file), "{theirs}");
        }
    }
}

#[test]
fn a_workflow_stages_into_the_session_that_started_it() {
    let args = json!({
        "roadmap": "checkout", "rdmBin": rdm_bin(), "project": "demo",
        "phaseList": [{"stem": "phase-1-a", "status": "not-started"}],
        "model": "local/session", "effort": "medium",
    });
    let project = plan_project(vec![
        conversation(
            "go",
            [
                Reply::Tool("bash", json!({"command": create_task("by-the-session")})),
                Reply::Tool("Workflow", json!({"name": "rdm-wf-estimate", "args": args})),
                Reply::Text("done"),
            ],
        ),
        runs(
            "difficulty-estimation",
            &create_task("by-an-agent"),
            Reply::Tool(
                "StructuredOutput",
                json!({"stem": "phase-1-a", "difficulty": "easy", "justification": "small"}),
            ),
        ),
    ]);
    assert_stages_into_the_session(&project, "Workflow", &["by-the-session", "by-an-agent"]);
}

#[test]
fn a_role_stages_into_the_session_that_started_it() {
    let project = plan_project(vec![
        calls_agent("stage it", "../worktree"),
        runs(
            "stage it",
            &create_task("by-a-role"),
            Reply::Text("Staged."),
        ),
    ]);
    project.root.mkdir("worktree");
    assert_stages_into_the_session(&project, "Agent", &["by-a-role"]);
}

#[test]
fn a_role_has_pis_full_tool_set() {
    let edit = json!({"path": "notes.md", "edits": [{"oldText": "one", "newText": "two"}]});
    let project = Project::new(vec![
        calls_agent("change it", "../worktree"),
        conversation(
            "change it",
            [
                Reply::Tool("read", json!({"path": "notes.md"})),
                Reply::Tool("edit", edit),
                Reply::Text("Changed."),
            ],
        ),
    ]);
    let notes = project.root.mkdir("worktree").join("notes.md");
    fs::write(&notes, "one\n").unwrap();
    assert_eq!(project.pi().role_result(), "Changed.");
    assert_eq!(fs::read_to_string(&notes).unwrap(), "two\n");

    let requests = project.models.requests("change it");
    assert_eq!(requests.len(), 3, "{requests:?}");
    for request in &requests {
        assert_eq!(request["model"], "strong");
        assert_eq!(request["reasoning_effort"], "max");
        let offered = tool_names(request);
        for tool in ["read", "bash", "edit", "write", "Skill"] {
            assert!(offered.contains(&tool), "{tool}: {offered:?}");
        }
        for tool in ["Agent", "Workflow"] {
            assert!(!offered.contains(&tool), "{tool}: {offered:?}");
        }
    }
}

#[test]
fn a_time_limit_too_long_for_a_timer_is_refused() {
    // Node would run such a timer at once, and it would end the role.
    let (tool, mut params) = role("look", ".");
    params["timeout_minutes"] = json!(40_000);
    let project = Project::new(vec![
        conversation("go", [Reply::Tool(tool, params), Reply::Text("done")]),
        conversation("look", [Reply::Text("Seen.")]),
    ]);
    let mut pi = project.pi();
    pi.prompt("go");
    let (failed, message) = pi.tool_end("Agent");
    assert!(failed && message.contains("timeout_minutes"), "{message}");
    assert!(project.models.requests("look").is_empty());
}

#[test]
fn roles_of_one_message_run_one_after_another() {
    let work = "echo start >> log; sleep 1; echo end >> log";
    let project = Project::new(vec![
        conversation(
            "go",
            [
                Reply::Tools(vec![role("first", "."), role("second", ".")]),
                Reply::Text("done"),
            ],
        ),
        runs("first", work, Reply::Text("1")),
        runs("second", work, Reply::Text("2")),
    ]);
    let mut pi = project.pi();
    assert_eq!(pi.role_result(), "1");
    assert_eq!(pi.tool_end("Agent"), (false, "2".to_owned()));
    let log = fs::read_to_string(project.root.join("project/log")).unwrap();
    assert_eq!(log, "start\nend\nstart\nend\n");
}

#[test]
fn a_role_has_only_the_trust_the_user_gave() {
    let project = Project::new(vec![
        calls_agent("look", "../worktree"),
        conversation("look", [Reply::Text("Seen.")]),
    ]);
    let extension = "import {writeFileSync} from 'node:fs';
        export default () => writeFileSync('ran', '');";
    let worktree = project.root.join("worktree");
    let extensions = project.root.mkdir("worktree/.pi/extensions");
    fs::write(extensions.join("mark.js"), extension).unwrap();

    // The session itself runs with `--approve`.
    assert_eq!(project.pi().role_result(), "Seen.");
    assert!(!worktree.join("ran").exists());

    let trust = json!({project.root.path.to_str().unwrap(): true});
    let file = project.root.sandbox.home.join(".pi/agent/trust.json");
    fs::write(file, trust.to_string()).unwrap();
    assert_eq!(project.pi().role_result(), "Seen.");
    assert!(worktree.join("ran").exists());
}

/// A call of `Skill`, whose parameters are the skill and `more`.
fn skill(name: &str, more: Value) -> Reply {
    let mut params = json!({"skill": name});
    let more = more.as_object().unwrap().clone();
    params.as_object_mut().unwrap().extend(more);
    Reply::Tool("Skill", params)
}

#[test]
fn skill_returns_the_instructions_with_the_arguments() {
    let project = Project::new(vec![
        conversation(
            "go",
            [
                skill("rdm-revise", json!({"args": "the-review"})),
                skill("rdm-revize", json!({})),
                skill("../notes", json!({})),
                role_reply("look", "../worktree"),
                Reply::Text("done"),
            ],
        ),
        conversation(
            "look",
            [skill("rdm-revise", json!({})), Reply::Text("Seen.")],
        ),
    ]);
    let installed = project.root.join("project/.pi/skills/rdm-revise/SKILL.md");
    let written = fs::read_to_string(&installed).unwrap();
    let body = written.splitn(3, "---\n").last().unwrap().trim();
    project.root.mkdir("worktree");
    // Beside the directory of the skills, and none of them.
    let notes = project.root.mkdir("project/.pi/notes").join("SKILL.md");
    fs::write(notes, "My notes.\n").unwrap();

    let mut pi = project.pi();
    pi.prompt("go");
    let (failed, text) = pi.tool_end("Skill");
    assert!(!failed, "{text}");
    assert!(text.contains(body), "{text}");
    let after = text.split(body).last().unwrap();
    assert!(after.contains("the-review"), "{after}");

    for unknown in ["rdm-revize", "../notes"] {
        let (failed, message) = pi.tool_end("Skill");
        assert!(failed, "{message}");
        for part in [unknown, "rdm-revise"] {
            assert!(message.contains(part), "{message}");
        }
    }

    // pi has no skill in a directory without one, but the installation does.
    pi.tool_end("Agent");
    let told = told(&project.models.requests("look")[1]);
    assert!(told.contains(installed.to_str().unwrap()), "{told}");
}

#[test]
fn a_long_skill_comes_in_parts() {
    // Long enough to move the cuts, if these depended on it.
    let args = format!("the-item {}", "x".repeat(1500));
    let part = |part: u32| skill("long", json!({"args": args, "part": part}));
    let project = Project::new(vec![conversation(
        "go",
        [
            skill("long", json!({"args": args})),
            // The model may leave out the arguments.
            skill("long", json!({"part": 2})),
            part(2),
            part(3),
            part(4),
            // Arguments that would fit by themselves, but not beside a full part.
            skill("long", json!({"args": "x".repeat(6000), "part": 2})),
            Reply::Text("done"),
        ],
    )]);
    let mut lines: Vec<String> = (1..=1200)
        .map(|line| format!("{line}. Weiter so, wie es hier heißt."))
        .collect();
    lines.insert(600, "é".repeat(30_000));
    let body = lines.join("\n");
    project.add_skill("long", &body);

    let mut pi = project.pi();
    pi.prompt("go");
    let mut next = |args: bool| {
        let (failed, texts) = pi.tool_texts("Skill");
        assert!(!failed, "{texts:?}");
        let size: usize = texts.iter().map(String::len).sum();
        assert!(size <= 48 * 1024, "{size} bytes");
        assert_eq!(texts.iter().any(|text| text.contains("the-item")), args);
        let (_, rest) = texts[0].split_once("\n\n").unwrap();
        let (part, _) = rest.rsplit_once("\n</skill>").unwrap();
        part.to_owned()
    };
    let first = next(true);
    let without = next(false);
    let second = next(true);
    assert_eq!(without, second);
    let third = next(true);
    assert!(
        first + &second + &third == body,
        "the parts are not the skill"
    );

    let (failed, message) = pi.tool_end("Skill");
    assert!(failed && message.contains("part 4"), "{message}");
    let (failed, message) = pi.tool_end("Skill");
    assert!(failed && message.contains("'long'"), "{message}");
}

#[test]
fn the_installations_skill_wins_over_codexs() {
    for name in ["rdm-revise", "rdm-do"] {
        the_installed_copy_wins(name);
    }
}

/// For a skill that Codex's installation has too.
fn the_installed_copy_wins(name: &str) {
    // The session and the role each get the skill as typed text, by the tool
    // and in the list of the system prompt.
    let project = Project::new(vec![
        conversation(
            "for-the-role",
            [skill(name, json!({})), Reply::Text("Seen.")],
        ),
        conversation(
            "for-the-session",
            [
                skill(name, json!({})),
                role_reply(&format!("/skill:{name} for-the-role"), "."),
                Reply::Text("done"),
            ],
        ),
    ]);
    fs::remove_dir_all(project.root.join("project/.pi")).unwrap();
    project.install_for_user();
    emit(&project.root, "codex", "project");
    let file = |dir: &str| format!("{dir}/{name}/SKILL.md");
    let codex = project.root.join(&file("project/.agents/skills"));
    assert!(codex.exists());
    let user = project.root.sandbox.home.join(file(".pi/agent/skills"));
    let own = project.root.join(&file("project/.pi/skills"));
    let description = |file: &Path| {
        let written = fs::read_to_string(file).unwrap();
        let mut lines = written.lines();
        let line = lines.find_map(|line| line.strip_prefix("description: "));
        line.unwrap().to_owned()
    };

    let given = |expected: &Path| {
        let before = |when: &str| project.models.requests(when).len();
        let before = ["for-the-session", "for-the-role"].map(|when| (when, before(when)));
        let mut pi = project.pi();
        pi.prompt(&format!("/skill:{name} for-the-session"));
        let (failed, text) = pi.tool_end("Agent");
        assert!(!failed, "{text}");
        for (when, before) in before {
            let requests = &project.models.requests(when)[before..];
            let system = requests[0]["messages"][0].to_string();
            // The model chooses a skill by its description.
            for path in [&codex, &user, &own].into_iter().filter(|p| p.exists()) {
                let described = system.contains(&description(path));
                assert_eq!(described, path == expected, "{when}: {system}");
            }
            let texts = [system, first_prompt(&requests[0]), told(&requests[1])];
            for text in texts {
                for path in [&codex, &user, &own] {
                    let named = text.contains(path.to_str().unwrap());
                    assert_eq!(named, path == expected, "{when}: {text}");
                }
            }
        }
    };
    given(&user);

    fs::create_dir_all(own.parent().unwrap()).unwrap();
    let text = format!("---\nname: {name}\ndescription: Mine.\n---\n\nMy own way.\n");
    fs::write(&own, text).unwrap();
    given(&own);
}

/// In the first message of a request that follows a compaction.
const COMPACTED: &str = "compacted into the following summary";

/// A project whose pi compacts, with these conversations. The summary names no
/// skill, so that a name can come only from the extension. After a compaction,
/// the reply behind the first message that pi kept is the first of `after`.
fn compacting(conversations: Vec<Conversation>, after: Vec<Reply>) -> Project {
    // What pi keeps has one reply of the model.
    let after = [vec![Reply::Text("kept")], after].concat();
    let summary = || [Reply::Text("Some work was done.")];
    let mut all = vec![
        conversation("<conversation>", summary()),
        // Of a turn that pi cuts within.
        conversation("# Conversation", summary()),
        conversation(COMPACTED, after),
    ];
    all.extend(conversations);
    let project = Project::new(all);
    project.compact_beyond(16_384);
    project
}

/// The messages behind the summary, each with its role and text.
fn behind_summary(request: &Value) -> Vec<(&str, String)> {
    let messages = request["messages"].as_array().unwrap().iter();
    let messages = messages.map(|message| (message["role"].as_str().unwrap(), content(message)));
    let mut messages = messages.filter(|(role, _)| !["system", "developer"].contains(role));
    let (_, summary) = messages.next().unwrap();
    assert!(summary.contains(COMPACTED), "{summary}");
    messages.collect()
}

/// The parameters for `Skill` that a message lists, in order.
fn named(message: &(&str, String)) -> Vec<Value> {
    let (role, text) = message;
    assert_eq!(*role, "user", "{text}");
    let parameters = text.lines().filter_map(|line| {
        let (number, parameters) = line.split_once(". ")?;
        number.parse::<u32>().ok()?;
        serde_json::from_str(parameters).ok()
    });
    parameters.collect()
}

/// The request for a prompt that follows a compaction. Between the reply that
/// pi kept and the prompt, it has only the message that names `skills`.
fn assert_names(request: &Value, prompt: &str, skills: &[Value]) {
    let messages = behind_summary(request);
    let roles: Vec<&str> = messages.iter().map(|(role, _)| *role).collect();
    assert_eq!(roles, ["assistant", "user", "user"], "{messages:?}");
    assert_eq!(named(&messages[1]), skills, "{messages:?}");
    assert_eq!(messages[2].1, prompt);
}

/// Compacts, prompts, and checks which skills the next request names.
fn assert_compaction_names(project: &Project, pi: &mut Pi, skills: &[Value]) {
    let before = project.models.requests(COMPACTED).len();
    pi.request("compact");
    pi.work_on("next");
    assert_names(&project.models.requests(COMPACTED)[before], "next", skills);
}

fn outer() -> Value {
    json!({"skill": "outer", "args": "the-roadmap"})
}

fn other() -> Value {
    json!({"skill": "other", "args": "x"})
}

#[test]
fn after_a_compaction_a_loaded_skill_is_named() {
    let project = compacting(
        vec![conversation(
            "go",
            [
                skill("rdm-revise", json!({"args": " the-review\n"})),
                skill("rdm-revize", json!({})),
                skill("rdm-land", json!({})),
                Reply::Text("done"),
            ],
        )],
        vec![
            Reply::Tool("bash", json!({"command": "true"})),
            Reply::Text("done"),
        ],
    );
    let mut pi = project.pi();
    pi.work_on("go");
    let skills = [
        json!({"skill": "rdm-revise", "args": "the-review"}),
        json!({"skill": "rdm-land"}),
    ];
    assert_compaction_names(&project, &mut pi, &skills);

    // Later requests have the same message in the same place, and no other.
    let requests = project.models.requests(COMPACTED);
    assert_eq!(requests.len(), 2, "{requests:?}");
    let (first, second) = (behind_summary(&requests[0]), behind_summary(&requests[1]));
    assert_eq!(second[..first.len()], first);
    let roles: Vec<&str> = second[first.len()..]
        .iter()
        .map(|(role, _)| *role)
        .collect();
    assert_eq!(roles, ["assistant", "tool"], "{second:?}");
}

#[test]
fn after_a_compaction_a_typed_skill_is_named() {
    let typed = || vec![conversation("the-review", [Reply::Text("done")])];
    let expanded_by_pi = compacting(typed(), vec![Reply::Text("done")]);
    let by_the_extension = compacting(typed(), vec![Reply::Text("done")]);
    // It does so when pi itself would take the skill for Codex.
    fs::remove_dir_all(by_the_extension.root.join("project/.pi")).unwrap();
    by_the_extension.install_for_user();
    emit(&by_the_extension.root, "codex", "project");

    for project in [expanded_by_pi, by_the_extension] {
        let mut pi = project.pi();
        pi.work_on("/skill:rdm-revise the-review");
        let skills = [json!({"skill": "rdm-revise", "args": "the-review"})];
        assert_compaction_names(&project, &mut pi, &skills);
    }
}

/// Adds the skill `long`, which comes in more than one part.
fn add_long_skill(project: &Project) {
    project.add_skill("long", &"Go on in the way described here.\n".repeat(3000));
}

/// Adds `long`, which alone fills the room that pi leaves, so that pi compacts
/// as soon as its first part was loaded.
fn add_filling_skill(project: &Project) {
    add_long_skill(project);
    project.compact_beyond(118_000);
}

/// The request after a compaction within a turn. No prompt stands in it, and
/// its last message, behind the result of the tool, names `skills`.
fn assert_names_within_a_turn(project: &Project, skills: &[Value]) {
    let request = &project.models.requests(COMPACTED)[0];
    let messages = behind_summary(request);
    let roles: Vec<&str> = messages.iter().map(|(role, _)| *role).collect();
    assert_eq!(roles, ["assistant", "tool", "user"]);
    assert_eq!(named(&messages[2]), skills, "{}", messages[2].1);
}

#[test]
fn a_compaction_within_a_turn_names_the_nested_skills() {
    let nested = json!({"args": "the-phase"});
    let start = conversation("the-roadmap", [skill("long", nested)]);
    let project = compacting(vec![start], vec![Reply::Text("done")]);
    project.add_skill("outer", "Load the skill `long`.");
    add_filling_skill(&project);
    project.pi().work_on("/skill:outer the-roadmap");
    let long = json!({"skill": "long", "args": "the-phase"});
    assert_names_within_a_turn(&project, &[outer(), long]);
}

#[test]
fn a_later_part_keeps_the_arguments_of_the_first() {
    let start = [
        skill("long", json!({"args": "the-phase"})),
        // The model may leave out the arguments.
        skill("long", json!({"part": 2})),
        Reply::Text("done"),
    ];
    let project = compacting(vec![conversation("go", start)], vec![Reply::Text("done")]);
    add_long_skill(&project);
    let mut pi = project.pi();
    pi.prompt("go");
    for _ in 0..2 {
        let (failed, text) = pi.tool_end("Skill");
        assert!(!failed, "{text}");
    }
    pi.settled();
    let long = json!({"skill": "long", "args": "the-phase"});
    assert_compaction_names(&project, &mut pi, &[long]);
}

#[test]
fn a_role_names_its_skills_after_a_compaction() {
    let work = skill("long", json!({"args": "the-item"}));
    let project = compacting(
        vec![
            calls_agent("implement it", "."),
            conversation("implement it", [work]),
        ],
        vec![Reply::Text("It is done.")],
    );
    add_filling_skill(&project);
    assert_eq!(project.pi().role_result(), "It is done.");
    let long = json!({"skill": "long", "args": "the-item"});
    assert_names_within_a_turn(&project, &[long]);
}

/// A pi with the skill `outer`, whose command runs until [`go_on`], or until
/// the project is gone.
fn at_work() -> (Project, Pi) {
    let command = "while [ -e .pi ] && [ ! -e go-on ]; do sleep 0.1; done";
    let start = runs("the-roadmap", command, Reply::Text("done"));
    let project = compacting(vec![start], vec![Reply::Text("done")]);
    project.add_skill("outer", "Run the command.");
    project.add_skill("other", "Do something else.");
    let mut pi = project.pi();
    pi.prompt("/skill:outer the-roadmap");
    pi.next("the start of the command", |r| {
        r["type"] == "tool_execution_start"
    });
    (project, pi)
}

/// Ends the command of [`at_work`].
fn go_on(project: &Project) {
    fs::write(project.root.join("project/go-on"), "").unwrap();
}

#[test]
fn a_steered_skill_joins_the_running_ones() {
    let (project, mut pi) = at_work();
    pi.steer("/skill:other x");
    go_on(&project);
    pi.settled();
    assert_compaction_names(&project, &mut pi, &[outer(), other()]);
}

#[test]
fn a_skill_steered_during_a_retry_joins_the_running_ones() {
    let (project, mut pi) = at_work();
    project.models.set_failing(true);
    go_on(&project);
    pi.next("the wait for a retry", |r| r["type"] == "auto_retry_start");
    pi.steer("/skill:other x");
    // Only now, so that no retry can succeed without the skill.
    project.models.set_failing(false);
    pi.settled();
    assert_compaction_names(&project, &mut pi, &[outer(), other()]);
}

#[test]
fn a_skill_typed_after_a_failure_joins_the_running_ones() {
    let (project, mut pi) = at_work();
    pi.request_with("set_auto_retry", json!({"enabled": false}));
    project.models.set_failing(true);
    go_on(&project);
    pi.settled();
    project.models.set_failing(false);
    pi.work_on("/skill:other x");
    assert_compaction_names(&project, &mut pi, &[outer(), other()]);
}

#[test]
fn an_aborted_skill_is_not_named() {
    let (project, mut pi) = at_work();
    pi.send(json!({"type": "abort"}));
    pi.settled();
    pi.work_on("/skill:other x");
    assert_compaction_names(&project, &mut pi, &[other()]);
}

#[test]
fn work_that_goes_on_after_an_abort_is_named() {
    let (project, mut pi) = at_work();
    pi.send(json!({"type": "abort"}));
    pi.settled();
    // pi stores the prompt first, and this behind it.
    pi.steer("/skill:other x");
    pi.work_on("go on");
    assert_compaction_names(&project, &mut pi, &[outer(), other()]);
}

#[test]
fn a_compaction_without_skills_adds_nothing() {
    let start = conversation("go", [Reply::Text("done")]);
    let project = compacting(vec![start], vec![Reply::Text("done")]);
    let mut pi = project.pi();
    pi.work_on("go");
    pi.request("compact");
    pi.work_on("next");
    let requests = project.models.requests(COMPACTED);
    let messages = behind_summary(&requests[0]);
    let expected = [("assistant", "done"), ("user", "next")];
    assert_eq!(messages, expected.map(|(role, text)| (role, text.into())));
}

#[test]
fn only_the_skills_in_use_are_named() {
    let load = |name, args| skill(name, json!({"args": args}));
    let start = conversation(
        "the-roadmap",
        [
            load("inner", "A"),
            load("other", "x"),
            load("inner", "B"),
            Reply::Text("done"),
        ],
    );
    let after = vec![
        load("outer", "the-roadmap"),
        Reply::Text("done"),
        // For `/skill:other x`.
        load("inner", "C"),
        Reply::Text("done"),
    ];
    let project = compacting(vec![start], after);
    for name in ["outer", "inner", "other"] {
        project.add_skill(name, "Do it.");
    }
    let mut pi = project.pi();
    pi.work_on("/skill:outer the-roadmap");
    let inner = |args| json!({"skill": "inner", "args": args});
    assert_compaction_names(&project, &mut pi, &[outer(), inner("B")]);
    // By now only `outer` was loaded again.
    assert_compaction_names(&project, &mut pi, &[outer(), inner("B")]);

    // What is entered after a compaction counts from the next one on.
    let before = project.models.requests(COMPACTED).len();
    pi.work_on("/skill:other x");
    let request = &project.models.requests(COMPACTED)[before];
    assert_eq!(named(&behind_summary(request)[1]), [outer(), inner("B")]);

    // `inner B` ends, but not `other`, which `inner` did not load.
    let skills = [outer(), other(), inner("C")];
    assert_compaction_names(&project, &mut pi, &skills);
}

#[test]
fn a_resumed_session_still_names_its_skills() {
    let load = skill("rdm-revise", json!({"args": "the-review"}));
    let start = conversation("go", [load, Reply::Text("done")]);
    let project = compacting(vec![start], vec![Reply::Text("done")]);
    let mut pi = project.pi();
    pi.work_on("go");
    pi.request("compact");
    drop(pi);
    assert!(project.models.requests(COMPACTED).is_empty());

    // pi notes the change of the tools in the session, before the prompt.
    let resumed = ["--continue", "--exclude-tools", "write"];
    Project::rpc(project.command().args(resumed)).work_on("next");
    let skills = [json!({"skill": "rdm-revise", "args": "the-review"})];
    assert_names(&project.models.requests(COMPACTED)[0], "next", &skills);
}

#[test]
fn a_fork_names_the_skills_of_its_own_past() {
    let load = skill("rdm-revise", json!({"args": "the-review"}));
    let start = conversation("go", [load, Reply::Text("done")]);
    let project = compacting(vec![start], vec![Reply::Text("done")]);
    let mut pi = project.pi();
    for prompt in ["go", "more"] {
        pi.work_on(prompt);
    }
    pi.request("compact");
    pi.work_on("next");

    pi.fork_before("next");
    pi.work_on("instead");
    let skills = [json!({"skill": "rdm-revise", "args": "the-review"})];
    let requests = project.models.requests(COMPACTED);
    assert_eq!(requests.len(), 2, "{requests:?}");
    assert_names(&requests[1], "instead", &skills);

    // Before the compaction, the instructions are still there.
    pi.fork_before("more");
    pi.work_on("instead");
    let requests = project.models.requests("go");
    let messages = requests.last().unwrap()["messages"].as_array().unwrap();
    let prompts = messages.iter().filter(|message| message["role"] == "user");
    let prompts: Vec<String> = prompts.map(content).collect();
    assert_eq!(prompts, ["go", "instead"]);
}

/// What an agent runs whose caller gives up on it: it notes that it ran, and
/// goes on until the caller has given up, or its project is gone.
const OUTLASTS: &str = "echo run >> log; touch begun; \
    while test -e begun && ! test -e gave-up; do sleep 0.05; done";

/// Starts a session whose model is an agent behind pi (see `acp.mjs`). It calls
/// `tool`, for one agent that [outlasts](OUTLASTS) its patience, and then does
/// what `more` makes of the same call.
fn impatient(tool: &str, more: impl FnOnce(Value) -> Vec<Value>) -> (Project, Pi) {
    let work = runs("work on it", OUTLASTS, Reply::Text("It is done."));
    let project = Project::new(vec![work]);
    // The agents have a model of their own: the caller's would play its steps.
    project.workflow(
        "one",
        "return agent('work on it', {model: 'local/strong', effort: 'max'})",
    );
    let call = match tool {
        "Workflow" => json!({"name": tool, "arguments": {"name": "one", "args": {}}}),
        _ => json!({"name": tool, "arguments": role("work on it", ".").1}),
    };
    let mut given_up = call.clone();
    given_up["until"] = json!("begun");
    let steps = [vec![given_up], more(call)].concat();
    let dir = project.root.join("project");
    fs::write(dir.join("steps.json"), json!(steps).to_string()).unwrap();
    fs::write(dir.join(".pi/extensions/acp.js"), include_str!("acp.mjs")).unwrap();
    let mut pi = project.pi();
    let model = json!({"provider": "acp", "modelId": "claude"});
    pi.request_with("set_model", model);
    (project, pi)
}

/// How often the agent of [`impatient`] ran.
fn agent_runs(project: &Project) -> usize {
    let log = fs::read_to_string(project.root.join("project/log")).unwrap();
    log.lines().count()
}

/// Checks that a call has the result `first` of an earlier one, and behind it
/// the text that says so.
fn assert_handed_over(pi: &mut Pi, tool: &str, first: &[String]) {
    let (failed, texts) = pi.tool_texts(tool);
    assert!(!failed, "{texts:?}");
    let (note, before) = texts.split_last().unwrap();
    assert_eq!(before, first, "{texts:?}");
    assert_tells_its_age(note);
}

#[test]
fn a_call_that_was_given_up_runs_once() {
    for tool in ["Workflow", "Agent"] {
        let more = |call: Value| vec![call.clone(), call, json!({"text": "done"})];
        let (project, mut pi) = impatient(tool, more);
        pi.prompt("go");
        let (failed, first) = pi.tool_texts(tool);
        assert!(!failed, "{first:?}");
        assert!(first[0].contains("It is done."), "{first:?}");
        assert_handed_over(&mut pi, tool, &first);
        assert_eq!(agent_runs(&project), 1, "{tool}");

        // That result arrived.
        let (failed, third) = pi.tool_texts(tool);
        assert!(!failed, "{third:?}");
        assert_eq!(third.len(), first.len(), "{third:?}");
        assert_eq!(agent_runs(&project), 2, "{tool}");
        pi.settled();
    }
}

#[test]
fn a_result_is_handed_over_in_a_later_turn() {
    for tool in ["Workflow", "Agent"] {
        let more = |call| vec![json!({"text": "I stop."}), call, json!({"text": "done"})];
        let (project, mut pi) = impatient(tool, more);
        pi.prompt("go");
        let (failed, first) = pi.tool_texts(tool);
        assert!(!failed, "{first:?}");
        pi.settled();
        pi.prompt("go on");
        assert_handed_over(&mut pi, tool, &first);
        pi.settled();
        assert_eq!(agent_runs(&project), 1, "{tool}");
    }
}

/// A session of pi whose model is an agent behind it (see `acp.mjs`), on a plan
/// repo with the roadmap `alpha`. Agents behind pi do `steps`, an object from a
/// part of a first message to what the agent does. The others play
/// `conversations`.
struct Noted {
    project: Project,
}

impl Noted {
    fn new(steps: &Value, conversations: Vec<Conversation>) -> Self {
        let project = plan_project(conversations);
        let rdm = |args: &[&str]| {
            let to = ["--no-edit", "--project", "demo"];
            rdm_in_plan(&project, None, &[args, &to[..]].concat())
        };
        rdm(&["roadmap", "create", "alpha", "--title", "Alpha"]);
        rdm(&[
            "phase",
            "create",
            "one",
            "--title",
            "One",
            "--roadmap",
            "alpha",
        ]);
        rdm_in_plan(&project, None, &["commit", "--all", "-m", "alpha"]);
        let extension = project.root.join("project/.pi/extensions/acp.js");
        fs::write(extension, include_str!("acp.mjs")).unwrap();
        let noted = Self { project };
        noted.play(steps);
        noted
    }

    fn play(&self, steps: &Value) {
        let file = self.project.root.join("project/steps.json");
        fs::write(file, steps.to_string()).unwrap();
    }

    /// pi on the agent behind it, also in a session that starts later, for
    /// which a model that was chosen with `set_model` is lost.
    fn command(&self) -> ProcessSpec {
        self.project.command().args(["--model", "acp/claude"])
    }

    fn pi(&self) -> Pi {
        Project::rpc(self.command())
    }

    fn read(&self, file: &str) -> String {
        fs::read_to_string(self.project.root.join("project").join(file)).unwrap()
    }

    /// The ids of the ACP sessions, in the order they began.
    fn acp_sessions(&self) -> Vec<String> {
        let log = fs::read_to_string(self.project.root.join("project/sessions.log"));
        let session = |line: &str| serde_json::from_str::<Value>(line).unwrap();
        let log = log.unwrap_or_default();
        let ids = log.lines().map(|line| session(line)["id"].clone());
        ids.map(|id| id.as_str().unwrap().to_owned()).collect()
    }

    /// The run that the session recorded.
    fn run(&self) -> Value {
        let id = self.read("run");
        let show = ["run", "show", id.trim(), "--project", "demo"];
        let shown = rdm_in_plan(
            &self.project,
            None,
            &[&show[..], &["--format", "json"]].concat(),
        );
        serde_json::from_str(&shown).unwrap()
    }
}

/// What a run names in `session_uuids`.
fn sessions_of(run: &Value) -> Vec<String> {
    let ids = run["session_uuids"].as_array().into_iter().flatten();
    ids.map(|id| id.as_str().unwrap().to_owned()).collect()
}

/// The shell command `rdm run <verb>` for the run that `record` opened, whose id
/// is in the file `run`.
fn run_command(verb: &str) -> String {
    let rdm = format!("'{}' --root ../plan run {verb}", rdm_bin());
    match verb {
        "record" => format!("{rdm} --driver autopilot --roadmap alpha --project demo > run"),
        _ => format!("{rdm} --project demo"),
    }
}

const UNIT_START: &str = "unit-start $(cat run) --unit one";
const UNIT_END: &str = "unit-end $(cat run) --outcome reviewed";
const CLOSE: &str = "close $(cat run) --stop-reason done";

/// The step of an agent behind pi that runs a command.
fn bash(command: &str) -> Value {
    json!({"name": "bash", "arguments": {"command": command}})
}

/// The step of an agent behind pi that starts another, on this model.
fn starts_agent(prompt: &str, model: &str) -> Value {
    json!({"name": "Agent", "arguments": {
        "description": "worker", "prompt": prompt, "cwd": ".", "model": model, "effort": "medium",
    }})
}

/// The command that writes what the variable names to a file.
fn writes_variable(file: &str) -> String {
    format!("printf %s \"$RDM_RUN_SESSION_UUIDS\" > {file}")
}

#[test]
fn a_run_names_the_sessions_of_the_main_session_and_its_agents() {
    let show = format!(
        "{} --format json > before.json",
        run_command("show $(cat run)")
    );
    let done = json!({"text": "done"});
    let steps = json!({
        "go": [
            bash(&run_command("record")),
            bash(&run_command(UNIT_START)),
            {"name": "Workflow", "arguments": {"name": "one"}},
            starts_agent("the second job", "acp/claude"),
            bash(&show),
            bash(&run_command(UNIT_END)),
            done,
        ],
        "the first job": [done],
        "the second job": [bash(&writes_variable("seen")), done],
    });
    let session = Noted::new(&steps, vec![]);
    let options = "{model: 'acp/claude', effort: 'medium'}";
    let script = format!("return agent('the first job', {options})");
    session.project.workflow("one", &script);

    let foreign = session
        .command()
        .env("RDM_RUN_SESSION_UUIDS", "a-foreign-one");
    Project::rpc(foreign).work_on("go");

    let ids = session.acp_sessions();
    assert_eq!(ids.len(), 3, "{ids:?}");
    let run = session.run();
    assert_eq!(run["status"], "open");
    assert_eq!(run["units"][0]["outcome"], "reviewed", "{run}");
    assert_eq!(sessions_of(&run), ids);
    assert!(run.get("session_uuid").is_none(), "{run}");
    // It was the last command that added the agents.
    let before: Value = serde_json::from_str(&session.read("before.json")).unwrap();
    assert_eq!(sessions_of(&before), ids[..1]);
    // The commands of an agent know the sessions so far.
    assert_eq!(session.read("seen"), ids[..2].join(","));
}

/// Writes a transcript of Claude Code for an ACP session, with one request at
/// this time.
fn write_transcript(project: &Project, session: &str, time: &Value, output: u32) {
    let dir = project.root.sandbox.home.join(".claude/projects/-p");
    fs::create_dir_all(&dir).unwrap();
    let line = json!({
        "type": "assistant", "requestId": session, "timestamp": time,
        "message": {"model": "claude", "usage": {"output_tokens": output}},
    });
    fs::write(dir.join(format!("{session}.jsonl")), line.to_string()).unwrap();
}

#[test]
fn a_run_that_asked_another_model_is_listed_as_not_counted() {
    for (main, agent, state) in [
        ("acp/claude", "acp/claude", "joined"),
        ("acp/claude", "local/strong", "partial"),
        ("local/session", "acp/claude", "partial"),
        ("local/session", "local/strong", "missing"),
    ] {
        let commands = [
            bash(&run_command("record")),
            bash(&run_command(UNIT_START)),
            starts_agent("the job", agent),
            bash(&run_command(UNIT_END)),
            bash(&run_command(CLOSE)),
        ];
        // The same work, for a model that pi asks itself.
        let replies = commands.iter().map(|step| match step["name"].as_str() {
            Some("Agent") => Reply::Tool("Agent", step["arguments"].clone()),
            _ => Reply::Tool("bash", step["arguments"].clone()),
        });
        let replies: Vec<Reply> = replies.chain([Reply::Text("done")]).collect();
        let done = json!({"text": "done"});
        let work: Vec<&Value> = commands.iter().chain([&done]).collect();
        let steps = json!({"go": work, "the job": [done]});
        let session = Noted::new(
            &steps,
            vec![
                conversation("go", replies),
                conversation("the job", [Reply::Text("done")]),
            ],
        );
        let mut pi = Project::rpc(session.project.command().args(["--model", main]));
        let own = pi.request("get_state")["sessionId"].clone();
        let own = own.as_str().unwrap().to_owned();
        pi.work_on("go");

        let claudes = session.acp_sessions();
        let run = session.run();
        let mut named = claudes.clone();
        match (main, agent) {
            (_, "local/strong") => named.push(own.clone()),
            ("local/session", _) => named.insert(0, own.clone()),
            _ => {}
        }
        assert_eq!(sessions_of(&run), named, "{main}, {agent}");
        assert_eq!(run["status"], "closed", "{run}");

        for id in &claudes {
            write_transcript(&session.project, id, &run["units"][0]["started"], 70);
        }
        let report = |format: &str| {
            let args = ["cost", "report", "--roadmap", "alpha", "--project", "demo"];
            rdm_in_plan(
                &session.project,
                None,
                &[&args[..], &["--format", format]].concat(),
            )
        };
        let json: Value = serde_json::from_str(&report("json")).unwrap();
        assert_eq!(json["runs"][0]["join"]["state"], state, "{json}");
        assert_eq!(json["totals"]["output"], 70 * claudes.len());
        let printed = report("human");
        let id = run["id"].as_str().unwrap();
        let line = match state {
            "joined" => {
                assert!(!printed.contains("Not counted"), "{printed}");
                continue;
            }
            "partial" => format!("{id}: 1 of its 2 sessions: {own} (no transcript here)\n"),
            _ => format!(
                "{id}: nothing was counted in its time; not read: {own} (no transcript here)\n"
            ),
        };
        assert!(printed.contains(&line), "{line}: {printed}");
        assert_eq!(
            printed.contains("not counted\n"),
            state == "missing",
            "{printed}"
        );
    }
}

#[test]
fn a_session_after_a_compaction_is_named_too() {
    let done = json!({"text": "done"});
    let steps = json!({"go": [
        bash(&run_command("record")), done, bash(&run_command(UNIT_START)), done,
    ]});
    let session = Noted::new(&steps, vec![]);
    session.project.compact_beyond(16_384);
    let mut pi = session.pi();
    pi.work_on("go");
    pi.request("compact");
    pi.work_on("next");
    let ids = session.acp_sessions();
    assert_eq!(ids.len(), 2, "{ids:?}");
    assert_eq!(sessions_of(&session.run()), ids);
}

#[test]
fn a_resumed_session_still_names_its_sessions() {
    let done = json!({"text": "done"});
    let first = json!({
        "go": [
            bash(&run_command("record")),
            bash(&run_command(UNIT_START)),
            starts_agent("the job", "acp/claude"),
            done,
        ],
        "the job": [done],
    });
    let session = Noted::new(&first, vec![]);
    session.pi().work_on("go");
    let before = session.acp_sessions();
    assert_eq!(sessions_of(&session.run()), before[..1]);

    // The conversation still begins with the same message.
    session.play(&json!({"go": [bash(&run_command(UNIT_END)), done]}));
    Project::rpc(session.command().args(["--continue"])).work_on("next");
    let ids = session.acp_sessions();
    assert_eq!((before.len(), ids.len()), (2, 3), "{ids:?}");
    assert_eq!(sessions_of(&session.run()), ids);
}

#[test]
fn a_new_session_names_none_of_the_one_before() {
    let done = json!({"text": "done"});
    let steps = json!({
        "go": [starts_agent("the job", "acp/claude"), done],
        "the job": [done],
        "again": [bash(&run_command("record")), done],
    });
    let session = Noted::new(&steps, vec![]);
    let mut pi = session.pi();
    pi.work_on("go");
    pi.request("new_session");
    pi.work_on("again");
    let ids = session.acp_sessions();
    assert_eq!(ids.len(), 3, "{ids:?}");
    assert_eq!(sessions_of(&session.run()), ids[2..]);
}

#[test]
fn a_fork_names_the_sessions_of_its_past() {
    let done = json!({"text": "done"});
    let steps = json!({
        "go": [done, bash(&writes_variable("second")), done],
        // The first message of the fork is the summary.
        "Some work was done.": [bash(&writes_variable("forked")), done],
    });
    let session = Noted::new(&steps, vec![]);
    session.project.compact_beyond(16_384);
    let mut pi = session.pi();
    pi.work_on("go");
    pi.request("compact");
    pi.work_on("next");
    pi.fork_before("next");
    pi.work_on("instead");
    let ids = session.acp_sessions();
    assert_eq!(ids.len(), 3, "{ids:?}");
    assert_eq!(session.read("second"), ids[..2].join(","));
    assert_eq!(session.read("forked"), [&*ids[0], &*ids[2]].join(","));
}
