//! The `Workflow` and `Agent` tools with a stand-in for pi.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use rdm_devtools::workflow::{Host, HostConfig, PendingCall, resolve_node};
use regex::Regex;
use serde_json::{Value, json};

use crate::node_process::{
    Reaper, Root, gone_within, group_alive, host_config, js_ok, read_pid, signal, until,
};
use crate::workflow_support::{Agent, Lib, Reply, run_driver};

/// Overrides the time limit of each agent.
const LIMIT_VARIABLE: &str = "RDM_PI_WORKFLOW_AGENT_TIMEOUT_MINUTES";
/// The model of the session the tool is called in, and another that pi offers.
const SESSION_MODEL: &str = "anthropic/opus";
const OTHER_MODEL: &str = "acp/claude/opus";
/// A model that pi offers once it has refreshed its lists.
const LATE_MODEL: &str = "acp/claude/late";

/// Calls the tool as pi does, and returns its reply with the texts it showed
/// while it ran, as `updates`. The parameters are [`TOOL_PARAMS`].
const CALL_TOOL: &str = r#"
const offered = new Set(['anthropic/opus', 'acp/claude/opus']);
const updates = [];
const update = ({content}) => updates.push(content[0].text);
const reply = await createWorkflowTool(options).execute('call', {name, args}, signal, update, {
  cwd: options.cwd,
  model: {provider: 'anthropic', id: 'opus'},
  thinkingLevel: 'medium',
  isProjectTrusted: () => true,
  sessionManager: {getSessionId: () => 'the-session'},
  modelRegistry: {
    find: (provider, id) => offered.has(`${provider}/${id}`) ? {provider, id} : undefined,
    refresh: async () => {offered.add('acp/claude/late');},
  },
});
return {...reply, updates};
"#;
const TOOL_PARAMS: [&str; 5] = ["createWorkflowTool", "options", "name", "args", "signal"];

/// Calls the `Agent` tool as pi does, in a session that trusts its project
/// unless `options.trusted` is false. Aborts `options.cancelsRefresh` while pi
/// refreshes its model lists, which then does not end. Returns its reply with
/// the texts it showed while it ran, as `updates`, and the milliseconds of every
/// timer the extension set meanwhile, as `timers`.
const CALL_ROLE: &str = r#"
const updates = [], timers = [];
const originals = {setTimeout, setInterval};
for (const [name, set] of Object.entries(originals)) {
  globalThis[name] = (run, ms, ...rest) => {
    timers.push(ms);
    return set(run, ms, ...rest);
  };
}
const update = ({content}) => updates.push(content[0].text);
const reply = await createAgentTool(options).execute('call', role, signal, update, {
  cwd: options.cwd,
  isProjectTrusted: () => options.trusted ?? true,
  sessionManager: {getSessionId: () => 'the-session'},
  modelRegistry: {
    find: (provider, id) => `${provider}/${id}` === 'acp/claude/opus' ? {provider, id} : undefined,
    refresh: async () => {
      if (options.cancelsRefresh) await new Promise(() => {setImmediate(() => options.cancelsRefresh.abort());});
    },
  },
});
Object.assign(globalThis, originals);
return {...reply, updates, timers};
"#;
const ROLE_PARAMS: [&str; 4] = ["createAgentTool", "options", "role", "signal"];

/// What one agent's process was started with and asked.
struct Started {
    args: Vec<String>,
    cwd: PathBuf,
    env: Value,
    prompts: Vec<String>,
    /// How many messages its model gave.
    turns: u32,
    /// How many agents ran when it started, itself included.
    at_once: u32,
}

impl Started {
    fn has(&self, flag: &str) -> bool {
        self.args.iter().any(|arg| arg == flag)
    }

    /// The value of an option.
    fn after(&self, flag: &str) -> Option<&str> {
        let at = self.args.iter().position(|arg| arg == flag);
        at.map(|at| self.args[at + 1].as_str())
    }
}

/// A project with the emitted extension, and agents that play `agents` (see
/// `pi.mjs`).
pub struct Project {
    // Dropped first: it reads the process ids from files under `root`.
    _reaper: Reaper,
    root: Root,
    config: HostConfig,
    host: Host,
}

impl Project {
    pub fn new(agents: Value) -> Self {
        Self::with_env(agents, &[])
    }

    pub fn with_env(agents: Value, env: &[(&str, &str)]) -> Self {
        let root = Root::new();
        root.mkdir("project");
        root.mkdir("calls");
        fs::write(root.join("pi.mjs"), include_str!("pi.mjs")).unwrap();
        emit(&root, "pi", "project");
        let env: Vec<_> = env.iter().map(|(k, v)| (*k, v.into())).collect();
        let config = host_config(&root, &env).timeout(Duration::from_secs(90));
        let host = Host::start(&config).unwrap_or_else(|e| panic!("{e}"));
        let _reaper = Reaper::new(&[&root.path]);
        let project = Self {
            _reaper,
            root,
            config,
            host,
        };
        project.play(agents);
        project
    }

    /// Agents that start from here on play `agents`.
    pub fn play(&self, agents: Value) {
        fs::write(self.root.join("agents.json"), agents.to_string()).unwrap();
    }

    /// Kills the process that runs the tools, as SIGKILL ends pi, and starts
    /// another.
    pub fn restart(&mut self) {
        signal(&format!("-{}", self.host.pid()), "KILL");
        self.host = Host::start(&self.config).unwrap_or_else(|e| panic!("{e}"));
    }

    /// Waits until an agent has written a process id to `file`, in the
    /// session's directory.
    pub fn wait_for(&self, file: &str) {
        let file = self.root.join("project").join(file);
        let written = until(Duration::from_secs(60), || read_pid(&file).is_some());
        assert!(written, "{} was not written", file.display());
    }

    fn extension(&self, file: &str) -> PathBuf {
        self.root.join("project/.pi/extensions/rdm").join(file)
    }

    /// Adds a workflow with this body.
    fn workflow(&self, name: &str, body: &str) {
        let script = format!("export const meta = {{ name: '{name}' }}\n{body}\n");
        fs::write(self.extension(&format!("workflows/{name}.js")), script).unwrap();
    }

    fn command(&self) -> Value {
        json!([
            resolve_node().unwrap(),
            self.root.join("pi.mjs"),
            self.root.path
        ])
    }

    /// Calls `Workflow`, with `options` for `createWorkflowTool`.
    pub fn start(&mut self, name: &str, args: Value, options: Value, signal: Value) -> PendingCall {
        let options = self.in_project(options);
        let module = self.host.import(&self.extension("workflow.mjs")).unwrap();
        let create = self.host.export(&module, "createWorkflowTool").unwrap();
        let call = self.host.compile(&TOOL_PARAMS, CALL_TOOL).unwrap();
        self.host
            .start_call(&call, vec![create, options, json!(name), args, signal])
            .unwrap()
    }

    fn in_project(&self, mut options: Value) -> Value {
        options["command"] = self.command();
        options["cwd"] = json!(self.root.join("project"));
        options
    }

    /// Calls `Agent` with these parameters and defaults for the others, with
    /// `options` for `createAgentTool`.
    fn start_role(&mut self, params: Value, options: Value, signal: Value) -> PendingCall {
        let options = self.in_project(options);
        let mut role = json!({
            "description": "planner", "prompt": "plan it", "cwd": ".",
            "model": OTHER_MODEL, "effort": "high",
        });
        let given = params.as_object().unwrap().clone();
        role.as_object_mut().unwrap().extend(given);
        let module = self.host.import(&self.extension("role.mjs")).unwrap();
        let create = self.host.export(&module, "createAgentTool").unwrap();
        let call = self.host.compile(&ROLE_PARAMS, CALL_ROLE).unwrap();
        self.host
            .start_call(&call, vec![create, options, role, signal])
            .unwrap()
    }

    /// The reply of `Agent`, which never throws.
    pub fn role(&mut self, params: Value, options: Value) -> Value {
        let call = self.start_role(params, options, Host::undefined());
        js_ok(self.host.await_call(call), "Agent")
    }

    /// The reply of `Workflow`, which never throws.
    pub fn call(&mut self, name: &str, args: Value, options: Value) -> Value {
        let call = self.start(name, args, options, Host::undefined());
        js_ok(self.host.await_call(call), name)
    }

    /// The value a workflow returned, read from the tool's first text.
    pub fn result(&mut self, name: &str, args: Value) -> Value {
        let reply = self.call(name, args, json!({}));
        assert_ne!(reply["isError"], true, "{reply}");
        serde_json::from_str(text(&reply)).unwrap()
    }

