//! `rdm-measure replay-refuter-corpus`: replay the frozen refuter-precision
//! corpus ([`super::precision`]) through the refuter at two model profiles
//! (`{model, effort}`, or a `review-verify` preset), with replicates, and
//! score the paired decisions ([`super::replay_score`]).
//!
//! **Classes.** Every corpus item falls into one class per mode: `addressed`
//! (truth: defect), `refuted` and `survived` (judge-labelled by
//! `label-refuter-corpus`; truth is the label, weighted by its inclusion
//! probability), `wont-fix`, and `unlabelled` (refuted or undispositioned,
//! with no label). Each class `c` is replayed at fraction `f_c`, multiplied by
//! `--below-floor` for an item below the canonical finder-confidence floor
//! (`survives(finding, null)` false). An item is selected when
//! `draw(seed, "replay", id) < f`, so raising a fraction only adds items.
//!
//! **Pinned context.** The corpus records the rendered context block of each
//! refuter's target ([`parse_target_block`]). The replay recovers its
//! commands, pins every `show` to the document's commit with `--at` and to
//! the `--rdm-bin` given ([`pin_context`]), and renders the prompt through
//! the canonical `refutePrompt(mode, dim, finding, context)` of
//! `.claude/workflows/lib/review.mjs`; the `--json-schema` is the canonical
//! `VERDICT_SCHEMA`. A code item, and a plan item with a source pin, runs in
//! a private `--shared` clone of its repository at the pinned head
//! ([`super::checkout`]); its source command becomes `cat` of a report with
//! the shape `rdm review source --format json` prints
//! ([`pinned_source_report`]), because that command refuses a private
//! checkout. An unpinned plan item runs in an empty directory. Items sharing
//! a `(repository, head)` share one clone, which carries the smallest branch
//! name any of them recorded, so the choice never depends on run order.
//!
//! **Isolation.** Every call runs `claude -p` with [`refuter_args`]:
//! `--safe-mode`, `--no-session-persistence`, the read-only tools `Bash`,
//! `Read`, `Grep` and `Glob` under `--permission-mode dontAsk` with an
//! allowlist of read-only commands, and the verdict schema. The child gets
//! `RDM_ROOT` and loses `RDM_PROJECT`.
//!
//! **COST.** A run DISPATCHES PAID AGENTS: items x 2 arms x replicates. It
//! requires `--max-calls N`, the most calls one invocation may make, so a
//! bare command can never start the full corpus. `--dry-run` and `--report`
//! dispatch nothing.
//!
//! **The replay file is the journal.** It is append-only JSONL: a header
//! naming the corpus sha, then one record per call. A record is reused when
//! its `(id, model, effort, replicate, promptSha256, schemaSha256)` equals a
//! planned call's and it holds a decision; a failed call is recorded with
//! `decision: null` and re-dispatched by the next run. Pending calls run in
//! a seeded random review order, both arms interleaved per replicate, so any
//! completed prefix is a uniform sample of reviews. `--max-items N`
//! ([`cap_reviews`]) keeps only the whole reviews of that order that first
//! hold at least N prepared items, for a run, a dry run and a report alike;
//! raising it only appends reviews, so every finished call is reused. After
//! `--max-consecutive-failures` failed calls in a row (a usage limit fails
//! every call) no new call starts and the run exits 3; re-running the same
//! command resumes. Replay records carry finding-derived rationales and local
//! paths: they are local artifacts, never committed.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use super::checkout::{
    CheckoutCache, CheckoutKey, CheckoutKind, CheckoutUse, git_output, has_commit,
    resolve_repository,
};
use super::corpus::sha256;
use super::dispatch::{Dispatcher, Profile, is_legal_effort, parse_refuter_result, run_pool};
use super::is_legal_tier;
use super::labels::{Corpus, default_out, draw, load_corpus, stratum_of};
use super::replay_score::{self, Labels, load_labels};
use crate::measure::jsjson::{JsValue, obj};
use crate::measure::jsnum::to_locale_en_us;
use crate::measure::review_rules::ReviewRules;

/// The header's `instrument`.
pub const INSTRUMENT: &str = "rdm-measure replay-refuter-corpus";
/// The replay file's `schemaVersion`.
pub const SCHEMA_VERSION: f64 = 1.0;
/// The corpus modes, in report order.
pub const MODES: [&str; 2] = ["code", "plan"];
/// The replay classes, in report order.
pub const CLASSES: [&str; 5] = ["addressed", "refuted", "survived", "wont-fix", "unlabelled"];
/// Every preparation skip reason, in report order.
pub const SKIP_REASONS: [&str; 3] = [
    "context-unrecoverable",
    "review-commit-unavailable",
    "checkout-unavailable",
];
/// The fewest measured calls a token projection is made from.
pub const MIN_MEASURED_CALLS: usize = 10;
/// The `review-verify` step a `preset:NAME` arm resolves.
pub const REVIEW_VERIFY: &str = "review-verify";

// ---------------------------------------------------------------- arms

/// One arm: the profile its calls run on, and the preset it was resolved
/// from, if any.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Arm {
    /// The `--model` value.
    pub model: String,
    /// The `--effort` value.
    pub effort: String,
    /// The preset it came from (`none` for `preset:none`).
    pub preset: Option<String>,
}

impl Arm {
    /// The dispatch profile.
    pub fn profile(&self) -> Profile {
        Profile {
            model: self.model.clone(),
            effort: Some(self.effort.clone()),
        }
    }

    /// `model:effort`.
    pub fn label(&self) -> String {
        format!("{}:{}", self.model, self.effort)
    }

    /// The record's `arm` object.
    pub fn value(&self) -> JsValue {
        obj([
            ("model", self.model.clone().into()),
            ("effort", self.effort.clone().into()),
            ("preset", self.preset.clone().into()),
        ])
    }
}

/// Resolves a preset name to its `(model, effort)`.
pub type PresetResolver<'a> = dyn FnMut(&str) -> Result<(String, String), String> + 'a;

/// Parses one `--arm` value: `MODEL:EFFORT`, or `preset:NAME` resolved by
/// `resolve(NAME)` (`preset:none` resolves with no preset).
///
/// # Errors
///
/// A malformed value, an illegal model or effort, or a failed resolution.
pub fn parse_arm(raw: &str, resolve: &mut PresetResolver<'_>) -> Result<Arm, String> {
    if let Some(name) = raw.strip_prefix("preset:") {
        if name.is_empty() {
            return Err("--arm preset: needs a preset name (or none)".to_owned());
        }
        let (model, effort) = resolve(name)?;
        if model.is_empty() || !is_legal_effort(&effort) {
            return Err(format!(
                "--arm {raw} resolved to model \"{model}\" at effort \"{effort}\", which is not a dispatchable profile"
            ));
        }
        return Ok(Arm {
            model,
            effort,
            preset: Some(name.to_owned()),
        });
    }
    let (model, effort) = raw
        .rsplit_once(':')
        .ok_or_else(|| format!("--arm must be MODEL:EFFORT or preset:NAME, got \"{raw}\""))?;
    if !is_legal_tier(model) {
        return Err(format!(
            "--arm model \"{model}\" is not a tier alias (opus|sonnet|haiku) or a claude-* model id"
        ));
    }
    if !is_legal_effort(effort) {
        return Err(format!(
            "--arm effort \"{effort}\" is not one of {}",
            super::dispatch::EFFORTS.join(", ")
        ));
    }
    Ok(Arm {
        model: model.to_owned(),
        effort: effort.to_owned(),
        preset: None,
    })
}

/// `<rdm-bin> model resolve review-verify --format json (--preset P |
/// --no-preset)`, as `(model, effort)`.
///
/// # Errors
///
/// When the command fails or prints no `model` and `effort`.
pub fn resolve_preset(
    rdm_bin: &Path,
    rdm_root: &Path,
    name: &str,
) -> Result<(String, String), String> {
    let mut cmd = Command::new(rdm_bin);
    cmd.args(["model", "resolve", REVIEW_VERIFY, "--format", "json"]);
    if name == "none" {
        cmd.arg("--no-preset");
    } else {
        cmd.args(["--preset", name]);
    }
    let out = cmd
        .env("RDM_ROOT", rdm_root)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("cannot run {}: {e}", rdm_bin.display()))?;
    if !out.status.success() {
        return Err(format!(
            "`rdm model resolve {REVIEW_VERIFY}` for preset {name} failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let v: serde_json::Value = serde_json::from_slice(&out.stdout)
        .map_err(|e| format!("`rdm model resolve` printed no JSON: {e}"))?;
    let s = |k: &str| {
        v.get(k)
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned)
    };
    match (s("model"), s("effort")) {
        (Some(m), Some(e)) => Ok((m, e)),
        _ => Err(format!(
            "`rdm model resolve` named no model and effort: {v}"
        )),
    }
}

// ---------------------------------------------------------------- selection

/// Parses `--fraction MODE:CLASS=F` values into all ten classes (unnamed
/// ones stay 1).
///
/// # Errors
///
/// A value that is not `MODE:CLASS=F`, an unknown or repeated class, or `F`
/// outside `[0, 1]`.
pub fn parse_fractions(values: &[String]) -> Result<BTreeMap<String, f64>, String> {
    let keys: Vec<String> = MODES
        .iter()
        .flat_map(|m| CLASSES.iter().map(move |c| format!("{m}:{c}")))
        .collect();
    let mut out: BTreeMap<String, f64> = keys.iter().map(|k| (k.clone(), 1.0)).collect();
    let mut seen = BTreeSet::new();
    for v in values {
        let (k, f) = v
            .split_once('=')
            .ok_or_else(|| format!("--fraction must be MODE:CLASS=F, got \"{v}\""))?;
        if !keys.iter().any(|x| x == k) {
            return Err(format!(
                "--fraction class \"{k}\" is not one of {}",
                keys.join(", ")
            ));
        }
        let f: f64 = f
            .trim()
            .parse()
            .ok()
            .filter(|f: &f64| (0.0..=1.0).contains(f))
            .ok_or_else(|| format!("--fraction {k} must be a number in [0, 1], got \"{f}\""))?;
        if !seen.insert(k.to_owned()) {
            return Err(format!("--fraction {k} is given more than once"));
        }
        out.insert(k.to_owned(), f);
    }
    Ok(out)
}

/// One selected corpus item.
#[derive(Debug, Clone, PartialEq)]
pub struct ReplayItem {
    /// Its index in the corpus.
    pub index: usize,
    /// Its corpus id.
    pub id: String,
    /// `code` or `plan`.
    pub mode: String,
    /// Its review (the bootstrap cluster).
    pub review_id: String,
    /// Its corpus `project` (`(none)` when absent).
    pub project: String,
    /// One of [`CLASSES`].
    pub class: &'static str,
    /// For `unlabelled`: `refuted` or `survived`.
    pub unlabelled_kind: Option<&'static str>,
    /// Defect (`true`), not a defect (`false`), or unknown.
    pub truth: Option<bool>,
    /// The labels' inclusion probability (1 for an unlabelled class).
    pub pi_label: f64,
    /// Whether the finding is below the finder-confidence floor.
    pub below_floor: bool,
    /// Its replay inclusion probability.
    pub pi_replay: f64,
}

impl ReplayItem {
    /// `1 / (πlabel · πreplay)`.
    pub fn weight(&self) -> f64 {
        1.0 / (self.pi_label * self.pi_replay)
    }

    /// `<mode>:<class>`.
    pub fn stratum(&self) -> String {
        format!("{}:{}", self.mode, self.class)
    }
}

/// The selection outcome.
#[derive(Debug, Clone, Default)]
pub struct Selection {
    /// Items per `<mode>:<class>` (every key present).
    pub population: BTreeMap<String, usize>,
    /// The selected items, in corpus order.
    pub selected: Vec<ReplayItem>,
}

fn item_str<'a>(item: &'a JsValue, k: &str) -> Option<&'a str> {
    item.get(k).and_then(JsValue::as_str)
}

