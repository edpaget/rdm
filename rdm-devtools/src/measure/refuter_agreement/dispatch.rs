//! Opt-in paid dispatch: one `claude -p --model <tier> --output-format json`
//! per trial with the prompt on stdin, through a bounded worker pool whose
//! concurrency never changes the recorded order, plus the pure parsers for
//! its response bodies. The [`Journal`] of finished calls and the
//! [`FailureStop`] that ends a run whose calls all fail serve every command
//! that pays for calls and can be resumed.
//!
//! A per-trial failure (non-zero exit, non-JSON body, no boolean `refuted`)
//! records `verdict: null` — ungraded, never coerced to `refuted: false` —
//! and never aborts the run. A missing `claude` binary is a setup error and
//! is fatal, naming the fix.

use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde_json::Value;

use super::extract::match_brace;
use crate::measure::jsjson::{JsValue, obj};
use crate::measure::sidecar::{read_text, transcript_entries, truthy};

/// The project-slug directory name Claude Code uses for a working directory
/// (every non-alphanumeric UTF-16 unit becomes `-`).
pub fn project_slug_for(cwd: &str) -> String {
    let units: Vec<u16> = cwd
        .encode_utf16()
        .map(|u| {
            if u < 0x80 && (u as u8).is_ascii_alphanumeric() {
                u
            } else {
                u16::from(b'-')
            }
        })
        .collect();
    String::from_utf16_lossy(&units)
}

/// Counts `tool_use` blocks in a finished session's transcript
/// (`<projects_root>/<slug(cwd)>/<session>.jsonl`); `None` when unreadable.
pub fn count_session_tool_uses(session_id: &str, cwd: &str, projects_root: &Path) -> Option<usize> {
    let file = projects_root
        .join(project_slug_for(cwd))
        .join(format!("{session_id}.jsonl"));
    let raw = read_text(&file).ok()?;
    let mut n = 0;
    for entry in transcript_entries(&raw) {
        if entry.get("type").and_then(Value::as_str) != Some("assistant") {
            continue;
        }
        if let Some(content) = entry
            .get("message")
            .and_then(|m| m.get("content"))
            .and_then(Value::as_array)
        {
            n += content
                .iter()
                .filter(|b| b.get("type").and_then(Value::as_str) == Some("tool_use"))
                .count();
        }
    }
    Some(n)
}

fn try_parse_json(text: Option<&Value>) -> Option<Value> {
    serde_json::from_str(text?.as_str()?).ok()
}

/// The first balanced `{...}` span inside a prose or fenced answer, parsed.
pub fn try_parse_embedded_json(text: &str) -> Option<Value> {
    let start = text.find('{')?;
    let end = match_brace(text, start)?;
    serde_json::from_str(&text[start..=end]).ok()
}

fn parse_result_field(body: &Value) -> Option<Value> {
    let result = body.get("result");
    try_parse_json(result)
        .filter(|v| truthy(Some(v)))
        .or_else(|| {
            result
                .and_then(Value::as_str)
                .and_then(try_parse_embedded_json)
        })
}

/// The four token classes of a `claude -p --output-format json` body's
/// `usage` (`output`, `uncachedInput`, `cacheWrite`, `cacheRead`; 0 when
/// absent).
pub(crate) fn usage_of(body: &Value) -> JsValue {
    let u = body.get("usage");
    let n = |k: &str| -> JsValue {
        let v = u.and_then(|u| u.get(k));
        JsValue::Number(if truthy(v) { super::audit::num(v) } else { 0.0 })
    };
    obj([
        ("output", n("output_tokens")),
        ("uncachedInput", n("input_tokens")),
        ("cacheWrite", n("cache_creation_input_tokens")),
        ("cacheRead", n("cache_read_input_tokens")),
    ])
}

fn verdict_from(input: &Value) -> Option<JsValue> {
    let refuted = input.get("refuted").and_then(Value::as_bool)?;
    Some(obj([
        ("refuted", JsValue::Bool(refuted)),
        (
            "confidence",
            input.get("confidence").and_then(Value::as_f64).into(),
        ),
        (
            "rationale",
            input
                .get("rationale")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .into(),
        ),
    ]))
}

/// Every `tool_use` block in a body's `messages`, in order.
pub(crate) fn tool_blocks(body: &Value) -> Vec<&Value> {
    body.get("messages")
        .and_then(Value::as_array)
        .map(|ms| {
            ms.iter()
                .filter_map(|m| {
                    m.get("message")
                        .and_then(|x| x.get("content"))
                        .and_then(Value::as_array)
                })
                .flatten()
                .filter(|b| b.get("type").and_then(Value::as_str) == Some("tool_use"))
                .collect()
        })
        .unwrap_or_default()
}

