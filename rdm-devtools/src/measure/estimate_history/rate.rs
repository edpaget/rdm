//! `estimate-eval rate`: blind ratings from an externally supplied rater
//! command.
//!
//! Each prompt goes on the stdin of `sh -c <rater-cmd>`, run through
//! [`crate::process::run_bounded`] with its working directory a fresh, empty
//! temporary directory and `RDM_ROOT` / `RDM_PROJECT` removed from its
//! environment, so the rater cannot look the item (or its outcome) up in the
//! plan repo. Nothing here chooses a model or spends by default: the caller
//! names the command.
//!
//! The answer is read from stdout by [`parse_rater_output`]: a
//! `claude -p --output-format json` envelope (the last `StructuredOutput`
//! tool input, else the `result` string) or bare JSON, then its
//! `difficulty`. A failed run, an unparseable answer or a difficulty outside
//! the scale is recorded as `difficulty: null` with the reason, never
//! coerced.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::corpus::DIFFICULTIES;
use super::prompt::PromptRecord;
use crate::measure::refuter_agreement::dispatch::{run_pool, try_parse_embedded_json};
use crate::process::{Hooks, ProcessSpec, RunError, run_bounded};

/// Per-prompt wall-clock limit for the rater command.
pub const RATER_TIMEOUT: Duration = Duration::from_secs(600);

/// Environment variables removed from the rater's environment.
pub const STRIPPED_ENV: [&str; 2] = ["RDM_ROOT", "RDM_PROJECT"];

/// One blind rating.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rating {
    /// The corpus item id.
    pub id: String,
    /// The sha256 of the prompt the rating answers.
    pub prompt_sha256: String,
    /// The rating, or `null` when ungraded.
    pub difficulty: Option<String>,
    /// Why the rating is ungraded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Extracts the difficulty from a rater's stdout.
///
/// Accepts a `claude -p --output-format json` envelope — the last
/// `StructuredOutput` tool input with a `difficulty`, else the `result`
/// string (bare JSON, fenced or in prose) — or bare JSON / prose holding a
/// JSON object.
///
/// # Errors
///
/// A message when no `difficulty` string can be found, or it is not one of
/// [`DIFFICULTIES`].
pub fn parse_rater_output(stdout: &str) -> Result<String, String> {
    let trimmed = stdout.trim();
    let answer = match serde_json::from_str::<Value>(trimmed) {
        Ok(body) if is_envelope(&body) => envelope_answer(&body),
        Ok(body) => Some(body),
        Err(_) => try_parse_embedded_json(trimmed),
    };
    let answer = answer.ok_or_else(|| "no JSON answer in the rater output".to_owned())?;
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

fn is_envelope(body: &Value) -> bool {
    body.get("type").and_then(Value::as_str) == Some("result")
        || body.get("result").is_some_and(Value::is_string)
        || body.get("messages").is_some_and(Value::is_array)
}

fn envelope_answer(body: &Value) -> Option<Value> {
    let structured = body
        .get("messages")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|m| m.get("message")?.get("content")?.as_array())
        .flatten()
        .filter(|b| {
            b.get("type").and_then(Value::as_str) == Some("tool_use")
                && b.get("name").and_then(Value::as_str) == Some("StructuredOutput")
        })
        .filter_map(|b| b.get("input"))
        .filter(|i| i.get("difficulty").is_some())
        .last()
        .cloned();
    structured.or_else(|| {
        let result = body.get("result")?.as_str()?;
        serde_json::from_str::<Value>(result.trim())
            .ok()
            .filter(Value::is_object)
            .or_else(|| try_parse_embedded_json(result))
    })
}

/// How to run the rater.
#[derive(Debug, Clone)]
pub struct RateOptions {
    /// The shell command; the prompt arrives on its stdin.
    pub rater_cmd: String,
    /// Parallel ratings.
    pub concurrency: usize,
    /// Per-prompt limit.
    pub timeout: Duration,
}

