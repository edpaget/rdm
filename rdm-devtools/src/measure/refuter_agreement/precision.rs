//! `rdm-measure mine-refuter-corpus --corpus precision`: the refuter-precision
//! corpus, mined from a transcript archive and joined to review dispositions.
//!
//! One item per code-mode refute record of the current review workflows: the
//! finding (as the refuter was given it), a code excerpt from this repository
//! at the review's pinned head, the refuter's verdict and profile, and — for
//! a survived finding — the disposition of the review comment it was
//! persisted as, read through `rdm review show --format json` (never the plan
//! repo's files). Plan-mode refute records grade findings against plan
//! documents, have no source pin and use a different stance, so they are
//! counted (`planModeSkipped`) and never emitted.
//!
//! Every emitted string is scrubbed: the run's worktree prefix is removed (a
//! bare mention of the worktree becomes `.`) and its rdm binary path becomes
//! `rdm`. Any path naming the mined session (its id or project slug — a
//! session scratch directory, say) becomes `<session-path>`. A record that
//! still carries a home path or session marker is skipped as `local-path`.
//! No session, run or agent id, project slug, prompt text or archive path
//! is written. Output is deterministic (no clock;
//! the window comes from the runs' own start times), so re-mining the same
//! archive is byte-identical and a growing archive yields a superset.
//!
//! The committed corpus was produced from this repository's checkout with:
//!
//! ```text
//! cargo run -q -p rdm-devtools --bin rdm-measure -- mine-refuter-corpus \
//!   --corpus precision --root ~/rdm-transcript-archive \
//!   --rdm-bin "$PWD/target/debug/rdm" --project rdm \
//!   --out tests/fixtures/refuter-precision/corpus.jsonl
//! ```

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::Value;

use super::miner::{DEFAULT_PROJECT_SLUG_PREFIXES, INSTRUMENT, RefuterRecord, read_refuter_record};
use super::prompt::{reconstruct_refute_inputs, unframe};
use crate::measure::jsjson::{JsValue, js_str_cmp, obj};
use crate::measure::sidecar::{
    AgentRecord, RunFilters, build_records, filter_until, find_workflow_run_files,
    locate_session_dirs, read_text, transcript_path_for,
};

/// The workflows whose refuters are walked: code-mode review and plan review
/// (the latter only so its refuters can be counted).
pub const PRECISION_WORKFLOWS: [&str; 2] = ["rdm-wf-review-refute-fix", "rdm-wf-plan-review"];

/// The header's `corpus` value.
pub const CORPUS: &str = "refuter-precision";

/// The header's `schemaVersion`.
pub const SCHEMA_VERSION: f64 = 1.0;

/// Lines of context on each side of the cited range.
pub const CONTEXT_LINES: usize = 5;

/// The disposition labels the header tallies, in order (`none`: refuted).
pub const DISPOSITIONS: [&str; 5] = ["addressed", "wont-fix", "open", "unpersisted", "none"];

/// Mining options.
#[derive(Debug, Clone)]
pub struct PrecisionOptions {
    /// The archive root (laid out like `~/.claude/projects`).
    pub root: PathBuf,
    /// Project-slug prefixes (empty: the defaults).
    pub project_slug_prefixes: Vec<String>,
    /// Ignore runs starting after this instant.
    pub until: Option<String>,
    /// The `rdm` executable review dispositions are read through.
    pub rdm_bin: PathBuf,
    /// The rdm project.
    pub project: String,
    /// The git checkout excerpts are read from.
    pub repo: PathBuf,
}

/// The mining result.
#[derive(Debug, Clone, PartialEq)]
pub struct PrecisionResult {
    /// Refute records walked (after the slug, workflow and `--until` filters).
    pub refute_records: usize,
    /// Plan-mode refute records counted and not emitted.
    pub plan_mode_skipped: usize,
    /// Skip reason → count; `items + plan_mode_skipped + Σ skips ==
    /// refute_records`.
    pub skips: BTreeMap<String, usize>,
    /// Earliest start time (epoch ms) of a run carrying a refute record.
    pub window_from: Option<f64>,
    /// Latest such start time.
    pub window_to: Option<f64>,
    /// The `--until` bound, as given.
    pub until: Option<String>,
    /// The items, in stable order.
    pub items: Vec<JsValue>,
}

