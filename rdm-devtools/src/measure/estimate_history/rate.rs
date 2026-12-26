//! `estimate-eval rate`: blind ratings from an externally supplied rater
//! command, several for each prompt.
//!
//! Each prompt goes on the stdin of `sh -c <rater-cmd>`, run through
//! [`crate::process::run_bounded`] with its working directory a fresh, empty
//! temporary directory and `RDM_ROOT` / `RDM_PROJECT` removed from its
//! environment, so the rater cannot look the item (or its outcome) up in the
//! plan repo. Nothing here chooses a model or spends by default: the caller
//! names the command.
//!
//! The answer is read from stdout by [`parse_rater_output`]: a
//! `claude -p --output-format json` envelope or bare JSON, then its
//! `difficulty` and an optional `size`. A failed run, an unparseable answer or
//! a difficulty outside the scale is recorded as `difficulty: null` with the
//! reason, never coerced.
//!
//! `--out` is the journal of the calls as well as their result: a finished
//! call is appended at once, and a call it holds a rating for is not made
//! again. At the end it is put in order.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::corpus::{DIFFICULTIES, item_label, to_jsonl};
use super::prompt::PromptRecord;
use super::target::Target;
use crate::measure::jsjson::JsValue;
use crate::measure::jsnum::to_locale_en_us;
use crate::measure::refuter_agreement::dispatch::{
    EXIT_STOPPED, FailureStop, Journal, run_pool, structured_payload, tokens_of,
    try_parse_embedded_json,
};
use crate::process::{Hooks, ProcessSpec, RunError, run_bounded};

/// Per-prompt wall-clock limit for the rater command.
pub const RATER_TIMEOUT: Duration = Duration::from_secs(600);

/// Environment variables removed from the rater's environment.
pub const STRIPPED_ENV: [&str; 2] = ["RDM_ROOT", "RDM_PROJECT"];

/// The sizes a rater may give, smallest first.
pub const SIZES: std::ops::RangeInclusive<u8> = 1..=5;

/// The tokens of one call.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    /// Input tokens outside the cache.
    pub input: u64,
    /// Output tokens.
    pub output: u64,
    /// Tokens read from the cache.
    pub cache_read: u64,
    /// Tokens written to the cache.
    pub cache_write: u64,
}

impl Usage {
    fn of(body: &Value) -> Self {
        let tokens = tokens_of(body);
        let class = |name: &str| {
            let n = tokens.get(name).and_then(JsValue::as_f64).unwrap_or(0.0);
            // A token count is a small whole number.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let n = n as u64;
            n
        };
        Self {
            input: class("input"),
            output: class("output"),
            cache_read: class("cacheRead"),
            cache_write: class("cacheWrite"),
        }
    }

    /// Every input token, cached or not.
    fn all_input(self) -> u64 {
        self.input + self.cache_read + self.cache_write
    }
}

/// One call to the rater: one blind rating.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rating {
    /// The corpus item's project.
    pub project: String,
    /// The corpus item id.
    pub id: String,
    /// The targets it is for.
    pub targets: Vec<Target>,
    /// The sha256 of the prompt the rating answers.
    pub prompt_sha256: String,
    /// The sha256 of the estimator module that built the prompt.
    pub estimator_lib_sha256: String,
    /// The rater command.
    pub rater: String,
    /// Which of the prompt's ratings this is, from 1.
    pub repeat: usize,
    /// The rating, or `null` when ungraded.
    pub difficulty: Option<String>,
    /// How big the rater takes the work to be, one of [`SIZES`], if it said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u8>,
    /// Why a size it gave is left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_error: Option<String>,
    /// Why the rating is ungraded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The models that answered.
    pub models: Vec<String>,
    /// What the call used.
    pub usage: Usage,
    /// What it cost, when the rater said.
    pub cost_usd: Option<f64>,
    /// How long it took.
    pub seconds: f64,
    /// The peak memory of the model's server by then, in bytes, where it was
    /// measured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peak_memory_bytes: Option<u64>,
}

/// What identifies a call: project, id, prompt and repeat.
type CallKey = (String, String, String, usize);

