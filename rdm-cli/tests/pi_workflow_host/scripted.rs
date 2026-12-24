//! The `Workflow` tool with a stand-in for pi.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use rdm_devtools::workflow::{Host, PendingCall, WorkflowError, resolve_node};
use serde_json::{Value, json};

use crate::node_process::{Reaper, Root, gone_within, host_config, js_err, js_ok, read_pid, until};

/// Overrides the time limit of each agent.
const LIMIT_VARIABLE: &str = "RDM_PI_WORKFLOW_AGENT_TIMEOUT_MINUTES";
/// The model of the session the tool is called in, and another that pi offers.
const SESSION_MODEL: &str = "anthropic/opus";
const OTHER_MODEL: &str = "acp/claude/opus";
/// A model that pi offers once it has refreshed its lists.
const LATE_MODEL: &str = "acp/claude/late";

/// Calls the tool as pi does. The parameters are [`TOOL_PARAMS`].
const CALL_TOOL: &str = r#"
const offered = new Set(['anthropic/opus', 'acp/claude/opus']);
return createWorkflowTool(options).execute('call', {name, args}, signal, undefined, {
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
"#;
const TOOL_PARAMS: [&str; 5] = ["createWorkflowTool", "options", "name", "args", "signal"];

/// What one agent's process was started with and asked.
struct Started {
    args: Vec<String>,
    env: Value,
    prompts: Vec<String>,
    /// How many messages its model gave.
    turns: u32,
}

/// A project with the emitted extension, and agents that play `agents` (see
/// `pi.mjs`).
struct Project {
    // Dropped first: it reads the process ids from files under `root`.
    _reaper: Reaper,
    root: Root,
    host: Host,
}

impl Project {
    fn new(agents: Value) -> Self {
        Self::with_env(agents, &[])
    }

    fn with_env(agents: Value, env: &[(&str, &str)]) -> Self {
        let root = Root::new();
        root.mkdir("project");
        root.mkdir("calls");
        fs::write(root.join("agents.json"), agents.to_string()).unwrap();
        fs::write(root.join("pi.mjs"), include_str!("pi.mjs")).unwrap();
        emit(&root, "pi", "project");
        let env: Vec<_> = env.iter().map(|(k, v)| (*k, v.into())).collect();
        let config = host_config(&root, &env).timeout(Duration::from_secs(90));
        let host = Host::start(&config).unwrap_or_else(|e| panic!("{e}"));
        let _reaper = Reaper::new(&[&root.path]);
        Self {
            _reaper,
            root,
            host,
        }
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
    fn start(&mut self, name: &str, args: Value, mut options: Value, signal: Value) -> PendingCall {
        options["command"] = self.command();
        options["cwd"] = json!(self.root.join("project"));
        let module = self.host.import(&self.extension("workflow.mjs")).unwrap();
        let create = self.host.export(&module, "createWorkflowTool").unwrap();
        let call = self.host.compile(&TOOL_PARAMS, CALL_TOOL).unwrap();
        self.host
            .start_call(&call, vec![create, options, json!(name), args, signal])
            .unwrap()
    }

    fn call(&mut self, name: &str, args: Value, options: Value) -> Result<Value, WorkflowError> {
        let call = self.start(name, args, options, Host::undefined());
        self.host.await_call(call)
    }

    /// The value a workflow returned, read from the tool's first text.
    fn result(&mut self, name: &str, args: Value) -> Value {
        let reply = js_ok(self.call(name, args, json!({})), name);
        serde_json::from_str(reply["content"][0]["text"].as_str().unwrap()).unwrap()
    }

    /// The message a failed call gives.
    fn failure(&mut self, name: &str, options: Value) -> String {
        js_err(self.call(name, json!({}), options), name).message
    }

    fn started(&self) -> Vec<Started> {
        let read = |path: PathBuf| fs::read_to_string(path).unwrap_or_default();
        fs::read_dir(self.root.join("calls"))
            .unwrap()
            .map(|entry| {
                let dir = entry.unwrap().path();
                Started {
                    args: serde_json::from_str(&read(dir.join("args.json"))).unwrap(),
                    env: serde_json::from_str(&read(dir.join("env.json"))).unwrap(),
                    prompts: read(dir.join("prompts.jsonl"))
                        .lines()
                        .map(|line| serde_json::from_str(line).unwrap())
                        .collect(),
                    turns: read(dir.join("turns")).parse().unwrap_or(0),
                }
            })
            .collect()
    }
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
fn clean_agents() -> Vec<Value> {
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
    let mut project = Project::new(json!(clean_agents()));
    emit(&project.root, "claude", "claude");
    for name in ["review-refute-fix", "plan-review", "estimate"] {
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

    let args = json!({
        "roadmap": "checkout", "rdmBin": "rdm", "project": "demo",
        "phaseList": [{"stem": "phase-1-a", "status": "not-started"}],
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
        let after = |flag: &str| {
            let at = agent.args.iter().position(|arg| arg == flag);
            at.map(|at| agent.args[at + 1].as_str())
        };
        assert_eq!(after("--model"), Some(model), "{:?}", agent.args);
        assert_eq!(after("--thinking"), Some(effort), "{:?}", agent.args);
        assert_eq!(after("--tools"), Some(tools), "{:?}", agent.args);
        assert_eq!(after("--session-id"), Some("the-session"));
        let has = |flag: &str| agent.args.iter().any(|arg| arg == flag);
        assert!(has("--no-mcp") && has("--approve"), "{:?}", agent.args);
        assert_eq!(!has("--no-context-files"), context, "{:?}", agent.args);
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
    let message = project.failure("count", json!({}));
    assert!(message.contains("counter"), "{message}");
    assert!(message.contains("$.count"), "{message}");
    let started = project.started();
    assert_eq!(started.len(), 1);
    assert_eq!(started[0].turns, 3);
}

#[test]
fn cancelling_fails_the_call_and_ends_the_agents() {
    let mut project = Project::new(json!([
        {"when": "commands", "turns": [[
            {"bash": "sleep 600 & echo $! > background"},
            {"bash": "trap '' TERM; echo $$ > running; while :; do sleep 1; done"},
        ]]},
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
    let controller = project.host.construct("AbortController", vec![]).unwrap();
    let signal = project.host.get_ref(&controller, "signal").unwrap();
    let call = project.start("both", json!({}), json!({}), signal);
    let files =
        ["background", "running", "stubborn"].map(|name| project.root.join("project").join(name));
    let _reaper = files.iter().fold(Reaper::new(&[]), |reaper, file| {
        reaper.pid_file(file.clone())
    });
    assert!(until(Duration::from_secs(60), || {
        files.iter().all(|file| read_pid(file).is_some())
    }));
    let mut pids: Vec<u32> = files.iter().filter_map(|file| read_pid(file)).collect();
    pids.extend(
        fs::read_dir(project.root.join("calls"))
            .unwrap()
            .map(|entry| {
                let name = entry.unwrap().file_name();
                name.to_str().unwrap().parse::<u32>().unwrap()
            }),
    );

    project.host.invoke(&controller, "abort", vec![]).unwrap();
    let message = js_err(project.host.await_call(call), "a cancelled call").message;
    assert!(message.contains("cancelled"), "{message}");
    for pid in pids {
        assert!(gone_within(pid, Duration::from_secs(2)), "{pid} is alive");
    }
}

#[test]
fn an_agent_that_exits_or_times_out_has_failed() {
    let mut project = Project::new(json!([
        {"when": "exits", "turns": [[{"exit": 1}]]},
        {"when": "breaks", "turns": [[{"error": "overloaded"}]]},
        {"when": "hangs", "turns": [[{"hang": true}]]},
    ]));
    for name in ["exits", "breaks", "hangs"] {
        project.workflow(
            name,
            &format!("return agent('{name}', {{label: '{name}'}})"),
        );
    }
    for (name, options, cause) in [
        ("exits", json!({}), "exit code 1"),
        ("breaks", json!({}), "overloaded"),
        ("hangs", json!({"agentTimeoutMs": 2000}), "2 seconds"),
    ] {
        let message = project.failure(name, options);
        assert!(message.contains(name), "{message}");
        assert!(message.contains(cause), "{message}");
    }
}

#[test]
fn a_review_with_a_failed_reviewer_does_not_approve() {
    let mut agents = vec![json!({"when": "(correctness).", "turns": [[{"exit": 1}]]})];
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
    let message = project.failure("unknown", json!({}));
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
    let message = project.failure("typed", json!({}));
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
    let reply = js_ok(project.call("long", result.clone(), json!({})), "long");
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
    let message = js_err(project.call("run", json!("silent"), json!({})), "0.05").message;
    assert!(started.elapsed() >= Duration::from_secs(3));
    assert!(message.contains("3 seconds"), "{message}");
    assert!(message.contains(LIMIT_VARIABLE), "{message}");

    assert_eq!(run("0").result("run", json!("slow")), json!("done"));

    let mut project = run("ten");
    let message = js_err(project.call("run", json!("slow"), json!({})), "ten").message;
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
    let reply = js_ok(project.call("queue", json!({}), options), "queue");
    let result: Value =
        serde_json::from_str(reply["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(result, json!(["done", "done", "done"]));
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