    fn started(&self) -> Vec<Started> {
        let read = |path: PathBuf| fs::read_to_string(path).unwrap_or_default();
        fs::read_dir(self.root.join("calls"))
            .unwrap()
            .map(|entry| {
                let dir = entry.unwrap().path();
                Started {
                    args: serde_json::from_str(&read(dir.join("args.json"))).unwrap(),
                    cwd: read(dir.join("cwd")).into(),
                    env: serde_json::from_str(&read(dir.join("env.json"))).unwrap(),
                    prompts: read(dir.join("prompts.jsonl"))
                        .lines()
                        .map(|line| serde_json::from_str(line).unwrap())
                        .collect(),
                    turns: read(dir.join("turns")).parse().unwrap_or(0),
                    at_once: read(dir.join("at-once")).parse().unwrap(),
                }
            })
            .collect()
    }

    /// The process id of each agent that has started, with its directory under
    /// `calls`.
    fn pids(&self) -> Vec<(PathBuf, u32)> {
        fs::read_dir(self.root.join("calls"))
            .unwrap()
            .map(|entry| {
                let dir = entry.unwrap().path();
                let pid = dir.file_name().unwrap().to_str().unwrap().parse();
                (dir, pid.unwrap())
            })
            .collect()
    }

    /// The most agents that ran at once.
    fn peak(&self) -> u32 {
        let counts = self.started().into_iter().map(|agent| agent.at_once);
        counts.max().unwrap()
    }
}

/// The first text of a tool's reply.
pub fn text(reply: &Value) -> &str {
    reply["content"][0]["text"].as_str().unwrap()
}

/// The text of a call that failed because of the tools, which says so.
pub fn tool_failure(reply: &Value) -> &str {
    assert_eq!(reply["isError"], true, "{reply}");
    assert_eq!(reply["details"]["toolFailure"], true, "{reply}");
    let text = text(reply);
    assert!(text.starts_with("Tool failure"), "{text}");
    text
}

/// The text of a call that failed although the tools worked.
fn other_failure(reply: &Value) -> &str {
    assert_eq!(reply["isError"], true, "{reply}");
    assert!(reply["details"].get("toolFailure").is_none(), "{reply}");
    let text = text(reply);
    assert!(!text.contains("Tool failure"), "{text}");
    text
}

/// A way in which an agent can fail without a word about its work.
pub struct Cause {
    /// What the agent does.
    pub turn: Value,
    /// The time limit it has, in milliseconds.
    pub limit: Option<u32>,
    /// What the failed call has to name.
    pub named: Vec<&'static str>,
}

/// One of each kind. The messages are made up, in the form of real ones.
pub fn causes() -> Vec<Cause> {
    let cause = |turn, limit, named: &[&'static str]| Cause {
        turn,
        limit,
        named: named.to_vec(),
    };
    let reported = |message| {
        cause(
            json!([{"text": "I look."}, {"error": message}]),
            None,
            &[message],
        )
    };
    vec![
        cause(
            json!([{"hang": true}]),
            Some(2000),
            &["time limit of 2 seconds"],
        ),
        cause(
            json!([{"stderr": "some-acp: command not found\n"}, {"exit": 3}]),
            None,
            &["exit code 3", "some-acp: command not found"],
        ),
        reported("Connection lost mid-response. Check the network"),
        reported("You've reached your weekly limit · resets Dec 31, 9am"),
        reported("some-acp requires authentication. Sign in with the agent's own CLI"),
    ]
}

/// `rdm agent-config <platform> --skills` into `out`.
pub fn emit(root: &Root, platform: &str, out: &str) {
    let output = root
        .sandbox
        .rdm()
        .args(["agent-config", platform, "--skills", "--out"])
        .arg(root.join(out))
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
}

/// The schema of `{"count": <integer>}`, for a workflow's own agents.
pub const COUNT_SCHEMA: &str = "{type: 'object', properties: {count: {type: 'integer'}}, required: ['count'], additionalProperties: false}";

/// Agents that find nothing: reviewers of either mode, and an estimator.
pub fn clean_agents() -> Vec<Value> {
    let criteria = json!([[{"answer": {
        "ac": [{"criterion": "It works", "verdict": "demonstrated", "command": "true"}],
        "findings": [],
    }}]]);
    vec![
        json!({"when": "(ac).", "turns": criteria}),
        json!({"when": "(acceptance-criteria).", "turns": criteria}),
        json!({"when": "difficulty-estimation", "turns": [[{"answer": {
            "stem": "phase-1-a", "difficulty": "easy", "justification": "small",
        }}]]}),
        json!({"when": "", "turns": [[{"answer": {"findings": []}}]]}),
    ]
}

fn review_args(project: &Project) -> Value {
    let commit = "0123456789abcdef0123456789abcdef01234567";
    json!({
        "mode": "code", "task": "tidy", "rdmBin": "rdm", "project": "demo",
        "source": project.root.join("project"), "base": commit,
        "expectedHead": commit, "expectedBranch": "task/tidy",
    })
}

#[test]
fn each_emitted_script_runs_to_a_result() {
    let mut agents = clean_agents();
    agents.insert(
        0,
        json!({"when": "[\"src/a.rs\"]", "turns": [[{"answer": {"findings": [], "not_read": []}}]]}),
    );
    let mut project = Project::new(json!(agents));
    emit(&project.root, "claude", "claude");
    for name in [
        "review-refute-fix",
        "plan-review",
        "estimate",
        "standards-sweep",
    ] {
        let file = format!("workflows/rdm-wf-{name}.js");
        let claude = fs::read(project.root.join("claude/.claude").join(&file)).unwrap();
        assert!(
            fs::read(project.extension(&file)).unwrap() == claude,
            "{file}"
        );
    }

    let args = review_args(&project);
    let review = project.result("rdm-wf-review-refute-fix", args);
    assert_eq!(review["outcome"], "reviewed", "{review}");

    let args = json!({"task": "tidy", "rdmBin": "rdm", "project": "demo"});
    let review = project.result("rdm-wf-plan-review", args);
    let unit = &review["units"][0];
    assert_eq!(unit["outcome"], "reviewed", "{review}");
    assert_eq!(unit["coverage"]["failed"], json!([]), "{review}");

    let args = sweep_args(&[("RULE-1", "src/a.rs")]);
    let sweep = project.result("rdm-wf-standards-sweep", args);
    assert_eq!(sweep["outcome"], "no-proposals", "{sweep}");
    assert_eq!(sweep["complete"], true, "{sweep}");

    let args = json!({
        "roadmap": "checkout", "rdmBin": "rdm", "project": "demo",
        "phaseList": [{"stem": "phase-1-a", "status": "not-started"}],
        "model": OTHER_MODEL, "effort": "low",
    });
    let estimate = project.result("rdm-wf-estimate", args);
    let phase = &estimate["estimated"][0];
    assert_eq!(phase["stem"], "phase-1-a", "{estimate}");
    assert_eq!(phase["difficulty"], "easy", "{estimate}");
    assert!(
        phase["writebackScript"]
            .as_str()
            .is_some_and(|script| script.contains("--difficulty easy")),
        "{estimate}"
    );
    let started = project.started();
    let rater = started
        .iter()
        .find(|agent| agent.prompts[0].contains("difficulty-estimation"))
        .unwrap();
    assert_eq!(
        rater.after("--model"),
        Some(OTHER_MODEL),
        "{:?}",
        rater.args
    );
    assert_eq!(rater.after("--thinking"), Some("low"), "{:?}", rater.args);
}

/// The arguments of a sweep over one unit for each of `rules`, a rule and a file.
fn sweep_args(rules: &[(&str, &str)]) -> Value {
    let units: Vec<Value> = rules
        .iter()
        .map(|(rule, file)| {
            json!({
                "rank": 1, "part": 1, "parts": 1, "lines": 9, "score": 9, "module": "src",
                "rule": {"id": rule, "title": "A rule"},
                "document": {"path": "docs/rules.md", "kind": "practice"},
                "files": [file],
            })
        })
        .collect();
    json!({
        "units": {
            "revision": "0123456789abcdef0123456789abcdef01234567", "total": 9,
            "location": "docs/*.md", "fallback": false, "left_out": [], "units": units,
        },
        "knownDeviations": [], "source": "/checkout", "rdmBin": "rdm", "project": "demo",
    })
}

/// Agents of a sweep over the files `src/a.rs` and `src/b.rs`, each as what its
/// prompt contains and what it answers. Each finder reports one breach, the
/// refuters confirm both, and they have two causes.
fn sweep_answers() -> Vec<(&'static str, Value)> {
    let finds = |rule: &str, file: &str| {
        json!({"not_read": [], "findings": [{
            "kind": "violation", "rule_anchor": rule, "rule_text": "Never.", "path": file,
            "symbol": "open", "quote": "it's here", "what_fails": "It does.", "why": "It hurts.",
        }]})
    };
    let confirms = |finding: &str| json!({"verdicts": [{"finding": finding, "verdict": "confirmed", "found": "It is there."}]});
    vec![
        ("[\"src/a.rs\"]", finds("RULE-1", "src/a.rs")),
        ("[\"src/b.rs\"]", finds("RULE-2", "src/b.rs")),
        ("\"finding\": \"c0\"", confirms("c0")),
        ("\"finding\": \"c1\"", confirms("c1")),
        (
            "",
            json!({"clusters": [{"ids": ["c1"], "why": "One."}, {"ids": ["c0"], "why": "Two."}]}),
        ),
    ]
}