fn rate_one(opts: &RateOptions, record: &PromptRecord) -> Result<Rating, String> {
    let ungraded = |error: String| Rating {
        id: record.id.clone(),
        prompt_sha256: record.prompt_sha256.clone(),
        difficulty: None,
        error: Some(error),
    };
    // The prompt lives in one temp dir and the rater runs in another, empty
    // one, so its cwd holds nothing to read.
    let input = tempfile::tempdir().map_err(|e| format!("cannot create a temp dir: {e}"))?;
    let cwd = tempfile::tempdir().map_err(|e| format!("cannot create a temp dir: {e}"))?;
    let prompt_file: PathBuf = input.path().join("prompt.txt");
    std::fs::write(&prompt_file, &record.prompt)
        .map_err(|e| format!("cannot write the prompt file: {e}"))?;
    let mut spec = ProcessSpec::new("sh")
        .args([
            "-c",
            r#"sh -c "$1" < "$2""#,
            "rdm-measure-rater",
            &opts.rater_cmd,
        ])
        .arg(&prompt_file)
        .cwd(cwd.path())
        .timeout(opts.timeout);
    for key in STRIPPED_ENV {
        spec = spec.env_remove(key);
    }
    match run_bounded(&spec, Hooks::new()) {
        Ok(out) => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            Ok(match parse_rater_output(&stdout) {
                Ok(d) => Rating {
                    id: record.id.clone(),
                    prompt_sha256: record.prompt_sha256.clone(),
                    difficulty: Some(d),
                    error: None,
                },
                Err(e) => ungraded(e),
            })
        }
        Err(e @ (RunError::Interrupted(_) | RunError::Signals(_) | RunError::Spawn(_))) => {
            Err(format!("the rater command could not run: {e}"))
        }
        Err(e) => Ok(ungraded(format!("the rater command failed: {e}"))),
    }
}

/// Rates every prompt, in input order whatever the concurrency.
///
/// # Errors
///
/// When the rater cannot be started at all or the run is interrupted; a
/// single failed rating is an ungraded entry, not an error.
pub fn rate(opts: &RateOptions, prompts: &[PromptRecord]) -> Result<Vec<Rating>, String> {
    run_pool(prompts.len(), opts.concurrency, &|i| {
        rate_one(opts, &prompts[i])
    })
}

/// Reads a ratings JSONL file.
///
/// # Errors
///
/// When the file cannot be read or a line is not a rating.
pub fn load_ratings(path: &Path) -> Result<Vec<Rating>, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read ratings {}: {e}", path.display()))?;
    text.lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty())
        .map(|(i, l)| {
            serde_json::from_str(l)
                .map_err(|e| format!("ratings line {} is not a rating: {e}", i + 1))
        })
        .collect()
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
    fn reads_the_result_string_of_a_claude_envelope() {
        let body = envelope(r#"{"stem":"x","difficulty":"moderate","justification":"j"}"#);
        assert_eq!(parse_rater_output(&body).unwrap(), "moderate");
        let fenced = envelope("Here you go:\n```json\n{\"difficulty\": \"Hard\"}\n```");
        assert_eq!(parse_rater_output(&fenced).unwrap(), "hard");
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
        assert_eq!(parse_rater_output(&body).unwrap(), "trivial");
    }

    #[test]
    fn bare_json_and_prose_are_accepted() {
        assert_eq!(
            parse_rater_output(r#"{"difficulty":"easy"}"#).unwrap(),
            "easy"
        );
        assert_eq!(
            parse_rater_output("I think {\"difficulty\": \"hard\"} fits").unwrap(),
            "hard"
        );
    }

    #[test]
    fn anything_else_is_ungraded_not_coerced() {
        assert!(parse_rater_output("garbage").is_err());
        assert!(parse_rater_output(&envelope("no json here")).is_err());
        assert!(parse_rater_output(r#"{"difficulty":"medium"}"#).is_err());
        assert!(parse_rater_output(r#"{"refuted":true}"#).is_err());
    }
}