impl Rating {
    fn key(&self) -> CallKey {
        (
            self.project.clone(),
            self.id.clone(),
            self.prompt_sha256.clone(),
            self.repeat,
        )
    }
}

/// What a rater printed.
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    /// The difficulty, one of [`DIFFICULTIES`], or why there is none.
    pub difficulty: Result<String, String>,
    /// The size, if one was given that is one of [`SIZES`].
    pub size: Option<u8>,
    /// Why a size that was given is not.
    pub size_error: Option<String>,
    /// The models that answered.
    pub models: Vec<String>,
    /// What the call used.
    pub usage: Usage,
    /// What it cost.
    pub cost_usd: Option<f64>,
}

/// What a command answered, whatever it was asked.
pub(super) struct Said {
    /// The JSON of its answer; `None` when there is none.
    pub(super) answer: Option<Value>,
    /// The models that answered.
    pub(super) models: Vec<String>,
    /// What the call used.
    pub(super) usage: Usage,
    /// What it cost.
    pub(super) cost_usd: Option<f64>,
}

impl Said {
    /// Reads a command's stdout: a `claude -p --output-format json` envelope,
    /// with its structured output if that is an `answer` and else with its
    /// `result` string (bare JSON, fenced or in prose), or bare JSON / prose
    /// holding a JSON object. The models, the tokens and the cost are the
    /// envelope's.
    pub(super) fn read(stdout: &str, answer: &dyn Fn(&Value) -> bool) -> Self {
        let trimmed = stdout.trim();
        let body = serde_json::from_str::<Value>(trimmed)
            .ok()
            .or_else(|| try_parse_embedded_json(trimmed));
        let envelope = body.as_ref().filter(|b| is_envelope(b));
        Self {
            answer: match (envelope, &body) {
                (Some(e), _) => structured_payload(e, answer),
                (None, body) => body.clone(),
            },
            models: envelope
                .and_then(|e| e.get("modelUsage")?.as_object())
                .map(|m| m.keys().cloned().collect())
                .unwrap_or_default(),
            usage: envelope.map(Usage::of).unwrap_or_default(),
            cost_usd: envelope.and_then(|e| e.get("total_cost_usd")?.as_f64()),
        }
    }
}

/// Reads a rater's stdout: a `claude -p --output-format json` envelope, whose
/// structured output is taken if it has a `difficulty` and else its `result`,
/// or bare JSON.
#[must_use]
pub fn parse_rater_output(stdout: &str) -> Answer {
    let said = Said::read(stdout, &|v| v.get("difficulty").is_some());
    let answer = said.answer.as_ref();
    let (size, size_error) = match answer.map_or(Ok(None), size_of) {
        Ok(size) => (size, None),
        Err(e) => (None, Some(e)),
    };
    Answer {
        difficulty: answer
            .ok_or_else(|| "no JSON answer in the rater output".to_owned())
            .and_then(difficulty_of),
        size,
        size_error,
        models: said.models,
        usage: said.usage,
        cost_usd: said.cost_usd,
    }
}

fn is_envelope(body: &Value) -> bool {
    body.get("type").and_then(Value::as_str) == Some("result")
        || body.get("result").is_some_and(Value::is_string)
        || body.get("messages").is_some_and(Value::is_array)
}

fn difficulty_of(answer: &Value) -> Result<String, String> {
    let d = answer
        .get("difficulty")
        .and_then(Value::as_str)
        .ok_or_else(|| "no string `difficulty` in the rater answer".to_owned())?;
    let d = d.trim().to_ascii_lowercase();
    if DIFFICULTIES.contains(&d.as_str()) {
        Ok(d)
    } else {
        Err(format!(
            "difficulty {d:?} is not one of {}",
            DIFFICULTIES.join(", ")
        ))
    }
}

fn size_of(answer: &Value) -> Result<Option<u8>, String> {
    let given = match answer.get("size") {
        None | Some(Value::Null) => return Ok(None),
        Some(given) => given,
    };
    SIZES
        .into_iter()
        .find(|size| given.as_f64() == Some(f64::from(*size)))
        .map(Some)
        .ok_or_else(|| {
            format!(
                "size {given} is not a whole number from {} to {}",
                SIZES.start(),
                SIZES.end()
            )
        })
}

