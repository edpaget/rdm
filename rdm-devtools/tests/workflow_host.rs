//! Binding tests for `rdm_devtools::workflow`, exercised against the real
//! review core (`.claude/workflows/lib/review.mjs`) — no JavaScript fixture
//! is authored here — plus the failure modes a test author will hit: a
//! missing runtime, an invalid module, a malformed protocol stream and a hung
//! child, each of which must fail actionably and leave nothing behind.

mod common;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use common::{ReapGuard, fixture, gone_within, read_pid, wait_for_file};
use rdm_devtools::process::{ProcessSpec, Session, SessionError};
use rdm_devtools::workflow::{
    Host, HostConfig, MutantTree, WorkflowError, helper_source, invert_helper_source, member,
};
use serde_json::{Value, json};
use tempfile::TempDir;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("rdm-devtools has a parent directory")
        .to_path_buf()
}

fn review_lib() -> PathBuf {
    repo_root().join(".claude/workflows/lib/review.mjs")
}

/// One recorded agent call.
#[derive(Debug, Clone)]
struct Call {
    seq: usize,
    label: String,
}

type Script = Box<dyn FnMut(&str) -> Result<Value, String>>;

/// Registers a recording fake agent whose replies come from `script(label)`.
fn fake_agent(host: &mut Host, mut script: Script) -> (Value, Rc<RefCell<Vec<Call>>>) {
    let calls = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&calls);
    let agent = host.register(move |inv, out| {
        let label = inv
            .args
            .get(1)
            .and_then(|o| o.get("label"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        sink.borrow_mut().push(Call {
            seq: inv.seq,
            label: label.clone(),
        });
        out.reply(inv.call_id, script(&label));
    });
    (agent, calls)
}

fn deps(host: &mut Host, agent: Value) -> Value {
    let log = host.register_fn(|_| Ok(Value::Null));
    json!({
        "agent": agent,
        "pipeline": Host::primitive("pipeline"),
        "parallel": Host::primitive("parallel"),
        "log": log,
    })
}

/// A clean finder reply for `label`; `ac` gets an (empty) AC table.
fn clean_finder(label: &str) -> Value {
    if label.starts_with("find:code:ac") {
        json!({ "ac": [], "findings": [] })
    } else {
        json!({ "findings": [] })
    }
}

#[test]
fn async_calls_return_functions_and_drive_rust_callbacks() {
    let mut host = Host::start_default().expect("start host");
    let module = host.import(&review_lib()).expect("import review.mjs");
    let (agent, calls) = fake_agent(&mut host, Box::new(|label| Ok(clean_finder(label))));
    let d = deps(&mut host, agent);
    let run = host
        .call_export(&module, "buildReviewPipeline", vec![json!("code"), d])
        .expect("buildReviewPipeline");
    assert!(rdm_devtools::workflow::is_fn(&run), "a $fn handle: {run}");
    let result = host
        .call(&run, vec![json!({ "target": "task/demo" })])
        .expect("runReview resolves");
    assert_eq!(result["survivors"], json!([]));
    assert_eq!(result["coverage"]["complete"], json!(true));
    let labels: Vec<String> = calls.borrow().iter().map(|c| c.label.clone()).collect();
    assert!(
        labels.iter().all(|l| l.starts_with("find:code:")),
        "{labels:?}"
    );
    assert!(labels.len() >= 2, "every code reviewer ran: {labels:?}");
    host.shutdown().expect("clean shutdown");
}

/// A structural problem, which a refuter checks by reading.
fn structural(id: &str) -> Value {
    json!({
        "id": id, "kind": "structural", "concern": "architecture",
        "location": "src/a.rs:1", "what_fails": "x", "problem": "duplicated-logic",
        "places": [{ "path": "src/a.rs", "quote": "a" }, { "path": "src/b.rs", "quote": "b" }],
    })
}

/// A code refuter's reply that confirms each finding in `refs`.
fn confirmed(refs: &[&str]) -> Value {
    let verdicts: Vec<Value> = refs
        .iter()
        .map(|r| json!({ "finding": r, "verdict": "confirmed", "found": "seen" }))
        .collect();
    json!({ "verdicts": verdicts })
}

#[test]
fn parallel_finders_all_arrive_before_any_refuter() {
    let mut host = Host::start_default().expect("start host");
    let module = host.import(&review_lib()).expect("import");
    let (agent, calls) = fake_agent(
        &mut host,
        Box::new(|label| {
            if label == "find:code:architecture" {
                Ok(json!({ "findings": [structural("f1"), structural("f2")]}))
            } else if label.starts_with("refute:") {
                Ok(confirmed(&["c0", "c1"]))
            } else {
                Ok(clean_finder(label))
            }
        }),
    );
    let d = deps(&mut host, agent);
    let run = host
        .call_export(&module, "buildReviewPipeline", vec![json!("code"), d])
        .unwrap();
    host.call(&run, vec![json!({ "target": "t" })]).unwrap();
    let calls = calls.borrow();
    let last_find = calls
        .iter()
        .filter(|c| c.label.starts_with("find:"))
        .map(|c| c.seq)
        .max()
        .unwrap();
    let refutes: Vec<usize> = calls
        .iter()
        .filter(|c| c.label.starts_with("refute:"))
        .map(|c| c.seq)
        .collect();
    assert_eq!(refutes.len(), 1, "both are read in one call: {calls:?}");
    assert!(
        refutes.iter().all(|&s| s > last_find),
        "every finder must arrive before any refuter: {calls:?}"
    );
}

#[test]
fn rust_rejections_and_js_throws_propagate() {
    let mut host = Host::start_default().expect("start host");
    let module = host.import(&review_lib()).expect("import");

    // A synchronous JavaScript throw comes back as a JsError with its message.
    let err = host
        .call_export(
            &module,
            "buildReviewPipeline",
            vec![json!("bogus"), json!({})],
        )
        .unwrap_err();
    let js = err.as_js().expect("a JavaScript error");
    assert!(js.message.contains("unknown review mode: bogus"), "{js:?}");
    assert!(!js.stack.is_empty(), "the stack is carried");

    // A Rust-side rejection reaches JavaScript as a thrown agent() call: every
    // finder rejects, none is retried (a throw is not a null), and the review
    // core's wholesale-failure guard rejects the run.
    let (agent, calls) = fake_agent(&mut host, Box::new(|_| Err("rust-side boom".to_owned())));
    let d = deps(&mut host, agent);
    let run = host
        .call_export(&module, "buildReviewPipeline", vec![json!("plan"), d])
        .unwrap();
    let err = host.call(&run, vec![json!({ "target": "t" })]).unwrap_err();
    let js = err.as_js().expect("a JavaScript rejection");
    assert!(
        js.message.contains("every plan dimension finder failed"),
        "{js:?}"
    );
    assert!(
        calls.borrow().iter().all(|c| !c.label.ends_with(":retry")),
        "a rejected finder is not retried"
    );
    // The host stays usable after a JavaScript error.
    let outcomes = host.export(&module, "OUTCOMES").unwrap();
    assert_eq!(outcomes, json!(["reviewed", "rework", "escalated"]));
    host.shutdown().unwrap();
}

#[test]
fn missing_runtime_is_an_actionable_spawn_error() {
    let missing = "/nonexistent/rdm-test/node";
    let err = Host::start(&HostConfig::new().runtime(missing)).unwrap_err();
    assert!(matches!(err, WorkflowError::Runtime(_)), "{err:?}");
    let text = err.to_string();
    assert!(text.contains(missing), "names the path: {text}");
    assert!(text.contains("mise install"), "names the fix: {text}");
    assert!(text.contains("RDM_TEST_NODE"), "names the override: {text}");
}

#[test]
fn invalid_module_reports_node_syntax_error_then_cleans_up() {
    let tree = MutantTree::copy(&repo_root(), &[".claude/workflows/lib/review.mjs"]).unwrap();
    let path = tree.root().join(".claude/workflows/lib/review.mjs");
    let text = std::fs::read_to_string(&path).unwrap();
    // Truncate just inside a function body: the module can no longer parse.
    let open = "function buildReviewPipeline(mode, deps) {";
    let cut = text.find(open).expect("anchor present") + open.len();
    std::fs::write(&path, &text[..cut]).unwrap();

    let mut host = Host::start_default().expect("start host");
    let dir = host.temp_dir().to_owned();
    let pid = host.pid();
    let err = host.import(&path).unwrap_err();
    let js = err
        .as_js()
        .unwrap_or_else(|| panic!("a JavaScript error: {err}"));
    assert_eq!(js.name, "SyntaxError", "{js:?}");
    assert_eq!(
        js.file,
        path.display().to_string(),
        "the error names the file"
    );
    assert!(err.to_string().contains("review.mjs"), "{err}");
    host.shutdown().expect("the host still shuts down cleanly");
    assert!(!dir.exists(), "temp dir removed");
    assert!(gone_within(pid, Duration::from_secs(3)), "runtime reaped");
}

#[test]
fn malformed_protocol_quotes_the_line_and_tears_down() {
    let config = HostConfig::new()
        .runtime(fixture())
        .runtime_args(["print", "garbage"]);
    let mut host = Host::start(&config).expect("start");
    let dir = host.temp_dir().to_owned();
    let pid = host.pid();
    let err = host.import(&review_lib()).unwrap_err();
    assert!(matches!(err, WorkflowError::Protocol { .. }), "{err:?}");
    let text = err.to_string();
    assert!(text.contains("garbage"), "quotes the line: {text}");
    assert!(gone_within(pid, Duration::from_secs(3)), "child reaped");
    assert!(!dir.exists(), "temp dir removed on the failure path");
    assert!(matches!(
        host.import(&review_lib()),
        Err(WorkflowError::Dead)
    ));
}

#[test]
fn hung_child_times_out_naming_the_pending_request() {
    let config = HostConfig::new()
        .runtime(fixture())
        .runtime_args(["sleep"])
        .timeout(Duration::from_millis(800));
    let mut host = Host::start(&config).expect("start");
    let dir = host.temp_dir().to_owned();
    let pid = host.pid();
    let err = host.import(&review_lib()).unwrap_err();
    match &err {
        WorkflowError::Session {
            pending,
            source: SessionError::TimedOut { .. },
        } => assert!(pending.contains("import of"), "{pending}"),
        other => panic!("expected a session timeout, got {other:?}"),
    }
    let text = err.to_string();
    assert!(text.contains("request #1"), "names the request: {text}");
    assert!(gone_within(pid, Duration::from_secs(3)), "group killed");
    assert!(!dir.exists(), "temp dir removed on the failure path");
}

#[test]
fn over_long_line_kills_the_session() {
    let spec = ProcessSpec::new(fixture())
        .arg("flood")
        .timeout(Duration::from_secs(10));
    let mut session = Session::spawn_with_line_cap(&spec, 1024).expect("spawn");
    let pid = session.pid();
    let err = session.recv_line().unwrap_err();
    assert!(
        matches!(err, SessionError::LineTooLong { cap: 1024, .. }),
        "{err:?}"
    );
    assert!(session.is_closed());
    assert!(gone_within(pid, Duration::from_secs(3)));
}

#[test]
fn a_renewed_session_outlives_its_first_limit() {
    let spec = ProcessSpec::new("sh")
        .args(["-c", "echo first; sleep 3; echo second; cat >/dev/null"])
        .timeout(Duration::from_secs(2));
    let mut session = Session::spawn(&spec).expect("spawn");
    assert_eq!(session.recv_line().expect("in time"), "first");
    session.renew(Duration::from_secs(30));
    assert_eq!(session.recv_line().expect("in the new time"), "second");
    session.renew(Duration::from_secs(1));
    match session.recv_line().unwrap_err() {
        SessionError::TimedOut { timeout, .. } => assert_eq!(timeout, Duration::from_secs(1)),
        other => panic!("expected a timeout, got {other:?}"),
    }
}

#[test]
fn a_child_can_be_given_longer_to_end() {
    // Longer than `shutdown` waits.
    let spec = ProcessSpec::new("sh").args(["-c", "cat >/dev/null; sleep 3"]);
    let session = Session::spawn(&spec).expect("spawn");
    let status = session.shutdown_within(Duration::from_secs(30));
    assert!(status.expect("it ends by itself").success());
}

#[test]
fn dropping_a_live_session_kills_and_reaps_its_group() {
    let dir = TempDir::new().unwrap();
    let pidfile = dir.path().join("grandchild.pid");
    let spec = ProcessSpec::new(fixture())
        .arg("spawn-grandchild")
        .arg(&pidfile)
        .timeout(Duration::from_secs(10));
    let mut session = Session::spawn(&spec).expect("spawn");
    let pid = session.pid();
    let mut guard = ReapGuard::default();
    guard.track(pid);
    assert_eq!(session.recv_line().expect("ready line"), "ready");
    assert!(wait_for_file(&pidfile, Duration::from_secs(3)));
    let grandchild = read_pid(&pidfile).unwrap();
    guard.track(grandchild);

    drop(session);

    assert!(gone_within(pid, Duration::from_secs(3)), "child reaped");
    assert!(
        gone_within(grandchild, Duration::from_secs(3)),
        "the whole process group is killed"
    );
    guard.clear();
}

#[test]
fn dropping_a_started_host_reaps_the_runtime_and_removes_its_dir() {
    let host = Host::start_default().expect("start host");
    let pid = host.pid();
    let dir = host.temp_dir().to_owned();
    assert!(dir.exists(), "the host's temp dir exists while it runs");

    drop(host);

    assert!(gone_within(pid, Duration::from_secs(3)), "runtime reaped");
    assert!(!dir.exists(), "temp dir removed");
}

#[test]
fn child_exiting_mid_request_reports_exited_with_its_stderr() {
    let spec = ProcessSpec::new(fixture())
        .args(["stderr-exit", "fixture fell over", "3"])
        .timeout(Duration::from_secs(10));
    let mut session = Session::spawn(&spec).expect("spawn");
    let pid = session.pid();
    session
        .send_line("{\"op\":\"ping\"}")
        .expect("queue a request");
    let err = session.recv_line().unwrap_err();
    match &err {
        SessionError::Exited { stderr } => {
            assert!(
                stderr.contains("fixture fell over"),
                "stderr tail: {stderr:?}"
            );
        }
        other => panic!("expected Exited, got {other:?}"),
    }
    assert!(
        err.to_string().contains("fixture fell over"),
        "the message carries the tail: {err}"
    );
    assert!(session.is_closed(), "the session is torn down");
    assert!(gone_within(pid, Duration::from_secs(3)), "child reaped");
}

#[test]
fn concurrent_hosts_are_isolated() {
    let handles: Vec<_> = (0..4)
        .map(|n| {
            std::thread::spawn(move || {
                let mut host = Host::start_default().expect("start host");
                let module = host.import(&review_lib()).expect("import");
                let own = format!("finding-{n}");
                let planted = own.clone();
                let (agent, calls) = fake_agent(
                    &mut host,
                    Box::new(move |label| {
                        if label == "find:code:architecture" {
                            Ok(json!({ "findings": [structural(&planted)]}))
                        } else if label.starts_with("refute:") {
                            Ok(confirmed(&["c0"]))
                        } else {
                            Ok(clean_finder(label))
                        }
                    }),
                );
                let d = deps(&mut host, agent);
                let run = host
                    .call_export(&module, "buildReviewPipeline", vec![json!("code"), d])
                    .unwrap();
                let out = host.call(&run, vec![json!({ "target": own })]).unwrap();
                let ids: Vec<String> = out["survivors"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|f| f["id"].as_str().unwrap().to_owned())
                    .collect();
                assert_eq!(ids, vec![own.clone()], "host {n} sees only its own finding");
                let refutes: Vec<String> = calls
                    .borrow()
                    .iter()
                    .filter(|c| c.label.starts_with("refute:"))
                    .map(|c| c.label.clone())
                    .collect();
                assert_eq!(refutes, vec!["refute:code:reading".to_owned()]);
                assert!(member(&out, "survivors").is_some());
                host.shutdown().unwrap();
            })
        })
        .collect();
    for h in handles {
        h.join().expect("isolated host thread");
    }
}

/// Helper names the downstream distribution tests extract from the engine.
const ENGINE_HELPERS: [&str; 3] = ["resolveReviewers", "persistReviewCommands", "meta"];

fn review_engine() -> String {
    std::fs::read_to_string(repo_root().join(".claude/workflows/rdm-wf-review-refute-fix.js"))
        .expect("read the review engine")
}

#[test]
fn invert_helper_source_round_trips_the_real_engine() {
    let src = review_engine();
    let transformed = helper_source(&src, &ENGINE_HELPERS).expect("transform");
    assert_ne!(transformed, src, "the transform must change the text");
    let back = invert_helper_source(&transformed, &ENGINE_HELPERS).expect("invert");
    assert!(
        back == src,
        "the inverse must reproduce the engine byte for byte"
    );
}

#[test]
fn invert_helper_source_rejects_a_tampered_transform() {
    let src = review_engine();
    let transformed = helper_source(&src, &ENGINE_HELPERS).expect("transform");
    // A different name list than the one injected.
    let wrong_names = invert_helper_source(&transformed, &["resolveReviewers"]);
    assert!(
        matches!(wrong_names, Err(WorkflowError::Transform(_))),
        "a mismatched injected line must be refused: {wrong_names:?}"
    );
    // The injected return removed by hand.
    let injected = format!("return {{ {} }};\n", ENGINE_HELPERS.join(", "));
    let stripped = transformed.replacen(&injected, "", 1);
    assert!(matches!(
        invert_helper_source(&stripped, &ENGINE_HELPERS),
        Err(WorkflowError::Transform(_))
    ));
    // A second meta line planted after the transform.
    let doubled = format!("const meta = {{}};\n{transformed}");
    assert!(matches!(
        invert_helper_source(&doubled, &ENGINE_HELPERS),
        Err(WorkflowError::Transform(_))
    ));
}

// --- Generic extensions: construct / kept members / invoke, detached calls,
// --- child-only environment. Built-ins and registered callbacks only.

#[test]
fn construct_get_ref_and_invoke_drive_a_real_abort_controller() {
    let mut host = Host::start_default().expect("start host");
    let controller = host
        .construct("AbortController", Vec::new())
        .expect("construct");
    let signal = host.get_ref(&controller, "signal").expect("kept signal");
    assert!(signal.get("$ref").is_some(), "a kept handle: {signal}");
    assert_eq!(host.get(&signal, "aborted").unwrap(), json!(false));
    let out = host.invoke(&controller, "abort", Vec::new()).unwrap();
    assert!(rdm_devtools::workflow::is_undefined(&out), "{out}");
    assert_eq!(
        host.get(&signal, "aborted").unwrap(),
        json!(true),
        "invoke ran with its receiver, and the kept signal is the live object"
    );
    let err = host.construct("NoSuchGlobal", Vec::new()).unwrap_err();
    assert!(err.as_js().is_some(), "{err:?}");
    let err = host.invoke(&controller, "signal", Vec::new()).unwrap_err();
    assert!(err.as_js().is_some(), "a non-function member: {err:?}");
    host.shutdown().unwrap();
}

#[test]
fn a_started_call_settles_only_after_its_held_reply() {
    let mut host = Host::start_default().expect("start host");
    let held = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&held);
    let thunk = host.register(move |inv, _out| sink.borrow_mut().push(inv.call_id));
    let call = host
        .start_call(&Host::primitive("parallel"), vec![json!([thunk])])
        .expect("start");
    host.flush().expect("flush");
    assert_eq!(held.borrow().len(), 1, "the thunk was invoked and held");
    assert!(!host.is_settled(&call), "unsettled while its reply is held");
    // A request made meanwhile still completes.
    let controller = host.construct("AbortController", Vec::new()).unwrap();
    assert!(controller.get("$ref").is_some());
    let id = held.borrow()[0];
    host.reply(id, Ok(json!(7))).expect("reply");
    host.flush().expect("flush");
    assert!(host.is_settled(&call), "the answer is buffered");
    assert_eq!(host.await_call(call).unwrap(), json!([7]));
    host.shutdown().unwrap();
}