#[test]
fn a_sweep_proposes_in_pi_what_it_proposes_in_claude_code() {
    let args = sweep_args(&[("RULE-1", "src/a.rs"), ("RULE-2", "src/b.rs")]);
    let agents: Vec<Value> = sweep_answers()
        .into_iter()
        .map(|(when, answer)| json!({"when": when, "turns": [[{"answer": answer}]]}))
        .collect();
    let mut project = Project::new(json!(agents));
    let pi = project.result("rdm-wf-standards-sweep", args.clone());

    let agent = Agent::scripted(|call| {
        let answers = sweep_answers();
        let mut fitting = answers
            .iter()
            .filter(|(when, _)| call.prompt.contains(when));
        Reply::Value(fitting.next().unwrap().1.clone())
    });
    let script = ".claude/workflows/rdm-wf-standards-sweep.js";
    let claude = run_driver(&Lib::real(), script, args, &agent)
        .unwrap()
        .unwrap();
    let commands = |result: &Value| -> Vec<Value> {
        let proposals = result["proposals"].as_array().unwrap().iter();
        proposals.map(|p| p["command"].clone()).collect()
    };
    assert_eq!(commands(&claude).len(), 2, "{claude}");
    assert_eq!(commands(&pi), commands(&claude));
}

#[test]
fn an_agent_gets_the_model_effort_and_tools_asked_for() {
    let mut project = Project::new(json!([
        {"when": "counts", "turns": [[{"answer": {"count": 1}}]]},
        {"when": "", "turns": [[{"text": "done"}]]},
    ]));
    project.workflow(
        "three",
        &format!(
            "return parallel([
               () => agent('inherits'),
               () => agent('counts', {{model: '{OTHER_MODEL}', effort: 'max', schema: {COUNT_SCHEMA}}}),
               () => agent('is late', {{model: '{LATE_MODEL}', effort: 'low'}}),
             ])"
        ),
    );
    assert_eq!(
        project.result("three", json!({})),
        json!(["done", {"count": 1}, "done"])
    );

    let started = project.started();
    assert_eq!(started.len(), 3);
    for (prompt, model, effort, tools, context) in [
        ("inherits", SESSION_MODEL, "medium", "bash", true),
        ("counts", OTHER_MODEL, "max", "bash,StructuredOutput", false),
        ("is late", LATE_MODEL, "low", "bash", false),
    ] {
        let agent = started
            .iter()
            .find(|agent| agent.prompts[0].starts_with(prompt))
            .unwrap();
        assert_eq!(agent.after("--model"), Some(model), "{:?}", agent.args);
        assert_eq!(agent.after("--thinking"), Some(effort), "{:?}", agent.args);
        assert_eq!(agent.after("--tools"), Some(tools), "{:?}", agent.args);
        assert_eq!(agent.after("--session-id"), Some("the-session"));
        for flag in ["--no-mcp", "--no-skills", "--approve"] {
            assert!(agent.has(flag), "{flag}: {:?}", agent.args);
        }
        assert_eq!(!agent.has("--no-context-files"), context);
        assert!(agent.env["RDM_PI_AGENT"].is_string());
    }
}

#[test]
fn a_wrong_answer_is_asked_for_again() {
    let mut project = Project::new(json!([{"when": "", "turns": [
        [{"text": "one"}],
        [{"answer": {"count": "one"}}],
        [{"answer": {"count": 1}}],
    ]}]));
    project.workflow(
        "count",
        &format!("return agent('count', {{schema: {COUNT_SCHEMA}}})"),
    );
    assert_eq!(project.result("count", json!({})), json!({"count": 1}));

    // An agent that calls no tool has to be prompted again. For the wrong
    // call, pi asks the model again by itself.
    let agent = &project.started()[0];
    assert_eq!(agent.turns, 3);
    assert_eq!(agent.prompts.len(), 2, "{:?}", agent.prompts);
    assert!(agent.prompts[1].contains("StructuredOutput"));
}

#[test]
fn an_agent_fails_after_three_wrong_answers() {
    let mut project = Project::new(json!([
        {"when": "", "turns": [[{"answer": {"count": "one"}}]]},
    ]));
    project.workflow(
        "count",
        &format!("return agent('count', {{label: 'counter', schema: {COUNT_SCHEMA}}})"),
    );
    let reply = project.call("count", json!({}), json!({}));
    let message = other_failure(&reply);
    assert!(message.contains("counter"), "{message}");
    assert!(message.contains("$.count"), "{message}");
    let started = project.started();
    assert_eq!(started.len(), 1);
    assert_eq!(started[0].turns, 3);
}

/// Leaves a job in the background that starts a process after a second, and
/// ends. A second later the process writes its id to `late`: by then, every
/// process that ran when the command ended is gone.
pub const START_LATE: &str =
    r#"sh -c 'sleep 1; sh -c "sleep 1; echo \$\$ > late; exec sleep 600" &' &"#;
/// Starts a process in a process group of its own, writes its id to `apart`,
/// and waits for it.
const START_APART: &str = "bash -c 'set -m; sleep 600 & echo $! > apart; wait'";

/// The work of a role that is killed within it, and of one that comes after it
/// in the same directory. The first names its pi in `role` and its shell in
/// `running`, and does not end.
pub const CUT_OFF_WORK: &str = "if test -e work; then cp work found; else
    echo half > work; echo $PPID > role; echo $$ > running; exec sleep 600; fi";

/// What an agent does that leaves a process behind in every way the extension
/// can find, and is then busy with a command that ignores SIGTERM. Each writes
/// its process id to one of [`BUSY_FILES`].
fn busy_turn() -> Value {
    json!([
        {"bash": "sleep 600 & echo $! > background"},
        {"bash": START_LATE},
        {"bash": format!("{START_APART} &")},
        {"start": "echo $$ > pis-own; exec sleep 600"},
        {"bash": "trap '' TERM; echo $$ > running; while :; do sleep 1; done"},
    ])
}
const BUSY_FILES: [&str; 5] = ["background", "late", "apart", "pis-own", "running"];

/// Starts a call with an abort signal, aborts it when each of `files` names a
/// process, and checks that those and the agents have ended by the time the
/// call has. Returns its reply.
fn cancel(
    project: &mut Project,
    files: &[&str],
    start: impl FnOnce(&mut Project, Value) -> PendingCall,
) -> Value {
    let controller = project.host.construct("AbortController", vec![]).unwrap();
    let signal = project.host.get_ref(&controller, "signal").unwrap();
    let call = start(project, signal);
    let files: Vec<PathBuf> = files
        .iter()
        .map(|name| project.root.join("project").join(name))
        .collect();
    let _reaper = files.iter().fold(Reaper::new(&[]), |reaper, file| {
        reaper.pid_file(file.clone())
    });
    assert!(until(Duration::from_secs(60), || {
        files.iter().all(|file| read_pid(file).is_some())
    }));
    let mut pids: Vec<(PathBuf, u32)> = files
        .iter()
        .map(|file| (file.clone(), read_pid(file).unwrap()))
        .collect();
    pids.extend(project.pids());

    project.host.invoke(&controller, "abort", vec![]).unwrap();
    let end = project.host.await_call(call);
    for (process, pid) in pids {
        let gone = gone_within(pid, Duration::from_secs(2));
        assert!(gone, "{} is alive", process.display());
    }
    js_ok(end, "a cancelled call")
}

#[test]
fn cancelling_fails_the_call_and_ends_the_agents() {
    let mut project = Project::new(json!([
        {"when": "commands", "turns": [busy_turn()]},
        {"when": "stubborn", "ignoresSigterm": true, "turns": [[
            {"bash": "echo $PPID > stubborn"},
            {"hang": true},
        ]]},
    ]));
    project.workflow(
        "both",
        "await parallel([() => agent('commands'), () => agent('stubborn')])
         return {outcome: 'reviewed'}",
    );
    let files = [&BUSY_FILES[..], &["stubborn"]].concat();
    let end = cancel(&mut project, &files, |project, signal| {
        project.start("both", json!({}), json!({}), signal)
    });
    let message = tool_failure(&end);
    assert!(message.contains("cancelled"), "{message}");
}