/// Reads the `rdm` CLI's JSON output for `args` (stdin null).
fn rdm_json(opts: &PrecisionOptions, args: &[&str]) -> Result<Value, String> {
    let out = Command::new(&opts.rdm_bin)
        .args(args)
        .args(["--project", &opts.project])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("cannot run {}: {e}", opts.rdm_bin.display()))?;
    if !out.status.success() {
        return Err(format!(
            "`rdm {}` failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    serde_json::from_slice(&out.stdout)
        .map_err(|e| format!("`rdm {}` did not print JSON: {e}", args.join(" ")))
}

/// `git -C <repo> show <head>:<path>` as text, or `None` when unavailable.
fn git_show(repo: &Path, head: &str, path: &str) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["show", &format!("{head}:{path}")])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8(out.stdout).ok()
}

/// The 1-based line holding byte offset `at`.
fn line_of(blob: &str, at: usize) -> usize {
    blob.as_bytes()[..at]
        .iter()
        .filter(|b| **b == b'\n')
        .count()
        + 1
}

/// The 1-based line range `quote` occupies in `blob`: the whole quote when
/// it occurs verbatim, else the line holding its first (trimmed) line.
pub fn quote_lines(blob: &str, quote: &str) -> Option<(usize, usize)> {
    if !quote.trim().is_empty()
        && let Some(at) = blob.find(quote)
    {
        let end = at + quote.trim_end_matches('\n').len().max(1) - 1;
        return Some((line_of(blob, at), line_of(blob, end)));
    }
    let first = quote.split('\n').map(str::trim).find(|l| !l.is_empty())?;
    let at = blob.find(first)?;
    let line = line_of(blob, at);
    Some((line, line))
}

/// Whole lines `first-CONTEXT ..= last+CONTEXT` of `blob`, clamped, as the
/// exact byte slice (newline-terminated as in the blob). `None` when `first`
/// lies past the end.
pub fn excerpt_lines(blob: &str, first: usize, last: usize) -> Option<String> {
    let lines: Vec<&str> = blob.split_inclusive('\n').collect();
    let (first, last) = (first.min(last).max(1), first.max(last).max(1));
    if first > lines.len() {
        return None;
    }
    let from = first.saturating_sub(CONTEXT_LINES).max(1);
    let to = (last + CONTEXT_LINES).min(lines.len());
    Some(lines[from - 1..to].concat())
}

fn line_number(v: Option<&JsValue>) -> Option<usize> {
    let n = v?.as_f64()?;
    // Line numbers are small positive integers.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    (n.is_finite() && n >= 1.0 && n.fract() == 0.0).then_some(n as usize)
}

/// The excerpt for `finding` at `head`, or the skip reason.
fn excerpt(repo: &Path, head: &str, finding: &JsValue) -> Result<JsValue, &'static str> {
    let path = finding
        .get("path")
        .and_then(JsValue::as_str)
        .filter(|p| !p.is_empty())
        .ok_or("no-excerpt-path")?;
    let blob = git_show(repo, head, path).ok_or("excerpt-unavailable")?;
    let by_lines = line_number(finding.get("start_line")).and_then(|start| {
        let end = line_number(finding.get("end_line")).unwrap_or(start);
        excerpt_lines(&blob, start, end)
    });
    let text = by_lines
        .or_else(|| {
            let quote = finding.get("quote").and_then(JsValue::as_str)?;
            let (first, last) = quote_lines(&blob, quote)?;
            excerpt_lines(&blob, first, last)
        })
        .ok_or("no-excerpt-anchor")?;
    Ok(obj([("path", path.into()), ("text", text.into())]))
}