/// Text with the two characters that JSON leaves as they are and Node's
/// `readline` ends a line at.
const LINE_SEPARATORS: &str = "one\u{2028}two\u{2029}three";

#[test]
fn a_request_carries_unicode_line_separators() {
    let mut host = Host::start_default().expect("start host");
    let module = host
        .import(&repo_root().join(".claude/workflows/lib/estimate.mjs"))
        .expect("import estimate.mjs");
    let prompt = host
        .call_export(
            &module,
            "buildEstimatorPrompt",
            vec![json!(LINE_SEPARATORS)],
        )
        .expect("the request arrives whole");
    let prompt = prompt.as_str().expect("a prompt");
    assert!(prompt.contains(LINE_SEPARATORS), "{prompt:?}");
    host.shutdown().unwrap();
}

#[test]
fn a_callback_reply_carries_unicode_line_separators() {
    let mut host = Host::start_default().expect("start host");
    let answer = host.register_fn(|_| Ok(json!(LINE_SEPARATORS)));
    assert_eq!(
        host.call(&answer, Vec::new())
            .expect("the reply arrives whole"),
        json!(LINE_SEPARATORS)
    );
    let refuse = host.register_fn(|_| Err(LINE_SEPARATORS.to_owned()));
    let err = host.call(&refuse, Vec::new()).unwrap_err();
    let js = err.as_js().expect("the rejection arrives whole");
    assert_eq!(js.message, LINE_SEPARATORS);
    host.shutdown().unwrap();
}