#[test]
fn ended_commands_leave_only_what_they_started() {
    let background = ["one", "two", "three"];
    let mut turn: Vec<Value> = background
        .iter()
        .map(|name| json!({"bash": format!("echo $$ >> shells; sleep 600 & echo $! > {name}")}))
        .collect();
    turn.extend(vec![json!({"bash": "echo $$ >> shells"}); 10]);
    turn.push(json!({"start": "echo $$ > last"}));
    turn.push(json!({"hang": true}));
    let mut project = Project::new(json!([{"when": "", "turns": [turn]}]));
    project.workflow("run", "return agent('run them')");
    let _call = project.start("run", json!({}), json!({}), Host::undefined());
    let background = background.map(|name| project.root.join("project").join(name));
    let _reaper = background.iter().fold(Reaper::new(&[]), |reaper, file| {
        reaper.pid_file(file.clone())
    });
    let last = project.root.join("project/last");
    assert!(until(Duration::from_secs(60), || read_pid(&last).is_some()));

    // The shells led their process groups, so these exist only as long as
    // something else is in them.
    let shells = fs::read_to_string(project.root.join("project/shells")).unwrap();
    let shells: Vec<u32> = shells.lines().map(|id| id.parse().unwrap()).collect();
    assert_eq!(shells.len(), 13);
    let left = || shells.iter().filter(|shell| group_alive(**shell)).count();
    // What marks an empty group goes after a later command.
    assert!((3..=6).contains(&left()), "{} groups are left", left());

    // Killed, the host can end nothing. Only the background commands stay.
    drop(project.host);
    for file in &background {
        signal(&read_pid(file).unwrap().to_string(), "KILL");
    }
    let ended = until(Duration::from_secs(5), || left() == 0);
    assert!(ended, "{} groups are left", left());
}

#[test]
fn a_script_that_leaves_an_agent_running_still_returns() {
    let mut project = Project::new(json!([
        {"when": "hangs", "turns": [[{"hang": true}]]},
        {"when": "works", "turns": [[{"gather": 2}, {"text": "done"}]]},
    ]));
    project.workflow("leaves", "agent('hangs')\nreturn agent('works')");
    assert_eq!(project.result("leaves", json!({})), "done");
    assert_eq!(project.started().len(), 2);
}

#[test]
fn a_tool_failure_of_one_agent_ends_the_others() {
    let mut project = Project::new(json!([
        {"when": "hangs", "turns": [[{"hang": true}]]},
        {"when": "breaks", "turns": [[{"gather": 2}, {"exit": 3}]]},
    ]));
    project.workflow(
        "both",
        "return parallel(['hangs', 'breaks'].map(label => () => agent(label, {label})))",
    );
    // The limit ends the test if nothing else ends the agent that hangs.
    let reply = project.call("both", json!({}), json!({"agentTimeoutMs": 30_000}));
    let message = tool_failure(&reply);
    assert!(message.contains("agent 'breaks'"), "{message}");
    assert!(message.contains("exit code 3"), "{message}");

    let shown = reply["updates"].as_array().unwrap().last().unwrap();
    let shown = shown.as_str().unwrap();
    assert!(shown.contains("agent 'hangs': cancelled"), "{shown}");
    let pids = project.pids();
    assert_eq!(pids.len(), 2);
    for (process, pid) in pids {
        let gone = gone_within(pid, Duration::from_secs(2));
        assert!(gone, "{} is alive", process.display());
    }
}

#[test]
fn a_review_with_a_failed_reviewer_does_not_approve() {
    let wrong = json!({"when": "(correctness).", "turns": [[{"answer": {"findings": "none"}}]]});
    let mut agents = vec![wrong];
    agents.extend(clean_agents());
    let mut project = Project::new(json!(agents));
    let args = review_args(&project);
    let review = project.result("rdm-wf-review-refute-fix", args);
    assert_ne!(review["outcome"], "reviewed", "{review}");
    let has = |list: &str| {
        let names = review["reviewCoverage"][list].as_array().unwrap();
        names.contains(&json!("correctness"))
    };
    assert!(has("failed") && !has("ran"), "{review}");
}

#[test]
fn an_unknown_model_fails_the_call() {
    let mut project = Project::new(json!([]));
    project.workflow(
        "unknown",
        "await parallel([() => agent('x', {model: 'acp/claude/opsu'})])
         return {outcome: 'reviewed'}",
    );
    let reply = project.call("unknown", json!({}), json!({}));
    let message = tool_failure(&reply);
    assert!(message.contains("acp/claude/opsu"), "{message}");
    assert!(project.started().is_empty());
}

#[test]
fn an_unsupported_option_fails_the_call() {
    let mut project = Project::new(json!([]));
    project.workflow(
        "typed",
        "await parallel([() => agent('x', {label: 'typist', agentType: 'reviewer'})])
         return {outcome: 'reviewed'}",
    );
    let reply = project.call("typed", json!({}), json!({}));
    let message = tool_failure(&reply);
    assert!(message.contains("typist"), "{message}");
    assert!(message.contains("agentType"), "{message}");
    assert!(project.started().is_empty());
}

#[test]
fn a_long_result_is_returned_as_a_file() {
    let mut project = Project::new(json!([]));
    let long = "x".repeat(49 * 1024);
    let result = json!({"outcome": "rework", "summary": "Two defects", "findings": long});
    project.workflow("long", "return args");
    let reply = project.call("long", result.clone(), json!({}));
    let text: Vec<&str> = reply["content"]
        .as_array()
        .unwrap()
        .iter()
        .map(|part| part["text"].as_str().unwrap())
        .collect();
    let text = text.join("\n");
    let file = reply["details"]["file"].as_str().unwrap();
    assert!(text.len() < 1000, "{} bytes", text.len());
    for part in ["rework", "Two defects", file] {
        assert!(text.contains(part), "{text}");
    }
    let written: Value = serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
    assert_eq!(written, result);
}

#[test]
fn the_agent_limit_can_be_set() {
    let run = |minutes: &str| {
        let project = Project::with_env(
            json!([
                {"when": "slow", "turns": [[{"sleep": 1}, {"text": "done"}]]},
                {"when": "silent", "turns": [[{"hang": true}]]},
            ]),
            &[(LIMIT_VARIABLE, minutes)],
        );
        project.workflow("run", "return agent(args)");
        project
    };

    let started = Instant::now();
    let mut project = run("0.05");
    let reply = project.call("run", json!("silent"), json!({}));
    let message = tool_failure(&reply);
    assert!(started.elapsed() >= Duration::from_secs(3));
    assert!(message.contains("3 seconds"), "{message}");
    assert!(message.contains(LIMIT_VARIABLE), "{message}");

    assert_eq!(run("0").result("run", json!("slow")), json!("done"));

    let mut project = run("ten");
    let reply = project.call("run", json!("slow"), json!({}));
    let message = tool_failure(&reply);
    assert!(message.contains(LIMIT_VARIABLE), "{message}");
    assert!(project.started().is_empty());
}

#[test]
fn waiting_for_a_slot_does_not_count() {
    let mut project = Project::new(json!([
        {"when": "slow", "turns": [[{"sleep": 6}, {"text": "done"}]]},
        {"when": "quick", "turns": [[{"text": "done"}]]},
    ]));
    project.workflow(
        "queue",
        "return Promise.all([agent('slow'), agent('slow'), agent('quick')])",
    );
    let options = json!({"maxAgents": 1, "agentTimeoutMs": 10_000});
    let reply = project.call("queue", json!({}), options);
    let result: Value = serde_json::from_str(text(&reply)).unwrap();
    assert_eq!(result, json!(["done", "done", "done"]));
    assert_eq!(project.peak(), 1);
}

#[test]
fn eight_agents_run_at_once() {
    let mut project = Project::new(json!([
        {"when": "", "turns": [[{"gather": 8}, {"text": "done"}]]},
    ]));
    project.workflow(
        "many",
        "return Promise.all(args.map(prompt => agent(prompt)))",
    );
    let result = project.result("many", json!(vec!["work"; 11]));
    assert_eq!(result, json!(vec!["done"; 11]));
    assert_eq!(project.peak(), 8);
}

#[test]
fn a_call_shows_its_progress_and_keeps_each_agents_stderr() {
    let mut project = Project::new(json!([
        {"when": "works", "turns": [[{"stderr": "a warning"}, {"text": "done"}]]},
        {"when": "is silent", "turns": [[{"text": ""}]]},
    ]));
    project.workflow(
        "stages",
        "phase('Find')
         log('one by one')
         await agent('works', {label: 'worker'})
         return pipeline([1, 2],
           item => item === 1 ? agent('is silent', {label: 'silent one'}) : item * 10,
           (value, item, index) => [value, item, index])",
    );
    let reply = project.call("stages", json!({}), json!({}));
    assert_eq!(text(&reply), "[null,[20,2,1]]");

    let shown = reply["updates"].as_array().unwrap().last().unwrap();
    let (before, last) = shown.as_str().unwrap().rsplit_once('\n').unwrap();
    assert_eq!(
        before,
        "phase: Find\none by one\nworker: started\nworker: answered\nsilent one: started"
    );
    assert!(
        last.contains("silent one") && last.contains("final message"),
        "{last}"
    );

    let mut worker = reply["details"]["agents"][0].clone();
    assert!(worker["seconds"].take().is_u64());
    assert_eq!(
        worker,
        json!({
            "label": "worker", "phase": "Find", "model": SESSION_MODEL,
            "thinking": "medium", "seconds": null, "stderr": "a warning",
        })
    );
}