/// An item's class, its unlabelled kind, its truth and its label inclusion
/// probability.
pub type Classified = (&'static str, Option<&'static str>, Option<bool>, f64);

/// Classifies `item` against `labels` (`None`: no `code`/`plan` mode).
pub fn classify(item: &JsValue, labels: Option<&Labels>) -> Option<Classified> {
    let stratum = stratum_of(item)?;
    let kind = stratum.split(':').nth(1).unwrap_or("");
    let id = item_str(item, "id").unwrap_or("");
    match kind {
        "addressed" => Some(("addressed", None, Some(true), 1.0)),
        "wont-fix" => Some(("wont-fix", None, None, 1.0)),
        k => {
            let class: &'static str = if k == "refuted" {
                "refuted"
            } else {
                "survived"
            };
            match labels.and_then(|l| l.by_id.get(id)) {
                Some(rec) if rec.verdict.is_some() && rec.inclusion_probability > 0.0 => {
                    Some((class, None, rec.verdict, rec.inclusion_probability))
                }
                _ => Some(("unlabelled", Some(class), None, 1.0)),
            }
        }
    }
}

/// Selects the replayed items: class fraction `f_c`, times `below_floor`
/// for an item `is_below_floor` says is under the floor, then
/// `draw(seed, "replay", id) < f`.
///
/// # Errors
///
/// When `is_below_floor` fails.
pub fn select(
    items: &[JsValue],
    labels: Option<&Labels>,
    fractions: &BTreeMap<String, f64>,
    below_floor: f64,
    seed: u64,
    is_below_floor: &mut dyn FnMut(&JsValue) -> Result<bool, String>,
) -> Result<Selection, String> {
    let mut sel = Selection::default();
    for m in MODES {
        for c in CLASSES {
            sel.population.insert(format!("{m}:{c}"), 0);
        }
    }
    for (index, item) in items.iter().enumerate() {
        let Some((class, unlabelled_kind, truth, pi_label)) = classify(item, labels) else {
            continue;
        };
        let mode = item_str(item, "mode").unwrap_or("").to_owned();
        let key = format!("{mode}:{class}");
        *sel.population.entry(key.clone()).or_insert(0) += 1;
        let f_c = fractions.get(&key).copied().unwrap_or(1.0);
        if f_c <= 0.0 {
            continue;
        }
        let below = is_below_floor(item.get("finding").unwrap_or(&JsValue::Null))?;
        let f = if below { f_c * below_floor } else { f_c };
        let id = item_str(item, "id").unwrap_or("").to_owned();
        if f > 0.0 && draw(seed, "replay", &id) < f {
            sel.selected.push(ReplayItem {
                index,
                review_id: item_str(item, "reviewId").unwrap_or("").to_owned(),
                project: item_str(item, "project").unwrap_or("(none)").to_owned(),
                id,
                mode,
                class,
                unlabelled_kind,
                truth,
                pi_label,
                below_floor: below,
                pi_replay: f,
            });
        }
    }
    Ok(sel)
}

// ---------------------------------------------------------------- the block

/// A recorded `rdm review source` command.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SourceCommand {
    /// `--on`.
    pub on: Option<String>,
    /// `--source`.
    pub path: Option<String>,
    /// `--base`.
    pub base: Option<String>,
    /// `--expected-head`.
    pub head: Option<String>,
    /// `--expected-branch`.
    pub branch: Option<String>,
    /// `--no-code`.
    pub no_code: bool,
}

/// The commands a recorded context block named, classified by shape.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TargetBlock {
    /// The first line: the item ref.
    pub item_ref: String,
    /// The `rdm review source` command, parsed.
    pub source: Option<SourceCommand>,
    /// The first `show` command: the document under review.
    pub item: Option<String>,
    /// A later non-roadmap `show`: the plan (code mode) or the implemented
    /// item (plan mode).
    pub other: Option<String>,
    /// A later `roadmap show`.
    pub roadmap: Option<String>,
}

/// Splits a shell command line into words (single quotes, double quotes
/// with backslash escapes, and bare backslash escapes), each with the byte
/// offset just past it.
///
/// # Errors
///
/// An unterminated quote.
pub fn shell_words(line: &str) -> Result<Vec<(String, usize)>, String> {
    let mut out = Vec::new();
    let mut chars = line.char_indices().peekable();
    loop {
        while chars.peek().is_some_and(|(_, c)| c.is_whitespace()) {
            chars.next();
        }
        if chars.peek().is_none() {
            return Ok(out);
        }
        let mut word = String::new();
        let mut end = line.len();
        while let Some(&(i, c)) = chars.peek() {
            if c.is_whitespace() {
                end = i;
                break;
            }
            chars.next();
            match c {
                '\'' => loop {
                    match chars.next() {
                        Some((_, '\'')) => break,
                        Some((_, ch)) => word.push(ch),
                        None => return Err(format!("unterminated ' in: {line}")),
                    }
                },
                '"' => loop {
                    match chars.next() {
                        Some((_, '"')) => break,
                        Some((_, '\\')) => match chars.next() {
                            Some((_, ch)) => word.push(ch),
                            None => return Err(format!("unterminated \" in: {line}")),
                        },
                        Some((_, ch)) => word.push(ch),
                        None => return Err(format!("unterminated \" in: {line}")),
                    }
                },
                '\\' => {
                    if let Some((_, ch)) = chars.next() {
                        word.push(ch);
                    }
                }
                ch => word.push(ch),
            }
        }
        out.push((word, end));
    }
}

/// `'…'`-quotes `s` for a POSIX shell (the canonical `shellQuote`).
pub fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\"'\"'"))
}

fn flag_of(words: &[(String, usize)], name: &str) -> Option<String> {
    words
        .iter()
        .position(|(w, _)| w == name)
        .and_then(|i| words.get(i + 1))
        .map(|(w, _)| w.clone())
}

/// Parses a recorded context block: the first line is the item ref, every
/// later line starting with exactly two spaces is a command (prose is
/// ignored), and each command's first word must be an `rdm` binary. A
/// command is `review source`, the first `show` (the item), a later
/// `roadmap show`, or another later `show`; anything else is an error.
///
/// # Errors
///
/// An empty block, an unparseable or non-`rdm` command, an unknown command
/// shape, or one shape given twice.
pub fn parse_target_block(target: &str) -> Result<TargetBlock, String> {
    let mut lines = target.split('\n');
    let item_ref = lines.next().unwrap_or("").trim().to_owned();
    if item_ref.is_empty() {
        return Err("the target block names no item".to_owned());
    }
    let mut block = TargetBlock {
        item_ref,
        ..TargetBlock::default()
    };
    for line in lines {
        let Some(cmd) = line.strip_prefix("  ") else {
            continue;
        };
        if cmd.starts_with(' ') {
            continue;
        }
        let words = shell_words(cmd)?;
        let bin = words.first().map_or("", |(w, _)| w.as_str());
        if Path::new(bin).file_name().and_then(|n| n.to_str()) != Some("rdm") {
            return Err(format!("a command is not an rdm command: {cmd}"));
        }
        let w = |i: usize| words.get(i).map_or("", |(w, _)| w.as_str());
        if w(1) == "review" && w(2) == "source" {
            if block.source.is_some() {
                return Err("the block names two source commands".to_owned());
            }
            block.source = Some(SourceCommand {
                on: flag_of(&words, "--on"),
                path: flag_of(&words, "--source"),
                base: flag_of(&words, "--base"),
                head: flag_of(&words, "--expected-head"),
                branch: flag_of(&words, "--expected-branch"),
                no_code: words.iter().any(|(w, _)| w == "--no-code"),
            });
        } else if w(2) == "show" && ["plan", "phase", "task", "roadmap"].contains(&w(1)) {
            let slot = if block.item.is_none() {
                &mut block.item
            } else if w(1) == "roadmap" {
                &mut block.roadmap
            } else {
                &mut block.other
            };
            if slot.is_some() {
                return Err(format!(
                    "the block names a second command of this shape: {cmd}"
                ));
            }
            *slot = Some(cmd.to_owned());
        } else {
            return Err(format!("an unknown command shape: {cmd}"));
        }
    }
    Ok(block)
}

/// What a pinned context substitutes.
#[derive(Debug, Clone)]
pub struct Pins {
    /// The `rdm` binary every `show` runs through.
    pub rdm_bin: PathBuf,
    /// The plan-repo commit every `show` reads at.
    pub commit: String,
    /// The source report `cat` prints (only when the block had a source).
    pub source_report: Option<PathBuf>,
}

/// `cmd` with its leading `rdm` word replaced by the quoted `rdm_bin` and
/// ` --at <commit>` appended.
fn pin_command(cmd: &str, pins: &Pins) -> String {
    let end = shell_words(cmd)
        .ok()
        .and_then(|w| w.first().map(|(_, e)| *e))
        .unwrap_or(0);
    format!(
        "{}{} --at {}",
        shell_quote(&pins.rdm_bin.to_string_lossy()),
        &cmd[end..],
        pins.commit
    )
}