/// Replaces each `(from, to)` in every string of `v`, recursively.
fn scrub(v: &JsValue, subs: &[(String, &str)]) -> JsValue {
    match v {
        JsValue::String(s) => {
            let mut s = s.clone();
            for (from, to) in subs {
                s = s.replace(from.as_str(), to);
            }
            JsValue::String(s)
        }
        JsValue::Array(a) => JsValue::Array(a.iter().map(|x| scrub(x, subs)).collect()),
        JsValue::Object(o) => {
            JsValue::Object(o.iter().map(|(k, x)| (k.clone(), scrub(x, subs))).collect())
        }
        other => other.clone(),
    }
}

/// What a path naming the mined session (a session scratch directory, say)
/// is replaced by.
pub const SESSION_PATH: &str = "<session-path>";

fn is_path_delimiter(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            '`' | '\'' | '"' | '(' | ')' | '[' | ']' | '<' | '>' | ','
        )
}

/// Replaces every delimited token of `s` that contains one of `markers`
/// with [`SESSION_PATH`].
fn replace_tokens_containing(s: &str, markers: &[&str]) -> String {
    let mut out = String::new();
    let mut token = String::new();
    let flush = |token: &mut String, out: &mut String| {
        if markers.iter().any(|m| !m.is_empty() && token.contains(m)) {
            out.push_str(SESSION_PATH);
        } else {
            out.push_str(token);
        }
        token.clear();
    };
    for c in s.chars() {
        if is_path_delimiter(c) {
            flush(&mut token, &mut out);
            out.push(c);
        } else {
            token.push(c);
        }
    }
    flush(&mut token, &mut out);
    out
}

/// [`replace_tokens_containing`] over every string of `v`, recursively.
fn scrub_session_paths(v: &JsValue, markers: &[&str]) -> JsValue {
    match v {
        JsValue::String(s) => JsValue::String(replace_tokens_containing(s, markers)),
        JsValue::Array(a) => {
            JsValue::Array(a.iter().map(|x| scrub_session_paths(x, markers)).collect())
        }
        JsValue::Object(o) => JsValue::Object(
            o.iter()
                .map(|(k, x)| (k.clone(), scrub_session_paths(x, markers)))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// Whether any string in `v` still carries a home-directory path or one of
/// `markers` (the session id and project slug).
fn has_local_path(v: &JsValue, markers: &[&str]) -> bool {
    match v {
        JsValue::String(s) => {
            s.contains("/Users/")
                || s.contains("/home/")
                || markers.iter().any(|m| !m.is_empty() && s.contains(m))
        }
        JsValue::Array(a) => a.iter().any(|x| has_local_path(x, markers)),
        JsValue::Object(o) => o.iter().any(|(_, x)| has_local_path(x, markers)),
        _ => false,
    }
}

fn str_at<'a>(v: &'a Value, path: &[&str]) -> Option<&'a str> {
    path.iter()
        .try_fold(v, |v, k| v.get(k))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
}

/// One review as `review list` reports it.
#[derive(Debug, Clone)]
struct ReviewSummary {
    id: String,
    created: Option<f64>,
    finding_ids: Vec<String>,
}

/// The `finding-id:` lines of a review's comments.
fn finding_ids(review: &Value) -> Vec<String> {
    review
        .get("comments")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|c| c.get("body").and_then(Value::as_str))
        .flat_map(|b| b.lines())
        .filter_map(|l| l.strip_prefix("finding-id: "))
        .map(|id| id.trim().to_owned())
        .collect()
}