#[test]
fn run_agent_needs_no_limit() {
    let mut project = Project::new(json!([{"when": "", "turns": [[{"text": "done"}]]}]));
    let agent = project
        .host
        .import(&project.extension("agent.mjs"))
        .unwrap();
    let options = json!({
        "prompt": "work", "label": "worker", "model": OTHER_MODEL, "thinking": "high",
        "tools": ["bash", "edit"], "cwd": project.root.path, "sessionId": "s",
        "trusted": false, "command": project.command(),
    });
    let answer = project.host.call_export(&agent, "runAgent", vec![options]);
    assert_eq!(js_ok(answer, "runAgent"), json!("done"));
    let args = &project.started()[0].args;
    assert!(args.contains(&"bash,edit".to_owned()), "{args:?}");
    assert!(args.contains(&"--no-approve".to_owned()), "{args:?}");
}

#[test]
fn a_role_runs_as_asked_and_returns_its_final_message() {
    let mut project = Project::new(json!([{"when": "plan it", "turns": [
        [{"text": "I look around."}, {"bash": "true"}, {"stderr": "a warning"}],
        [{"text": "The plan is saved."}],
    ]}]));
    let elsewhere = project.root.mkdir("worktree");
    let reply = project.role(json!({"cwd": "../worktree"}), json!({}));
    assert_eq!(text(&reply), "The plan is saved.");
    assert_ne!(reply["isError"], true, "{reply}");

    let mut details = reply["details"].clone();
    assert!(details["seconds"].take().is_u64(), "{reply}");
    assert_eq!(
        details,
        json!({
            "label": "planner", "model": OTHER_MODEL, "effort": "high",
            "seconds": null, "stderr": "a warning",
        })
    );
    let updates = reply["updates"].as_array().unwrap();
    let shown = |text: &str| {
        updates.iter().any(|update| {
            let update = update.as_str().unwrap();
            update.contains("planner") && update.contains(text)
        })
    };
    assert!(shown("I look around."), "{updates:?}");

    let started = project.started();
    assert_eq!(started.len(), 1);
    let role = &started[0];
    assert_eq!(role.cwd, elsewhere);
    assert_eq!(role.prompts, ["plan it"]);
    assert_eq!(role.after("--model"), Some(OTHER_MODEL));
    assert_eq!(role.after("--thinking"), Some("high"));
    assert_eq!(role.after("--session-id"), Some("the-session"));
    assert!(role.has("--no-prompt-templates") && role.has("--no-context-files"));
    for flag in ["--tools", "--no-mcp", "--no-skills"] {
        assert!(!role.has(flag), "{flag}: {:?}", role.args);
    }
}

#[test]
fn a_role_reports_a_tool_failure() {
    let mut project = Project::new(json!([]));
    for Cause { turn, limit, named } in causes() {
        project.play(json!([{"when": "", "turns": [turn]}]));
        let mut params = json!({});
        if let Some(ms) = limit {
            params["timeout_minutes"] = json!(f64::from(ms) / 60_000.0);
        }
        let reply = project.role(params, json!({}));
        let message = tool_failure(&reply);
        for part in [&["planner"], &named[..]].concat() {
            assert!(message.contains(part), "no {part:?} in {message}");
        }
    }

    // An agent that worked to its end and said nothing is no failure of the
    // tools.
    for (turns, cause) in [
        (
            json!([[{"text": "I start."}, {"bash": "true"}], [{"text": ""}]]),
            "without a final message",
        ),
        (json!([[{"cut": "The plan is"}]]), "cut off"),
    ] {
        project.play(json!([{"when": "", "turns": turns}]));
        let reply = project.role(json!({}), json!({}));
        let message = other_failure(&reply);
        assert!(message.contains("planner"), "{message}");
        assert!(message.contains(cause), "{message}");
    }
}

#[test]
fn a_failed_call_keeps_each_agents_stderr() {
    let long = format!("{}the cause", "x".repeat(2000));
    let mut project = Project::new(json!([
        {"when": "", "turns": [[{"stderr": long}, {"exit": 1}]]},
    ]));
    project.workflow("run", "return agent('run')");
    let reply = project.call("run", json!({}), json!({}));
    let message = tool_failure(&reply);
    assert!(message.contains("xthe cause"), "{message}");
    assert!(message.len() < 1000, "{message}");
    assert_eq!(reply["details"]["agents"][0]["stderr"], long);
}

#[test]
fn a_result_that_cannot_be_written_is_a_tool_failure() {
    let mut project = Project::new(json!([
        {"when": "", "turns": [[{"stderr": "a warning"}, {"text": "done"}]]},
    ]));
    // The agent needs the temporary directory too, so it goes only afterwards.
    project.workflow(
        "run",
        "const answer = await agent('work', {label: 'worker'})
         process.env.TMPDIR = args
         return answer",
    );
    let missing = project.root.join("gone");
    let reply = project.call("run", json!(missing), json!({}));
    let message = tool_failure(&reply);
    assert!(message.contains(missing.to_str().unwrap()), "{message}");
    let agents = reply["details"]["agents"].as_array().unwrap();
    assert_eq!(agents.len(), 1, "{reply}");
    assert_eq!(agents[0]["label"], "worker");
    assert_eq!(agents[0]["stderr"], "a warning");
}

#[test]
fn cancelling_a_role_ends_what_it_started() {
    let mut project = Project::new(json!([{"when": "", "turns": [busy_turn()]}]));
    let reply = cancel(&mut project, &BUSY_FILES, |project, signal| {
        project.start_role(json!({}), json!({}), signal)
    });
    let message = tool_failure(&reply);
    assert!(message.contains("planner"), "{message}");
    assert!(message.contains("cancelled"), "{message}");
}

#[test]
fn a_killed_role_can_run_again() {
    let mut project = Project::new(json!([{"when": "", "turns": [
        [{"bash": CUT_OFF_WORK}], [{"text": "It is done."}],
    ]}]));
    for (cwd, whole_session) in [("one", false), ("two", true)] {
        let dir = project.root.mkdir(cwd);
        let _reaper = Reaper::new(&[]).pid_file(dir.join("running"));
        let params = json!({"cwd": dir});
        let call = project.start_role(params.clone(), json!({}), Host::undefined());
        let running = || read_pid(&dir.join("running")).is_some();
        assert!(until(Duration::from_secs(60), running), "{cwd}");
        if whole_session {
            project.restart();
        } else {
            let role = read_pid(&dir.join("role")).unwrap();
            signal(&role.to_string(), "KILL");
            let reply = js_ok(project.host.await_call(call), "a killed role");
            let message = tool_failure(&reply);
            assert!(message.contains("SIGKILL"), "{message}");
        }

        let reply = project.role(params, json!({}));
        assert_eq!(text(&reply), "It is done.", "{cwd}");
        let found = fs::read_to_string(dir.join("found")).unwrap();
        assert_eq!(found, "half\n", "{cwd}");
    }
}

#[test]
fn a_role_can_be_cancelled_while_pi_looks_for_its_model() {
    let mut project = Project::new(json!([]));
    let controller = project.host.construct("AbortController", vec![]).unwrap();
    let signal = project.host.get_ref(&controller, "signal").unwrap();
    let options = json!({"cancelsRefresh": controller});
    let started = Instant::now();
    let call = project.start_role(json!({"model": LATE_MODEL}), options, signal);
    let reply = js_ok(project.host.await_call(call), "a cancelled role");
    let message = tool_failure(&reply);
    // Without the signal, it would end when the refresh has had its 30 seconds.
    assert!(started.elapsed() < Duration::from_secs(30));
    assert!(message.contains("planner"), "{message}");
    assert!(message.contains("cancelled"), "{message}");
    assert!(project.started().is_empty());
}

#[test]
fn a_role_has_no_time_limit_of_its_own() {
    let agents = json!([{"when": "", "turns": [[{"sleep": 3}, {"text": "done"}]]}]);
    let mut project = Project::with_env(agents, &[(LIMIT_VARIABLE, "0.02")]);
    let reply = project.role(json!({}), json!({}));
    assert_eq!(text(&reply), "done");
    let timers = reply["timers"].as_array().unwrap();
    let longest = timers.iter().filter_map(Value::as_f64).fold(0.0, f64::max);
    assert!(longest <= 60_000.0, "{timers:?}");
}

