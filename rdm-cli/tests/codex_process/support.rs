//! Fake binaries and evidence readers for the `codex_process` binary, beside
//! the fixtures and process guards of `common/node_process.rs`.
//!
//! - The fake binaries ([`FAKE_CODEX`], [`FAKE_RDM`], [`FAKE_RUNNER_CODEX`])
//!   are POSIX `sh`. Each records its call — pid, argv (one per line), stdin,
//!   `pwd -P`, environment — under `calls/<pid>/` and replays a response Rust
//!   wrote. What a fake does is chosen by those Rust-written files or by the
//!   argument the code under test passes, never decided by the fake.
//! - Evidence (`journal.jsonl`, `manifest.json`, recorded calls, event lines)
//!   is parsed structurally; nothing here matches text against a pattern.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::node_process::read_pid;

/// The workspace root (read only).
pub fn repo() -> PathBuf {
    crate::workflow_support::repo_root()
}

/// Writes `text` to `path` as an owner-only executable.
pub fn write_exec(path: &Path, text: &str) {
    fs::write(path, text).expect("write fake binary");
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).expect("chmod fake binary");
}

/// One recorded fake invocation.
#[derive(Debug, Clone)]
pub struct Call {
    /// The fake's pid (also its process-group id).
    pub pid: u32,
    /// Its argv after the program name.
    pub argv: Vec<String>,
    /// Its stdin, when the fake records it.
    pub prompt: String,
    /// `pwd -P`, when recorded.
    pub cwd: String,
    /// Its environment, when recorded.
    pub env: BTreeMap<String, String>,
    /// The `--output-schema` it was given, when recorded.
    pub schema: Option<Value>,
    /// Its recorded descendant, if it started one.
    pub descendant: Option<u32>,
    /// The recording directory.
    pub dir: PathBuf,
}

impl Call {
    /// The argument following `flag`.
    pub fn after(&self, flag: &str) -> Option<&str> {
        let i = self.argv.iter().position(|a| a == flag)?;
        self.argv.get(i + 1).map(String::as_str)
    }

    /// Whether `arg` is one of its arguments.
    pub fn has(&self, arg: &str) -> bool {
        self.argv.iter().any(|a| a == arg)
    }

    /// Every `-c` configuration value it was given.
    pub fn configs(&self) -> Vec<&str> {
        self.argv
            .windows(2)
            .filter(|w| w[0] == "-c")
            .map(|w| w[1].as_str())
            .collect()
    }
}

fn parse_env(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .filter_map(|l| l.split_once('='))
        .filter(|(k, _)| !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect()
}

/// Every call recorded under `<fixture>/calls`, in pid order. A call whose
/// recording is still incomplete (no `argv` yet) is skipped.
pub fn calls(fixture: &Path) -> Vec<Call> {
    let Ok(entries) = fs::read_dir(fixture.join("calls")) else {
        return Vec::new();
    };
    let mut out: Vec<Call> = entries
        .filter_map(Result::ok)
        .filter_map(|e| {
            let dir = e.path();
            let pid = e.file_name().to_str()?.parse().ok()?;
            let argv = fs::read_to_string(dir.join("argv")).ok()?;
            let read = |name: &str| fs::read_to_string(dir.join(name)).unwrap_or_default();
            Some(Call {
                pid,
                argv: argv.lines().map(str::to_owned).collect(),
                prompt: read("prompt"),
                cwd: read("cwd").trim_end().to_owned(),
                env: parse_env(&read("env")),
                schema: serde_json::from_str(&read("schema.json")).ok(),
                descendant: read_pid(&dir.join("descendant")),
                dir,
            })
        })
        .collect();
    out.sort_by_key(|c| c.pid);
    out
}

/// `<run>/journal.jsonl`, one parsed record per line.
pub fn journal(run: &Path) -> Vec<Value> {
    fs::read_to_string(run.join("journal.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap_or_else(|e| panic!("journal line {l:?}: {e}")))
        .collect()
}

/// The journal records of `kind`.
pub fn records<'a>(journal: &'a [Value], kind: &str) -> Vec<&'a Value> {
    journal.iter().filter(|e| e["type"] == kind).collect()
}

/// `<run>/manifest.json`.
pub fn manifest(run: &Path) -> Value {
    let text = fs::read_to_string(run.join("manifest.json")).expect("read manifest.json");
    serde_json::from_str(&text).expect("parse manifest.json")
}

/// The transport fake `codex`: records the call, then replays the response
/// directory `$FAKE_RESPONSE` (files `stderr`, `behaviour`, `output`,
/// `stdout`, `exit`, each optional).
pub const FAKE_CODEX: &str = r#"#!/bin/sh
# Transport-only fake codex: record this call, replay the Rust-written response.
call="$FAKE_ROOT/calls/$$"
mkdir -p "$call"
echo $$ > "$call/pid"
pwd -P > "$call/cwd"
env > "$call/env"
: > "$call/argv"
prev=
for arg in "$@"; do
  printf '%s\n' "$arg" >> "$call/argv"
  case "$prev" in
    --output-schema) cp "$arg" "$call/schema.json" ;;
    -o) out="$arg" ;;
  esac
  prev="$arg"
done
cat > "$call/prompt"
R="$FAKE_RESPONSE"
if [ -f "$R/stderr" ]; then cat "$R/stderr" >&2; fi
case "$(cat "$R/behaviour" 2>/dev/null)" in
  hang) exec sleep 600 ;;
  kill-self) kill -KILL $$ ;;
  spawn-and-hang) sleep 600 & echo $! > "$call/descendant"; wait; exit 0 ;;