/// The canonical `refutePrompt` context for a recorded block: `target` is
/// the item ref; `itemCommand`, `planCommand` (code) or `implementsCommand`
/// (plan) and `roadmapCommand` are the recorded commands pinned with
/// [`Pins`]; `sourceCommand`, only when the block had one, is
/// `cat '<report>'`.
pub fn pin_context(block: &TargetBlock, mode: &str, pins: &Pins) -> JsValue {
    let mut fields: Vec<(&str, JsValue)> = vec![("target", block.item_ref.clone().into())];
    if block.source.is_some()
        && let Some(report) = &pins.source_report
    {
        fields.push((
            "sourceCommand",
            format!("cat {}", shell_quote(&report.to_string_lossy())).into(),
        ));
    }
    if let Some(c) = &block.item {
        fields.push(("itemCommand", pin_command(c, pins).into()));
    }
    if let Some(c) = &block.other {
        let key = if mode == "code" {
            "planCommand"
        } else {
            "implementsCommand"
        };
        fields.push((key, pin_command(c, pins).into()));
    }
    if let Some(c) = &block.roadmap {
        fields.push(("roadmapCommand", pin_command(c, pins).into()));
    }
    obj(fields)
}

/// The report `rdm review source --format json` would print for the range
/// `base..head` of the checkout at `checkout`, with the same `git diff`
/// flags.
///
/// # Errors
///
/// When a git command fails.
pub fn pinned_source_report(
    checkout: &Path,
    item_ref: &str,
    branch: Option<&str>,
    base: &str,
    head: &str,
    no_code: bool,
) -> Result<rdm_ext_worktrees::source::ReviewSource, String> {
    let text = |args: &[&str]| -> Result<String, String> {
        git_output(checkout, args).map(|o| String::from_utf8_lossy(&o).into_owned())
    };
    let names = text(&[
        "diff",
        "--no-ext-diff",
        "--no-relative",
        "--name-only",
        "-z",
        base,
        head,
        "--",
    ])?;
    let diff_text = text(&[
        "diff",
        "--no-ext-diff",
        "--no-textconv",
        "--no-relative",
        base,
        head,
        "--",
    ])?;
    let common = text(&["rev-parse", "--git-common-dir"])?;
    let common = checkout.join(common.trim());
    let repository = std::fs::canonicalize(&common).unwrap_or(common);
    Ok(rdm_ext_worktrees::source::ReviewSource {
        item: item_ref.to_owned(),
        repository: repository.to_string_lossy().into_owned(),
        path: checkout.to_string_lossy().into_owned(),
        branch: branch.unwrap_or_default().to_owned(),
        base: base.to_owned(),
        head: head.to_owned(),
        changed_files: names
            .split('\0')
            .filter(|n| !n.is_empty())
            .map(str::to_owned)
            .collect(),
        diff_text,
        no_code,
        base_note: None,
        head_moved_from: None,
    })
}

/// The refuter's flags after the model and effort: `--safe-mode`,
/// `--no-session-persistence`, the read-only tools under `dontAsk` with an
/// allowlist of read-only commands (git reads, `cd`/`cat` under `work`, and
/// `rdm … show` through `rdm_bin`), and the verdict schema. There is no edit
/// or write tool.
pub fn refuter_args(work: &Path, rdm_bin: &Path, schema: &str) -> Vec<String> {
    let work = work.to_string_lossy();
    let rdm = rdm_bin.to_string_lossy();
    let rdm_q = shell_quote(&rdm);
    let mut args: Vec<String> = [
        "--safe-mode",
        "--no-session-persistence",
        "--tools",
        "Bash,Read,Grep,Glob",
        "--permission-mode",
        "dontAsk",
        "--allowedTools",
        "Read",
        "Grep",
        "Glob",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    for sub in ["log", "diff", "show", "status"] {
        args.push(format!("Bash(git {sub})"));
        args.push(format!("Bash(git {sub} *)"));
        args.push(format!("Bash(git -C * {sub})"));
        args.push(format!("Bash(git -C * {sub} *)"));
    }
    for verb in ["cd", "cat"] {
        args.push(format!("Bash({verb} {work}/*)"));
        args.push(format!("Bash({verb} '{work}/*)"));
    }
    for kind in ["plan", "phase", "roadmap", "task"] {
        args.push(format!("Bash({rdm} {kind} show *)"));
        args.push(format!("Bash({rdm_q} {kind} show *)"));
    }
    args.push("--json-schema".to_owned());
    args.push(schema.to_owned());
    args
}

// ---------------------------------------------------------------- options

/// What one invocation does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Dispatch at most this many pending calls.
    Run {
        /// `--max-calls`.
        max_calls: usize,
    },
    /// Print the plan; dispatch nothing.
    DryRun,
    /// Print the report; dispatch nothing.
    Report {
        /// JSON instead of Markdown.
        json: bool,
        /// Bootstrap resamples.
        bootstrap: usize,
    },
}

/// Every option of a replay (the CLI's flags).
#[derive(Debug, Clone)]
pub struct ReplayOptions {
    /// The schema-2 corpus.
    pub corpus: PathBuf,
    /// The labels file (default: [`default_out`] of the corpus, when present).
    pub labels: Option<PathBuf>,
    /// The replay file (default: [`default_replay_out`]).
    pub out: Option<PathBuf>,
    /// The raw `--arm` values.
    pub arms: Vec<String>,
    /// Replicates per item and arm.
    pub replicates: usize,
    /// The raw `--fraction` values.
    pub fractions: Vec<String>,
    /// The below-floor multiplier.
    pub below_floor: f64,
    /// The seed of every draw and of the bootstrap.
    pub seed: u64,
    /// `--max-items`: cap the sample at whole reviews, in replay order, once
    /// it holds at least this many prepared items.
    pub max_items: Option<usize>,
    /// What to do (`None`: a usage error naming `--max-calls` and
    /// `--dry-run`).
    pub action: Option<Action>,
    /// Failed calls in a row that stop the run.
    pub max_consecutive_failures: usize,
    /// Parallel calls.
    pub concurrency: usize,
    /// The `claude` executable.
    pub claude_bin: PathBuf,
    /// The `rdm` binary the pinned commands run through.
    pub rdm_bin: PathBuf,
    /// The plan repo (`RDM_ROOT` for the child; default `$RDM_ROOT`).
    pub rdm_root: Option<PathBuf>,
    /// Where clones, source reports and the empty directory live (default:
    /// [`default_work_dir`]).
    pub work_dir: Option<PathBuf>,
}

/// `<corpus without .jsonl>.replay.jsonl`, beside the corpus.
pub fn default_replay_out(corpus: &Path) -> PathBuf {
    let name = corpus.to_string_lossy();
    let stem = name.strip_suffix(".jsonl").unwrap_or(&name);
    PathBuf::from(format!("{stem}.replay.jsonl"))
}

/// `<replay file without .jsonl>.work`, beside the replay file.
pub fn default_work_dir(out: &Path) -> PathBuf {
    let name = out.to_string_lossy();
    let stem = name.strip_suffix(".jsonl").unwrap_or(&name);
    PathBuf::from(format!("{stem}.work"))
}

/// An absolute path that does not change once it exists: the longest
/// existing ancestor canonicalized, then the rest appended.
fn stable_abs(p: &Path) -> PathBuf {
    let abs = std::path::absolute(p).unwrap_or_else(|_| p.to_owned());
    let mut existing = abs.as_path();
    let mut rest: Vec<&std::ffi::OsStr> = Vec::new();
    loop {
        if let Ok(c) = std::fs::canonicalize(existing) {
            let mut out = c;
            for part in rest.iter().rev() {
                out.push(part);
            }
            return out;
        }
        match (existing.parent(), existing.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name);
                existing = parent;
            }
            _ => return abs,
        }
    }
}

/// An executable's stable absolute path: its directory made stable by
/// [`stable_abs`], its own name kept, so a symlinked binary (a tool shim, a
/// multi-call binary) still runs under the name it was given.
fn stable_bin(p: &Path) -> PathBuf {
    match (p.parent(), p.file_name()) {
        (Some(dir), Some(name)) => {
            let dir = if dir.as_os_str().is_empty() {
                Path::new(".")
            } else {
                dir
            };
            stable_abs(dir).join(name)
        }
        _ => stable_abs(p),
    }
}

// ---------------------------------------------------------------- the world

/// One selected item made ready to dispatch.
#[derive(Debug, Clone)]
pub struct Prepared {
    /// The selected item.
    pub item: ReplayItem,
    /// `checkout`, `document+checkout` or `document`.
    pub context: &'static str,
    /// Its checkout, when it runs in one.
    pub key: Option<CheckoutKey>,
    /// The branch its source command recorded.
    pub branch: Option<String>,
    /// The source report to write, when the block had a source command.
    pub source: Option<SourceSpec>,
    /// The rendered prompt.
    pub prompt: String,
    /// Its sha256.
    pub prompt_sha: String,
}

/// A source report to write before an item's first call.
#[derive(Debug, Clone)]
pub struct SourceSpec {
    /// Where it is written.
    pub path: PathBuf,
    /// `--on`.
    pub item_ref: String,
    /// The range base.
    pub base: String,
    /// The range head.
    pub head: String,
    /// `--no-code`.
    pub no_code: bool,
}

/// Everything a run, a dry run and a report share.
pub struct World {
    /// The loaded corpus.
    pub corpus: Corpus,
    /// The corpus header (the `header` value).
    pub corpus_header: JsValue,
    /// The labels, when a file was read.
    pub labels: Option<Labels>,
    /// The two arms, A first.
    pub arms: [Arm; 2],
    /// Every class fraction.
    pub fractions: BTreeMap<String, f64>,
    /// The selection.
    pub selection: Selection,
    /// The dispatchable items (within the item cap, when there is one), in
    /// corpus order.
    pub prepared: Vec<Prepared>,
    /// The item cap, when `--max-items` was given.
    pub item_cap: Option<ItemCap>,
    /// Skips per `<mode>:<class>` and reason.
    pub skips: BTreeMap<String, BTreeMap<&'static str, usize>>,
    /// The verdict schema text.
    pub schema: String,
    /// Its sha256.
    pub schema_sha: String,
    /// The replay file.
    pub out: PathBuf,
    /// The work directory (absolute, stable).
    pub work: PathBuf,
    /// The `rdm` binary (absolute).
    pub rdm_bin: PathBuf,
    /// The plan repo.
    pub rdm_root: PathBuf,
}

