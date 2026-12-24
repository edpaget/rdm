use std::collections::BTreeMap;
use std::io::Cursor;

use semver::{Version, VersionReq};
use serde_json::json;

use super::*;
use crate::event::{Event, EventName, Reason, Verdict};
use crate::extension::ErrorClass;
use crate::history_index::LastChange;
use crate::manifest::{AdapterHints, Manifest, OperationSpec};
use crate::ui::{FailureKind, FragmentContent, FragmentFailure};

/// An extension that echoes, reads through its host, warns,
/// fails (after warning), and refuses `validate` (after warning).
struct Probe;

impl Extension for Probe {
    fn manifest(&mut self) -> std::result::Result<Manifest, ExtensionError> {
        let op = |name: &str| OperationSpec {
            name: name.to_string(),
            summary: name.to_string(),
            input: json!({ "type": "object" }),
            output: json!({}),
            mutates: false,
            hints: AdapterHints::default(),
            renders: Vec::new(),
            view: false,
        };
        Ok(Manifest {
            name: "probe".to_string(),
            version: Version::new(1, 2, 3),
            api: VersionReq::parse("^0.1").unwrap(),
            requires: BTreeMap::new(),
            operations: vec![
                op("probe.echo"),
                op("probe.get"),
                op("probe.slot"),
                op("probe.last"),
                op("probe.warn"),
                op("probe.fail"),
            ],
            subscriptions: Vec::new(),
            routes: Vec::new(),
            assets: Vec::new(),
            slots: Vec::new(),
            fields: Vec::new(),
        })
    }

    fn call(
        &mut self,
        op: &str,
        input: Value,
        host: &mut dyn Host,
    ) -> std::result::Result<Value, ExtensionError> {
        match op {
            "probe.echo" => Ok(json!({
                "input": input,
                "actor": host.context().actor(),
                "flag": host.context().get("test.flag"),
                "deadline_set": host.deadline().is_some(),
            })),
            "probe.get" => match host.get("p", &DocRef::new("widget", "a"), None) {
                Ok(doc) => Ok(json!({ "body": doc.map(|doc| doc.body().to_string()) })),
                Err(err) => Ok(json!({ "err": ExtensionError::from(&err) })),
            },
            "probe.slot" => {
                let query = SlotQuery {
                    project: Some("p".to_string()),
                    docs: vec!["task/t".to_string()],
                    ..SlotQuery::new("search.result")
                };
                match host.fragments(&query) {
                    Ok(found) => Ok(json!(
                        found.iter().map(|it| format!("{it:?}")).collect::<Vec<_>>()
                    )),
                    Err(err) => Ok(json!({ "err": ExtensionError::from(&err) })),
                }
            }
            "probe.last" => {
                let docs = ["a", "b"].map(|id| DocRef::new("widget", id));
                Ok(json!(format!("{:?}", host.last_changes("p", &docs)?)))
            }
            "probe.warn" => {
                host.warn(Warning::new("probe.first", "the first"));
                host.warn(Warning::new("probe.second", "the second"));
                Ok(json!({}))
            }
            _ => {
                host.warn(Warning::new("probe.lost", "dropped with the failure"));
                Err(ExtensionError::new(
                    "probe.nope",
                    "probe fails on purpose",
                    ErrorClass::NotFound,
                ))
            }
        }
    }

    fn event(
        &mut self,
        event: &Event,
        host: &mut dyn Host,
    ) -> std::result::Result<Verdict, ExtensionError> {
        host.warn(Warning::new("probe.event", "dropped with the event"));
        Ok(match event.event {
            EventName::Validate => Verdict::Refuse(vec![Reason {
                doc: None,
                message: format!("refused for {}", host.context().actor().unwrap_or("?")),
            }]),
            _ => Verdict::Accept,
        })
    }
}

/// Runs `Probe` over `input`, one line per message, and returns what it
/// wrote, line by line, decoded.
fn serve_lines(input: &[Value]) -> (io::Result<()>, Vec<Message>) {
    let mut text = String::new();
    for line in input {
        text.push_str(&line.to_string());
        text.push('\n');
    }
    let mut output = Vec::new();
    let result = serve_on(Probe, Cursor::new(text.into_bytes()), &mut output);
    let lines = String::from_utf8(output)
        .unwrap()
        .lines()
        .map(|line| decode_line(line).unwrap())
        .collect();
    (result, lines)
}

fn request(id: u64, method: &str, params: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })
}

fn ok(message: &Message) -> &Value {
    match message {
        Message::Response {
            outcome: Ok(value), ..
        } => value,
        other => panic!("expected a result, got {other:?}"),
    }
}

fn err(message: &Message) -> &RpcError {
    match message {
        Message::Response {
            outcome: Err(err), ..
        } => err,
        other => panic!("expected an error, got {other:?}"),
    }
}