/// The answer object of a `claude -p --output-format json` body run under
/// `--json-schema`: the first of the body's `structured_output`, the LAST
/// `StructuredOutput` `tool_use` input, and the `result` string (bare,
/// fenced or in prose) that `accept` admits.
pub(crate) fn structured_payload(body: &Value, accept: &dyn Fn(&Value) -> bool) -> Option<Value> {
    let structured = body.get("structured_output").filter(|v| accept(v)).cloned();
    let tool = || {
        tool_blocks(body)
            .into_iter()
            .filter(|b| b.get("name").and_then(Value::as_str) == Some("StructuredOutput"))
            .filter_map(|b| b.get("input"))
            .rfind(|i| accept(i))
            .cloned()
    };
    let result = || {
        let text = body.get("result")?.as_str()?;
        serde_json::from_str::<Value>(text)
            .ok()
            .filter(|v| accept(v))
            .or_else(|| try_parse_embedded_json(text).filter(|v| accept(v)))
    };
    structured.or_else(tool).or_else(result)
}

/// `{input, output, cacheRead, cacheWrite}` from a body's `usage` (0 when
/// absent).
pub(crate) fn tokens_of(body: &Value) -> JsValue {
    let usage = usage_of(body);
    let class = |k: &str| usage.get(k).cloned().unwrap_or(JsValue::Number(0.0));
    obj([
        ("input", class("uncachedInput")),
        ("output", class("output")),
        ("cacheRead", class("cacheRead")),
        ("cacheWrite", class("cacheWrite")),
    ])
}

/// A refuter's decision: the production validity rule (`review.mjs`'s
/// "invalid refuter verdict") requires a boolean `refuted` and a numeric
/// `confidence`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RefuterDecision {
    /// Whether the finding was refuted.
    pub refuted: bool,
    /// `inScope`, kept only when it is a boolean.
    pub in_scope: Option<bool>,
    /// The refuter's confidence.
    pub confidence: f64,
}

/// One replayed refuter call, parsed.
#[derive(Debug, Clone, PartialEq)]
pub struct RefuterOutcome {
    /// The decision, or `None` when the body held no valid verdict.
    pub decision: Option<RefuterDecision>,
    /// The refuter's rationale, when given.
    pub rationale: Option<String>,
    /// `{input, output, cacheRead, cacheWrite}`.
    pub tokens: JsValue,
    /// The body's `total_cost_usd`.
    pub cost_usd: Option<f64>,
    /// How many tool uses the CLI denied (`permission_denials`).
    pub permission_denials: usize,
    /// The body's `num_turns`.
    pub num_turns: Option<f64>,
    /// The body's `duration_ms`.
    pub duration_ms: Option<f64>,
    /// Why there is no decision.
    pub error: Option<String>,
}