/// Picks the review for one finding among those sharing its pin.
fn pick_review<'a>(
    candidates: &'a [ReviewSummary],
    finding_id: &str,
    run_start: Option<f64>,
) -> Option<&'a ReviewSummary> {
    if candidates.len() <= 1 {
        return candidates.first();
    }
    let carrying: Vec<&ReviewSummary> = candidates
        .iter()
        .filter(|r| r.finding_ids.iter().any(|f| f == finding_id))
        .collect();
    let pool: Vec<&ReviewSummary> = if carrying.is_empty() {
        candidates.iter().collect()
    } else {
        carrying
    };
    let earliest = |rs: Vec<&'a ReviewSummary>| {
        rs.into_iter().min_by(|a, b| {
            a.created
                .unwrap_or(f64::INFINITY)
                .total_cmp(&b.created.unwrap_or(f64::INFINITY))
                .then_with(|| js_str_cmp(&a.id, &b.id))
        })
    };
    let after: Vec<&ReviewSummary> = pool
        .iter()
        .copied()
        .filter(|r| match (run_start, r.created) {
            (Some(start), Some(created)) => created >= start,
            _ => false,
        })
        .collect();
    if after.is_empty() {
        earliest(pool)
    } else {
        earliest(after)
    }
}

/// The disposition of finding `finding_id` in a `review show` payload.
fn disposition(review: &Value, finding_id: &str) -> JsValue {
    let comment = review
        .get("comments")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .find(|c| {
            c.get("body").and_then(Value::as_str).is_some_and(|b| {
                b.lines()
                    .any(|l| l.strip_prefix("finding-id: ").map(str::trim) == Some(finding_id))
            })
        });
    let Some(comment) = comment else {
        return obj([("status", "unpersisted".into())]);
    };
    match comment.get("status").and_then(Value::as_str) {
        Some("addressed") => obj([
            ("status", "addressed".into()),
            (
                "appliedCommit",
                comment
                    .get("applied_commit")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .into(),
            ),
        ]),
        Some("wont-fix") => obj([("status", "wont-fix".into())]),
        _ => obj([("status", "open".into())]),
    }
}

/// The run's sidecar fields the miner needs.
#[derive(Debug, Clone, Default)]
struct RunPin {
    base: Option<String>,
    head: Option<String>,
    effort: Option<String>,
    source: Option<String>,
    rdm_bin: Option<String>,
    start: Option<f64>,
}

fn read_pin(file: &Path, start: Option<f64>) -> RunPin {
    let data: Value = read_text(file)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or(Value::Null);
    let pick = |a: &[&str], b: &[&str]| {
        str_at(&data, a)
            .or_else(|| str_at(&data, b))
            .map(str::to_owned)
    };
    RunPin {
        base: pick(&["result", "source", "base"], &["args", "base"]),
        head: pick(&["result", "source", "head"], &["args", "expectedHead"]),
        effort: str_at(&data, &["args", "verifyEffort"]).map(str::to_owned),
        source: pick(&["args", "source"], &["result", "source", "path"]),
        rdm_bin: str_at(&data, &["args", "rdmBin"]).map(str::to_owned),
        start,
    }
}

fn bump(skips: &mut BTreeMap<String, usize>, reason: &str) {
    *skips.entry(reason.to_owned()).or_insert(0) += 1;
}

/// Per-run and per-review lookups, memoised.
struct Lookups<'o> {
    opts: &'o PrecisionOptions,
    reviews_by_pin: BTreeMap<(String, String), Vec<ReviewSummary>>,
    shown: BTreeMap<String, Value>,
}

impl Lookups<'_> {
    fn reviews(&mut self, head: &str, base: &str) -> Result<&[ReviewSummary], String> {
        let key = (head.to_owned(), base.to_owned());
        if !self.reviews_by_pin.contains_key(&key) {
            let on = format!("change/{head}");
            let list = rdm_json(
                self.opts,
                &["review", "list", "--on", &on, "--format", "json"],
            )?;
            let found = list
                .as_array()
                .into_iter()
                .flatten()
                .filter(|r| str_at(r, &["target", "base"]) == Some(base))
                .filter_map(|r| {
                    Some(ReviewSummary {
                        id: str_at(r, &["id"])?.to_owned(),
                        created: str_at(r, &["created"]).and_then(crate::measure::jsdate::parse),
                        finding_ids: finding_ids(r),
                    })
                })
                .collect();
            self.reviews_by_pin.insert(key.clone(), found);
        }
        Ok(self.reviews_by_pin.get(&key).map_or(&[], Vec::as_slice))
    }

    fn show(&mut self, id: &str) -> Result<&Value, String> {
        if !self.shown.contains_key(id) {
            let review = rdm_json(self.opts, &["review", "show", id, "--format", "json"])?;
            self.shown.insert(id.to_owned(), review);
        }
        Ok(&self.shown[id])
    }
}