/// What `--max-items` kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ItemCap {
    /// The requested cap.
    pub max_items: usize,
    /// Prepared items kept.
    pub items: usize,
    /// Reviews kept.
    pub reviews: usize,
    /// Reviews among every prepared item.
    pub reviews_available: usize,
}

/// The run order of `items`: reviews in the seeded order
/// `draw(seed, "replay-order", reviewId)`, then review id, then item id. A
/// review's items are contiguous. Returns indices into `items`.
pub fn replay_order(items: &[&ReplayItem], seed: u64) -> Vec<usize> {
    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by(|&x, &y| {
        let (a, b) = (items[x], items[y]);
        draw(seed, "replay-order", &a.review_id)
            .total_cmp(&draw(seed, "replay-order", &b.review_id))
            .then_with(|| a.review_id.cmp(&b.review_id))
            .then_with(|| a.id.cmp(&b.id))
    });
    order
}

/// Takes whole reviews from `ordered` (`(review id, index)` in run order,
/// each review's entries contiguous) until at least `max_items` entries are
/// taken, and returns their indices in order. A review is never split.
pub fn cap_reviews(ordered: &[(&str, usize)], max_items: usize) -> Vec<usize> {
    let mut out = Vec::new();
    let mut current: Option<&str> = None;
    for &(review, idx) in ordered {
        if current != Some(review) {
            if out.len() >= max_items {
                break;
            }
            current = Some(review);
        }
        out.push(idx);
    }
    out
}

/// Keeps the prepared items of whole reviews, in replay order, until at
/// least `max_items` are kept; the rest are dropped. `prepared` stays in
/// corpus order.
fn apply_item_cap(
    prepared: Vec<Prepared>,
    max_items: usize,
    seed: u64,
) -> (Vec<Prepared>, ItemCap) {
    let items: Vec<&ReplayItem> = prepared.iter().map(|p| &p.item).collect();
    let order = replay_order(&items, seed);
    let ordered: Vec<(&str, usize)> = order
        .iter()
        .map(|&i| (items[i].review_id.as_str(), i))
        .collect();
    let kept: BTreeSet<usize> = cap_reviews(&ordered, max_items).into_iter().collect();
    let reviews = |keep: &dyn Fn(usize) -> bool| {
        items
            .iter()
            .enumerate()
            .filter(|(i, _)| keep(*i))
            .map(|(_, it)| it.review_id.as_str())
            .collect::<BTreeSet<_>>()
            .len()
    };
    let cap = ItemCap {
        max_items,
        items: kept.len(),
        reviews: reviews(&|i| kept.contains(&i)),
        reviews_available: reviews(&|_| true),
    };
    let prepared = prepared
        .into_iter()
        .enumerate()
        .filter(|(i, _)| kept.contains(i))
        .map(|(_, p)| p)
        .collect();
    (prepared, cap)
}

/// The item-cap line a dry run and a report print.
pub fn item_cap_line(max_items: f64, items: f64, reviews: f64, available: f64) -> String {
    format!(
        "Item cap: {} requested; {} items in {} of {} reviews in replay order.",
        to_locale_en_us(max_items),
        to_locale_en_us(items),
        to_locale_en_us(reviews),
        to_locale_en_us(available)
    )
}

/// Checks the options that are usage errors before anything is read.
///
/// # Errors
///
/// Not exactly two arms, fewer than 3 replicates, a below-floor multiplier
/// outside `[0, 1]`, or a real run without `--max-calls`.
pub fn validate(o: &ReplayOptions) -> Result<(), String> {
    if o.arms.len() != 2 {
        return Err(format!(
            "--arm must be given exactly twice (A, then B), got {}",
            o.arms.len()
        ));
    }
    if o.replicates < 3 {
        return Err(format!(
            "--replicates must be at least 3 (the arm decision is a replicate majority), got {}",
            o.replicates
        ));
    }
    if !(0.0..=1.0).contains(&o.below_floor) {
        return Err(format!(
            "--below-floor must be in [0, 1], got {}",
            o.below_floor
        ));
    }
    if o.action.is_none() {
        return Err(
            "a real run needs --max-calls N (the most paid calls this invocation may make); run --dry-run first to see the planned calls"
                .to_owned(),
        );
    }
    Ok(())
}

/// The `created_commit` of `review` in `project`, through `rdm review show`.
fn review_commit(rdm_bin: &Path, rdm_root: &Path, project: &str, review: &str) -> Option<String> {
    let out = Command::new(rdm_bin)
        .args([
            "review",
            "show",
            review,
            "--format",
            "json",
            "--project",
            project,
        ])
        .env("RDM_ROOT", rdm_root)
        .env_remove("RDM_PROJECT")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
    v.get("created_commit")
        .and_then(serde_json::Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// Loads, selects and prepares: everything before a dispatch. It reads
/// reviews and renders prompts, but clones nothing.
///
/// # Errors
///
/// Bad options, an unreadable corpus or labels file, a labels file for
/// another corpus, or a failed canonical call.
pub fn build_world(o: &ReplayOptions, rules: &mut dyn ReviewRules) -> Result<World, String> {
    validate(o)?;
    let rdm_root = o
        .rdm_root
        .clone()
        .or_else(|| std::env::var_os("RDM_ROOT").map(PathBuf::from))
        .ok_or("no plan repo: pass --rdm-root or set RDM_ROOT")?;
    let rdm_bin = stable_bin(&o.rdm_bin);
    let mut resolve = |name: &str| resolve_preset(&rdm_bin, &rdm_root, name);
    let a = parse_arm(&o.arms[0], &mut resolve)?;
    let b = parse_arm(&o.arms[1], &mut resolve)?;
    if a.model == b.model && a.effort == b.effort {
        return Err(format!(
            "the two arms are the same profile ({}); a paired comparison needs two",
            a.label()
        ));
    }
    let fractions = parse_fractions(&o.fractions)?;
    let text = std::fs::read_to_string(&o.corpus)
        .map_err(|e| format!("cannot read the corpus {}: {e}", o.corpus.display()))?;
    let corpus = load_corpus(&text)?;
    let corpus_header = text
        .lines()
        .next()
        .and_then(|l| JsValue::parse(l).ok())
        .and_then(|h| h.get("header").cloned())
        .unwrap_or(JsValue::Null);
    let labels = match &o.labels {
        Some(p) => Some(read_labels(p, &corpus.sha256)?),
        None => {
            let p = default_out(&o.corpus);
            if p.is_file() {
                Some(read_labels(&p, &corpus.sha256)?)
            } else {
                None
            }
        }
    };
    let out = o
        .out
        .clone()
        .unwrap_or_else(|| default_replay_out(&o.corpus));
    let work = stable_abs(&o.work_dir.clone().unwrap_or_else(|| default_work_dir(&out)));
    let mut below = |finding: &JsValue| rules.survives(finding, None).map(|s| !s);
    let selection = select(
        &corpus.items,
        labels.as_ref(),
        &fractions,
        o.below_floor,
        o.seed,
        &mut below,
    )?;
    let schema = rules.verdict_schema()?.stringify();
    let schema_sha = sha256(&schema);
    let mut skips: BTreeMap<String, BTreeMap<&'static str, usize>> = BTreeMap::new();
    let mut prepared = Vec::new();
    let mut commits: BTreeMap<(String, String), Option<String>> = BTreeMap::new();
    let env = Env {
        rdm_bin: &rdm_bin,
        rdm_root: &rdm_root,
        work: &work,
    };
    for it in &selection.selected {
        let item = &corpus.items[it.index];
        match prepare_one(it, item, &env, &mut commits, rules)? {
            Ok(p) => prepared.push(p),
            Err(reason) => {
                *skips
                    .entry(it.stratum())
                    .or_default()
                    .entry(reason)
                    .or_insert(0) += 1;
            }
        }
    }
    let (prepared, item_cap) = match o.max_items {
        Some(n) => {
            let (p, cap) = apply_item_cap(prepared, n, o.seed);
            (p, Some(cap))
        }
        None => (prepared, None),
    };
    Ok(World {
        corpus,
        corpus_header,
        labels,
        arms: [a, b],
        fractions,
        selection,
        prepared,
        item_cap,
        skips,
        schema,
        schema_sha,
        out,
        work,
        rdm_bin,
        rdm_root,
    })
}

fn read_labels(path: &Path, corpus_sha: &str) -> Result<Labels, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read the labels file {}: {e}", path.display()))?;
    load_labels(&text, corpus_sha)
}

struct Env<'a> {
    rdm_bin: &'a Path,
    rdm_root: &'a Path,
    work: &'a Path,
}