fn op_call(id: u64, op: &str) -> Value {
    request(
        id,
        method::OP_CALL,
        json!({
            "op": op,
            "input": { "x": 1 },
            "context": { "actor": "tester", "entries": { "test.flag": "on" } },
            "deadline_ms": 60000
        }),
    )
}

#[test]
fn initialize_returns_the_manifest() {
    let (result, lines) = serve_lines(&[request(1, method::INITIALIZE, json!({ "api": "0.1.0" }))]);
    result.unwrap();
    assert_eq!(lines.len(), 1);
    let InitializeResult { manifest } = serde_json::from_value(ok(&lines[0]).clone()).unwrap();
    assert_eq!(manifest.name, "probe");
    assert_eq!(manifest.operations.len(), 6);
}

#[test]
fn op_call_reaches_call_with_the_input_and_context() {
    let (result, lines) = serve_lines(&[op_call(7, "probe.echo")]);
    result.unwrap();
    assert!(matches!(lines[0], Message::Response { id: 7, .. }));
    assert_eq!(
        ok(&lines[0]),
        &json!({ "input": { "x": 1 }, "actor": "tester", "flag": "on", "deadline_set": true })
    );
}

#[test]
fn a_host_get_round_trips_through_the_pipe() {
    let (result, lines) = serve_lines(&[
        op_call(1, "probe.get"),
        json!({ "jsonrpc": "2.0", "id": 1, "result": "---\ntitle: A\n---\nThe body.\n" }),
    ]);
    result.unwrap();
    assert_eq!(lines.len(), 2);
    assert_eq!(
        lines[0],
        Message::Request {
            id: 1,
            method: method::GET.to_string(),
            params: json!({ "project": "p", "doc": "widget/a" }),
        }
    );
    assert_eq!(ok(&lines[1]), &json!({ "body": "The body.\n" }));
}

#[test]
fn a_page_s_fragments_round_trip_through_the_pipe() {
    let failure = json!({ "kind": "time-spent", "message": "too late" });
    let (result, lines) = serve_lines(&[
        op_call(1, "probe.slot"),
        json!({ "jsonrpc": "2.0", "id": 1, "result": [
            { "extension": "a", "html": "<p>a</p>" },
            { "extension": "b", "docs": { "task/t": "<b>t</b>" } },
            { "extension": "c", "failed": failure },
        ] }),
    ]);
    result.unwrap();
    let Message::Request { method, params, .. } = &lines[0] else {
        panic!("{:?}", lines[0]);
    };
    assert_eq!(method, "host/fragments");
    assert_eq!(
        *params,
        json!({ "query": { "slot": "search.result", "project": "p", "docs": ["task/t"] } })
    );
    let of = |extension: &str, content| Fragment {
        extension: extension.to_string(),
        content,
    };
    let docs = BTreeMap::from([("task/t".to_string(), "<b>t</b>".to_string())]);
    let failed = FragmentFailure::new(FailureKind::TimeSpent, "too late");
    let expected = [
        of("a", FragmentContent::Html("<p>a</p>".to_string())),
        of("b", FragmentContent::Docs(docs)),
        of("c", FragmentContent::Failed(failed)),
    ];
    assert_eq!(*ok(&lines[1]), json!(expected.map(|it| format!("{it:?}"))));
}

#[test]
fn last_changes_round_trip_through_the_pipe() {
    let answer = |docs: Value| {
        serve_lines(&[
            op_call(1, "probe.last"),
            json!({ "jsonrpc": "2.0", "id": 1, "result": { "state": "known", "docs": docs } }),
        ])
    };
    let none = json!({ "uncommitted": true });
    let (result, lines) = answer(json!([none, none]));
    result.unwrap();
    let Message::Request { method, params, .. } = &lines[0] else {
        panic!("{:?}", lines[0]);
    };
    assert_eq!(method, "host/last-changes");
    assert_eq!(
        *params,
        json!({ "project": "p", "docs": ["widget/a", "widget/b"] })
    );
    let change = LastChange {
        commit: None,
        uncommitted: true,
    };
    let known = LastChanges::Known(vec![change.clone(), change]);
    assert_eq!(*ok(&lines[1]), json!(format!("{known:?}")));

    // An answer for one document of the two breaks the protocol.
    let (result, lines) = answer(json!([none]));
    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::InvalidData);
    assert_eq!(lines.len(), 1, "the operation's answer is not sent");
}