/// Parses a replayed refuter's body. The verdict object is
/// [`structured_payload`]'s first object carrying `refuted`; anything but a
/// boolean `refuted` with a numeric `confidence` is no decision plus an
/// error, never coerced.
pub fn parse_refuter_result(body: &Value) -> RefuterOutcome {
    let found = structured_payload(body, &|v| v.get("refuted").is_some());
    let rationale = found
        .as_ref()
        .and_then(|f| f.get("rationale"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let (decision, error) = match &found {
        None => (
            None,
            Some("no verdict with `refuted` in the response".to_owned()),
        ),
        Some(f) => match (
            f.get("refuted").and_then(Value::as_bool),
            f.get("confidence").and_then(Value::as_f64),
        ) {
            (Some(refuted), Some(confidence)) => (
                Some(RefuterDecision {
                    refuted,
                    in_scope: f.get("inScope").and_then(Value::as_bool),
                    confidence,
                }),
                None,
            ),
            (None, _) => (
                None,
                Some(format!(
                    "`refuted` is {}, not a boolean",
                    f.get("refuted")
                        .map_or_else(|| "absent".to_owned(), Value::to_string)
                )),
            ),
            (Some(_), None) => (
                None,
                Some(format!(
                    "`confidence` is {}, not a number",
                    f.get("confidence")
                        .map_or_else(|| "absent".to_owned(), Value::to_string)
                )),
            ),
        },
    };
    RefuterOutcome {
        decision,
        rationale,
        tokens: tokens_of(body),
        cost_usd: body.get("total_cost_usd").and_then(Value::as_f64),
        permission_denials: body
            .get("permission_denials")
            .and_then(Value::as_array)
            .map_or(0, Vec::len),
        num_turns: body.get("num_turns").and_then(Value::as_f64),
        duration_ms: body.get("duration_ms").and_then(Value::as_f64),
        error,
    }
}

/// One per-finding dispatch outcome.
#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    /// `{refuted, confidence, rationale}`, or `None` (ungraded).
    pub verdict: Option<JsValue>,
    /// The four token classes.
    pub usage: JsValue,
    /// Tool calls.
    pub tool_calls: f64,
    /// Why it is ungraded.
    pub error: Option<String>,
}

/// Parses a `claude -p --output-format json` body: the LAST `StructuredOutput`
/// with a boolean `refuted` wins; failing that, the `result` string (bare,
/// fenced or in prose); a non-boolean `refuted` stays ungraded.
pub fn parse_claude_result(body: &Value) -> Outcome {
    let blocks = tool_blocks(body);
    let mut verdict = None;
    for b in &blocks {
        if b.get("name").and_then(Value::as_str) == Some("StructuredOutput")
            && let Some(v) = b
                .get("input")
                .filter(|i| truthy(Some(i)))
                .and_then(verdict_from)
        {
            verdict = Some(v);
        }
    }
    if verdict.is_none() {
        verdict = parse_result_field(body).as_ref().and_then(verdict_from);
    }
    #[allow(clippy::cast_precision_loss)]
    let mut tool_calls = blocks.len() as f64;
    if let Some(n) = body.get("num_tool_uses").and_then(Value::as_f64)
        && tool_calls == 0.0
    {
        tool_calls = n;
    }
    Outcome {
        error: verdict
            .is_none()
            .then(|| "no boolean `refuted` in the response".to_owned()),
        verdict,
        usage: usage_of(body),
        tool_calls,
    }
}

/// One batched dispatch outcome.
#[derive(Debug, Clone, PartialEq)]
pub struct BatchOutcome {
    /// Per-id verdicts (`None`: no `verdicts` array at all — a crash).
    pub verdicts: Option<Vec<JsValue>>,
    /// Verdict ids the dispatch did not contain (dropped).
    pub unknown_verdict_ids: Vec<String>,
    /// The four token classes.
    pub usage: JsValue,
    /// Tool calls.
    pub tool_calls: f64,
    /// Why it failed.
    pub error: Option<String>,
}

/// Parses a batched body: unknown ids are dropped and recorded, a
/// non-boolean `refuted` stays `null`, and a body with no `verdicts` array is
/// a crash (every id stays ungraded).
pub fn parse_claude_batch_result(body: &Value, expected_ids: &[String]) -> BatchOutcome {
    let blocks = tool_blocks(body);
    let mut raw: Option<Vec<Value>> = None;
    for b in &blocks {
        if b.get("name").and_then(Value::as_str) == Some("StructuredOutput")
            && let Some(v) = b
                .get("input")
                .and_then(|i| i.get("verdicts"))
                .and_then(Value::as_array)
        {
            raw = Some(v.clone());
        }
    }
    if raw.is_none() {
        raw = parse_result_field(body)
            .and_then(|p| p.get("verdicts").and_then(Value::as_array).cloned());
    }
    #[allow(clippy::cast_precision_loss)]
    let mut tool_calls = blocks.len() as f64;
    if let Some(n) = body.get("num_tool_uses").and_then(Value::as_f64)
        && tool_calls == 0.0
    {
        tool_calls = n;
    }
    let usage = usage_of(body);
    let Some(raw) = raw else {
        return BatchOutcome {
            verdicts: None,
            unknown_verdict_ids: Vec::new(),
            usage,
            tool_calls,
            error: Some("no `verdicts` array in the response".to_owned()),
        };
    };
    let mut verdicts = Vec::new();
    let mut unknown = Vec::new();
    for v in raw.iter().filter(|v| v.is_object()) {
        let id = crate::measure::sidecar::js_display(v.get("id"));
        if !expected_ids.is_empty() && !expected_ids.contains(&id) {
            unknown.push(id);
            continue;
        }
        verdicts.push(obj([
            ("id", JsValue::String(id)),
            ("refuted", v.get("refuted").and_then(Value::as_bool).into()),
            (
                "confidence",
                v.get("confidence").and_then(Value::as_f64).into(),
            ),
            (
                "rationale",
                v.get("rationale")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .into(),
            ),
        ]));
    }
    BatchOutcome {
        verdicts: Some(verdicts),
        unknown_verdict_ids: unknown,
        usage,
        tool_calls,
        error: None,
    }
}

/// The efforts `claude --effort` accepts, lowest first.
pub const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

/// Whether `effort` is one of [`EFFORTS`].
pub fn is_legal_effort(effort: &str) -> bool {
    EFFORTS.contains(&effort)
}

/// The model profile one dispatch runs on: a model (a tier alias or a
/// `claude-*` id) and, optionally, an effort.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    /// The `--model` value.
    pub model: String,
    /// The `--effort` value; `None` passes no `--effort` (the CLI default).
    pub effort: Option<String>,
}

/// How to reach `claude`. Build it with struct-update syntax over
/// [`Dispatcher::default`] so a new field never breaks a call site.
#[derive(Debug, Clone)]
pub struct Dispatcher {
    /// The executable (default `claude` on `PATH`).
    pub claude_bin: PathBuf,
    /// The working directory the agent runs in (the checkout).
    pub cwd: PathBuf,
    /// Where finished session transcripts live, for the tool-call recount
    /// (`$HOME/.claude/projects`).
    pub projects_root: PathBuf,
    /// Caller-supplied flags appended after the model, output format and
    /// effort (empty for the refuter replay).
    pub extra_args: Vec<String>,
    /// Variables set on the child, after [`Self::env_remove`].
    pub env: Vec<(String, String)>,
    /// Variables removed from the child's inherited environment.
    pub env_remove: Vec<String>,
}