#[test]
fn a_role_has_only_the_trust_the_user_gave() {
    let mut project = Project::new(json!([{"when": "", "turns": [[{"text": "done"}]]}]));
    let session = project.root.join("project");
    project.root.mkdir("worktree");
    std::os::unix::fs::symlink(&session, project.root.join("link")).unwrap();
    for (prompt, cwd, trusted, flag) in [
        ("one", ".", true, Some("--approve")),
        ("two", "../link", true, Some("--approve")),
        ("three", ".", false, Some("--no-approve")),
        ("four", "../worktree", true, None),
        ("five", "../worktree", false, None),
    ] {
        project.role(
            json!({"prompt": prompt, "cwd": cwd}),
            json!({"trusted": trusted}),
        );
        let started = project.started();
        let role = started.iter().find(|role| role.prompts == [prompt]);
        let role = role.unwrap();
        for other in ["--approve", "--no-approve"] {
            let expected = flag == Some(other);
            assert_eq!(role.has(other), expected, "{prompt}: {:?}", role.args);
        }
    }
}

#[test]
fn a_role_that_cannot_start_names_the_cause() {
    let mut project = Project::new(json!([]));
    let missing = project.root.join("gone");
    let missing = missing.to_str().unwrap();
    let file = project.extension("role.mjs");
    let file = file.to_str().unwrap();
    for (params, cause) in [
        (json!({"cwd": missing}), missing),
        (json!({"cwd": file}), file),
        (json!({"model": "acp/claude/opsu"}), "acp/claude/opsu"),
    ] {
        let reply = project.role(params, json!({}));
        let message = tool_failure(&reply);
        assert!(message.contains("planner"), "{message}");
        assert!(message.contains(cause), "{message}");
    }
    assert!(project.started().is_empty());
}

#[test]
fn a_long_final_message_is_returned_as_a_file() {
    let long = format!("The plan is saved. {}", "é".repeat(25 * 1024));
    let mut project = Project::new(json!([{"when": "", "turns": [[{"text": long}]]}]));
    let reply = project.role(json!({}), json!({}));
    let shown = text(&reply);
    assert!(shown.len() < 10_000, "{} bytes", shown.len());
    let file = reply["details"]["file"].as_str().unwrap();
    assert!(shown.contains("The plan is saved. é"), "{shown}");
    assert!(shown.contains(file), "{shown}");
    assert_eq!(fs::read_to_string(file).unwrap(), long);
}

/// Notes ids as `onSession`, and returns them.
const NOTES: &str = "const ids = []; return {note: id => {ids.push(id);}, ids: () => ids};";