#[test]
fn a_host_error_reaches_the_extension_as_the_same_error() {
    let host_error = Error::DocumentNotFound {
        doc: "widget/a".to_string(),
    };
    let rpc = RpcError::new(code::HOST_ERROR, host_error.to_string())
        .with_data(serde_json::to_value(WireError::from(&host_error)).unwrap());
    let (result, lines) = serve_lines(&[
        op_call(1, "probe.get"),
        json!({ "jsonrpc": "2.0", "id": 1, "error": rpc }),
    ]);
    result.unwrap();
    assert_eq!(
        ok(&lines[1]),
        &json!({ "err": ExtensionError::from(&host_error) })
    );
}

#[test]
fn an_extension_error_comes_back_as_32001() {
    let (result, lines) = serve_lines(&[op_call(2, "probe.fail")]);
    result.unwrap();
    let error = err(&lines[0]);
    assert_eq!(error.code, code::EXTENSION_ERROR);
    let data: ExtensionError = serde_json::from_value(error.data.clone().unwrap()).unwrap();
    assert_eq!(
        data,
        ExtensionError::new("probe.nope", "probe fails on purpose", ErrorClass::NotFound)
    );
}

#[test]
fn an_event_is_answered_with_a_verdict_and_an_unknown_method_with_32601() {
    let event = json!({
        "event": "validate",
        "operation": "a.b",
        "context": { "actor": "ed" },
        "changes": []
    });
    let (result, lines) = serve_lines(&[
        request(
            1,
            method::EVENT,
            json!({ "event": event, "deadline_ms": 1000 }),
        ),
        request(2, "ui/render", json!({})),
        request(3, method::OP_CALL, json!({ "op": 1 })),
    ]);
    result.unwrap();
    let verdict: Verdict = serde_json::from_value(ok(&lines[0]).clone()).unwrap();
    assert_eq!(
        verdict,
        Verdict::Refuse(vec![Reason {
            doc: None,
            message: "refused for ed".to_string(),
        }])
    );
    assert_eq!(err(&lines[1]).code, code::METHOD_NOT_FOUND);
    assert_eq!(err(&lines[2]).code, code::INVALID_PARAMS);
}

#[test]
fn op_view_reaches_view_and_its_default_is_not_handled() {
    let (result, lines) = serve_lines(&[
        request(
            1,
            method::OP_VIEW,
            json!({ "op": "probe.echo", "output": { "id": "a" }, "deadline_ms": 1000 }),
        ),
        request(2, method::OP_VIEW, json!({ "op": "probe.echo" })),
    ]);
    result.unwrap();
    let failed = err(&lines[0]);
    assert_eq!(failed.code, code::EXTENSION_ERROR);
    let error: ExtensionError = serde_json::from_value(failed.data.clone().unwrap()).unwrap();
    assert_eq!(error.code, "host.view-not-handled");
    assert_eq!(err(&lines[1]).code, code::INVALID_PARAMS);
}

fn warnings(message: &Message) -> &[Warning] {
    match message {
        Message::Response { warnings, .. } => warnings,
        other => panic!("expected a response, got {other:?}"),
    }
}

#[test]
fn serve_attaches_an_operations_warnings_to_its_op_call_result() {
    let event = json!({
        "event": "validate",
        "operation": "a.b",
        "context": { "actor": "ed" },
        "changes": []
    });
    let (result, lines) = serve_lines(&[
        op_call(1, "probe.warn"),
        op_call(2, "probe.fail"),
        request(
            3,
            method::EVENT,
            json!({ "event": event, "deadline_ms": 1000 }),
        ),
        op_call(4, "probe.echo"),
    ]);
    result.unwrap();
    assert_eq!(
        warnings(&lines[0]),
        [
            Warning::new("probe.first", "the first"),
            Warning::new("probe.second", "the second"),
        ]
    );
    assert!(warnings(&lines[1]).is_empty(), "a failed call carries none");
    assert!(
        warnings(&lines[2]).is_empty(),
        "an event answer carries none"
    );
    assert!(
        warnings(&lines[3]).is_empty(),
        "nothing carries over to the next call"
    );
}

#[test]
fn end_of_file_returns_ok() {
    let (result, lines) = serve_lines(&[]);
    result.unwrap();
    assert!(lines.is_empty());
}

#[test]
fn a_host_that_breaks_the_protocol_ends_serving() {
    // A response to the wrong request.
    let (result, lines) = serve_lines(&[
        op_call(1, "probe.get"),
        json!({ "jsonrpc": "2.0", "id": 9, "result": null }),
    ]);
    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::InvalidData);
    assert_eq!(lines.len(), 1, "the operation's answer is not sent");

    // A line that is not a message.
    let mut output = Vec::new();
    let result = serve_on(Probe, Cursor::new(b"hello\n".to_vec()), &mut output);
    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::InvalidData);

    // The host closing the pipe while a request is awaited.
    let (result, _) = serve_lines(&[op_call(1, "probe.get")]);
    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::InvalidData);
}