/// `new Date(0).getTimezoneOffset()` in a host started with `config`: an
/// observable of the child's `TZ` that needs no JavaScript source.
fn epoch_offset(config: &HostConfig) -> Value {
    let mut host = Host::start(config).expect("start host");
    let date = host.construct("Date", vec![json!(0)]).unwrap();
    let offset = host.invoke(&date, "getTimezoneOffset", Vec::new()).unwrap();
    host.shutdown().unwrap();
    offset
}

#[test]
fn host_config_env_reaches_the_child_and_env_remove_cancels_it() {
    // Etc/GMT-14 is UTC+14: an offset of -840 minutes, which no inherited
    // local zone produces at the epoch.
    let set = epoch_offset(&HostConfig::new().env("TZ", "Etc/GMT-14"));
    assert_eq!(set, json!(-840), "the child saw TZ");
    let inherited = epoch_offset(&HostConfig::new());
    let removed = epoch_offset(&HostConfig::new().env("TZ", "Etc/GMT-14").env_remove("TZ"));
    assert_ne!(inherited, json!(-840));
    assert_eq!(removed, inherited, "env_remove cancelled the set");
}

/// `process.env[key]` in a host started with `config`, `None` when unset.
fn child_env(config: &HostConfig, key: &str) -> Option<String> {
    let mut host = Host::start(config).expect("start host");
    let read = host
        .compile(&["key"], "return process.env[key] ?? null;")
        .unwrap();
    let value = host.call(&read, vec![json!(key)]).unwrap();
    host.shutdown().unwrap();
    value.as_str().map(str::to_owned)
}