impl Default for Dispatcher {
    /// `claude` on `PATH`, run in the current directory, with no extra flags
    /// and the inherited environment unchanged.
    fn default() -> Self {
        Self {
            claude_bin: PathBuf::from("claude"),
            cwd: PathBuf::from("."),
            projects_root: PathBuf::new(),
            extra_args: Vec::new(),
            env: Vec::new(),
            env_remove: Vec::new(),
        }
    }
}

struct Raw {
    status: Option<i32>,
    stdout: String,
    stderr: String,
}

impl Dispatcher {
    /// The argv after the executable: `-p --model <m> --output-format json`,
    /// then `--effort <e>` when the profile has one, then [`Self::extra_args`].
    pub fn argv(&self, profile: &Profile) -> Vec<String> {
        let mut argv: Vec<String> = ["-p", "--model", &profile.model, "--output-format", "json"]
            .iter()
            .map(|a| (*a).to_owned())
            .collect();
        if let Some(effort) = &profile.effort {
            argv.push("--effort".to_owned());
            argv.push(effort.clone());
        }
        argv.extend(self.extra_args.iter().cloned());
        argv
    }

    fn run(&self, profile: &Profile, prompt: &str) -> Result<Result<Raw, String>, String> {
        let mut cmd = Command::new(&self.claude_bin);
        for k in &self.env_remove {
            cmd.env_remove(k);
        }
        for (k, v) in &self.env {
            cmd.env(k, v);
        }
        let spawned = cmd
            .args(self.argv(profile))
            .current_dir(&self.cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn();
        let mut child = match spawned {
            Ok(c) => c,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(format!(
                    "the `claude` binary was not found ({}). rdm-measure dispatches real agents through `claude -p`; install/authenticate the CLI or pass --claude-bin, or use --dry-run / --score-only.",
                    self.claude_bin.display()
                ));
            }
            Err(e) => return Ok(Err(format!("claude failed to start: {e}"))),
        };
        if let Some(mut stdin) = child.stdin.take() {
            let input = prompt.to_owned();
            // A child that exits without reading must not wedge the writer.
            std::thread::spawn(move || {
                let _ = stdin.write_all(input.as_bytes());
            });
        }
        match child.wait_with_output() {
            Ok(out) => Ok(Ok(Raw {
                status: out.status.code(),
                stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
                stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
            })),
            Err(e) => Ok(Err(format!("claude failed to start: {e}"))),
        }
    }

    fn recount(&self, body: &Value, tool_calls: &mut f64) {
        if *tool_calls == 0.0
            && let Some(session) = body.get("session_id").and_then(Value::as_str)
            && let Some(n) =
                count_session_tool_uses(session, &self.cwd.to_string_lossy(), &self.projects_root)
        {
            #[allow(clippy::cast_precision_loss)]
            {
                *tool_calls = n as f64;
            }
        }
    }

    /// Spawns one call and parses its body as JSON: the outer `Err` is fatal
    /// (the binary is missing), the inner `Err` is a per-call failure (it did
    /// not start, exited non-zero, or printed no JSON). `stderr_tail` appends
    /// the first 400 characters of stderr to a non-zero-exit error.
    fn call_json(
        &self,
        profile: &Profile,
        prompt: &str,
        stderr_tail: bool,
    ) -> Result<Result<Value, String>, String> {
        let raw = match self.run(profile, prompt)? {
            Ok(raw) => raw,
            Err(e) => return Ok(Err(e)),
        };
        if raw.status != Some(0) {
            let code = raw
                .status
                .map_or_else(|| "null".to_owned(), |c| c.to_string());
            return Ok(Err(if stderr_tail {
                let tail: String = raw.stderr.trim().chars().take(400).collect();
                format!("claude exited {code}: {tail}")
            } else {
                format!("claude exited {code}")
            }));
        }
        Ok(serde_json::from_str(&raw.stdout)
            .map_err(|e| format!("claude returned a non-JSON body: {e}")))
    }

    /// Dispatches one call and returns its parsed JSON body.
    ///
    /// # Errors
    ///
    /// The outer `Err` only when the binary cannot be found (fatal); the
    /// inner `Err` is a per-call failure (a non-zero exit, with the start of
    /// stderr, or a non-JSON body), to be recorded, never fatal.
    pub fn dispatch_json(
        &self,
        profile: &Profile,
        prompt: &str,
    ) -> Result<Result<Value, String>, String> {
        self.call_json(profile, prompt, true)
    }