esac
if [ -f "$R/output" ]; then cp "$R/output" "$out"; fi
if [ -f "$R/stdout" ]; then cat "$R/stdout"; fi
if [ -f "$R/exit" ]; then exit "$(cat "$R/exit")"; fi
exit 0
"#;

/// The fake `rdm` for `createRun`: records the call under
/// `$CODEX_FIXTURE_DIR/calls`, performs the process shape its first argument
/// names (the argv the code under test passes), or replays
/// `$CODEX_FIXTURE_DIR/reply`.
pub const FAKE_RDM: &str = r#"#!/bin/sh
# Transport-only fake rdm: record this call; replay the Rust-written reply.
call="$CODEX_FIXTURE_DIR/calls/$$"
mkdir -p "$call"
echo $$ > "$call/pid"
: > "$call/args"
for arg in "$@"; do printf '%s\n' "$arg" >> "$call/args"; done
pwd -P > "$call/cwd"
env > "$call/env"
mv "$call/args" "$call/argv"
case "$1" in
  fail) echo written > "$RDM_ROOT/effect"; exit 1 ;;
  descendant|orphan)
    (sleep 1; : > "$RDM_ROOT/late-effect") &
    echo $! > "$call/child"
    if [ "$1" = descendant ]; then exec sleep 30; fi ;;
  overflow) head -c 9437184 /dev/zero | tr '\0' x; exit 0 ;;
  sleep) exec sleep 30 ;;
esac
cat "$CODEX_FIXTURE_DIR/reply"
"#;

/// The fake `codex` for whole-runtime runs (first on the runtime's `PATH`):
/// records the call and `start`/`end` event lines, then replays
/// `$CODEX_FIXTURE_DIR/responses/<key>` and `$CODEX_FIXTURE_DIR/stream`.
/// The key follows from what the runtime sent: an estimator prompt's
/// `Phase stem:` line, the consolidator schema (`clusters`), a refuter
/// schema (`refuted` of a plan, `verdicts` of code), the AC schema (`ac`),
/// or the finder prompt's dimension (falling back to `finder`). Optional
/// Rust-written files: `delay-<role>` (seconds before answering),
/// `spawn-descendant`, and `dirty-refuter`: a refuter appends the file to the
/// tracked file it names and to a new one, and records the `HEAD` it starts in
/// and its `git status` before and after. `FIXTURE_HOLD=1` holds the call on its descendant.
pub const FAKE_RUNNER_CODEX: &str = r#"#!/bin/sh
# Transport-only fake codex: record this call, replay the Rust-written response.
F="$CODEX_FIXTURE_DIR"
call="$F/calls/$$"
mkdir -p "$call"
echo $$ > "$call/pid"
pwd -P > "$call/cwd"
: > "$call/args"
prev=
for arg in "$@"; do
  printf '%s\n' "$arg" >> "$call/args"
  case "$prev" in
    --output-schema) schema="$arg" ;;
    -o) out="$arg" ;;
  esac
  prev="$arg"
done
cat > "$call/prompt"
cp "$schema" "$call/schema.json"
stem=$(sed -n 's/^Phase stem: \([^ ]*\).*$/\1/p' "$call/prompt" | head -n 1)
dimension=$(sed -n 's/^Your single dimension is [^(]*(\([^)]*\))\..*$/\1/p' "$call/prompt" | head -n 1)
if [ -n "$stem" ]; then role=estimator; key="estimate-$stem"
elif grep -q '"clusters"' "$call/schema.json"; then role=consolidator; key=consolidator
elif grep -q -e '"refuted"' -e '"verdicts"' "$call/schema.json"; then role=refuter; key=refuter
elif grep -q '"ac"' "$call/schema.json"; then role=finder; key=ac
else role=finder; key="finder-$dimension"; [ -f "$F/responses/$key" ] || key=finder
fi
if [ -f "$F/spawn-descendant" ]; then sleep 600 & echo $! > "$call/descendant"; fi
if [ "$role" = refuter ] && [ -f "$F/dirty-refuter" ]; then
  git rev-parse HEAD > "$call/head"
  git status --porcelain > "$call/status"
  cat "$F/dirty-refuter" >> "$(cat "$F/dirty-refuter")"
  cat "$F/dirty-refuter" >> left-behind
  git status --porcelain > "$call/status-after"
fi
mv "$call/args" "$call/argv"
printf 'start %s %s\n' $$ "$role" >> "$F/events"
if [ "$FIXTURE_HOLD" = 1 ]; then wait; exit 0; fi
if [ -f "$F/delay-$role" ]; then sleep "$(cat "$F/delay-$role")"; fi
cp "$F/responses/$key" "$out"
cat "$F/stream"
printf 'end %s %s\n' $$ "$role" >> "$F/events"
"#;

/// One `start`/`end` line a runner fake appended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    /// `start` or `end`.
    pub kind: String,
    /// The fake's pid.
    pub pid: u32,
    /// `finder`, `consolidator`, `refuter` or `estimator`.
    pub role: String,
}

/// Every event line under `<fixture>/events`, in append order.
pub fn events(fixture: &Path) -> Vec<Event> {
    fs::read_to_string(fixture.join("events"))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| {
            let mut parts = l.split(' ');
            Some(Event {
                kind: parts.next()?.to_owned(),
                pid: parts.next()?.parse().ok()?,
                role: parts.next()?.to_owned(),
            })
        })
        .collect()
}

/// The highest number of calls live at once, from `start`/`end` order.
pub fn peak(events: &[Event]) -> usize {
    let (mut live, mut peak) = (0usize, 0usize);
    for e in events {
        if e.kind == "start" {
            live += 1;
            peak = peak.max(live);
        } else {
            live = live.saturating_sub(1);
        }
    }
    peak
}