/// Prepares one selected item, or names why it is skipped.
fn prepare_one(
    it: &ReplayItem,
    item: &JsValue,
    env: &Env<'_>,
    commits: &mut BTreeMap<(String, String), Option<String>>,
    rules: &mut dyn ReviewRules,
) -> Result<Result<Prepared, &'static str>, String> {
    let Ok(block) = parse_target_block(item_str(item, "target").unwrap_or("")) else {
        return Ok(Err("context-unrecoverable"));
    };
    let dim = item.get("dim").cloned().unwrap_or(JsValue::Null);
    if block.item.is_none() || dim.get("key").and_then(JsValue::as_str).is_none() {
        return Ok(Err("context-unrecoverable"));
    }
    let is_code = it.mode == "code";
    if is_code && block.source.is_none() {
        return Ok(Err("context-unrecoverable"));
    }
    // The plan-repo commit every show reads at.
    let commit = if is_code {
        let project = item_str(item, "project").unwrap_or("").to_owned();
        commits
            .entry((project.clone(), it.review_id.clone()))
            .or_insert_with(|| review_commit(env.rdm_bin, env.rdm_root, &project, &it.review_id))
            .clone()
    } else {
        item.get("document")
            .and_then(|d| d.get("commit"))
            .and_then(JsValue::as_str)
            .map(str::to_owned)
    };
    let Some(commit) = commit else {
        return Ok(Err("review-commit-unavailable"));
    };
    // The checkout and range.
    let mut key = None;
    let mut source = None;
    let mut branch = None;
    if let Some(src) = &block.source {
        let (repo, base, head) = if is_code {
            (
                item_str(item, "repository").map(PathBuf::from),
                item_str(item, "base").map(str::to_owned),
                item_str(item, "head").map(str::to_owned),
            )
        } else {
            (
                src.path.as_deref().and_then(resolve_repository),
                src.base.clone(),
                src.head.clone(),
            )
        };
        let (Some(repo), Some(base), Some(head)) = (repo, base, head) else {
            return Ok(Err("checkout-unavailable"));
        };
        if !repo.is_dir() || !has_commit(&repo, &head) || !has_commit(&repo, &base) {
            return Ok(Err("checkout-unavailable"));
        }
        let item_ref = src.on.clone().unwrap_or_else(|| block.item_ref.clone());
        let no_code = !is_code && src.no_code;
        let report_name = sha256(&format!(
            "{}\0{head}\0{base}\0{item_ref}\0{no_code}",
            repo.display()
        ));
        source = Some(SourceSpec {
            path: env
                .work
                .join("sources")
                .join(format!("{}.json", &report_name[..16])),
            item_ref,
            base,
            head: head.clone(),
            no_code,
        });
        branch = src.branch.clone().filter(|b| !b.is_empty());
        key = Some((repo, head));
    }
    let pins = Pins {
        rdm_bin: env.rdm_bin.to_owned(),
        commit,
        source_report: source.as_ref().map(|s| s.path.clone()),
    };
    let context = pin_context(&block, &it.mode, &pins);
    let finding = item.get("finding").cloned().unwrap_or(JsValue::Null);
    let prompt = rules.refute_prompt_with_context(&it.mode, &dim, &finding, &context)?;
    let prompt_sha = sha256(&prompt);
    Ok(Ok(Prepared {
        item: it.clone(),
        context: match (is_code, key.is_some()) {
            (true, _) => "checkout",
            (false, true) => "document+checkout",
            (false, false) => "document",
        },
        key,
        branch,
        source,
        prompt,
        prompt_sha,
    }))
}

// ---------------------------------------------------------------- the journal

/// The replay file's header line.
pub fn header_line(corpus_sha: &str) -> String {
    obj([(
        "header",
        obj([
            ("instrument", INSTRUMENT.into()),
            ("schemaVersion", JsValue::Number(SCHEMA_VERSION)),
            (
                "corpus",
                obj([
                    ("sha256", corpus_sha.into()),
                    ("schemaVersion", JsValue::Number(2.0)),
                ]),
            ),
        ]),
    )])
    .stringify()
}

/// Reads the replay file's records (none when it does not exist).
///
/// # Errors
///
/// An unreadable file, or one whose header names another corpus.
pub fn read_records(path: &Path, corpus_sha: &str) -> Result<Vec<JsValue>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => {
            return Err(format!(
                "cannot read the replay file {}: {e}",
                path.display()
            ));
        }
    };
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let Some(first) = lines.next() else {
        return Ok(Vec::new());
    };
    let theirs = JsValue::parse(first)
        .ok()
        .and_then(|h| h.get("header").cloned())
        .filter(|h| h.get("instrument").and_then(JsValue::as_str) == Some(INSTRUMENT))
        .ok_or_else(|| format!("{} is not a replay file (no header line)", path.display()))?;
    let their_sha = theirs
        .get("corpus")
        .and_then(|c| c.get("sha256"))
        .and_then(JsValue::as_str)
        .unwrap_or("");
    if their_sha != corpus_sha {
        return Err(format!(
            "the replay file {} was written for corpus sha256 {their_sha}, but this corpus is {corpus_sha}; pass another --out",
            path.display()
        ));
    }
    // A line cut short by a crash is skipped; its call is re-dispatched.
    Ok(lines.filter_map(|l| JsValue::parse(l).ok()).collect())
}

/// A call's identity in the replay file.
pub fn call_key(
    id: &str,
    model: &str,
    effort: &str,
    replicate: usize,
    prompt: &str,
    schema: &str,
) -> String {
    format!("{id}\0{model}\0{effort}\0{replicate}\0{prompt}\0{schema}")
}

fn rec_replicate(r: &JsValue) -> Option<usize> {
    let n = r.get("replicate").and_then(JsValue::as_f64)?;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Some(n as usize)
}

fn rec_arm<'a>(r: &'a JsValue, k: &str) -> Option<&'a str> {
    r.get("arm")
        .and_then(|a| a.get(k))
        .and_then(JsValue::as_str)
}

/// The identity of a record.
pub fn record_key(r: &JsValue) -> Option<String> {
    let s = |k: &str| r.get(k).and_then(JsValue::as_str);
    Some(call_key(
        s("id")?,
        rec_arm(r, "model")?,
        rec_arm(r, "effort")?,
        rec_replicate(r)?,
        s("promptSha256")?,
        s("schemaSha256")?,
    ))
}

/// Whether a record holds a decision.
pub fn decided(r: &JsValue) -> bool {
    r.get("decision").is_some_and(JsValue::is_object)
}

/// The sum of a record's four token classes.
pub fn record_tokens(r: &JsValue) -> f64 {
    ["input", "output", "cacheRead", "cacheWrite"]
        .iter()
        .filter_map(|k| {
            r.get("tokens")
                .and_then(|t| t.get(k))
                .and_then(JsValue::as_f64)
        })
        .sum()
}

/// One planned call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Call {
    /// Index into [`World::prepared`].
    pub item: usize,
    /// 0 (A) or 1 (B).
    pub arm: usize,
    /// 1-based replicate.
    pub replicate: usize,
}

/// The plan against the replay file.
#[derive(Debug, Clone, Default)]
pub struct Plan {
    /// Every planned call, in run order.
    pub planned: Vec<Call>,
    /// The planned calls with no decided record, in run order.
    pub pending: Vec<Call>,
    /// Decided records of a planned `(item, arm, replicate)` whose prompt or
    /// schema sha no longer matches.
    pub superseded: usize,
}

/// Orders and matches every planned call: reviews in the seeded order
/// `draw(seed, "replay-order", reviewId)`, then item id, then per replicate
/// A before B.
pub fn plan_calls(world: &World, records: &[JsValue], replicates: usize, seed: u64) -> Plan {
    let done: BTreeSet<String> = records
        .iter()
        .filter(|r| decided(r))
        .filter_map(record_key)
        .collect();
    let items: Vec<&ReplayItem> = world.prepared.iter().map(|p| &p.item).collect();
    let order = replay_order(&items, seed);
    let mut plan = Plan::default();
    let mut slots: BTreeSet<String> = BTreeSet::new();
    let mut current: BTreeSet<String> = BTreeSet::new();
    for &i in &order {
        let p = &world.prepared[i];
        for replicate in 1..=replicates {
            for (arm_i, arm) in world.arms.iter().enumerate() {
                let call = Call {
                    item: i,
                    arm: arm_i,
                    replicate,
                };
                slots.insert(format!(
                    "{}\0{}\0{}\0{replicate}",
                    p.item.id, arm.model, arm.effort
                ));
                let key = call_key(
                    &p.item.id,
                    &arm.model,
                    &arm.effort,
                    replicate,
                    &p.prompt_sha,
                    &world.schema_sha,
                );
                plan.planned.push(call);
                if !done.contains(&key) {
                    plan.pending.push(call);
                }
                current.insert(key);
            }
        }
    }
    plan.superseded = records
        .iter()
        .filter(|r| decided(r))
        .filter(|r| {
            let slot = format!(
                "{}\0{}\0{}\0{}",
                r.get("id").and_then(JsValue::as_str).unwrap_or(""),
                rec_arm(r, "model").unwrap_or(""),
                rec_arm(r, "effort").unwrap_or(""),
                rec_replicate(r).unwrap_or(0)
            );
            slots.contains(&slot) && record_key(r).is_none_or(|k| !current.contains(&k))
        })
        .count();
    plan
}

// ---------------------------------------------------------------- run

fn line(w: &mut dyn Write, text: &str) {
    let _ = writeln!(w, "{text}");
}

/// The fields of one call record.
struct CallFields {
    decision: JsValue,
    rationale: Option<String>,
    error: Option<String>,
    permission_denials: usize,
    num_turns: Option<f64>,
    duration_ms: Option<f64>,
    tokens: JsValue,
    cost_usd: Option<f64>,
}

impl CallFields {
    fn failed(error: String) -> Self {
        Self {
            decision: JsValue::Null,
            rationale: None,
            error: Some(error),
            permission_denials: 0,
            num_turns: None,
            duration_ms: None,
            tokens: super::labels::zero_tokens(),
            cost_usd: None,
        }
    }
}

fn call_record(world: &World, call: Call, f: CallFields) -> JsValue {
    let p = &world.prepared[call.item];
    let arm = &world.arms[call.arm];
    obj([
        ("id", p.item.id.clone().into()),
        ("mode", p.item.mode.clone().into()),
        ("reviewId", p.item.review_id.clone().into()),
        ("stratum", p.item.stratum().into()),
        ("arm", arm.value()),
        ("replicate", call.replicate.into()),
        ("promptSha256", p.prompt_sha.clone().into()),
        ("schemaSha256", world.schema_sha.clone().into()),
        ("context", p.context.into()),
        ("decision", f.decision),
        ("rationale", f.rationale.into()),
        ("error", f.error.into()),
        ("permissionDenials", f.permission_denials.into()),
        ("numTurns", f.num_turns.into()),
        ("durationMs", f.duration_ms.into()),
        ("tokens", f.tokens),
        ("costUsd", f.cost_usd.into()),
        (
            "at",
            chrono::Utc::now()
                .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
                .into(),
        ),
    ])
}

/// Writes a source report once (through a temporary file and a rename, so
/// concurrent writers of the same report agree).
fn ensure_source_report(
    spec: &SourceSpec,
    checkout: &Path,
    branch: Option<&str>,
) -> Result<(), String> {
    if spec.path.is_file() {
        return Ok(());
    }
    let report = pinned_source_report(
        checkout,
        &spec.item_ref,
        branch,
        &spec.base,
        &spec.head,
        spec.no_code,
    )?;
    let text = serde_json::to_string_pretty(&report)
        .map_err(|e| format!("cannot serialise the source report: {e}"))?;
    let dir = spec
        .path
        .parent()
        .ok_or("the source report has no directory")?;
    std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)
        .map_err(|e| format!("cannot write a source report: {e}"))?;
    tmp.write_all(text.as_bytes())
        .map_err(|e| format!("cannot write a source report: {e}"))?;
    tmp.persist(&spec.path)
        .map_err(|e| format!("cannot write a source report: {e}"))?;
    Ok(())
}

