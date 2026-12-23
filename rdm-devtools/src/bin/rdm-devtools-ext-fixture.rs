//! The extension transport's conformance fixture as an executable
//! extension: it serves [`ScenarioExtension`] over stdin and stdout with
//! [`rdm_host::protocol::serve`].
//!
//! It reads its [`Scenario`] from `<its own path>.json`, appends
//! `start <pid>` to the scenario's start log when it starts and
//! `exit <pid>` when its stdin closes, and exits with status 2 at once when
//! the scenario says `fail_start`, or on its first start when it says
//! `fail_first_start`. When the scenario says `misbehave`, it speaks the
//! protocol by hand instead, and breaks it as the mode says ([`misbehave`]).

use std::fs::OpenOptions;
use std::io::{self, BufRead, Write};
use std::process::ExitCode;

use rdm_devtools::ext_fixture::{Misbehave, Scenario, ScenarioExtension};
use rdm_host::Extension;
use rdm_host::protocol::methods::InitializeResult;
use rdm_host::protocol::{Message, decode_line, encode_line, method};
use serde_json::{Value, json};

/// Writes `line` and a line feed to `out`, and flushes.
fn send(out: &mut impl Write, line: &[u8]) -> io::Result<()> {
    out.write_all(line)?;
    out.write_all(b"\n")?;
    out.flush()
}

/// Serves `scenario`'s extension by hand, misbehaving as `mode` says: it
/// answers `initialize` properly (unless `mode` acts on it), and for each
/// request after it does what `mode` says instead of answering. Returns at
/// the end of stdin; the host kills it sooner for every mode that breaks
/// the protocol.
fn misbehave(scenario: Scenario, mode: Misbehave) -> io::Result<()> {
    let mut extension = ScenarioExtension::new(scenario);
    let mut input = io::stdin().lock();
    let mut out = io::stdout().lock();
    let mut line = String::new();
    loop {
        line.clear();
        if input.read_line(&mut line)? == 0 {
            return Ok(());
        }
        let Ok(Message::Request {
            id, method: name, ..
        }) = decode_line(line.trim_end())
        else {
            continue;
        };
        if name == method::INITIALIZE && mode != Misbehave::InitializeRequest {
            let manifest = extension
                .manifest()
                .map_err(|err| io::Error::other(err.to_string()))?;
            let result = serde_json::to_value(InitializeResult { manifest })?;
            let answer = Message::Response {
                id,
                outcome: Ok(result),
                warnings: Vec::new(),
            };
            send(&mut out, encode_line(&answer).as_bytes())?;
            continue;
        }
        let request = |asked: &str, params: Value| {
            encode_line(&Message::Request {
                id: 1,
                method: asked.to_string(),
                params,
            })
        };
        let asked = match mode {
            Misbehave::Garbage => {
                send(&mut out, b"this is not JSON")?;
                continue;
            }
            Misbehave::WrongId => {
                let answer = Message::Response {
                    id: id + 1000,
                    outcome: Ok(json!({})),
                    warnings: Vec::new(),
                };
                send(&mut out, encode_line(&answer).as_bytes())?;
                continue;
            }
            Misbehave::Notification => {
                let notification = json!({ "jsonrpc": "2.0", "method": "host/kinds" });
                send(&mut out, notification.to_string().as_bytes())?;
                continue;
            }
            Misbehave::NonHostRequest => {
                send(&mut out, request(method::OP_CALL, json!({})).as_bytes())?;
                continue;
            }
            Misbehave::NonUtf8 => {
                send(&mut out, &[0xff, 0xfe, 0xfd])?;
                continue;
            }
            Misbehave::BadWarnings => {
                let answer = json!({ "jsonrpc": "2.0", "id": id, "result": {}, "warnings": 3 });
                send(&mut out, answer.to_string().as_bytes())?;
                continue;
            }
            Misbehave::BadVersion => {
                let answer = json!({ "jsonrpc": "1.0", "id": id, "result": {} });
                send(&mut out, answer.to_string().as_bytes())?;
                continue;
            }
            Misbehave::InitializeRequest => {
                send(&mut out, request(method::KINDS, json!({})).as_bytes())?;
                continue;
            }
            Misbehave::UnknownHostMethod => request("host/nope", json!({})),
            Misbehave::BadHostParams => request(method::GET, json!({ "project": 3 })),
        };
        send(&mut out, asked.as_bytes())?;
        line.clear();
        input.read_line(&mut line)?;
        let answer = match decode_line(line.trim_end()) {
            Ok(Message::Response {
                outcome: Ok(result),
                ..
            }) => json!({ "ok": result }),
            Ok(Message::Response {
                outcome: Err(error),
                ..
            }) => json!({ "err": error }),
            other => json!({ "unexpected": format!("{other:?}") }),
        };
        let answer = Message::Response {
            id,
            outcome: Ok(json!({ "answer": answer })),
            warnings: Vec::new(),
        };
        send(&mut out, encode_line(&answer).as_bytes())?;
    }
}

/// Appends `line` to the scenario's start log, if it names one.
fn log(scenario: &Scenario, line: &str) {
    if let Some(path) = &scenario.start_log
        && let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path)
    {
        let _ = writeln!(file, "{line}");
    }
}

fn main() -> ExitCode {
    let scenario = std::env::current_exe()
        .ok()
        .and_then(|exe| std::fs::read_to_string(Scenario::sidecar(&exe)).ok())
        .and_then(|text| serde_json::from_str::<Scenario>(&text).ok());
    let Some(scenario) = scenario else {
        eprintln!("rdm-devtools-ext-fixture: no readable scenario at <its own path>.json");
        return ExitCode::from(3);
    };
    let first_start = scenario
        .start_log
        .as_ref()
        .is_some_and(|path| !path.exists());
    let pid = std::process::id();
    log(&scenario, &format!("start {pid}"));
    if scenario.fail_start || (scenario.fail_first_start && first_start) {
        eprintln!("rdm-devtools-ext-fixture: failing to start, as the scenario says");
        return ExitCode::from(2);
    }
    let served = match scenario.misbehave {
        Some(mode) => misbehave(scenario.clone(), mode),
        None => rdm_host::protocol::serve(ScenarioExtension::new(scenario.clone())),
    };
    log(&scenario, &format!("exit {pid}"));
    match served {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("rdm-devtools-ext-fixture: {err}");
            ExitCode::from(1)
        }
    }
}