/// The label's mode segment (`refute:code:x` → `code`).
fn label_mode(label: &str) -> Option<&str> {
    label
        .split(':')
        .nth(1)
        .filter(|m| *m == "code" || *m == "plan")
}

/// Mines the precision corpus.
///
/// # Errors
///
/// When the root cannot be read, `until` is not a date, or the `rdm` CLI
/// cannot be run or fails.
#[allow(clippy::too_many_lines)]
pub fn mine(opts: &PrecisionOptions) -> Result<PrecisionResult, String> {
    let prefixes: Vec<String> = if opts.project_slug_prefixes.is_empty() {
        DEFAULT_PROJECT_SLUG_PREFIXES
            .iter()
            .map(|s| (*s).to_owned())
            .collect()
    } else {
        opts.project_slug_prefixes.clone()
    };
    let sessions: Vec<_> = locate_session_dirs(&opts.root)?
        .into_iter()
        .filter(|s| {
            prefixes
                .iter()
                .any(|p| s.project_slug.starts_with(p.as_str()))
        })
        .collect();
    let filters = RunFilters {
        since: None,
        workflow_names: PRECISION_WORKFLOWS
            .iter()
            .map(|s| (*s).to_owned())
            .collect(),
    };
    let mut runs = find_workflow_run_files(&sessions, &filters, &mut |_| {})?;
    let until = opts.until.clone().filter(|u| !u.is_empty());
    if let Some(u) = until.as_deref() {
        runs = filter_until(runs, u)?;
    }
    let mut run_info: BTreeMap<String, (PathBuf, RunPin)> = BTreeMap::new();
    for rf in &runs {
        run_info.insert(
            rf.run_key(),
            (
                rf.session_dir.clone(),
                read_pin(&rf.run.file_path, rf.run.start_time_ms),
            ),
        );
    }
    let mut records: Vec<AgentRecord> = build_records(&runs, &mut |_| {})
        .into_iter()
        .filter(|r| r.agent_class == "refute")
        .collect();
    let sort_key = |r: &AgentRecord| {
        format!(
            "{}|{}",
            r.run_key(),
            r.agent_id.as_deref().unwrap_or("undefined")
        )
    };
    records.sort_by(|a, b| js_str_cmp(&sort_key(a), &sort_key(b)));

    let mut lookups = Lookups {
        opts,
        reviews_by_pin: BTreeMap::new(),
        shown: BTreeMap::new(),
    };
    let mut skips = BTreeMap::new();
    let mut plan_mode_skipped = 0;
    let mut items = Vec::new();
    let (mut window_from, mut window_to): (Option<f64>, Option<f64>) = (None, None);
    for r in &records {
        let Some((dir, pin)) = run_info.get(&r.run_key()) else {
            bump(&mut skips, "no-transcript");
            continue;
        };
        if let Some(t) = pin.start {
            window_from = Some(window_from.map_or(t, |f| f.min(t)));
            window_to = Some(window_to.map_or(t, |x| x.max(t)));
        }
        if label_mode(&r.label) == Some("plan") {
            plan_mode_skipped += 1;
            continue;
        }
        let Some(agent_id) = r.agent_id.as_deref() else {
            bump(&mut skips, "no-transcript");
            continue;
        };
        let (prompt, verdict) =
            match read_refuter_record(&transcript_path_for(dir, &r.run_id, agent_id)) {
                RefuterRecord::Found { prompt, verdict } => (prompt, verdict),
                RefuterRecord::Skipped(reason) => {
                    bump(&mut skips, reason);
                    continue;
                }
            };
        let inputs = reconstruct_refute_inputs(&unframe(&prompt));
        match label_mode(&r.label).or(inputs.mode) {
            Some("plan") => {
                plan_mode_skipped += 1;
                continue;
            }
            Some(_) => {}
            None => {
                bump(&mut skips, "unrecoverable-mode");
                continue;
            }
        }
        let Some(finding) = inputs.finding else {
            bump(&mut skips, "unparseable-finding");
            continue;
        };
        let Some(verdict) = verdict else {
            bump(&mut skips, "no-verdict");
            continue;
        };
        let (Some(base), Some(head)) = (pin.base.as_deref(), pin.head.as_deref()) else {
            bump(&mut skips, "no-source-pin");
            continue;
        };

        let mut subs: Vec<(String, &str)> = Vec::new();
        if let Some(bin) = pin.rdm_bin.as_deref() {
            subs.push((bin.to_owned(), "rdm"));
        }
        if let Some(source) = pin.source.as_deref().map(|s| s.trim_end_matches('/')) {
            // A path under the worktree becomes repository-relative; the
            // worktree itself, named bare, becomes the repository root.
            subs.push((format!("{source}/"), ""));
            subs.push((source.to_owned(), "."));
        }
        let markers = [r.session_id.as_str(), r.project_slug.as_str()];
        let finding = scrub_session_paths(&scrub(&finding, &subs), &markers);
        let rationale = scrub_session_paths(
            &scrub(verdict.get("rationale").unwrap_or(&JsValue::Null), &subs),
            &markers,
        );
        if has_local_path(&finding, &markers) || has_local_path(&rationale, &markers) {
            bump(&mut skips, "local-path");
            continue;
        }
        let finding_id = finding
            .get("id")
            .map(JsValue::js_string)
            .unwrap_or_default();

        let candidates = lookups.reviews(head, base)?.to_vec();
        let Some(review) = pick_review(&candidates, &finding_id, pin.start) else {
            bump(&mut skips, "no-review");
            continue;
        };
        let review_id = review.id.clone();
        let excerpt = match excerpt(&opts.repo, head, &finding) {
            Ok(e) => e,
            Err(reason) => {
                bump(&mut skips, reason);
                continue;
            }
        };
        let refuted = verdict.get("refuted").and_then(JsValue::as_bool) == Some(true);
        let disposition = if refuted {
            JsValue::Null
        } else {
            disposition(lookups.show(&review_id)?, &finding_id)
        };
        items.push(obj([
            ("reviewId", review_id.into()),
            ("base", base.into()),
            ("head", head.into()),
            (
                "refuter",
                obj([
                    ("model", r.model.clone().into()),
                    ("effort", pin.effort.clone().into()),
                ]),
            ),
            ("finding", finding),
            ("excerpt", excerpt),
            (
                "verdict",
                obj([
                    ("refuted", refuted.into()),
                    (
                        "confidence",
                        verdict.get("confidence").cloned().unwrap_or(JsValue::Null),
                    ),
                    ("rationale", rationale),
                ]),
            ),
            ("disposition", disposition),
        ]));
    }
    Ok(PrecisionResult {
        refute_records: records.len(),
        plan_mode_skipped,
        skips,
        window_from,
        window_to,
        until,
        items,
    })
}