/// How to run the rater.
#[derive(Debug, Clone)]
pub struct RateOptions {
    /// The shell command; the prompt arrives on its stdin.
    pub rater_cmd: String,
    /// Where the ratings are written, and read from to resume.
    pub out: PathBuf,
    /// How often each prompt is rated.
    pub repeats: usize,
    /// Parallel ratings.
    pub concurrency: usize,
    /// The most calls to make, if there is a limit.
    pub max_calls: Option<usize>,
    /// Stop after so many failed calls in a row.
    pub max_consecutive_failures: usize,
    /// Per-prompt limit.
    pub timeout: Duration,
    /// Only say what would be done.
    pub dry_run: bool,
}

/// What a shell `command` printed for the `prompt` on its stdin, or why it
/// failed, and the seconds it took. It runs blind: in an empty directory, and
/// without the variables that name a plan repo. An error calls it `what`.
///
/// # Errors
///
/// When the command could not be run at all, or the run was interrupted.
pub(super) fn blind_call(
    what: &str,
    command: &str,
    prompt: &str,
    timeout: Duration,
) -> Result<(Result<String, String>, f64), String> {
    // The prompt lives in one temp dir and the command runs in another, empty
    // one, so its cwd holds nothing to read.
    let input = tempfile::tempdir().map_err(|e| format!("cannot create a temp dir: {e}"))?;
    let cwd = tempfile::tempdir().map_err(|e| format!("cannot create a temp dir: {e}"))?;
    let prompt_file: PathBuf = input.path().join("prompt.txt");
    std::fs::write(&prompt_file, prompt)
        .map_err(|e| format!("cannot write the prompt file: {e}"))?;
    let mut spec = ProcessSpec::new("sh")
        .args(["-c", r#"sh -c "$1" < "$2""#, "rdm-measure-rater", command])
        .arg(&prompt_file)
        .cwd(cwd.path())
        .timeout(timeout);
    for key in STRIPPED_ENV {
        spec = spec.env_remove(key);
    }
    let started = Instant::now();
    let printed = match run_bounded(&spec, Hooks::new()) {
        Ok(out) => Ok(String::from_utf8_lossy(&out.stdout).into_owned()),
        Err(e @ (RunError::Interrupted(_) | RunError::Signals(_) | RunError::Spawn(_))) => {
            return Err(format!("{what} could not run: {e}"));
        }
        Err(e) => Err(format!("{what} failed: {e}")),
    };
    Ok((printed, millis(started.elapsed())))
}

/// `elapsed` in seconds, to the millisecond.
pub(super) fn millis(elapsed: Duration) -> f64 {
    (elapsed.as_secs_f64() * 1000.0).round() / 1000.0
}

fn rate_one(opts: &RateOptions, prompt: &PromptRecord, repeat: usize) -> Result<Rating, String> {
    let (printed, seconds) = blind_call(
        "the rater command",
        &opts.rater_cmd,
        &prompt.prompt,
        opts.timeout,
    )?;
    let answer = match printed {
        Ok(stdout) => parse_rater_output(&stdout),
        Err(e) => Answer {
            difficulty: Err(e),
            ..parse_rater_output("")
        },
    };
    let (difficulty, error) = match answer.difficulty {
        Ok(d) => (Some(d), None),
        Err(e) => (None, Some(e)),
    };
    Ok(Rating {
        project: prompt.project.clone(),
        id: prompt.id.clone(),
        targets: prompt.targets.clone(),
        prompt_sha256: prompt.prompt_sha256.clone(),
        estimator_lib_sha256: prompt.estimator_lib_sha256.clone(),
        rater: opts.rater_cmd.clone(),
        repeat,
        difficulty,
        size: answer.size,
        size_error: answer.size_error,
        error,
        models: answer.models,
        usage: answer.usage,
        cost_usd: answer.cost_usd,
        seconds,
        peak_memory_bytes: None,
    })
}

/// Refuses to add to ratings of another estimator or rater.
fn check_same_run(
    opts: &RateOptions,
    prompts: &[PromptRecord],
    made: &[Rating],
) -> Result<(), String> {
    let libs: BTreeSet<&str> = prompts
        .iter()
        .map(|p| p.estimator_lib_sha256.as_str())
        .collect();
    if libs.len() > 1 {
        return Err("the prompts were built with more than one estimator module".to_owned());
    }
    let refuse = |what: &str, theirs: &str, ours: &str| {
        Err(format!(
            "{} was made with the {what} {theirs}, not {ours}; pass another --out",
            opts.out.display()
        ))
    };
    for r in made {
        if let Some(lib) = libs.first().filter(|l| **l != r.estimator_lib_sha256) {
            return refuse("estimator module", &r.estimator_lib_sha256, lib);
        }
        if r.rater != opts.rater_cmd {
            return refuse("rater command", &r.rater, &opts.rater_cmd);
        }
    }
    Ok(())
}

/// The ratings `made`, in the order of the prompts and their repeats, with
/// those of other prompts after them.
fn in_order(prompts: &[PromptRecord], made: Vec<Rating>) -> Vec<Rating> {
    let position: BTreeMap<(&str, &str, &str), (usize, &[Target])> = prompts
        .iter()
        .enumerate()
        .map(|(i, p)| {
            (
                (p.project.as_str(), p.id.as_str(), p.prompt_sha256.as_str()),
                (i, p.targets.as_slice()),
            )
        })
        .collect();
    let mut placed: Vec<(usize, Rating)> = made
        .into_iter()
        .map(|mut r| {
            let found = position.get(&(&r.project, &r.id, &r.prompt_sha256));
            let (at, targets) = found.copied().unwrap_or((usize::MAX, &[]));
            // Rated for one target first and for both now: it serves both.
            r.targets = Target::ALL
                .into_iter()
                .filter(|t| r.targets.contains(t) || targets.contains(t))
                .collect();
            (at, r)
        })
        .collect();
    placed.sort_by_key(|(at, r)| (*at, if *at == usize::MAX { 0 } else { r.repeat }));
    placed.into_iter().map(|(_, r)| r).collect()
}

/// Replaces `path` by a file with `text` in one step, so that a crash leaves
/// the old one.
pub(super) fn replace_file(path: &Path, text: &str) -> Result<(), String> {
    let dir = match path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir,
        _ => Path::new("."),
    };
    let write = || -> std::io::Result<()> {
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        file.write_all(text.as_bytes())?;
        file.as_file().sync_all()?;
        file.persist(path)?;
        Ok(())
    };
    write().map_err(|e| format!("cannot write {}: {e}", path.display()))
}

/// What one finished call took.
#[derive(Debug, Clone, Copy)]
pub(super) struct Spent {
    /// Its tokens.
    pub(super) usage: Usage,
    /// What it cost, when that is known.
    pub(super) cost_usd: Option<f64>,
    /// How long it took.
    pub(super) seconds: f64,
}

/// What `pending` calls would take, `concurrency` at a time, if each took what
/// one of the `done` did on average; `None` without any to go by.
#[allow(
    clippy::cast_precision_loss,
    reason = "counts of calls and tokens are far below 2^52"
)]
pub(super) fn projection(done: &[Spent], pending: usize, concurrency: usize) -> Option<String> {
    if done.is_empty() {
        return None;
    }
    let total = |f: &dyn Fn(&Spent) -> f64| {
        done.iter().map(f).sum::<f64>() / done.len() as f64 * pending as f64
    };
    let cost = if done.iter().all(|s| s.cost_usd.is_some()) {
        format!("${:.2}", total(&|s| s.cost_usd.unwrap_or(0.0)))
    } else {
        "cost unknown".to_owned()
    };
    Some(format!(
        "{} input tokens (cached ones included), {} output tokens, {cost}, {:.1} minutes",
        to_locale_en_us(total(&|s| s.usage.all_input() as f64).round()),
        to_locale_en_us(total(&|s| s.usage.output as f64).round()),
        total(&|s| s.seconds) / concurrency.max(1) as f64 / 60.0
    ))
}