#[test]
fn env_remove_strips_a_variable_the_child_would_only_inherit() {
    // Cargo and nextest both set CARGO_MANIFEST_DIR in the test process, so
    // it reaches the child by inheritance alone — no `env()` call, and this
    // test never mutates its own environment. Only `Host::start`'s
    // `env_remove` loop can take it away.
    const KEY: &str = "CARGO_MANIFEST_DIR";
    let ours = std::env::var(KEY).expect("the test runner sets CARGO_MANIFEST_DIR");
    assert_eq!(
        child_env(&HostConfig::new(), KEY).as_deref(),
        Some(ours.as_str()),
        "the child inherits the variable"
    );
    assert_eq!(
        child_env(&HostConfig::new().env_remove(KEY), KEY),
        None,
        "env_remove stripped the inherited variable from the child"
    );
    assert_eq!(std::env::var(KEY).ok(), Some(ours), "our own env untouched");
}

#[test]
fn service_dispatches_a_callback_then_buffers_the_started_calls_result() {
    let mut host = Host::start_default().expect("start host");
    let held = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&held);
    let thunk = host.register(move |inv, _out| sink.borrow_mut().push(inv.call_id));
    let call = host
        .start_call(&Host::primitive("parallel"), vec![json!([thunk])])
        .expect("start");
    host.service().expect("service the callback");
    assert_eq!(held.borrow().len(), 1, "service dispatched the callback");
    assert!(!host.is_settled(&call), "unsettled while its reply is held");
    let id = held.borrow()[0];
    host.reply(id, Ok(json!("done"))).expect("reply");
    host.service().expect("service the result");
    assert!(host.is_settled(&call), "service buffered the result");
    assert_eq!(host.await_call(call).unwrap(), json!(["done"]));
    host.shutdown().unwrap();
}

#[test]
fn a_result_for_an_unstarted_id_is_a_protocol_error() {
    let dir = TempDir::new().unwrap();
    let stray = dir.path().join("stray.jsonl");
    std::fs::write(&stray, "{\"op\":\"ok\",\"id\":99,\"value\":null}\n").unwrap();
    let config = HostConfig::new()
        .runtime(fixture())
        .runtime_args([std::ffi::OsString::from("cat"), stray.into_os_string()]);
    let mut host = Host::start(&config).expect("start");
    let pid = host.pid();
    let err = host.import(&review_lib()).unwrap_err();
    match &err {
        WorkflowError::Protocol { line, .. } => {
            assert_eq!(line, r#"{"op":"ok","id":99,"value":null}"#);
        }
        other => panic!("expected a protocol error, got {other:?}"),
    }
    assert!(gone_within(pid, Duration::from_secs(3)), "child reaped");
    assert!(matches!(
        host.import(&review_lib()),
        Err(WorkflowError::Dead)
    ));
}