fn iso(ms: Option<f64>) -> JsValue {
    // Epoch milliseconds fit an i64.
    #[allow(clippy::cast_possible_truncation)]
    ms.and_then(|ms| chrono::DateTime::from_timestamp_millis(ms as i64))
        .map(|d| {
            d.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
                .into()
        })
        .unwrap_or(JsValue::Null)
}

fn disposition_key(item: &JsValue) -> &str {
    item.get("disposition")
        .and_then(|d| d.get("status"))
        .and_then(JsValue::as_str)
        .unwrap_or("none")
}

/// The header object.
pub fn header(result: &PrecisionResult) -> JsValue {
    let refuted = result
        .items
        .iter()
        .filter(|i| {
            i.get("verdict")
                .and_then(|v| v.get("refuted"))
                .and_then(JsValue::as_bool)
                == Some(true)
        })
        .count();
    let by_disposition = obj(DISPOSITIONS.iter().map(|d| {
        (
            *d,
            result
                .items
                .iter()
                .filter(|i| disposition_key(i) == *d)
                .count()
                .into(),
        )
    }));
    obj([(
        "header",
        obj([
            ("instrument", INSTRUMENT.into()),
            ("corpus", CORPUS.into()),
            ("schemaVersion", JsValue::Number(SCHEMA_VERSION)),
            (
                "window",
                obj([
                    ("from", iso(result.window_from)),
                    ("to", iso(result.window_to)),
                    ("until", result.until.clone().into()),
                ]),
            ),
            (
                "counts",
                obj([
                    ("refuteRecords", result.refute_records.into()),
                    ("planModeSkipped", result.plan_mode_skipped.into()),
                    ("items", result.items.len().into()),
                    (
                        "byVerdict",
                        obj([
                            ("survived", (result.items.len() - refuted).into()),
                            ("refuted", refuted.into()),
                        ]),
                    ),
                    ("byDisposition", by_disposition),
                ]),
            ),
            (
                "skips",
                obj(result.skips.iter().map(|(k, v)| (k.clone(), (*v).into()))),
            ),
        ]),
    )])
}