    /// Dispatches one per-finding trial.
    ///
    /// # Errors
    ///
    /// Only when the binary cannot be found (fatal); every other failure is an
    /// ungraded outcome.
    pub fn dispatch(&self, profile: &Profile, prompt: &str) -> Result<Outcome, String> {
        let body = match self.dispatch_json(profile, prompt)? {
            Ok(body) => body,
            Err(error) => {
                return Ok(Outcome {
                    verdict: None,
                    usage: JsValue::empty_object(),
                    tool_calls: 0.0,
                    error: Some(error),
                });
            }
        };
        let mut out = parse_claude_result(&body);
        self.recount(&body, &mut out.tool_calls);
        Ok(out)
    }

    /// Dispatches one batched trial.
    ///
    /// # Errors
    ///
    /// Only when the binary cannot be found (fatal).
    pub fn dispatch_batch(
        &self,
        profile: &Profile,
        prompt: &str,
        ids: &[String],
    ) -> Result<BatchOutcome, String> {
        let body = match self.call_json(profile, prompt, false)? {
            Ok(body) => body,
            Err(error) => {
                return Ok(BatchOutcome {
                    verdicts: None,
                    unknown_verdict_ids: Vec::new(),
                    usage: JsValue::empty_object(),
                    tool_calls: 0.0,
                    error: Some(error),
                });
            }
        };
        let mut out = parse_claude_batch_result(&body, ids);
        self.recount(&body, &mut out.tool_calls);
        Ok(out)
    }
}

/// Runs `task(i)` for every `i < n` on at most `concurrency` threads and
/// returns the results in index order (completion order never matters). The
/// first fatal error stops new tasks and is returned.
///
/// # Errors
///
/// The first task error.
pub fn run_pool<T: Send>(
    n: usize,
    concurrency: usize,
    task: &(dyn Fn(usize) -> Result<T, String> + Sync),
) -> Result<Vec<T>, String> {
    let next = AtomicUsize::new(0);
    let stop = AtomicBool::new(false);
    let slots: Mutex<Vec<Option<T>>> = Mutex::new((0..n).map(|_| None).collect());
    let error: Mutex<Option<String>> = Mutex::new(None);
    std::thread::scope(|scope| {
        for _ in 0..concurrency.max(1).min(n.max(1)) {
            scope.spawn(|| {
                loop {
                    if stop.load(Ordering::SeqCst) {
                        return;
                    }
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    if i >= n {
                        return;
                    }
                    match task(i) {
                        Ok(v) => {
                            if let Ok(mut s) = slots.lock() {
                                s[i] = Some(v);
                            }
                        }
                        Err(e) => {
                            stop.store(true, Ordering::SeqCst);
                            if let Ok(mut slot) = error.lock()
                                && slot.is_none()
                            {
                                *slot = Some(e);
                            }
                            return;
                        }
                    }
                }
            });
        }
    });
    if let Some(e) = error.into_inner().ok().flatten() {
        return Err(e);
    }
    let slots = slots
        .into_inner()
        .map_err(|_| "a dispatch worker panicked".to_owned())?;
    slots
        .into_iter()
        .map(|s| s.ok_or_else(|| "a dispatch produced no result".to_owned()))
        .collect()
}

/// The exit code of a run that a [`FailureStop`] ended, which the same command
/// resumes.
pub const EXIT_STOPPED: u8 = 3;

/// An append-only file of finished paid calls, one JSON line each, so that a
/// run cut short loses only the calls in flight.
#[derive(Debug)]
pub struct Journal {
    file: Mutex<File>,
}

impl Journal {
    /// Opens `path` for appending. A new or empty file first gets the line
    /// `header`, if there is one. `what` names the file in an error ("the
    /// replay file").
    ///
    /// A last line that a crash left without its newline is ended when it is
    /// whole and cut off when it is not, so that the next record does not run
    /// into it.
    ///
    /// # Errors
    ///
    /// When the file cannot be opened, read or repaired, or the header cannot
    /// be written.
    pub fn open(path: &Path, what: &str, header: Option<&str>) -> Result<Self, String> {
        let mut file = File::options()
            .create(true)
            .append(true)
            .open(path)
            .map_err(|e| format!("cannot open {what} {}: {e}", path.display()))?;
        let written = std::fs::read(path)
            .map_err(|e| format!("cannot read {what} {}: {e}", path.display()))?;
        let ended = written
            .iter()
            .rposition(|b| *b == b'\n')
            .map_or(0, |n| n + 1);
        let last = &written[ended..];
        let whole = serde_json::from_slice::<Value>(last).is_ok();
        let prepared = if whole {
            file.write_all(b"\n")
        } else if let Some(header) = header.filter(|_| ended == 0) {
            file.set_len(0)
                .and_then(|()| file.write_all(format!("{header}\n").as_bytes()))
        } else if last.is_empty() {
            Ok(())
        } else {
            file.set_len(ended as u64)
        };
        prepared.map_err(|e| format!("cannot write {what} {}: {e}", path.display()))?;
        Ok(Self {
            file: Mutex::new(file),
        })
    }

    /// Appends `line` in one write. A failed write is ignored: it only costs
    /// the call again.
    pub fn append(&self, line: &str) {
        let mut file = self.file.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = file.write_all(format!("{line}\n").as_bytes());
    }
}