#[test]
fn the_sessions_of_agents_are_reported() {
    let mut project = Project::new(json!([
        {"when": "first", "turns": [[{"acp": "acp-1"}, {"text": "done"}]]},
        // It owes an answer, and the first prompt cannot say its session.
        {"when": "second", "turns": [
            [{"unstored": "acp-2"}, {"text": "I look."}],
            [{"acp": "acp-2"}, {"answer": {"count": 1}}],
        ]},
        {"when": "dies", "turns": [[{"acp": "acp-3"}, {"exit": 3}]]},
        {"when": "plan it", "turns": [[{"acp": "acp-4"}, {"text": "The plan."}]]},
        {"when": "asked by pi", "turns": [[{"acp": "of-the-payload"}, {"text": "done"}]]},
    ]));
    project.workflow(
        "two",
        &format!(
            "await agent('first', {{model: '{OTHER_MODEL}'}});
             return agent('second', {{model: '{OTHER_MODEL}', schema: {COUNT_SCHEMA}}})"
        ),
    );
    project.workflow(
        "dies",
        &format!("return agent('dies', {{model: '{OTHER_MODEL}'}})"),
    );
    project.workflow("own", "return agent('asked by pi')");
    let mut sessions = |call: &mut dyn FnMut(&mut Project, Value) -> Value| {
        let notes = project.host.compile(&[], NOTES).unwrap();
        let notes = js_ok(project.host.call(&notes, vec![]), "the notes");
        let reply = call(&mut project, json!({"onSession": notes["note"]}));
        let ids = project.host.call(&notes["ids"], vec![]);
        (reply, js_ok(ids, "the ids"))
    };

    let (reply, ids) = sessions(&mut |project, options| project.call("two", json!({}), options));
    assert_eq!(text(&reply), r#"{"count":1}"#);
    // Neither has the session of the pi that started them, which asked no
    // model itself.
    assert_eq!(ids, json!(["acp-1", "acp-2"]));
    let (reply, ids) = sessions(&mut |project, options| project.call("dies", json!({}), options));
    tool_failure(&reply);
    assert_eq!(ids, json!(["acp-3"]));
    let (reply, ids) = sessions(&mut |project, options| project.role(json!({}), options));
    assert_eq!(text(&reply), "The plan.");
    assert_eq!(ids, json!(["acp-4"]));
    // On the model of the session, `anthropic/opus`.
    let (_, ids) = sessions(&mut |project, options| project.call("own", json!({}), options));
    assert_eq!(ids, json!(["the-session"]));
}

/// The session of a user, as pi has it, whose sessions the extension keeps.
/// `asks` is one request to a model, `notes` tells it so many sessions of
/// agents, `starts` is the start of a session with these entries, and `named`
/// gives what its commands see.
const KEEPER: &str = r#"
const handlers = new Map();
const stored = [];
let writable = true;
const note = keepSessions({
  on: (event, handler) => handlers.set(event, handler),
  appendEntry: (customType, data) => {
    if (!writable) throw new Error('no space left on device');
    stored.push({type: 'custom', customType, data});
  },
});
return {
  asks: async (provider, sessionId) => {
    const context = {model: {provider, id: 'any'}, sessionManager: {getSessionId: () => 'pis-own'}};
    await handlers.get('context')({messages: []}, context);
    await handlers.get('before_provider_request')({payload: {sessionId}}, context);
  },
  fails: () => {writable = false;},
  note,
  notes: count => {for (let id = 1; id <= count; id++) note(`id-${id}`);},
  starts: (entries, branch) => handlers.get('session_start')({reason: 'resume'},
    {sessionManager: {getEntries: () => entries, getBranch: () => branch}}),
  stored: () => stored,
  named: () => process.env.RDM_RUN_SESSION_UUIDS ?? null,
};
"#;

/// A session whose sessions are kept, in a process that inherited those of
/// another.
struct Keeper {
    project: Project,
    functions: Value,
}

impl Keeper {
    fn new() -> Self {
        let mut project =
            Project::with_env(json!([]), &[("RDM_RUN_SESSION_UUIDS", "a-foreign-one")]);
        let module = project
            .host
            .import(&project.extension("sessions.mjs"))
            .unwrap();
        let keep = project.host.export(&module, "keepSessions").unwrap();
        let make = project.host.compile(&["keepSessions"], KEEPER).unwrap();
        let functions = js_ok(project.host.call(&make, vec![keep]), "the session");
        Self { project, functions }
    }

    fn send(&mut self, function: &str, args: Vec<Value>) -> Value {
        let sent = self.project.host.call(&self.functions[function], args);
        js_ok(sent, function)
    }

    fn asks(&mut self, provider: &str, session: &str) {
        self.send("asks", vec![json!(provider), json!(session)]);
    }

    /// What the variable names.
    fn named(&mut self) -> Vec<String> {
        let named = self.send("named", vec![]);
        let ids = named.as_str().map(|ids| ids.split(',').map(str::to_owned));
        ids.into_iter().flatten().collect()
    }
}

#[test]
fn a_session_that_cannot_be_stored_is_still_named() {
    let mut session = Keeper::new();
    session.asks("acp", "acp-1");
    session.send("fails", vec![]);
    session.asks("acp", "acp-2");
    session.send("note", vec![json!("of-an-agent")]);
    assert_eq!(session.named(), ["acp-1", "acp-2", "of-an-agent"]);
    let stored = session.send("stored", vec![]);
    assert_eq!(stored.as_array().unwrap().len(), 1, "{stored}");

    // A model that pi asks itself has no session but pi's.
    for _ in 0..3 {
        session.asks("anthropic", "of-the-payload");
    }
    session.asks("acp", "acp-2");
    let named = ["acp-1", "acp-2", "of-an-agent", "pis-own"];
    assert_eq!(session.named(), named);
}

#[test]
fn a_session_names_its_last_thousand_sessions() {
    let mut session = Keeper::new();
    assert!(session.named().is_empty(), "{:?}", session.named());

    session.send("notes", vec![json!(1005)]);
    let last: Vec<String> = (6..=1005).map(|id| format!("id-{id}")).collect();
    assert_eq!(session.named(), last);
    session.send("note", vec![json!("id-3")]);
    session.send("note", vec![json!("id-1005")]);
    assert_eq!(session.named(), last);
    let stored = session.send("stored", vec![]);
    let stored = stored.as_array().unwrap();
    assert_eq!(stored.len(), 1005);

    // A fork names the sessions of a branch it left, too.
    let others = [
        json!({"type": "message", "message": {"role": "user", "content": "go"}}),
        json!({"type": "custom", "customType": "another", "data": {"id": "no-session"}}),
    ];
    let entries = [&others[..], stored, &others[..]].concat();
    session.send("starts", vec![json!(entries), json!([stored[0]])]);
    assert_eq!(session.named(), last);
    session.send("starts", vec![json!(others), json!([])]);
    assert!(session.named().is_empty(), "{:?}", session.named());
}

/// Wraps a tool as the extension does, and returns functions that send what pi
/// sends with an agent behind it, in the parts a test puts in order. `reports`
/// is the agent's report of a call, by an id of the agent's own: the first form
/// has no parameters yet. `ends` is its report that the call has ended, `ask`
/// is pi's call of the tool, and `request` is pi's next request to a model,
/// which has the results of all calls so far.
const CALLER: &str = r#"
const handlers = new Map();
const results = [];
const keep = keepUndelivered({on: (event, handler) => handlers.set(event, handler)});
const tool = keep(create(options));
const update = data => handlers.get('provider_stream_event')({data: {sessionId: 's', update: data}}, {});
const context = {
  cwd: options.cwd,
  model: {provider: 'acp', id: 'claude/opus'},
  thinkingLevel: 'medium',
  isProjectTrusted: () => true,
  sessionManager: {getSessionId: () => 'the-session'},
  modelRegistry: {find: (provider, id) => ({provider, id})},
};
return {
  reports: (toolCallId, json) => {
    update({toolCallId, rawInput: {}, status: 'pending'});
    update({toolCallId, rawInput: JSON.parse(json)});
  },
  ends: (toolCallId, status) => update({toolCallId, status}),
  ask: async (toolCallId, json, signal) => {
    const result = await tool.execute(toolCallId, JSON.parse(json), signal, undefined, context);
    results.push({role: 'toolResult', toolCallId, content: result.content});
    return result;
  },
  request: provider => handlers.get('context')(
    {messages: [{role: 'user', content: 'go'}, ...results]}, {model: {provider, id: 'any'}}),
  turnEnds: stopReason => handlers.get('message_end')({message: {role: 'assistant', content: [], stopReason}}, {}),
};
"#;

/// A tool, with the parameters of one call as JSON, in two orders of the keys,
/// and those of another call, which differ in one value.
struct Tool {
    module: &'static str,
    create: &'static str,
    same: [&'static str; 2],
    other: &'static str,
}

const WORKFLOW: Tool = Tool {
    module: "workflow.mjs",
    create: "createWorkflowTool",
    same: [
        r#"{"name": "one", "args": {"a": 1, "b": [{"x": 1, "y": 2}]}}"#,
        r#"{"args": {"b": [{"y": 2, "x": 1}], "a": 1}, "name": "one"}"#,
    ],
    other: r#"{"name": "one", "args": {"a": 1, "b": [{"x": 1, "y": 3}]}}"#,
};
const AGENT: Tool = Tool {
    module: "role.mjs",
    create: "createAgentTool",
    same: [
        r#"{"description": "worker", "prompt": "work", "cwd": ".", "model": "acp/claude/opus", "effort": "high"}"#,
        r#"{"effort": "high", "model": "acp/claude/opus", "cwd": ".", "prompt": "work", "description": "worker"}"#,
    ],
    other: r#"{"description": "worker", "prompt": "rest", "cwd": ".", "model": "acp/claude/opus", "effort": "high"}"#,
};

/// Runs until the test lets it go on, or its project is gone.
const WAITS: &str = "echo $$ > begun; while test -e begun && ! test -e go-on; do sleep 0.05; done";

/// One tool, wrapped, whose only agent plays `turns`.
struct Caller {
    project: Project,
    /// The parameters of the call it makes, in two orders of the keys.
    parameters: [&'static str; 2],
    functions: Value,
}

impl Caller {
    fn new(tool: &Tool, turns: &Value) -> Self {
        let mut project = Project::new(json!([]));
        project.workflow("one", "return agent('work', {effort: 'high'})");
        let host = |project: &mut Project, file, name| {
            let module = project.host.import(&project.extension(file)).unwrap();
            project.host.export(&module, name).unwrap()
        };
        let keep = host(&mut project, "undelivered.mjs", "keepUndelivered");
        let create = host(&mut project, tool.module, tool.create);
        let options = project.in_project(json!({}));
        let params = ["keepUndelivered", "create", "options"];
        let make = project.host.compile(&params, CALLER).unwrap();
        let functions = project.host.call(&make, vec![keep, create, options]);
        let caller = Self {
            project,
            parameters: tool.same,
            functions: js_ok(functions, "the wrapped tool"),
        };
        caller.play(turns);
        caller
    }

    fn play(&self, turns: &Value) {
        self.project.play(json!([{"when": "", "turns": turns}]));
    }

    fn send(&mut self, function: &str, args: Vec<Value>) {
        let sent = self.project.host.call(&self.functions[function], args);
        js_ok(sent, function);
    }

    fn reports(&mut self, report: &str) {
        self.send("reports", vec![json!(report), json!(self.parameters[0])]);
    }

    fn ends(&mut self, report: &str, status: &str) {
        self.send("ends", vec![json!(report), json!(status)]);
    }

    /// The agent stops waiting for a call. This is its report of that.
    fn gives_up(&mut self, report: &str) {
        self.ends(report, "failed");
    }

    fn request(&mut self, provider: &str) {
        self.send("request", vec![json!(provider)]);
    }

    /// The agent gets the result it waited for.
    fn receives(&mut self, report: &str) {
        self.request("acp");
        self.ends(report, "completed");
    }

    fn turn_ends(&mut self, reason: &str) {
        self.send("turnEnds", vec![json!(reason)]);
    }

    /// Starts the call, and returns when the tool has it.
    fn start(&mut self, id: &str, order: usize, signal: Value) -> PendingCall {
        let args = vec![json!(id), json!(self.parameters[order]), signal];
        let ask = &self.functions["ask"];
        let call = self.project.host.start_call(ask, args).unwrap();
        self.project.host.flush().unwrap();
        call
    }

    /// Starts the call, and returns when its agent [waits](WAITS).
    fn start_waiting(&mut self, id: &str, signal: Value) -> PendingCall {
        let call = self.start(id, 0, signal);
        self.project.wait_for("begun");
        call
    }

    fn finish(&mut self, call: PendingCall) -> Value {
        js_ok(self.project.host.await_call(call), "a wrapped tool")
    }

    fn ask(&mut self, id: &str) -> Value {
        let call = self.start(id, 0, Host::undefined());
        self.finish(call)
    }

    fn go_on(&self) {
        fs::write(self.project.root.join("project/go-on"), "").unwrap();
    }

    fn runs(&self) -> usize {
        self.project.started().len()
    }
}

fn texts(reply: &Value) -> Vec<&str> {
    let parts = reply["content"].as_array().unwrap().iter();
    parts.map(|part| part["text"].as_str().unwrap()).collect()
}

/// Checks that the text behind a result that was handed over says how long ago
/// its call ended.
pub fn assert_tells_its_age(note: &str) {
    let age = Regex::new(r"\b\d+(\.\d+)? (second|minute|hour)").unwrap();
    assert!(age.is_match(note), "{note}");
}

/// Checks that `reply` is the result `first`, handed over: everything in it,
/// and behind that one text more.
fn assert_handed_over(reply: &Value, first: &Value) {
    let (reply_texts, first_texts) = (texts(reply), texts(first));
    let (note, before) = reply_texts.split_last().unwrap();
    assert_eq!(before, first_texts, "{reply}");
    assert_tells_its_age(note);
    assert_eq!(reply["details"], first["details"]);
    assert_ne!(reply["isError"], true, "{reply}");
}

#[test]
fn a_repeated_call_joins_the_one_that_was_given_up() {
    for tool in [WORKFLOW, AGENT] {
        let turns = json!([[{"bash": WAITS}], [{"text": "done"}]]);
        let mut caller = Caller::new(&tool, &turns);
        caller.reports("one");
        let first = caller.start_waiting("1", Host::undefined());
        caller.gives_up("one");
        caller.reports("two");
        let second = caller.start("2", 1, Host::undefined());
        assert!(!caller.project.host.is_settled(&second));
        caller.go_on();
        let first = caller.finish(first);
        let second = caller.finish(second);
        assert!(text(&first).contains("done"), "{first}");
        assert_handed_over(&second, &first);
        assert_eq!(caller.runs(), 1, "{}", tool.create);
    }
}

#[test]
fn an_undelivered_result_is_handed_over_until_it_arrives() {
    for tool in [WORKFLOW, AGENT] {
        let turns = json!([[{"bash": WAITS}], [{"text": "done"}]]);
        let mut caller = Caller::new(&tool, &turns);
        caller.reports("one");
        let first = caller.start_waiting("1", Host::undefined());
        caller.gives_up("one");
        caller.go_on();
        let first = caller.finish(first);
        caller.request("acp");

        caller.reports("two");
        assert_handed_over(&caller.ask("2"), &first);
        caller.gives_up("two");
        caller.request("acp");

        caller.reports("three");
        assert_handed_over(&caller.ask("3"), &first);
        assert_eq!(caller.runs(), 1, "{}", tool.create);
        caller.receives("three");

        caller.reports("four");
        let fourth = caller.ask("4");
        assert_eq!(texts(&fourth).len(), texts(&first).len(), "{fourth}");
        assert_eq!(caller.runs(), 2, "{}", tool.create);
    }
}

#[test]
fn another_call_does_not_get_a_kept_result() {
    for tool in [WORKFLOW, AGENT] {
        let mut caller = Caller::new(&tool, &json!([[{"text": "the first result"}]]));
        caller.reports("one");
        let first = caller.start("1", 0, Host::undefined());
        caller.gives_up("one");
        let first = caller.finish(first);
        caller.request("acp");

        caller.play(&json!([[{"text": "another result"}]]));
        caller.parameters = [tool.other; 2];
        caller.reports("two");
        let other = caller.ask("2");
        assert!(text(&other).contains("another result"), "{other}");
        assert_eq!(texts(&other).len(), texts(&first).len(), "{other}");
        assert_eq!(caller.runs(), 2, "{}", tool.create);
        caller.receives("two");

        caller.parameters = tool.same;
        caller.reports("three");
        assert_handed_over(&caller.ask("3"), &first);
        assert_eq!(caller.runs(), 2, "{}", tool.create);
    }
}

#[test]
fn a_repeat_that_never_reached_pi_changes_nothing() {
    for tool in [WORKFLOW, AGENT] {
        let turns = json!([[{"bash": WAITS}], [{"text": "done"}]]);
        let mut caller = Caller::new(&tool, &turns);
        caller.reports("one");
        let first = caller.start_waiting("1", Host::undefined());
        caller.gives_up("one");
        caller.reports("two");
        caller.gives_up("two");
        caller.go_on();
        let first = caller.finish(first);
        caller.request("acp");

        caller.reports("three");
        assert_handed_over(&caller.ask("3"), &first);
        assert_eq!(caller.runs(), 1, "{}", tool.create);
    }
}

#[test]
fn a_result_is_undelivered_when_the_agent_died() {
    for tool in [WORKFLOW, AGENT] {
        let mut caller = Caller::new(&tool, &json!([[{"text": "done"}]]));
        caller.reports("one");
        let first = caller.ask("1");
        caller.request("acp");
        caller.turn_ends("error");

        caller.reports("two");
        assert_handed_over(&caller.ask("2"), &first);
        assert_eq!(caller.runs(), 1, "{}", tool.create);
    }
}

#[test]
fn a_delivered_result_is_not_kept() {
    for tool in [WORKFLOW, AGENT] {
        let mut caller = Caller::new(&tool, &json!([[{"text": "done"}]]));
        caller.reports("one");
        let first = caller.ask("1");
        caller.receives("one");

        caller.reports("two");
        let second = caller.ask("2");
        assert_eq!(texts(&second).len(), texts(&first).len(), "{second}");
        assert_eq!(caller.runs(), 2, "{}", tool.create);

        // An agent that never says how the call ended, and one more turn that
        // fails without a call.
        caller.request("acp");
        caller.turn_ends("stop");
        caller.turn_ends("error");
        caller.reports("three");
        let third = caller.ask("3");
        assert_eq!(texts(&third).len(), texts(&first).len(), "{third}");
        assert_eq!(caller.runs(), 3, "{}", tool.create);
    }
}

#[test]
fn without_an_agent_behind_pi_every_result_is_delivered() {
    for tool in [WORKFLOW, AGENT] {
        let mut caller = Caller::new(&tool, &json!([[{"text": "done"}]]));
        let first = caller.ask("1");
        caller.request("local");
        caller.ask("2");
        caller.request("local");
        assert_eq!(caller.runs(), 2, "{}", tool.create);

        // The user chooses another model after the agent has given up. That
        // model sees the result in its first request.
        caller.reports("three");
        let third = caller.start("3", 0, Host::undefined());
        caller.gives_up("three");
        caller.finish(third);
        caller.request("local");
        let fourth = caller.ask("4");
        assert_eq!(texts(&fourth).len(), texts(&first).len(), "{fourth}");
        assert_eq!(caller.runs(), 4, "{}", tool.create);
    }
}

#[test]
fn equal_calls_made_at_once_both_run() {
    // Two calls of `Agent` never run at once.
    let mut caller = Caller::new(&WORKFLOW, &json!([[{"text": "done"}]]));
    caller.reports("one");
    caller.reports("two");
    let first = caller.ask("1");
    caller.request("acp");
    let second = caller.start("2", 0, Host::undefined());
    caller.ends("one", "completed");
    let second = caller.finish(second);
    caller.receives("two");
    let third = caller.ask("3");
    for reply in [&second, &third] {
        assert_eq!(texts(reply).len(), texts(&first).len(), "{reply}");
    }
    assert_eq!(caller.runs(), 3);
}

#[test]
fn the_end_of_a_call_leaves_the_result_of_an_equal_one() {
    for tool in [WORKFLOW, AGENT] {
        let mut caller = Caller::new(&tool, &json!([[{"text": "the first result"}]]));
        caller.reports("one");
        caller.reports("two");
        caller.ask("1");
        caller.request("acp");

        caller.play(&json!([[{"bash": WAITS}], [{"text": "the second result"}]]));
        let second = caller.start_waiting("2", Host::undefined());
        // The agent says that it got the first result when the second call
        // already runs.
        caller.ends("one", "completed");
        caller.gives_up("two");
        caller.go_on();
        let second = caller.finish(second);
        assert!(text(&second).contains("the second result"), "{second}");
        caller.request("acp");

        caller.reports("three");
        assert_handed_over(&caller.ask("3"), &second);
        assert_eq!(caller.runs(), 2, "{}", tool.create);
    }
}

#[test]
fn a_failed_call_runs_again() {
    for tool in [WORKFLOW, AGENT] {
        let mut caller = Caller::new(&tool, &json!([[{"bash": WAITS}, {"exit": 3}]]));
        caller.reports("one");
        let first = caller.start_waiting("1", Host::undefined());
        caller.gives_up("one");
        caller.reports("two");
        let second = caller.start("2", 0, Host::undefined());
        caller.go_on();
        let first = caller.finish(first);
        let message = tool_failure(&first);
        assert!(message.contains("exit code 3"), "{message}");
        // Who waited for the run gets its failure, and nothing else.
        assert_eq!(caller.finish(second), first);
        caller.gives_up("two");
        caller.request("acp");
        assert_eq!(caller.runs(), 1, "{}", tool.create);

        caller.play(&json!([[{"text": "done"}]]));
        caller.reports("three");
        let third = caller.ask("3");
        assert_ne!(third["isError"], true, "{third}");
        assert_eq!(caller.runs(), 2, "{}", tool.create);
    }
}

#[test]
fn an_abort_ends_a_run_that_two_calls_wait_for() {
    for tool in [WORKFLOW, AGENT] {
        let turns = json!([[{"bash": WAITS}], [{"text": "done"}]]);
        let mut caller = Caller::new(&tool, &turns);
        let host = &mut caller.project.host;
        let controller = host.construct("AbortController", vec![]).unwrap();
        // pi has one signal for all calls of its run.
        let signal = host.get_ref(&controller, "signal").unwrap();
        caller.reports("one");
        let first = caller.start_waiting("1", signal.clone());
        caller.gives_up("one");
        caller.reports("two");
        let second = caller.start("2", 0, signal);
        let pids = caller.project.pids();
        assert_eq!(pids.len(), 1);

        let host = &mut caller.project.host;
        host.invoke(&controller, "abort", vec![]).unwrap();
        for call in [first, second] {
            let reply = caller.finish(call);
            let message = tool_failure(&reply);
            assert!(message.contains("cancelled"), "{message}");
        }
        assert!(gone_within(pids[0].1, Duration::from_secs(2)));
        caller.request("acp");
        caller.turn_ends("aborted");

        caller.go_on();
        caller.reports("three");
        let third = caller.ask("3");
        assert_ne!(third["isError"], true, "{third}");
        assert_eq!(caller.runs(), 2, "{}", tool.create);
    }
}