/// The corpus: the header line, then one item per line, newline-terminated.
pub fn render(result: &PrecisionResult) -> String {
    std::iter::once(header(result))
        .chain(result.items.iter().cloned())
        .map(|v| v.stringify() + "\n")
        .collect()
}

/// The stderr accounting line.
pub fn summary_line(result: &PrecisionResult) -> String {
    let joined = result
        .skips
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join(" ");
    format!(
        "mine-refuter-corpus --corpus precision: {} item(s) of {} refute record(s), {} plan-mode skipped{}",
        result.items.len(),
        result.refute_records,
        result.plan_mode_skipped,
        if joined.is_empty() {
            String::new()
        } else {
            format!(" — skipped: {joined}")
        }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn excerpt_lines_clamps_context_to_the_file() {
        let blob = "a\nb\nc\n";
        assert_eq!(excerpt_lines(blob, 2, 2).as_deref(), Some(blob));
        assert_eq!(excerpt_lines(blob, 9, 9), None);
        let long: String = (1..=20).map(|i| format!("{i}\n")).collect();
        assert_eq!(
            excerpt_lines(&long, 10, 11).as_deref(),
            Some("5\n6\n7\n8\n9\n10\n11\n12\n13\n14\n15\n16\n")
        );
    }

    #[test]
    fn quote_lines_spans_a_multi_line_quote_or_falls_back_to_its_first_line() {
        let blob = "one\n  two\nthree\nfour\n";
        assert_eq!(quote_lines(blob, "two\nthree"), Some((2, 3)));
        assert_eq!(quote_lines(blob, "  two\nreflowed"), Some((2, 2)));
        assert_eq!(quote_lines(blob, "absent"), None);
        assert_eq!(quote_lines(blob, ""), None);
        assert_eq!(quote_lines("x\n— dash —\ny\n", "— dash —"), Some((2, 2)));
    }

    #[test]
    fn pick_review_prefers_the_one_carrying_the_finding_then_the_earliest_after_start() {
        let r = |id: &str, created: f64, ids: &[&str]| ReviewSummary {
            id: id.to_owned(),
            created: Some(created),
            finding_ids: ids.iter().map(|s| (*s).to_owned()).collect(),
        };
        let reviews = [r("b", 50.0, &[]), r("c", 200.0, &[]), r("a", 300.0, &["f"])];
        assert_eq!(
            pick_review(&reviews, "f", Some(100.0)).map(|x| x.id.as_str()),
            Some("a")
        );
        assert_eq!(
            pick_review(&reviews, "g", Some(100.0)).map(|x| x.id.as_str()),
            Some("c")
        );
        assert_eq!(
            pick_review(&reviews, "g", Some(999.0)).map(|x| x.id.as_str()),
            Some("b")
        );
    }
}