#[derive(Debug, Default)]
struct Failures {
    in_a_row: usize,
    all: usize,
    last: String,
    stopped: bool,
}

/// Stops a run after so many failed calls in a row, because a usage limit
/// fails every call.
#[derive(Debug)]
pub struct FailureStop {
    limit: usize,
    failures: Mutex<Failures>,
}

impl FailureStop {
    /// Stops at the `limit`th failure in a row; 0 is taken as 1.
    pub fn new(limit: usize) -> Self {
        Self {
            limit: limit.max(1),
            failures: Mutex::default(),
        }
    }

    fn failures(&self) -> MutexGuard<'_, Failures> {
        self.failures.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Counts a call that succeeded.
    pub fn succeeded(&self) {
        self.failures().in_a_row = 0;
    }

    /// Counts a call that failed with `error`.
    pub fn failed(&self, error: &str) {
        let mut f = self.failures();
        f.in_a_row += 1;
        f.all += 1;
        f.last = error.to_owned();
        f.stopped |= f.in_a_row >= self.limit;
    }

    /// Whether no more calls may start. A call in flight that still succeeds
    /// does not change that.
    pub fn stopped(&self) -> bool {
        self.failures().stopped
    }

    /// The calls that failed, in a row or not.
    pub fn count(&self) -> usize {
        self.failures().all
    }