/// The dry run's line on what the pending calls would take.
fn projected(made: &[Rating], pending: usize, concurrency: usize) -> String {
    let graded: Vec<Spent> = made
        .iter()
        .filter(|r| r.difficulty.is_some())
        .map(|r| Spent {
            usage: r.usage,
            cost_usd: r.cost_usd,
            seconds: r.seconds,
        })
        .collect();
    match projection(&graded, pending, concurrency) {
        None => "projection: none, because --out holds no graded call to go by".to_owned(),
        Some(all) => format!(
            "projection from {} graded call(s): {all} at --concurrency {concurrency}",
            graded.len()
        ),
    }
}

/// Rates every prompt `opts.repeats` times, except the calls that `opts.out`
/// already has a rating for, and returns the exit code: 0, or
/// [`EXIT_STOPPED`] when failures ended the run.
///
/// # Errors
///
/// - When `prompts` were built with more than one estimator module, or
///   `opts.out` was made with another one or with another rater;
/// - as for [`load_ratings`] and [`Journal::open`], for `opts.out`;
/// - when a rating cannot be serialized, or `opts.out` cannot be put in order
///   at the end;
/// - when a call's temporary files cannot be written, the rater cannot be
///   started at all, or the run is interrupted.
///
/// A single failed rating is an ungraded entry, not an error.
// docs/estimator-history-eval.md#resuming-a-rating-run
pub fn rate(
    opts: &RateOptions,
    prompts: &[PromptRecord],
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> Result<u8, String> {
    let made = if opts.out.exists() {
        load_ratings(&opts.out)?
    } else {
        Vec::new()
    };
    check_same_run(opts, prompts, &made)?;
    let graded: BTreeSet<CallKey> = made
        .iter()
        .filter(|r| r.difficulty.is_some())
        .map(Rating::key)
        .collect();
    // A whole pass before the next, so that a run cut short holds whole ones.
    let pending: Vec<(usize, &PromptRecord)> = (1..=opts.repeats)
        .flat_map(|repeat| prompts.iter().map(move |p| (repeat, p)))
        .filter(|(repeat, p)| {
            let key = (
                p.project.clone(),
                p.id.clone(),
                p.prompt_sha256.clone(),
                *repeat,
            );
            !graded.contains(&key)
        })
        .collect();
    let planned = prompts.len() * opts.repeats;
    let now = pending.len().min(opts.max_calls.unwrap_or(usize::MAX));
    if opts.dry_run {
        let _ = writeln!(
            stdout,
            "DRY RUN: planned {planned} call(s), done {}, pending {}, of which this command would make {now}. Nothing was called.\n{}",
            planned - pending.len(),
            pending.len(),
            projected(&made, pending.len(), opts.concurrency)
        );
        return Ok(0);
    }

    let journal = Journal::open(&opts.out, "the ratings", None)?;
    let failures = FailureStop::new(opts.max_consecutive_failures);
    let calls = AtomicUsize::new(0);
    run_pool(now, opts.concurrency, &|i| {
        if failures.stopped() {
            return Ok(());
        }
        let (repeat, prompt) = pending[i];
        let rating = rate_one(opts, prompt, repeat)?;
        journal.append(&serde_json::to_string(&rating).map_err(|e| e.to_string())?);
        match &rating.error {
            None => failures.succeeded(),
            Some(e) => failures.failed(e),
        }
        let _ = writeln!(
            std::io::stderr().lock(),
            "[{}/{now}] {} r{repeat}: {}",
            calls.fetch_add(1, Ordering::SeqCst) + 1,
            item_label(&rating.project, &rating.id),
            rating.difficulty.as_deref().unwrap_or("ungraded")
        );
        Ok(())
    })?;
    drop(journal);

    let calls = calls.load(Ordering::SeqCst);
    let made = in_order(prompts, load_ratings(&opts.out)?);
    replace_file(&opts.out, &to_jsonl(&made)?)?;
    let _ = writeln!(
        stderr,
        "rate: calls made {calls}, ungraded {}; {} of {planned} planned call(s) pending",
        failures.count(),
        pending.len() - (calls - failures.count())
    );
    if let Some(stopped) = failures.message(&opts.out) {
        let _ = writeln!(stderr, "{stopped}");
        return Ok(EXIT_STOPPED);
    }
    Ok(0)
}

/// Reads a ratings file: one rating per call, the last where a call was made
/// again.
///
/// # Errors
///
/// When the file cannot be read or a line is not a rating. A last line that a
/// crash cut short is passed over instead.
// docs/estimator-history-eval.md#resuming-a-rating-run
pub fn load_ratings(path: &Path) -> Result<Vec<Rating>, String> {
    let bytes = std::fs::read(path)
        .map_err(|e| format!("cannot read the ratings {}: {e}", path.display()))?;
    let mut last: BTreeMap<CallKey, usize> = BTreeMap::new();
    let mut read: Vec<Option<Rating>> = Vec::new();
    let mut lines = bytes.split(|b| *b == b'\n').enumerate().peekable();
    while let Some((i, line)) = lines.next() {
        if line.trim_ascii().is_empty() {
            continue;
        }
        let rating = match serde_json::from_slice::<Rating>(line) {
            Ok(rating) => rating,
            Err(_) if lines.peek().is_none() => break,
            Err(e) => {
                return Err(format!(
                    "{}: line {} is not a rating: {e}",
                    path.display(),
                    i + 1
                ));
            }
        };
        if let Some(earlier) = last.insert(rating.key(), read.len()) {
            read[earlier] = None;
        }
        read.push(Some(rating));
    }
    Ok(read.into_iter().flatten().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn envelope(result: &str) -> String {
        serde_json::json!({
            "type": "result",
            "subtype": "success",
            "is_error": false,
            "result": result,
            "session_id": "s",
            "usage": {"input_tokens": 10, "output_tokens": 5}
        })
        .to_string()
    }

    #[test]
    fn a_projection_takes_the_mean_of_the_finished_calls() {
        let spent = |input, cache_read, cost_usd, seconds| Spent {
            usage: Usage {
                input,
                output: 10,
                cache_read,
                cache_write: 0,
            },
            cost_usd,
            seconds,
        };
        let done = [
            spent(500, 100, Some(0.25), 60.0),
            spent(1000, 0, Some(0.75), 180.0),
        ];
        // Two at a time: 6 calls of 2 minutes.
        assert_eq!(
            projection(&done, 6, 2).as_deref(),
            Some("4,800 input tokens (cached ones included), 60 output tokens, $3.00, 6.0 minutes")
        );
        let unknown = [done[0], spent(1000, 0, None, 180.0)];
        let said = projection(&unknown, 6, 2).expect("a projection");
        assert!(said.contains("output tokens, cost unknown, "), "{said}");
        assert_eq!(projection(&[], 6, 2), None);
    }

    fn difficulty(stdout: &str) -> String {
        parse_rater_output(stdout).difficulty.expect("a difficulty")
    }

    #[test]
    fn reads_the_result_string_of_a_claude_envelope() {
        let body = envelope(r#"{"stem":"x","difficulty":"moderate","justification":"j"}"#);
        assert_eq!(difficulty(&body), "moderate");
        let fenced = envelope("Here you go:\n```json\n{\"difficulty\": \"Hard\"}\n```");
        assert_eq!(difficulty(&fenced), "hard");
    }

    #[test]
    fn the_last_structured_output_wins() {
        let body = serde_json::json!({
            "result": "",
            "messages": [
                {"message": {"content": [
                    {"type": "tool_use", "name": "StructuredOutput", "input": {"difficulty": "easy"}},
                    {"type": "tool_use", "name": "StructuredOutput", "input": {"difficulty": "trivial"}}
                ]}}
            ]
        })
        .to_string();
        assert_eq!(difficulty(&body), "trivial");
    }

    #[test]
    fn bare_json_and_prose_are_accepted() {
        assert_eq!(difficulty(r#"{"difficulty":"easy"}"#), "easy");
        assert_eq!(
            difficulty("I think {\"difficulty\": \"hard\"} fits"),
            "hard"
        );
    }

    #[test]
    fn anything_else_is_ungraded_not_coerced() {
        assert!(parse_rater_output("garbage").difficulty.is_err());
        assert!(
            parse_rater_output(&envelope("no json here"))
                .difficulty
                .is_err()
        );
        assert!(
            parse_rater_output(r#"{"difficulty":"medium"}"#)
                .difficulty
                .is_err()
        );
        assert!(
            parse_rater_output(r#"{"refuted":true}"#)
                .difficulty
                .is_err()
        );
    }
}