/// Runs the command.
///
/// # Errors
///
/// A fatal error: bad options, an unreadable corpus or labels file, a replay
/// file for another corpus, a failed canonical call, a missing `claude`, or
/// an unwritable replay file. Per-call failures are recorded, never fatal.
pub fn run(
    o: &ReplayOptions,
    rules: &mut dyn ReviewRules,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> Result<u8, String> {
    let world = build_world(o, rules)?;
    let records = read_records(&world.out, &world.corpus.sha256)?;
    let plan = plan_calls(&world, &records, o.replicates, o.seed);
    match o.action.clone().unwrap_or(Action::DryRun) {
        Action::DryRun => {
            dry_run(&world, &records, &plan, o, stdout);
            Ok(0)
        }
        Action::Report { json, bootstrap } => {
            let items: Vec<(&ReplayItem, &str)> = world
                .prepared
                .iter()
                .map(|p| (&p.item, p.prompt_sha.as_str()))
                .collect();
            let table = replay_score::decision_table(
                &items,
                &records,
                &world.arms,
                o.replicates,
                &world.schema_sha,
            );
            let score = replay_score::score(&table, bootstrap, o.seed);
            let meta = replay_score::meta(&world, o, &records, &plan, bootstrap);
            let doc = replay_score::report_value(&meta, &score);
            let text = if json {
                format!("{}\n", doc.stringify_pretty())
            } else {
                replay_score::render_report(&doc)
            };
            let _ = stdout.write_all(text.as_bytes());
            Ok(0)
        }
        Action::Run { max_calls } => run_calls(&world, &plan, o, max_calls, stderr),
    }
}

fn dry_run(
    world: &World,
    records: &[JsValue],
    plan: &Plan,
    o: &ReplayOptions,
    out: &mut dyn Write,
) {
    line(
        out,
        &format!(
            "DRY RUN — arm A {}, arm B {}, {} replicate(s), seed {}: planned {}, done {}, pending {}, superseded {}. Nothing cloned or dispatched.",
            world.arms[0].label(),
            world.arms[1].label(),
            o.replicates,
            o.seed,
            plan.planned.len(),
            plan.planned.len() - plan.pending.len(),
            plan.pending.len(),
            plan.superseded
        ),
    );
    if let Some(cap) = &world.item_cap {
        #[allow(clippy::cast_precision_loss)]
        line(
            out,
            &format!(
                "  {}",
                item_cap_line(
                    cap.max_items as f64,
                    cap.items as f64,
                    cap.reviews as f64,
                    cap.reviews_available as f64
                )
            ),
        );
    }
    for m in MODES {
        for c in CLASSES {
            let key = format!("{m}:{c}");
            let selected = world
                .selection
                .selected
                .iter()
                .filter(|s| s.stratum() == key)
                .count();
            let skips = world.skips.get(&key);
            let skipped: usize = skips.map_or(0, |s| s.values().sum());
            let reasons = skips
                .map(|s| {
                    s.iter()
                        .map(|(r, n)| format!("{r} {n}"))
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_default();
            let in_class = |calls: &[Call]| {
                calls
                    .iter()
                    .filter(|c| world.prepared[c.item].item.stratum() == key)
                    .count()
            };
            let planned = in_class(&plan.planned);
            let pending = in_class(&plan.pending);
            line(
                out,
                &format!(
                    "  {key}: population {}, fraction {}, selected {selected}, skipped {skipped}{}, planned {planned}, done {}, pending {pending}",
                    world.selection.population.get(&key).copied().unwrap_or(0),
                    world.fractions.get(&key).copied().unwrap_or(1.0),
                    if reasons.is_empty() {
                        String::new()
                    } else {
                        format!(" ({reasons})")
                    },
                    planned - pending,
                ),
            );
        }
    }
    for m in MODES {
        for (i, arm) in world.arms.iter().enumerate() {
            let pending = plan
                .pending
                .iter()
                .filter(|c| c.arm == i && world.prepared[c.item].item.mode == m)
                .count();
            let measured: Vec<f64> = records
                .iter()
                .filter(|r| {
                    decided(r)
                        && r.get("mode").and_then(JsValue::as_str) == Some(m)
                        && rec_arm(r, "model") == Some(arm.model.as_str())
                        && rec_arm(r, "effort") == Some(arm.effort.as_str())
                })
                .map(record_tokens)
                .collect();
            let projection = if measured.len() < MIN_MEASURED_CALLS {
                format!(
                    "projected tokens unmeasured ({} measured call(s), fewer than {MIN_MEASURED_CALLS})",
                    measured.len()
                )
            } else {
                #[allow(clippy::cast_precision_loss)]
                let mean = measured.iter().sum::<f64>() / measured.len() as f64;
                #[allow(clippy::cast_precision_loss)]
                let projected = mean * pending as f64;
                format!(
                    "projected {} tokens (mean {} per call over {} measured call(s))",
                    to_locale_en_us(projected.round()),
                    to_locale_en_us(mean.round()),
                    measured.len()
                )
            };
            line(
                out,
                &format!(
                    "  {m} arm {} {}: pending {pending} call(s), {projection}",
                    if i == 0 { "A" } else { "B" },
                    arm.label()
                ),
            );
        }
    }
}

/// The checkouts a batch uses: each key's planned-call count, carrying the
/// smallest branch any prepared item sharing its `(repository, head)`
/// recorded, so the choice never depends on which calls are pending.
fn checkout_uses(world: &World, batch: &[Call]) -> BTreeMap<CheckoutKey, CheckoutUse> {
    let mut uses: BTreeMap<CheckoutKey, CheckoutUse> = BTreeMap::new();
    for c in batch {
        if let Some(k) = &world.prepared[c.item].key {
            uses.entry(k.clone())
                .or_insert(CheckoutUse {
                    uses: 0,
                    branch: None,
                })
                .uses += 1;
        }
    }
    for p in &world.prepared {
        if let (Some(k), Some(b)) = (&p.key, &p.branch)
            && let Some(u) = uses.get_mut(k)
            && u.branch.as_ref().is_none_or(|cur| b < cur)
        {
            u.branch = Some(b.clone());
        }
    }
    uses
}

fn run_calls(
    world: &World,
    plan: &Plan,
    o: &ReplayOptions,
    max_calls: usize,
    stderr: &mut dyn Write,
) -> Result<u8, String> {
    let batch: Vec<Call> = plan.pending.iter().take(max_calls).copied().collect();
    let uses = checkout_uses(world, &batch);
    std::fs::create_dir_all(&world.work)
        .map_err(|e| format!("cannot create {}: {e}", world.work.display()))?;
    let cache = CheckoutCache::persistent(&world.work, &uses, CheckoutKind::Clone)?;
    let fresh = std::fs::metadata(&world.out).map_or(true, |m| m.len() == 0);
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&world.out)
        .map_err(|e| format!("cannot open the replay file {}: {e}", world.out.display()))?;
    if fresh {
        file.write_all(format!("{}\n", header_line(&world.corpus.sha256)).as_bytes())
            .map_err(|e| format!("cannot write the replay file {}: {e}", world.out.display()))?;
    }
    let file = Mutex::new(file);
    let stop = AtomicBool::new(false);
    let made = AtomicUsize::new(0);
    let failed = AtomicUsize::new(0);
    let consecutive = AtomicUsize::new(0);
    let tokens = Mutex::new(0.0_f64);
    let last_error: Mutex<Option<String>> = Mutex::new(None);
    let k_max = o.max_consecutive_failures.max(1);
    let total = batch.len();
    let pool = run_pool(total, o.concurrency, &|n| {
        let call = batch[n];
        let p = &world.prepared[call.item];
        let release = || {
            if let Some(k) = &p.key {
                cache.release(k);
            }
        };
        if stop.load(Ordering::SeqCst) {
            release();
            return Ok(());
        }
        let arm = &world.arms[call.arm];
        // The working directory, or why the call could not be made.
        let cwd: Result<PathBuf, String> = match &p.key {
            None => Ok(cache.empty_dir().to_owned()),
            Some(k) => cache.acquire(k).and_then(|dir| {
                if let Some(spec) = &p.source {
                    let branch = uses.get(k).and_then(|u| u.branch.as_deref());
                    ensure_source_report(spec, &dir, branch)?;
                }
                Ok(dir)
            }),
        };
        let fields = match cwd {
            Err(e) => {
                release();
                CallFields::failed(format!("not dispatched: {e}"))
            }
            Ok(cwd) => {
                let dispatcher = Dispatcher {
                    claude_bin: o.claude_bin.clone(),
                    cwd,
                    extra_args: refuter_args(&world.work, &world.rdm_bin, &world.schema),
                    env: vec![(
                        "RDM_ROOT".to_owned(),
                        world.rdm_root.to_string_lossy().into_owned(),
                    )],
                    env_remove: vec!["RDM_PROJECT".to_owned()],
                    ..Dispatcher::default()
                };
                let called = dispatcher.dispatch_json(&arm.profile(), &p.prompt);
                release();
                match called? {
                    Err(e) => CallFields::failed(e),
                    Ok(body) => {
                        let r = parse_refuter_result(&body);
                        CallFields {
                            decision: r.decision.map_or(JsValue::Null, |d| {
                                obj([
                                    ("refuted", d.refuted.into()),
                                    ("inScope", d.in_scope.into()),
                                    ("confidence", JsValue::Number(d.confidence)),
                                ])
                            }),
                            rationale: r.rationale,
                            error: r.error,
                            permission_denials: r.permission_denials,
                            num_turns: r.num_turns,
                            duration_ms: r.duration_ms,
                            tokens: r.tokens,
                            cost_usd: r.cost_usd,
                        }
                    }
                }
            }
        };
        let rec = call_record(world, call, fields);
        if let Ok(mut f) = file.lock() {
            // One write per line; a failed append only costs a re-dispatch.
            let _ = f.write_all(format!("{}\n", rec.stringify()).as_bytes());
        }
        let k = made.fetch_add(1, Ordering::SeqCst) + 1;
        if let Ok(mut t) = tokens.lock() {
            *t += record_tokens(&rec);
        }
        if decided(&rec) {
            consecutive.store(0, Ordering::SeqCst);
        } else {
            failed.fetch_add(1, Ordering::SeqCst);
            if let Ok(mut l) = last_error.lock() {
                *l = rec
                    .get("error")
                    .and_then(JsValue::as_str)
                    .map(str::to_owned);
            }
            if consecutive.fetch_add(1, Ordering::SeqCst) + 1 >= k_max {
                stop.store(true, Ordering::SeqCst);
            }
        }
        let _ = writeln!(
            std::io::stderr().lock(),
            "[{k}/{total}] {} {} r{}: {}",
            p.item.id,
            arm.label(),
            call.replicate,
            rec.get("decision")
                .and_then(|d| d.get("refuted"))
                .and_then(JsValue::as_bool)
                .map_or_else(|| "failed".to_owned(), |r| format!("refuted={r}"))
        );
        Ok(())
    });
    drop(cache);
    pool?;
    let made = made.load(Ordering::SeqCst);
    let failed = failed.load(Ordering::SeqCst);
    let tokens = tokens.lock().map_or(0.0, |t| *t);
    line(
        stderr,
        &format!(
            "replay-refuter-corpus: calls made {made}, failed {failed}, reused {}, superseded {}, pending {}; tokens {}",
            plan.planned.len() - plan.pending.len(),
            plan.superseded,
            plan.pending.len() - (made - failed),
            to_locale_en_us(tokens)
        ),
    );
    if stop.load(Ordering::SeqCst) {
        let last = last_error
            .lock()
            .ok()
            .and_then(|l| l.clone())
            .unwrap_or_default();
        line(
            stderr,
            &format!(
                "stopped after {k_max} consecutive failures (last: {last}); every finished call is in {}; re-run the same command to resume",
                world.out.display()
            ),
        );
        return Ok(3);
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::replay_score::LabelRec;
    use super::*;

    const CODE_BLOCK: &str = "phase/road/phase-1-x
RESOLVE THE CHANGE YOURSELF. Run exactly this read-only command and use what it reports:
  /opt/old/rdm review source --on 'phase/road/phase-1-x' --source '/gone/wt' --base 'b1' --expected-head 'h1' --expected-branch 'roadmap/road' --project demo --format json
Then `cd` into the `path` it reports and review exactly the committed range.
READ THE DOCUMENT UNDER REVIEW YOURSELF — nothing has transcribed it for you:
  /opt/old/rdm phase show 'phase-1-x' --roadmap 'road' --project demo --format json
The approved implementation plan this change implements is read the same way:
  /opt/old/rdm plan show 'p-x' --project demo --format json";

    const PINNED_PLAN_BLOCK: &str = "plan/p-x
VERIFY THE PINNED CHECKOUT YOURSELF. Run exactly this read-only command:
  rdm review source --on phase/road/phase-1-x --source '/src' --base 'b1' --expected-head 'h1' --expected-branch 'main' --no-code --project demo
A non-zero exit means the pinned checkout could not be verified.
READ THE DOCUMENT UNDER REVIEW YOURSELF — this command prints its body with a line number:
  rdm plan show p-x --project demo --numbered
THE ITEM THIS PLAN IMPLEMENTS — read it yourself.
  rdm phase show phase-1-x --roadmap road --project demo --format json
The PARENT ROADMAP — read it yourself when you need its recorded `## Intent` section:
  rdm roadmap show road --project demo --format json";

    #[test]
    fn parse_target_block_classifies_commands_by_shape() {
        let code = parse_target_block(CODE_BLOCK).unwrap_or_default();
        assert_eq!(code.item_ref, "phase/road/phase-1-x");
        let src = code.source.clone().unwrap_or_default();
        assert_eq!(src.on.as_deref(), Some("phase/road/phase-1-x"));
        assert_eq!(src.path.as_deref(), Some("/gone/wt"));
        assert_eq!(src.base.as_deref(), Some("b1"));
        assert_eq!(src.head.as_deref(), Some("h1"));
        assert_eq!(src.branch.as_deref(), Some("roadmap/road"));
        assert!(!src.no_code);
        assert!(
            code.item
                .as_deref()
                .is_some_and(|c| c.contains("phase show"))
        );
        assert!(
            code.other
                .as_deref()
                .is_some_and(|c| c.contains("plan show"))
        );
        assert_eq!(code.roadmap, None);
        let plan = parse_target_block(PINNED_PLAN_BLOCK).unwrap_or_default();
        assert!(plan.source.as_ref().is_some_and(|s| s.no_code));
        assert!(
            plan.item
                .as_deref()
                .is_some_and(|c| c.contains("plan show"))
        );
        assert!(
            plan.other
                .as_deref()
                .is_some_and(|c| c.contains("phase show"))
        );
        assert!(
            plan.roadmap
                .as_deref()
                .is_some_and(|c| c.contains("roadmap show"))
        );
        let phase = parse_target_block(
            "phase/road/phase-2-y\nREAD THE DOCUMENT UNDER REVIEW YOURSELF:\n  rdm phase show phase-2-y --roadmap road --project demo --numbered\nThe PARENT ROADMAP:\n  rdm roadmap show road --project demo --format json",
        )
        .unwrap_or_default();
        assert_eq!(phase.source, None);
        assert!(
            phase
                .item
                .as_deref()
                .is_some_and(|c| c.contains("phase show"))
        );
        assert!(phase.roadmap.is_some() && phase.other.is_none());
        let roadmap = parse_target_block(
            "roadmap/road\nREAD THE DOCUMENT UNDER REVIEW YOURSELF:\n  rdm roadmap show road --project demo --numbered",
        )
        .unwrap_or_default();
        assert!(
            roadmap
                .item
                .as_deref()
                .is_some_and(|c| c.contains("roadmap show"))
        );
        assert!(roadmap.roadmap.is_none(), "the first show is the item");
    }

    #[test]
    fn parse_target_block_rejects_an_unknown_command() {
        for bad in [
            "plan/p\n  cat -n -- 'plan.md'",
            "plan/p\n  rdm task list --project demo",
            "plan/p\n  rdm review show r-1 --format json",
            "plan/p\n  rdm plan show 'unterminated",
            "",
            "plan/p\n  rdm plan show a\n  rdm task show b\n  rdm task show c",
        ] {
            assert!(parse_target_block(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn pin_context_appends_at_commit_and_swaps_the_rdm_binary() {
        let block = parse_target_block(CODE_BLOCK).unwrap_or_default();
        let pins = Pins {
            rdm_bin: PathBuf::from("/new build/rdm"),
            commit: "c0ffee".to_owned(),
            source_report: Some(PathBuf::from("/w/sources/k.json")),
        };
        let ctx = pin_context(&block, "code", &pins);
        let g = |k: &str| {
            ctx.get(k)
                .and_then(JsValue::as_str)
                .unwrap_or("")
                .to_owned()
        };
        assert_eq!(g("target"), "phase/road/phase-1-x");
        assert_eq!(g("sourceCommand"), "cat '/w/sources/k.json'");
        assert_eq!(
            g("itemCommand"),
            "'/new build/rdm' phase show 'phase-1-x' --roadmap 'road' --project demo --format json --at c0ffee"
        );
        assert_eq!(
            g("planCommand"),
            "'/new build/rdm' plan show 'p-x' --project demo --format json --at c0ffee"
        );
        assert!(ctx.get("implementsCommand").is_none() && ctx.get("roadmapCommand").is_none());
        let plan = parse_target_block(PINNED_PLAN_BLOCK).unwrap_or_default();
        let ctx = pin_context(&plan, "plan", &pins);
        assert!(ctx.get("implementsCommand").is_some() && ctx.get("planCommand").is_none());
        assert!(
            ctx.get("roadmapCommand")
                .and_then(JsValue::as_str)
                .is_some_and(|c| c.ends_with("--format json --at c0ffee"))
        );
        let unpinned =
            parse_target_block("plan/p\nREAD:\n  rdm plan show p --project demo --numbered")
                .unwrap_or_default();
        let ctx = pin_context(&unpinned, "plan", &pins);
        assert!(
            ctx.get("sourceCommand").is_none(),
            "no source in the block, none in the context"
        );
    }

    #[test]
    fn pinned_prompt_is_canonical_refute_prompt_of_the_pinned_context() {
        use crate::measure::review_rules::NodeReviewRules;
        let dim = JsValue::parse(r#"{"key":"correctness"}"#).unwrap_or(JsValue::Null);
        let finding = JsValue::parse(
            r#"{"id":"f-1","severity":"concern","confidence":80,"what_fails":"[MARK:x]"}"#,
        )
        .unwrap_or(JsValue::Null);
        let pins = Pins {
            rdm_bin: PathBuf::from("/new/rdm"),
            commit: "c0ffee".to_owned(),
            source_report: Some(PathBuf::from("/w/sources/k.json")),
        };
        let render = |mode: &str, block: &str| {
            let mut rules = NodeReviewRules::start_default().unwrap_or_else(|e| panic!("{e}"));
            let block = parse_target_block(block).unwrap_or_default();
            let ctx = pin_context(&block, mode, &pins);
            let p = rules
                .refute_prompt_with_context(mode, &dim, &finding, &ctx)
                .unwrap_or_else(|e| panic!("{e}"));
            let _ = rules.shutdown();
            p
        };
        for (mode, block, shows) in [("code", CODE_BLOCK, 2), ("plan", PINNED_PLAN_BLOCK, 3)] {
            let prompt = render(mode, block);
            assert_eq!(prompt, render(mode, block), "byte-identical across runs");
            let show_lines: Vec<&str> = prompt
                .lines()
                .filter(|l| l.starts_with("  ") && l.contains(" show "))
                .collect();
            assert_eq!(show_lines.len(), shows, "{prompt}");
            for l in &show_lines {
                // The block's last line carries the `:` the prompt appends.
                let l = l.strip_suffix(':').unwrap_or(l);
                assert!(
                    l.starts_with("  '/new/rdm' ") && l.ends_with(" --at c0ffee"),
                    "every show is pinned: {l}"
                );
            }
            assert!(prompt.contains("  cat '/w/sources/k.json'"), "{prompt}");
            assert!(
                !prompt.contains("/opt/old/rdm"),
                "the recorded binary is gone"
            );
            assert!(prompt.contains("[MARK:x]"));
        }
    }

    #[test]
    fn pinned_source_report_lists_the_range_of_the_clone() {
        let tmp = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let repo = tmp.path().join("repo");
        std::fs::create_dir_all(repo.join("src")).unwrap_or_else(|e| panic!("{e}"));
        let git = |args: &[&str]| {
            let out = Command::new("git")
                .arg("-C")
                .arg(&repo)
                .args(["-c", "user.name=F", "-c", "user.email=f@example.com"])
                .args([
                    "-c",
                    "commit.gpgsign=false",
                    "-c",
                    "init.defaultBranch=main",
                ])
                .args(args)
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env_remove("GIT_DIR")
                .env_remove("GIT_INDEX_FILE")
                .env_remove("GIT_WORK_TREE")
                .output()
                .unwrap_or_else(|e| panic!("{e}"));
            assert!(out.status.success(), "{args:?}");
            String::from_utf8_lossy(&out.stdout).trim().to_owned()
        };
        git(&["init", "-q"]);
        std::fs::write(repo.join("src/lib.rs"), "one\n").unwrap_or_else(|e| panic!("{e}"));
        std::fs::write(repo.join("README"), "r\n").unwrap_or_else(|e| panic!("{e}"));
        git(&["add", "-A"]);
        git(&["commit", "-q", "-m", "one"]);
        let base = git(&["rev-parse", "HEAD"]);
        std::fs::write(repo.join("src/lib.rs"), "two\n").unwrap_or_else(|e| panic!("{e}"));
        git(&["commit", "-q", "-am", "two"]);
        let head = git(&["rev-parse", "HEAD"]);
        let key: CheckoutKey = (repo.clone(), head.clone());
        let uses = BTreeMap::from([(
            key.clone(),
            CheckoutUse {
                uses: 1,
                branch: Some("feature".to_owned()),
            },
        )]);
        let work = tmp.path().join("work");
        let cache = CheckoutCache::persistent(&work, &uses, CheckoutKind::Clone)
            .unwrap_or_else(|e| panic!("{e}"));
        let clone = cache.acquire(&key).unwrap_or_else(|e| panic!("{e}"));
        let report = pinned_source_report(&clone, "task/t", Some("feature"), &base, &head, false)
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(report.head, head);
        assert_eq!(report.base, base);
        assert_eq!(report.changed_files, ["src/lib.rs"]);
        assert!(report.diff_text.contains("+two"), "{}", report.diff_text);
        assert_eq!(PathBuf::from(&report.path), clone);
        assert_eq!(report.item, "task/t");
        assert_eq!(report.branch, "feature");
        let json = serde_json::to_value(&report).unwrap_or_default();
        assert!(json.get("changedFiles").is_some() && json.get("diffText").is_some());
    }

    #[test]
    fn cap_reviews_takes_whole_reviews_until_the_item_count_is_reached() {
        // Reviews of sizes [2, 2, 1], in run order.
        let ordered = [("r2", 7), ("r2", 3), ("r1", 0), ("r1", 5), ("r9", 1)];
        assert_eq!(cap_reviews(&ordered, 3), [7, 3, 0, 5], "two whole reviews");
        assert_eq!(cap_reviews(&ordered, 2), [7, 3], "one review reaches 2");
        assert_eq!(cap_reviews(&ordered, 1), [7, 3], "never split");
        assert_eq!(
            cap_reviews(&ordered, 100),
            [7, 3, 0, 5, 1],
            "past the total"
        );
        assert!(cap_reviews(&[], 3).is_empty());
    }

    #[test]
    fn shell_words_handle_quotes_and_offsets() {
        let w = shell_words("'/a b/rdm' x \"y \\\"z\\\"\" it\\'s").unwrap_or_default();
        let words: Vec<&str> = w.iter().map(|(s, _)| s.as_str()).collect();
        assert_eq!(words, ["/a b/rdm", "x", "y \"z\"", "it's"]);
        assert_eq!(w[0].1, 10);
        assert_eq!(shell_quote("it's"), "'it'\"'\"'s'");
    }

    #[test]
    fn fractions_and_arms_parse_and_reject() {
        let f = parse_fractions(&["code:addressed=0.2".to_owned()]).unwrap_or_default();
        assert_eq!(f.len(), 10);
        assert_eq!(f.get("code:addressed"), Some(&0.2));
        assert_eq!(f.get("plan:unlabelled"), Some(&1.0));
        for bad in [
            vec!["code:addressed"],
            vec!["code:nope=1"],
            vec!["code:refuted=2"],
            vec!["plan:survived=0.1", "plan:survived=0.2"],
        ] {
            let v: Vec<String> = bad.iter().map(|s| (*s).to_owned()).collect();
            assert!(parse_fractions(&v).is_err(), "{bad:?}");
        }
        let mut never = |_: &str| -> Result<(String, String), String> { Err("unused".to_owned()) };
        let arm = parse_arm("claude-opus-5-5:xhigh", &mut never).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            (arm.model.as_str(), arm.effort.as_str()),
            ("claude-opus-5-5", "xhigh")
        );
        for bad in ["opus", "gpt-4:high", "opus:ultra", "preset:"] {
            assert!(parse_arm(bad, &mut never).is_err(), "{bad}");
        }
        let mut fable = |n: &str| -> Result<(String, String), String> {
            Ok((format!("m-{n}"), "high".to_owned()))
        };
        let p = parse_arm("preset:fable", &mut fable).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(p.preset.as_deref(), Some("fable"));
        assert_eq!(p.model, "m-fable");
    }

    /// A synthetic corpus item: `code` mode, `addressed` or survived.
    fn synthetic_item(id: &str, addressed: bool) -> JsValue {
        let status = if addressed { "addressed" } else { "open" };
        obj([
            ("id", JsValue::from(id)),
            ("mode", JsValue::from("code")),
            ("reviewId", JsValue::from("r-1")),
            ("verdict", obj([("refuted", JsValue::Bool(false))])),
            ("disposition", obj([("status", JsValue::from(status))])),
            ("finding", obj([("id", JsValue::from(id))])),
        ])
    }

    fn selected_ids(sel: &Selection) -> BTreeSet<String> {
        sel.selected.iter().map(|i| i.id.clone()).collect()
    }

    #[test]
    fn select_draws_a_seeded_nested_sample_weighted_by_both_inclusions() {
        const SEED: u64 = 7;
        // Twelve items: even ones addressed (πlabel 1), odd ones survived
        // and labelled with πlabel 0.4.
        let ids: Vec<String> = (0..12).map(|i| format!("item-{i:02}")).collect();
        let items: Vec<JsValue> = ids
            .iter()
            .enumerate()
            .map(|(i, id)| synthetic_item(id, i % 2 == 0))
            .collect();
        let labels = Labels {
            sha256: "l".to_owned(),
            header: JsValue::Null,
            by_id: ids
                .iter()
                .enumerate()
                .filter(|(i, _)| i % 2 == 1)
                .map(|(_, id)| {
                    (
                        id.clone(),
                        LabelRec {
                            verdict: Some(false),
                            inclusion_probability: 0.4,
                        },
                    )
                })
                .collect(),
        };
        let at = |f: f64| -> BTreeMap<String, f64> {
            ["code:addressed", "code:survived"]
                .iter()
                .map(|k| ((*k).to_owned(), f))
                .collect()
        };
        let mut above = |_: &JsValue| -> Result<bool, String> { Ok(false) };
        let run = |f: f64, above: &mut dyn FnMut(&JsValue) -> Result<bool, String>| {
            select(&items, Some(&labels), &at(f), 1.0, SEED, above)
                .unwrap_or_else(|e| panic!("{e}"))
        };

        // (a) At 0.5 the selection is exactly the ids drawing under 0.5, and
        // each weight is 1 / (πlabel · 0.5).
        let half = run(0.5, &mut above);
        let expected: BTreeSet<String> = ids
            .iter()
            .filter(|id| draw(SEED, "replay", id) < 0.5)
            .cloned()
            .collect();
        assert!(!expected.is_empty() && expected.len() < ids.len());
        assert_eq!(selected_ids(&half), expected);
        for item in &half.selected {
            let pi_label = if item.class == "addressed" { 1.0 } else { 0.4 };
            assert_eq!(item.pi_label, pi_label, "{}", item.id);
            assert_eq!(item.pi_replay, 0.5, "{}", item.id);
            assert!(
                (item.weight() - 1.0 / (pi_label * 0.5)).abs() < 1e-12,
                "{}",
                item.id
            );
        }
        assert!(half.selected.iter().any(|i| i.class == "survived"));
        assert!(half.selected.iter().any(|i| i.class == "addressed"));

        // (c) Fraction 0 selects nothing but still counts the population.
        let none = run(0.0, &mut above);
        assert!(none.selected.is_empty());
        assert_eq!(none.population.get("code:addressed"), Some(&6));
        assert_eq!(none.population.get("code:survived"), Some(&6));
        assert_eq!(none.population.get("plan:addressed"), Some(&0));

        // (d) Raising the fraction only adds items.
        let low = selected_ids(&run(0.3, &mut above));
        let high = selected_ids(&run(0.6, &mut above));
        assert!(low.is_subset(&high), "{low:?} not within {high:?}");
        assert!(low.len() < high.len());

        // (b) At f_c = 1 with --below-floor 0.25, a below-floor item is kept
        // only when it draws under 0.25 and then carries πreplay 0.25; an
        // above-floor item is always kept at πreplay 1.
        let below: BTreeSet<String> = ids.iter().step_by(3).cloned().collect();
        let mut is_below = |finding: &JsValue| -> Result<bool, String> {
            let id = finding.get("id").and_then(JsValue::as_str).unwrap_or("");
            Ok(below.contains(id))
        };
        let floored = select(&items, Some(&labels), &at(1.0), 0.25, SEED, &mut is_below)
            .unwrap_or_else(|e| panic!("{e}"));
        let expected: BTreeSet<String> = ids
            .iter()
            .filter(|id| !below.contains(*id) || draw(SEED, "replay", id) < 0.25)
            .cloned()
            .collect();
        assert_eq!(selected_ids(&floored), expected);
        assert!(floored.selected.iter().any(|i| i.below_floor));
        for item in &floored.selected {
            let want = if below.contains(&item.id) { 0.25 } else { 1.0 };
            assert_eq!(item.below_floor, below.contains(&item.id), "{}", item.id);
            assert_eq!(item.pi_replay, want, "{}", item.id);
        }
    }
}