    /// When the run was stopped, what to tell the user, whose finished calls
    /// are in `journal`.
    pub fn message(&self, journal: &Path) -> Option<String> {
        let f = self.failures();
        f.stopped.then(|| {
            format!(
                "stopped after {} consecutive failures (last: {}); every finished call is in {}; re-run the same command to resume",
                self.limit,
                f.last,
                journal.display()
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn verdict(o: &Outcome) -> Option<bool> {
        o.verdict
            .as_ref()
            .and_then(|v| v.get("refuted"))
            .and_then(JsValue::as_bool)
    }

    #[test]
    fn parse_claude_result_last_structured_output_wins_fenced_bare_and_non_boolean_ungraded() {
        let two = json!({"messages": [
            {"message": {"content": [{"type": "tool_use", "name": "StructuredOutput", "input": {"refuted": true}}]}},
            {"message": {"content": [{"type": "tool_use", "name": "Read", "input": {}},
                                     {"type": "tool_use", "name": "StructuredOutput", "input": {"refuted": false, "confidence": 80, "rationale": "r"}}]}}
        ], "usage": {"output_tokens": 5, "input_tokens": 6, "cache_creation_input_tokens": 7, "cache_read_input_tokens": 8}});
        let o = parse_claude_result(&two);
        assert_eq!(verdict(&o), Some(false), "the LAST StructuredOutput wins");
        assert_eq!(o.tool_calls, 3.0);
        assert_eq!(
            o.usage.stringify(),
            r#"{"output":5,"uncachedInput":6,"cacheWrite":7,"cacheRead":8}"#
        );
        assert_eq!(o.error, None);
        let bare = parse_claude_result(
            &json!({"result": "{\"refuted\": true, \"confidence\": 70}", "num_tool_uses": 4}),
        );
        assert_eq!(verdict(&bare), Some(true));
        assert_eq!(
            bare.tool_calls, 4.0,
            "num_tool_uses fills in when no tool_use was seen"
        );
        let fenced = parse_claude_result(
            &json!({"result": "Here:\n```json\n{\"refuted\": false, \"rationale\": \"a \u{7d} in a string\"}\n```"}),
        );
        assert_eq!(verdict(&fenced), Some(false));
        let non_bool = parse_claude_result(&json!({"result": "{\"refuted\": \"yes\"}"}));
        assert_eq!(
            non_bool.verdict, None,
            "a non-boolean refuted is ungraded, never false"
        );
        assert_eq!(
            non_bool.error.as_deref(),
            Some("no boolean `refuted` in the response")
        );
        let nothing = parse_claude_result(&json!({}));
        assert_eq!(nothing.verdict, None);
        assert_eq!(
            nothing.usage.stringify(),
            r#"{"output":0,"uncachedInput":0,"cacheWrite":0,"cacheRead":0}"#
        );
    }

    #[test]
    fn parse_claude_batch_result_unknown_ids_non_boolean_missing_array() {
        let ids = vec!["a".to_owned(), "b".to_owned()];
        let body = json!({"messages": [{"message": {"content": [{"type": "tool_use", "name": "StructuredOutput",
            "input": {"verdicts": [{"id": "a", "refuted": true}, {"id": "zzz", "refuted": false}, {"id": "b", "refuted": "maybe"}, 7]}}]}}]});
        let o = parse_claude_batch_result(&body, &ids);
        assert_eq!(
            o.unknown_verdict_ids,
            ["zzz"],
            "an id the dispatch did not contain is dropped"
        );
        let v = o.verdicts.unwrap_or_default();
        assert_eq!(v.len(), 2);
        assert_eq!(
            v[1].get("refuted"),
            Some(&JsValue::Null),
            "non-boolean stays ungraded"
        );
        let missing = parse_claude_batch_result(&json!({"result": "{\"nope\": 1}"}), &ids);
        assert_eq!(
            missing.verdicts, None,
            "no verdicts array is a crash, not all-omitted"
        );
        assert_eq!(
            missing.error.as_deref(),
            Some("no `verdicts` array in the response")
        );
        let from_result = parse_claude_batch_result(
            &json!({"result": "{\"verdicts\": [{\"id\": \"b\", \"refuted\": false}]}"}),
            &ids,
        );
        assert_eq!(from_result.verdicts.map(|v| v.len()), Some(1));
    }

    #[test]
    fn parse_refuter_result_reads_structured_output_tool_use_and_result_and_never_coerces() {
        let usage = json!({"input_tokens": 3, "output_tokens": 4, "cache_read_input_tokens": 5, "cache_creation_input_tokens": 6});
        let structured = parse_refuter_result(&json!({
            "structured_output": {"refuted": true, "confidence": 85, "inScope": false, "rationale": "r1"},
            "result": "{\"refuted\": false, \"confidence\": 10}",
            "usage": usage, "total_cost_usd": 0.5, "num_turns": 7, "duration_ms": 1200,
            "permission_denials": [{"tool_name": "Bash"}, {"tool_name": "Edit"}]
        }));
        assert_eq!(
            structured.decision,
            Some(RefuterDecision {
                refuted: true,
                in_scope: Some(false),
                confidence: 85.0
            }),
            "structured_output wins"
        );
        assert_eq!(structured.rationale.as_deref(), Some("r1"));
        assert_eq!(
            structured.tokens.stringify(),
            r#"{"input":3,"output":4,"cacheRead":5,"cacheWrite":6}"#
        );
        assert_eq!(structured.cost_usd, Some(0.5));
        assert_eq!(structured.permission_denials, 2);
        assert_eq!(structured.num_turns, Some(7.0));
        assert_eq!(structured.duration_ms, Some(1200.0));
        assert_eq!(structured.error, None);
        let tool = parse_refuter_result(&json!({"messages": [
            {"message": {"content": [{"type": "tool_use", "name": "StructuredOutput", "input": {"refuted": true, "confidence": 1}}]}},
            {"message": {"content": [{"type": "tool_use", "name": "StructuredOutput", "input": {"refuted": false, "confidence": 60, "inScope": "no"}}]}}
        ]}));
        assert_eq!(
            tool.decision,
            Some(RefuterDecision {
                refuted: false,
                in_scope: None,
                confidence: 60.0
            }),
            "the last StructuredOutput wins and a non-boolean inScope is null"
        );
        let prose = parse_refuter_result(
            &json!({"result": "Verdict:\n```json\n{\"refuted\": true, \"confidence\": 70}\n```"}),
        );
        assert_eq!(prose.decision.map(|d| d.refuted), Some(true));
        let non_bool = parse_refuter_result(
            &json!({"structured_output": {"refuted": "yes", "confidence": 90}}),
        );
        assert_eq!(non_bool.decision, None, "never coerced");
        assert!(
            non_bool
                .error
                .as_deref()
                .is_some_and(|e| e.contains("not a boolean"))
        );
        let no_conf = parse_refuter_result(&json!({"structured_output": {"refuted": false}}));
        assert_eq!(no_conf.decision, None, "confidence is required");
        assert!(
            no_conf
                .error
                .as_deref()
                .is_some_and(|e| e.contains("`confidence` is absent"))
        );
        let nothing = parse_refuter_result(&json!({"result": "I think it is fine."}));
        assert_eq!(nothing.decision, None);
        assert!(nothing.error.is_some());
        assert_eq!(nothing.permission_denials, 0);
        assert_eq!(nothing.num_turns, None);
    }

    #[test]
    fn slug_and_tool_recount() {
        assert_eq!(
            project_slug_for("/Users/me/Projects/rdm"),
            "-Users-me-Projects-rdm"
        );
        assert_eq!(project_slug_for("/a b/\u{1f600}"), "-a-b---");
        let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let slug = dir.path().join(project_slug_for("/w"));
        std::fs::create_dir_all(&slug).unwrap_or_default();
        std::fs::write(
            slug.join("s1.jsonl"),
            "{\"type\":\"assistant\",\"message\":{\"content\":[{\"type\":\"tool_use\"},{\"type\":\"text\"},{\"type\":\"tool_use\"}]}}\nnot json\n",
        )
        .unwrap_or_default();
        assert_eq!(count_session_tool_uses("s1", "/w", dir.path()), Some(2));
        assert_eq!(count_session_tool_uses("missing", "/w", dir.path()), None);
    }

    #[test]
    fn argv_adds_effort_and_extra_args_only_when_given() {
        let plain = Dispatcher {
            projects_root: PathBuf::from("."),
            ..Dispatcher::default()
        };
        let bare = Profile {
            model: "opus".to_owned(),
            effort: None,
        };
        assert_eq!(
            plain.argv(&bare),
            ["-p", "--model", "opus", "--output-format", "json"],
            "no effort and no extras is the replay's argv, byte for byte"
        );
        let with_effort = Profile {
            model: "claude-fable-5-2".to_owned(),
            effort: Some("high".to_owned()),
        };
        assert_eq!(
            plain.argv(&with_effort),
            [
                "-p",
                "--model",
                "claude-fable-5-2",
                "--output-format",
                "json",
                "--effort",
                "high"
            ]
        );
        let extra = Dispatcher {
            extra_args: vec![
                "--safe-mode".to_owned(),
                "--tools".to_owned(),
                String::new(),
            ],
            ..plain
        };
        assert_eq!(
            extra.argv(&with_effort)[5..],
            ["--effort", "high", "--safe-mode", "--tools", ""]
        );
        assert_eq!(
            extra.argv(&bare)[5..],
            ["--safe-mode", "--tools", ""],
            "extras follow the output format when there is no effort"
        );
        for e in EFFORTS {
            assert!(is_legal_effort(e), "{e}");
        }
        for bad in ["", "High", "ultra", "medium "] {
            assert!(!is_legal_effort(bad), "{bad:?}");
        }
    }

    #[test]
    fn pool_preserves_order_and_stops_on_fatal() {
        let out = run_pool(20, 4, &|i| {
            std::thread::sleep(std::time::Duration::from_millis(((20 - i) % 5) as u64));
            Ok(i * 2)
        });
        assert_eq!(out, Ok((0..20).map(|i| i * 2).collect::<Vec<_>>()));
        let err = run_pool(5, 2, &|i| {
            if i == 3 {
                Err("fatal".to_owned())
            } else {
                Ok(i)
            }
        });
        assert_eq!(err, Err("fatal".to_owned()));
    }

    #[test]
    fn a_journal_writes_its_header_once_and_one_line_per_record() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("journal.jsonl");
        let journal = Journal::open(&path, "the journal", Some("head")).expect("open");
        run_pool(50, 8, &|i| {
            journal.append(&format!("record {i:02}"));
            Ok(())
        })
        .expect("pool");
        drop(journal);
        let again = Journal::open(&path, "the journal", Some("head")).expect("open");
        again.append("record 50");
        let text = std::fs::read_to_string(&path).expect("read");
        let mut lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.remove(0), "head");
        lines.sort_unstable();
        let want: Vec<String> = (0..=50).map(|i| format!("record {i:02}")).collect();
        assert_eq!(lines, want);

        let bare = dir.path().join("bare.jsonl");
        Journal::open(&bare, "the journal", None)
            .expect("open")
            .append("record");
        assert_eq!(std::fs::read_to_string(&bare).expect("read"), "record\n");
        let nowhere = dir.path().join("nowhere/journal.jsonl");
        let e = Journal::open(&nowhere, "the journal", None).expect_err("no directory");
        assert!(e.starts_with("cannot open the journal "), "{e}");
    }

    #[test]
    fn opening_a_journal_repairs_its_last_line() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("journal.jsonl");
        let next = |left: &str, header: Option<&str>| {
            std::fs::write(&path, left).expect("write");
            Journal::open(&path, "the journal", header)
                .expect("open")
                .append(r#"{"n":3}"#);
            std::fs::read_to_string(&path).expect("read")
        };
        let whole = "{\"n\":1}\n{\"n\":2}\n{\"n\":3}\n";
        assert_eq!(next("{\"n\":1}\n{\"n\":2}\n{\"n\"", None), whole, "cut");
        assert_eq!(next("{\"n\":1}\n{\"n\":2}", None), whole, "ended");
        assert_eq!(next("{\"n\":1}\n{\"n\":2}\n", None), whole, "left alone");
        assert_eq!(next("{\"n\":2}", Some("{}")), "{\"n\":2}\n{\"n\":3}\n");
        assert_eq!(next("{\"n", Some("{}")), "{}\n{\"n\":3}\n");
    }

    #[test]
    fn the_failure_stop_counts_failures_in_a_row() {
        let stop = FailureStop::new(2);
        stop.failed("first");
        stop.succeeded();
        stop.failed("second");
        assert!(!stop.stopped(), "a success starts the count again");
        assert_eq!(stop.message(Path::new("j")), None);
        stop.failed("limit reached");
        assert!(stop.stopped());
        stop.succeeded();
        assert!(stop.stopped(), "it stays stopped");
        assert_eq!(stop.count(), 3);
        let message = stop.message(Path::new("j")).expect("a message");
        assert!(message.contains("2 consecutive failures (last: limit reached)"));
        assert!(message.contains("is in j; re-run the same command"));

        let zero = FailureStop::new(0);
        assert!(!zero.stopped());
        zero.failed("e");
        assert!(zero.stopped());
    }
}
