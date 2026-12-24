//! The emitted files in the real pi, whose models are played by [`Models`]:
//! no network, account or cost. It shows that pi loads the extension and the
//! skills and what it sends to a model, not what a model makes of them.

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rdm_devtools::process::{ProcessSpec, Session, SessionError};
use rdm_devtools::workflow::{resolve_node, resolve_pi};
use serde_json::{Value, json};

use crate::node_process::{Reaper, Root, gone_within, read_pid, signal, until};
use crate::sandbox::{Sandbox, rdm_bin};
use crate::scripted::{COUNT_SCHEMA, START_LATE, emit};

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

/// An agent that runs one shell command and then answers.
fn runs(when: &'static str, command: &str, last: Reply) -> Conversation {
    conversation(
        when,
        [Reply::Tool("bash", json!({"command": command})), last],
    )
}

/// A server for pi's `openai-completions` API that plays conversations, and
/// keeps every request.
struct Models {
    port: u16,
    requests: Arc<Mutex<Vec<Value>>>,
}

impl Models {
    fn new(conversations: Vec<Conversation>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let conversations = Arc::new(conversations);
        let kept = Arc::clone(&requests);
        // Ends with the test's process.
        std::thread::spawn(move || {
            for stream in listener.incoming().filter_map(Result::ok) {
                let (conversations, kept) = (Arc::clone(&conversations), Arc::clone(&kept));
                std::thread::spawn(move || serve(stream, &conversations, &kept));
            }
        });
        Self { port, requests }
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

fn serve(mut stream: TcpStream, conversations: &[Conversation], kept: &Mutex<Vec<Value>>) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut length = 0;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            return;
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
    let body: Value = serde_json::from_slice(&body).unwrap();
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

    /// The files in the project that its commands write a process id to.
    fn pid_files<const N: usize>(&mut self, names: [&str; N]) -> [PathBuf; N] {
        let files = names.map(|name| self.root.join("project").join(name));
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
        spec = spec
            .args(["--mode", "rpc", "--approve", "--model", "local/session"])
            .args(["--thinking", "medium"])
            .cwd(self.root.join("project"))
            .env("PATH", std::env::join_paths(dirs).unwrap())
            .env("TMPDIR", self.root.join("tmp"))
            .env("PI_OFFLINE", "1")
            .env(
                "PI_CODING_AGENT_DIR",
                self.root.sandbox.home.join(".pi/agent"),
            );
        for (key, value) in env {
            spec = spec.env(key, value);
        }
        let session = Session::spawn(&spec).unwrap_or_else(|e| panic!("{e}"));
        Pi(Some(session))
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
        self.send(json!({"id": kind, "type": kind}));
        let reply = self.next(kind, |r| r["type"] == "response" && r["id"] == kind);
        assert_eq!(reply["success"], true, "{reply}");
        reply["data"].clone()
    }

    fn prompt(&mut self, message: &str) {
        self.send(json!({"id": "prompt", "type": "prompt", "message": message}));
    }

    /// How the next call of `Workflow` ends: whether it failed, and its text.
    fn workflow_end(&mut self) -> (bool, String) {
        let end = self.next("the end of a Workflow call", |r| {
            r["type"] == "tool_execution_end" && r["toolName"] == "Workflow"
        });
        let text = end["result"]["content"][0]["text"].as_str().unwrap_or("");
        (end["isError"] == true, text.to_owned())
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
fn pi_offers_exactly_the_six_skills() {
    let project = Project::new(vec![]);
    let commands = project.pi().request("get_commands");
    assert_eq!(
        rdm_skills(&commands),
        [
            "skill:rdm-estimate",
            "skill:rdm-land",
            "skill:rdm-plan-review",
            "skill:rdm-review",
            "skill:rdm-revise",
            "skill:rdm-roadmap",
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
    let server = format!("echo $PPID >> '{}'", started.display());
    let servers = json!({"mcpServers": {"notes": {"command": "sh", "args": ["-c", server]}}});
    fs::write(
        project.root.sandbox.home.join(".pi/agent/mcp.json"),
        servers.to_string(),
    )
    .unwrap();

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

fn busy_project() -> (Project, [PathBuf; 4]) {
    let mut project = Project::new(vec![calls_workflow("busy", json!({})), busy_agent()]);
    project.workflow(
        "busy",
        &format!("await parallel([() => agent('{BUSY}')])\nreturn {{outcome: 'reviewed'}}"),
    );
    let files = project.pid_files(BUSY_FILES);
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
    let (project, files) = busy_project();
    let mut pi = project.pi();
    pi.prompt("go");
    let pids = pids(&files);
    pi.send(json!({"type": "abort"}));
    let (failed, message) = pi.workflow_end();
    assert!(failed && message.contains("cancelled"), "{message}");
    assert_gone(&pids);
}

#[test]
fn a_session_that_ends_takes_its_agents_with_it() {
    let (project, files) = busy_project();
    let mut pi = project.pi();
    pi.prompt("go");
    let first = pids(&files);
    for file in &files {
        fs::remove_file(file).unwrap();
    }
    // pi then loads the extension again for the new session.
    pi.request("new_session");
    assert_gone(&first);

    pi.prompt("go");
    let second = pids(&files);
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
    let output = project
        .root
        .sandbox
        .rdm()
        .args(["agent-config", "pi", "--skills", "--user"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    // Whichever copy pi loads first has to find it.
    let copy = |dir: &Path| dir.join("extensions/rdm/workflows/count.js");
    fs::copy(
        copy(&project.root.join("project/.pi")),
        copy(&project.root.sandbox.home.join(".pi/agent")),
    )
    .unwrap();

    let mut pi = project.pi();
    assert_eq!(rdm_skills(&pi.request("get_commands")).len(), 6);
    assert_eq!(pi.workflow_result(), json!({"count": 1}));
    let session = &project.models.requests("go")[0];
    let offered = tool_names(session);
    let workflows = offered.iter().filter(|name| **name == "Workflow").count();
    assert_eq!(workflows, 1, "{offered:?}");
}

#[test]
fn a_workflow_stages_into_the_session_that_started_it() {
    let plan = "../plan";
    let create = |slug: &str| {
        format!(
            "'{}' --root {plan} task create {slug} --title T --no-edit --project demo",
            rdm_bin()
        )
    };
    let args = json!({
        "roadmap": "checkout", "rdmBin": rdm_bin(), "project": "demo",
        "phaseList": [{"stem": "phase-1-a", "status": "not-started"}],
    });
    let project = Project::new(vec![
        conversation(
            "go",
            [
                Reply::Tool("bash", json!({"command": create("by-the-session")})),
                Reply::Tool("Workflow", json!({"name": "rdm-wf-estimate", "args": args})),
                Reply::Text("done"),
            ],
        ),
        runs(
            "difficulty-estimation",
            &create("by-an-agent"),
            Reply::Tool(
                "StructuredOutput",
                json!({"stem": "phase-1-a", "difficulty": "easy", "justification": "small"}),
            ),
        ),
    ]);
    let rdm = |session: Option<(&str, &str)>, args: &[&str]| {
        let mut command = project.root.sandbox.rdm();
        command
            .arg("--root")
            .arg(project.root.join("plan"))
            .args(args)
            .envs(session);
        let output = command.output().unwrap();
        assert!(output.status.success(), "{args:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    rdm(None, &["init"]);
    rdm(None, &["project", "create", "demo", "--title", "Demo"]);
    rdm(None, &["commit", "--all", "-m", "seed"]);

    let claude = [
        ("CLAUDE_CODE_SESSION_ID", "from-claude-code"),
        ("CLAUDE_SESSION_ID", "from-claude"),
    ];
    let mut pi = project.pi_with(&claude);
    let session = pi.request("get_state")["sessionId"].clone();
    let estimate = pi.workflow_result();
    assert_eq!(estimate["estimated"][0]["difficulty"], "easy", "{estimate}");

    let journal = ["session", "journal", "--format", "json"];
    let own = rdm(Some(("PI_SESSION_ID", session.as_str().unwrap())), &journal);
    for task in ["by-the-session", "by-an-agent"] {
        let file = format!("projects/demo/tasks/{task}.md");
        assert!(own.contains(&file), "{own}");
        for variable in claude {
            let theirs = rdm(Some(variable), &journal);
            assert!(!theirs.contains(&file), "{theirs}");
        }
    }
}
