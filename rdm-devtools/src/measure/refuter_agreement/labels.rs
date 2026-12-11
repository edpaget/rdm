//! `rdm-measure label-refuter-corpus`: a stronger judge labels the
//! refuter-precision corpus ([`super::precision`]) offline, calibrated on the
//! findings a reviewer already dispositioned.
//!
//! **Method.** Every corpus item falls into one stratum, `<mode>:<kind>`:
//! `refuted` (the refuter dropped it), `survived` (it survived with an
//! `open` or `unpersisted` disposition), `addressed` or `wont-fix`. The first
//! two make up the *label set*, the findings no human ever graded; the last
//! two the *calibration set*. The judge (default `claude-fable-5-2` at effort
//! `high`) gives one binary verdict per judged item, real defect at the
//! pinned revision or not, through one headless `claude -p` per item (see
//! [`super::dispatch`]), never an interactive subagent.
//!
//! - The prompt ([`judge_prompt`]) is blind: it carries the finding, its
//!   dimension and target, and the code excerpt or the document text, never
//!   the refuter's verdict, rationale, model or effort, the review or the
//!   disposition.
//! - The two answers' order is drawn per item from the seed
//!   (`draw(seed, "order", id)`), and the judge's `A`/`B` maps back through
//!   it.
//! - A label-set item is kept with probability equal to its stratum's
//!   fraction (Poisson sampling on `draw(seed, "sample", id)`), and its
//!   record carries that probability as `inclusionProbability`. Each
//!   calibration stratum is a simple random sample of `--calibration-size`
//!   items (the smallest `draw(seed, "calibration", id)`), default every item.
//! - Agreement on `addressed` items, per mode, is the judge's *sensitivity*,
//!   reported with a 95% Wilson interval ([`wilson`]); `wont-fix` is reported
//!   apart as the judge's defect rate there, because it mixes valid-but-
//!   deferred findings with rejected ones.
//! - A failed call (non-zero exit, non-JSON body, no `A`/`B` answer, a code
//!   item whose checkout cannot be extracted) records `verdict: null` and the
//!   error, and counts as unlabelled; it is never coerced to "not a defect".
//!
//! **Isolation.** A code item runs in a private extraction of its repository
//! at the reviewed head ([`super::checkout`]); a plan item runs in an
//! extraction of its source pin when it has one, else in an empty directory.
//! The judge runs with `--safe-mode` (no user or project customisations),
//! `--tools Read,Grep,Glob` (or no tools without a checkout),
//! `--no-session-persistence` and the answer's `--json-schema`.
//!
//! **COST.** A run without `--dry-run` DISPATCHES ONE PAID AGENT PER JUDGED
//! ITEM. `--dry-run` prints the selection and the call count and dispatches
//! nothing; `--report` reads a labels file's header and dispatches nothing.
//!
//! **Output.** The labels file (JSONL: a header, then one record per judged
//! item in corpus order) carries rationales derived from the corpus, so like
//! the corpus it is a local artifact and never committed. It carries no
//! clock, host or path, so the same responses give the same bytes. Each
//! finished call is appended at once to `<out>.journal`; a re-run with the
//! same flags reuses every journalled verdict and re-dispatches only the
//! absent or unlabelled items, and a journal from other flags is refused.
//! The journal is removed once every judged item is labelled.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::Value;
use sha2::{Digest, Sha256};

use super::checkout::{CheckoutCache, CheckoutKey, resolve_repository};
use super::corpus::sha256;
use super::dispatch::{
    Dispatcher, Profile, is_legal_effort, run_pool, tool_blocks, try_parse_embedded_json, usage_of,
};
use super::is_legal_tier;
use crate::measure::jsjson::{JsValue, obj};
use crate::measure::jsnum::to_locale_en_us;

/// The header's `instrument`.
pub const INSTRUMENT: &str = "rdm-measure label-refuter-corpus";
/// The labels file's `schemaVersion`.
pub const SCHEMA_VERSION: f64 = 1.0;
/// The corpus `schemaVersion` this reads.
pub const CORPUS_SCHEMA_VERSION: f64 = 2.0;
/// The default judge model.
pub const DEFAULT_JUDGE_MODEL: &str = "claude-fable-5-2";
/// The default judge effort.
pub const DEFAULT_JUDGE_EFFORT: &str = "high";
/// The label-set strata, in header order.
pub const LABEL_STRATA: [&str; 4] = [
    "code:refuted",
    "code:survived",
    "plan:refuted",
    "plan:survived",
];
/// The calibration strata, in header order.
pub const CALIBRATION_STRATA: [&str; 4] = [
    "code:addressed",
    "code:wont-fix",
    "plan:addressed",
    "plan:wont-fix",
];
/// The record and header `context` values.
pub const CONTEXTS: [&str; 3] = ["checkout", "document+checkout", "document"];
/// The two-sided 95% normal quantile.
pub const Z95: f64 = 1.959_963_984_540_054;
/// The judge-provider sentence every report carries.
pub const SAME_PROVIDER: &str = "The judge is an Anthropic model, from the same provider as the refuter whose decisions it grades, so it may share the refuter's blind spots; that is why its agreement with real `addressed` dispositions is measured here rather than assumed.";

/// The answer schema passed as `--json-schema`.
pub const ANSWER_SCHEMA: &str = r#"{"type":"object","properties":{"answer":{"type":"string","enum":["A","B"]},"rationale":{"type":"string"}},"required":["answer","rationale"],"additionalProperties":false}"#;

const FINDING_FIELDS: [&str; 11] = [
    "category",
    "concern",
    "severity",
    "path",
    "start_line",
    "end_line",
    "location",
    "quote",
    "what_fails",
    "why",
    "recommendation",
];

const DEFECT_OPTION: &str = "Yes: it is a real defect in the artifact as it stands at that revision, and it should be changed.";
const NOT_DEFECT_OPTION: &str =
    "No: it is not a real defect at that revision, or it does not need changing.";

/// An item's stratum (`<mode>:refuted|survived|addressed|wont-fix`), or
/// `None` for an item with no `code`/`plan` mode.
pub fn stratum_of(item: &JsValue) -> Option<String> {
    let mode = item.get("mode").and_then(JsValue::as_str)?;
    if mode != "code" && mode != "plan" {
        return None;
    }
    let refuted = item
        .get("verdict")
        .and_then(|v| v.get("refuted"))
        .and_then(JsValue::as_bool)
        == Some(true);
    let kind = if refuted {
        "refuted"
    } else {
        match item
            .get("disposition")
            .and_then(|d| d.get("status"))
            .and_then(JsValue::as_str)
        {
            Some("addressed") => "addressed",
            Some("wont-fix") => "wont-fix",
            _ => "survived",
        }
    };
    Some(format!("{mode}:{kind}"))
}

/// A seeded uniform draw in `[0, 1)`: the first 8 bytes of
/// `sha256("{seed}\0{domain}\0{id}")` as a big-endian integer over 2^64
/// (kept to the top 53 bits, so it is exact in an `f64` and below 1). No RNG
/// state: it depends only on its arguments.
fn draw(seed: u64, domain: &str, id: &str) -> f64 {
    let digest = Sha256::digest(format!("{seed}\0{domain}\0{id}").as_bytes());
    let mut bytes = [0_u8; 8];
    bytes.copy_from_slice(&digest[..8]);
    #[allow(clippy::cast_precision_loss)]
    let top = (u64::from_be_bytes(bytes) >> 11) as f64;
    top / 9_007_199_254_740_992.0
}

/// Which option the judge sees first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnswerOrder {
    /// "Real defect" is option A.
    DefectFirst,
    /// "Real defect" is option B.
    DefectSecond,
}

impl AnswerOrder {
    /// The order drawn for `id` under `seed`.
    pub fn drawn(seed: u64, id: &str) -> Self {
        if draw(seed, "order", id) < 0.5 {
            Self::DefectFirst
        } else {
            Self::DefectSecond
        }
    }

    /// The record's `answerOrder` value.
    pub fn name(self) -> &'static str {
        match self {
            Self::DefectFirst => "defect-first",
            Self::DefectSecond => "defect-second",
        }
    }

    /// Parses an `answerOrder` value.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "defect-first" => Some(Self::DefectFirst),
            "defect-second" => Some(Self::DefectSecond),
            _ => None,
        }
    }

    /// Whether answer `letter` means "real defect" (`None`: not `A`/`B`).
    pub fn is_defect(self, letter: char) -> Option<bool> {
        match (letter, self) {
            ('A', Self::DefectFirst) | ('B', Self::DefectSecond) => Some(true),
            ('A', Self::DefectSecond) | ('B', Self::DefectFirst) => Some(false),
            _ => None,
        }
    }
}

fn field_text(v: &JsValue) -> Option<String> {
    match v {
        JsValue::Null => None,
        JsValue::String(s) => Some(s.clone()),
        other => Some(other.stringify()),
    }
}

/// The judge prompt for `item`, showing the options in `order`; `checkout`
/// says whether the working directory holds a checkout. It is blind: it
/// reads only the item's mode, `dim`, `target`, the finding's
/// [`FINDING_FIELDS`] and the `excerpt` (code) or `document` (plan).
pub fn judge_prompt(item: &JsValue, order: AnswerOrder, checkout: bool) -> String {
    let mode = item.get("mode").and_then(JsValue::as_str).unwrap_or("");
    let mut p = String::new();
    p.push_str(if mode == "code" {
        "You are grading one finding from an automated code review against the code it was raised on.\n"
    } else {
        "You are grading one finding from an automated plan review against the document it was raised on.\n"
    });
    p.push_str(
        "Judge the finding on its merits only. Read whatever you need before answering.\n\n",
    );
    let dim = item
        .get("dim")
        .and_then(|d| d.get("key"))
        .and_then(JsValue::as_str)
        .unwrap_or("(none)");
    let target = item
        .get("target")
        .and_then(JsValue::as_str)
        .unwrap_or("(none)");
    p.push_str(&format!(
        "Review dimension: {dim}\nReview target: {target}\n\n## The finding\n\n"
    ));
    let finding = item.get("finding");
    for name in FINDING_FIELDS {
        if let Some(text) = finding.and_then(|f| f.get(name)).and_then(field_text) {
            p.push_str(&format!("{name}: {text}\n"));
        }
    }
    p.push('\n');
    if mode == "code" {
        p.push_str("## The code\n\n");
        p.push_str(if checkout {
            "The working directory is the repository checked out at the reviewed revision; read any file in it.\n\n"
        } else {
            "No checkout is available; judge from the excerpt alone.\n\n"
        });
        if let Some(ex) = item.get("excerpt") {
            let path = ex.get("path").and_then(field_text).unwrap_or_default();
            let start = ex.get("startLine").and_then(field_text).unwrap_or_default();
            let end = ex.get("endLine").and_then(field_text).unwrap_or_default();
            let text = ex.get("text").and_then(field_text).unwrap_or_default();
            p.push_str(&format!(
                "Excerpt of {path}, lines {start}-{end}, at the reviewed revision:\n\n<excerpt>\n{text}</excerpt>\n\n"
            ));
        }
    } else {
        let doc = item.get("document");
        let doc_ref = doc
            .and_then(|d| d.get("ref"))
            .and_then(field_text)
            .unwrap_or_default();
        let text = doc
            .and_then(|d| d.get("text"))
            .and_then(field_text)
            .unwrap_or_default();
        p.push_str(&format!(
            "## The document\n\n{doc_ref}, as it stood when it was reviewed:\n\n<document>\n{text}\n</document>\n\n"
        ));
        p.push_str(if checkout {
            "The working directory is the implementation source checked out at the revision the plan was reviewed against; read any file in it.\n\n"
        } else {
            "No source checkout is available; judge from the document alone.\n\n"
        });
    }
    let (a, b) = match order {
        AnswerOrder::DefectFirst => (DEFECT_OPTION, NOT_DEFECT_OPTION),
        AnswerOrder::DefectSecond => (NOT_DEFECT_OPTION, DEFECT_OPTION),
    };
    p.push_str(&format!(
        "## Question\n\nIs this finding a real defect in the artifact as it stands at that revision, one that should be changed?\n\nA: {a}\nB: {b}\n\nAnswer with JSON only: {{\"answer\": \"A\" or \"B\", \"rationale\": \"one or two sentences\"}}.\n"
    ));
    p
}

/// The judge's flags after the model and effort: `checkout` selects the
/// read-only tools, otherwise no tools at all.
pub fn judge_args(checkout: bool) -> Vec<String> {
    vec![
        "--safe-mode".to_owned(),
        "--tools".to_owned(),
        if checkout { "Read,Grep,Glob" } else { "" }.to_owned(),
        "--no-session-persistence".to_owned(),
        "--json-schema".to_owned(),
        ANSWER_SCHEMA.to_owned(),
    ]
}

/// One judge call, parsed.
#[derive(Debug, Clone, PartialEq)]
pub struct JudgeOutcome {
    /// `A` or `B`; `None` when the body held no valid answer.
    pub answer: Option<char>,
    /// The judge's rationale, when given.
    pub rationale: Option<String>,
    /// `{input, output, cacheRead, cacheWrite}`.
    pub tokens: JsValue,
    /// The body's `total_cost_usd`.
    pub cost_usd: Option<f64>,
    /// Why the item stays unlabelled.
    pub error: Option<String>,
}

/// `{input, output, cacheRead, cacheWrite}`, all zero.
pub fn zero_tokens() -> JsValue {
    obj([
        ("input", JsValue::Number(0.0)),
        ("output", JsValue::Number(0.0)),
        ("cacheRead", JsValue::Number(0.0)),
        ("cacheWrite", JsValue::Number(0.0)),
    ])
}

fn has_answer(v: &Value) -> bool {
    v.get("answer").is_some()
}

/// Parses a judge body. The answer object is the first of: the body's
/// `structured_output`, the last `StructuredOutput` `tool_use` input, the
/// `result` string (bare, fenced or in prose) that carries an `answer`.
/// Anything but `"A"`/`"B"` leaves the item ungraded.
pub fn parse_judge_result(body: &Value) -> JudgeOutcome {
    let structured = body
        .get("structured_output")
        .filter(|v| has_answer(v))
        .cloned();
    let tool = || {
        tool_blocks(body)
            .into_iter()
            .filter(|b| b.get("name").and_then(Value::as_str) == Some("StructuredOutput"))
            .filter_map(|b| b.get("input"))
            .rfind(|i| has_answer(i))
            .cloned()
    };
    let result = || {
        let text = body.get("result")?.as_str()?;
        serde_json::from_str::<Value>(text)
            .ok()
            .filter(has_answer)
            .or_else(|| try_parse_embedded_json(text).filter(has_answer))
    };
    let found = structured.or_else(tool).or_else(result);
    let usage = usage_of(body);
    let class = |k: &str| usage.get(k).cloned().unwrap_or(JsValue::Number(0.0));
    let tokens = obj([
        ("input", class("uncachedInput")),
        ("output", class("output")),
        ("cacheRead", class("cacheRead")),
        ("cacheWrite", class("cacheWrite")),
    ]);
    let cost_usd = body.get("total_cost_usd").and_then(Value::as_f64);
    let rationale = found
        .as_ref()
        .and_then(|f| f.get("rationale"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let (answer, error) = match found.as_ref().and_then(|f| f.get("answer")) {
        None => (None, Some("no `answer` in the response".to_owned())),
        Some(Value::String(s)) if s == "A" || s == "B" => (s.chars().next(), None),
        Some(other) => (
            None,
            Some(format!("the answer {other} is not \"A\" or \"B\"")),
        ),
    };
    JudgeOutcome {
        answer,
        rationale,
        tokens,
        cost_usd,
        error,
    }
}

/// The 95% Wilson score interval for `k` successes in `n` trials, clamped to
/// `[0, 1]`; `None` when `n` is 0.
pub fn wilson(k: usize, n: usize) -> Option<(f64, f64)> {
    if n == 0 {
        return None;
    }
    let (none, all) = (k == 0, k >= n);
    #[allow(clippy::cast_precision_loss)]
    let (k, n) = (k as f64, n as f64);
    let p = k / n;
    let z2 = Z95 * Z95;
    let denom = 1.0 + z2 / n;
    let center = (p + z2 / (2.0 * n)) / denom;
    let half = Z95 * (p * (1.0 - p) / n + z2 / (4.0 * n * n)).sqrt() / denom;
    // The bounds at k = 0 and k = n are exactly 0 and 1; say so rather than
    // keep the rounding residue of `center ∓ half`.
    let lo = if none { 0.0 } else { (center - half).max(0.0) };
    let hi = if all { 1.0 } else { (center + half).min(1.0) };
    Some((lo, hi))
}

/// One judged item.
#[derive(Debug, Clone, PartialEq)]
pub struct Selected {
    /// Its index in the corpus.
    pub index: usize,
    /// Its corpus id.
    pub id: String,
    /// `label` or `calibration`.
    pub set: &'static str,
    /// Its stratum.
    pub stratum: String,
    /// `code` or `plan`.
    pub mode: String,
    /// Its inclusion probability.
    pub inclusion_probability: f64,
    /// Its answer order.
    pub answer_order: AnswerOrder,
}

/// The sampling outcome.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Selection {
    /// Items per stratum (every stratum present).
    pub population: BTreeMap<String, usize>,
    /// Each stratum's inclusion probability (`None`: an empty calibration
    /// stratum).
    pub inclusion: BTreeMap<String, Option<f64>>,
    /// The judged items, in corpus order.
    pub selected: Vec<Selected>,
}

impl Selection {
    /// How many judged items fall in `stratum`.
    pub fn selected_in(&self, stratum: &str) -> usize {
        self.selected
            .iter()
            .filter(|s| s.stratum == stratum)
            .count()
    }
}

fn item_id(item: &JsValue) -> &str {
    item.get("id").and_then(JsValue::as_str).unwrap_or("")
}

/// Selects the judged items: Poisson sampling at each label stratum's
/// fraction (default 1), and a simple random sample of
/// `min(calibration_size, N)` items per calibration stratum (default all).
pub fn select(
    items: &[JsValue],
    seed: u64,
    fractions: &BTreeMap<String, f64>,
    calibration_size: Option<usize>,
) -> Selection {
    let mut sel = Selection::default();
    let mut by_stratum: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for s in LABEL_STRATA.iter().chain(CALIBRATION_STRATA.iter()) {
        by_stratum.insert((*s).to_owned(), Vec::new());
    }
    for (i, item) in items.iter().enumerate() {
        if let Some(s) = stratum_of(item) {
            by_stratum.entry(s).or_default().push(i);
        }
    }
    let mut chosen: BTreeMap<usize, (&'static str, String, f64)> = BTreeMap::new();
    for (stratum, members) in &by_stratum {
        sel.population.insert(stratum.clone(), members.len());
        if LABEL_STRATA.contains(&stratum.as_str()) {
            let f = fractions.get(stratum).copied().unwrap_or(1.0);
            sel.inclusion.insert(stratum.clone(), Some(f));
            for &i in members {
                if draw(seed, "sample", item_id(&items[i])) < f {
                    chosen.insert(i, ("label", stratum.clone(), f));
                }
            }
        } else {
            let n_all = members.len();
            let take = calibration_size.map_or(n_all, |n| n.min(n_all));
            #[allow(clippy::cast_precision_loss)]
            let p = (n_all > 0).then(|| take as f64 / n_all as f64);
            sel.inclusion.insert(stratum.clone(), p);
            let mut ranked: Vec<(f64, &str, usize)> = members
                .iter()
                .map(|&i| {
                    let id = item_id(&items[i]);
                    (draw(seed, "calibration", id), id, i)
                })
                .collect();
            ranked.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(b.1)));
            for (_, _, i) in ranked.into_iter().take(take) {
                chosen.insert(i, ("calibration", stratum.clone(), p.unwrap_or(0.0)));
            }
        }
    }
    for (i, (set, stratum, p)) in chosen {
        let id = item_id(&items[i]).to_owned();
        sel.selected.push(Selected {
            index: i,
            mode: stratum.split(':').next().unwrap_or("").to_owned(),
            answer_order: AnswerOrder::drawn(seed, &id),
            id,
            set,
            stratum,
            inclusion_probability: p,
        });
    }
    sel
}

/// Parses `--fraction STRATUM=F` values into all four label strata
/// (unnamed ones stay 1).
///
/// # Errors
///
/// A value that is not `STRATUM=F`, an unknown or repeated stratum, or `F`
/// outside `[0, 1]`.
pub fn parse_fractions(values: &[String]) -> Result<BTreeMap<String, f64>, String> {
    let mut out: BTreeMap<String, f64> = LABEL_STRATA
        .iter()
        .map(|s| ((*s).to_owned(), 1.0))
        .collect();
    let mut seen = BTreeSet::new();
    for v in values {
        let (k, f) = v
            .split_once('=')
            .ok_or_else(|| format!("--fraction must be STRATUM=F, got \"{v}\""))?;
        if !LABEL_STRATA.contains(&k) {
            return Err(format!(
                "--fraction stratum \"{k}\" is not one of {}",
                LABEL_STRATA.join(", ")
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

/// A loaded corpus.
#[derive(Debug, Clone)]
pub struct Corpus {
    /// The file's sha256.
    pub sha256: String,
    /// Its items, in file order.
    pub items: Vec<JsValue>,
}

/// Parses a schema-2 refuter-precision corpus.
///
/// # Errors
///
/// A missing or other-schema header, an unparseable line, or an item without
/// a unique string `id`.
pub fn load_corpus(text: &str) -> Result<Corpus, String> {
    let mut lines = text
        .lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty());
    let header = lines
        .next()
        .and_then(|(_, l)| JsValue::parse(l).ok())
        .and_then(|h| h.get("header").cloned())
        .ok_or("the corpus has no header line")?;
    if header.get("schemaVersion").and_then(JsValue::as_f64) != Some(CORPUS_SCHEMA_VERSION) {
        return Err(
            "the corpus is not a schema-2 refuter-precision corpus (mine-refuter-corpus --corpus precision)"
                .to_owned(),
        );
    }
    let mut items = Vec::new();
    let mut ids = BTreeSet::new();
    for (n, line) in lines {
        let item =
            JsValue::parse(line).map_err(|e| format!("corpus line {} is not JSON: {e}", n + 1))?;
        let id = item
            .get("id")
            .and_then(JsValue::as_str)
            .ok_or_else(|| format!("corpus line {} has no string id", n + 1))?;
        if !ids.insert(id.to_owned()) {
            return Err(format!("corpus id \"{id}\" appears more than once"));
        }
        items.push(item);
    }
    Ok(Corpus {
        sha256: sha256(text),
        items,
    })
}

/// Every option of a labelling run (the CLI's flags).
#[derive(Debug, Clone)]
pub struct LabelOptions {
    /// The corpus JSONL.
    pub corpus: PathBuf,
    /// The labels file (default: beside the corpus, see [`default_out`]).
    pub out: Option<PathBuf>,
    /// The judge's model and effort.
    pub judge: Profile,
    /// Every label stratum's fraction (see [`parse_fractions`]).
    pub fractions: BTreeMap<String, f64>,
    /// Items per calibration stratum (`None`: every item).
    pub calibration_size: Option<usize>,
    /// The seed every draw uses.
    pub seed: u64,
    /// Parallel calls (and so, at most about this many live checkouts).
    pub concurrency: usize,
    /// The `claude` executable.
    pub claude_bin: PathBuf,
    /// Where checkouts are extracted (default: the system temp dir).
    pub work_dir: Option<PathBuf>,
    /// Print the selection; dispatch nothing.
    pub dry_run: bool,
}

/// `<corpus without .jsonl>.labels.jsonl`, beside the corpus.
pub fn default_out(corpus: &Path) -> PathBuf {
    let name = corpus.to_string_lossy();
    let stem = name.strip_suffix(".jsonl").unwrap_or(&name);
    PathBuf::from(format!("{stem}.labels.jsonl"))
}

fn journal_path(out: &Path) -> PathBuf {
    let mut p = out.as_os_str().to_owned();
    p.push(".journal");
    PathBuf::from(p)
}

fn judge_value(judge: &Profile) -> JsValue {
    obj([
        ("model", judge.model.clone().into()),
        ("effort", judge.effort.clone().into()),
    ])
}

fn fractions_value(fractions: &BTreeMap<String, f64>) -> JsValue {
    obj(LABEL_STRATA.iter().map(|s| {
        (
            *s,
            JsValue::Number(fractions.get(*s).copied().unwrap_or(1.0)),
        )
    }))
}

#[allow(clippy::cast_precision_loss)]
fn run_key(o: &LabelOptions, corpus_sha: &str) -> JsValue {
    obj([
        ("corpusSha256", corpus_sha.into()),
        ("judge", judge_value(&o.judge)),
        ("seed", JsValue::Number(o.seed as f64)),
        ("fractions", fractions_value(&o.fractions)),
        ("calibrationSize", o.calibration_size.into()),
    ])
}

/// The fields of one record.
struct RecordFields {
    context: &'static str,
    verdict: Option<bool>,
    rationale: Option<String>,
    error: Option<String>,
    checkout_error: Option<String>,
    tokens: JsValue,
    cost_usd: Option<f64>,
}

fn record(sel: &Selected, judge: &Profile, f: RecordFields) -> JsValue {
    obj([
        ("id", sel.id.clone().into()),
        ("set", sel.set.into()),
        ("stratum", sel.stratum.clone().into()),
        ("mode", sel.mode.clone().into()),
        (
            "inclusionProbability",
            JsValue::Number(sel.inclusion_probability),
        ),
        ("judge", judge_value(judge)),
        ("answerOrder", sel.answer_order.name().into()),
        ("context", f.context.into()),
        (
            "verdict",
            f.verdict
                .map(|d| if d { "defect" } else { "not-defect" })
                .into(),
        ),
        ("rationale", f.rationale.into()),
        ("error", f.error.into()),
        ("checkoutError", f.checkout_error.into()),
        ("tokens", f.tokens),
        ("costUsd", f.cost_usd.into()),
    ])
}

fn rec_str<'a>(r: &'a JsValue, k: &str) -> Option<&'a str> {
    r.get(k).and_then(JsValue::as_str)
}

/// Whether a record's call was made (a code item whose checkout failed was
/// never dispatched).
fn was_called(r: &JsValue) -> bool {
    !(rec_str(r, "mode") == Some("code") && r.get("checkoutError").is_some_and(JsValue::truthy))
}

fn tokens_total(records: &[&JsValue]) -> JsValue {
    let sum = |k: &str| -> f64 {
        records
            .iter()
            .filter_map(|r| {
                r.get("tokens")
                    .and_then(|t| t.get(k))
                    .and_then(JsValue::as_f64)
            })
            .sum()
    };
    let costs: Vec<f64> = records
        .iter()
        .filter_map(|r| r.get("costUsd").and_then(JsValue::as_f64))
        .collect();
    obj([
        (
            "calls",
            records.iter().filter(|r| was_called(r)).count().into(),
        ),
        ("input", JsValue::Number(sum("input"))),
        ("output", JsValue::Number(sum("output"))),
        ("cacheRead", JsValue::Number(sum("cacheRead"))),
        ("cacheWrite", JsValue::Number(sum("cacheWrite"))),
        (
            "costUsd",
            (!costs.is_empty())
                .then(|| costs.iter().sum::<f64>())
                .into(),
        ),
    ])
}

fn calibration_value(records: &[&JsValue], review_of: &BTreeMap<&str, &str>) -> JsValue {
    let labelled: Vec<&&JsValue> = records
        .iter()
        .filter(|r| rec_str(r, "verdict").is_some())
        .collect();
    let n = labelled.len();
    let agree = labelled
        .iter()
        .filter(|r| rec_str(r, "verdict") == Some("defect"))
        .count();
    let reviews: BTreeSet<&str> = labelled
        .iter()
        .filter_map(|r| rec_str(r, "id").and_then(|id| review_of.get(id).copied()))
        .collect();
    #[allow(clippy::cast_precision_loss)]
    let rate = (n > 0).then(|| agree as f64 / n as f64);
    obj([
        ("n", n.into()),
        ("agree", agree.into()),
        ("rate", rate.into()),
        (
            "ci95",
            wilson(agree, n).map_or(JsValue::Null, |(lo, hi)| {
                JsValue::Array(vec![JsValue::Number(lo), JsValue::Number(hi)])
            }),
        ),
        ("method", "wilson".into()),
        ("unlabelled", (records.len() - n).into()),
        ("reviews", reviews.len().into()),
    ])
}

/// The labels file's header object (`{"header": {...}}`).
pub fn build_header(
    corpus: &Corpus,
    o: &LabelOptions,
    selection: &Selection,
    records: &[JsValue],
) -> JsValue {
    let item_of: BTreeMap<&str, &JsValue> = corpus.items.iter().map(|i| (item_id(i), i)).collect();
    let refuter_model = |id: &str| {
        item_of
            .get(id)
            .and_then(|i| i.get("refuter"))
            .and_then(|r| r.get("model"))
            .and_then(JsValue::as_str)
    };
    let review_of: BTreeMap<&str, &str> = corpus
        .items
        .iter()
        .filter_map(|i| Some((item_id(i), i.get("reviewId")?.as_str()?)))
        .collect();
    let mut refuter_models: BTreeMap<String, usize> = BTreeMap::new();
    for s in &selection.selected {
        *refuter_models
            .entry(refuter_model(&s.id).unwrap_or("unknown").to_owned())
            .or_insert(0) += 1;
    }
    let in_stratum = |stratum: &str| -> Vec<&JsValue> {
        records
            .iter()
            .filter(|r| rec_str(r, "stratum") == Some(stratum))
            .collect()
    };
    let strata = obj(LABEL_STRATA
        .iter()
        .chain(CALIBRATION_STRATA.iter())
        .map(|stratum| {
            let rs = in_stratum(stratum);
            let count = |f: &dyn Fn(&JsValue) -> bool| rs.iter().filter(|r| f(r)).count();
            (
                *stratum,
                obj([
                    (
                        "population",
                        selection
                            .population
                            .get(*stratum)
                            .copied()
                            .unwrap_or(0)
                            .into(),
                    ),
                    (
                        "inclusionProbability",
                        selection.inclusion.get(*stratum).copied().flatten().into(),
                    ),
                    ("selected", selection.selected_in(stratum).into()),
                    (
                        "defect",
                        count(&|r| rec_str(r, "verdict") == Some("defect")).into(),
                    ),
                    (
                        "notDefect",
                        count(&|r| rec_str(r, "verdict") == Some("not-defect")).into(),
                    ),
                    (
                        "unlabelled",
                        count(&|r| rec_str(r, "verdict").is_none()).into(),
                    ),
                    (
                        "refuterIsJudgeModel",
                        count(&|r| {
                            rec_str(r, "id").and_then(refuter_model) == Some(o.judge.model.as_str())
                        })
                        .into(),
                    ),
                    (
                        "context",
                        obj(CONTEXTS
                            .iter()
                            .map(|c| (*c, count(&|r| rec_str(r, "context") == Some(c)).into()))),
                    ),
                    (
                        "checkoutErrors",
                        count(&|r| r.get("checkoutError").is_some_and(JsValue::truthy)).into(),
                    ),
                ]),
            )
        }));
    let calibration = obj(["code", "plan"].iter().map(|mode| {
        (
            *mode,
            obj([
                (
                    "addressed",
                    calibration_value(&in_stratum(&format!("{mode}:addressed")), &review_of),
                ),
                (
                    "wontFix",
                    calibration_value(&in_stratum(&format!("{mode}:wont-fix")), &review_of),
                ),
            ]),
        )
    }));
    let of_set = |set: &str| -> Vec<&JsValue> {
        records
            .iter()
            .filter(|r| rec_str(r, "set") == Some(set))
            .collect()
    };
    let all: Vec<&JsValue> = records.iter().collect();
    #[allow(clippy::cast_precision_loss)]
    let seed = JsValue::Number(o.seed as f64);
    obj([(
        "header",
        obj([
            ("instrument", INSTRUMENT.into()),
            ("schemaVersion", JsValue::Number(SCHEMA_VERSION)),
            (
                "corpus",
                obj([
                    ("sha256", corpus.sha256.clone().into()),
                    ("schemaVersion", JsValue::Number(CORPUS_SCHEMA_VERSION)),
                    ("items", corpus.items.len().into()),
                ]),
            ),
            (
                "judge",
                obj([
                    ("model", o.judge.model.clone().into()),
                    ("effort", o.judge.effort.clone().into()),
                    ("provider", "anthropic".into()),
                ]),
            ),
            (
                "refuterModels",
                obj(refuter_models.into_iter().map(|(k, v)| (k, v.into()))),
            ),
            ("seed", seed),
            (
                "sampling",
                obj([
                    ("fractions", fractions_value(&o.fractions)),
                    ("calibrationSize", o.calibration_size.into()),
                ]),
            ),
            ("strata", strata),
            ("calibration", calibration),
            (
                "tokens",
                obj([
                    ("label", tokens_total(&of_set("label"))),
                    ("calibration", tokens_total(&of_set("calibration"))),
                    ("total", tokens_total(&all)),
                ]),
            ),
        ]),
    )])
}

fn num(v: Option<&JsValue>) -> f64 {
    v.and_then(JsValue::as_f64).unwrap_or(0.0)
}

fn count_of(v: Option<&JsValue>) -> String {
    to_locale_en_us(num(v))
}

fn pct(x: f64) -> String {
    format!("{:.1}%", x * 100.0)
}

fn rate_cells(c: Option<&JsValue>) -> (String, String) {
    let rate = c.and_then(|c| c.get("rate")).and_then(JsValue::as_f64);
    let ci = c
        .and_then(|c| c.get("ci95"))
        .and_then(JsValue::as_array)
        .and_then(|a| Some((a.first()?.as_f64()?, a.get(1)?.as_f64()?)));
    (
        rate.map_or_else(|| "n/a".to_owned(), pct),
        ci.map_or_else(
            || "n/a".to_owned(),
            |(lo, hi)| format!("[{}, {}]", pct(lo), pct(hi)),
        ),
    )
}

fn cost_cell(v: Option<&JsValue>) -> String {
    v.and_then(JsValue::as_f64)
        .map_or_else(|| "n/a".to_owned(), |c| format!("${c:.2}"))
}

/// Renders the Markdown report from a labels file's header object (the value
/// under `"header"`). It reads nothing else, so it cannot reach finding text.
pub fn render_report(header: &JsValue) -> String {
    let h = |path: &[&str]| -> Option<&JsValue> {
        let mut v = header;
        for k in path {
            v = v.get(k)?;
        }
        Some(v)
    };
    let s = |path: &[&str]| h(path).map(JsValue::js_string).unwrap_or_default();
    let strata_total = |key: &str| -> f64 {
        h(&["strata"])
            .and_then(JsValue::as_object)
            .map(|o| o.iter().map(|(_, v)| num(v.get(key))).sum())
            .unwrap_or(0.0)
    };
    let judged = strata_total("selected");
    let same_model = strata_total("refuterIsJudgeModel");
    let mut out = String::new();
    out.push_str("# Refuter-precision labels: judge report\n\n## Judge\n\n");
    out.push_str(&format!(
        "- Judge: `{}` at effort `{}` (provider: {}).\n",
        s(&["judge", "model"]),
        s(&["judge", "effort"]),
        s(&["judge", "provider"])
    ));
    out.push_str(&format!("- {SAME_PROVIDER}\n"));
    out.push_str(&format!(
        "- For {} of the {} judged items the judge is also the model that originally refuted the finding; it never sees that decision.\n\n",
        to_locale_en_us(same_model),
        to_locale_en_us(judged)
    ));
    out.push_str("## Corpus and sampling\n\n");
    let sha = s(&["corpus", "sha256"]);
    out.push_str(&format!(
        "- Corpus: {} items (sha256 `{}`), schema {}.\n- Seed: {}.\n",
        count_of(h(&["corpus", "items"])),
        sha.get(..12).unwrap_or(&sha),
        s(&["corpus", "schemaVersion"]),
        s(&["seed"])
    ));
    let fractions = LABEL_STRATA
        .iter()
        .map(|st| format!("`{st}` {}", s(&["sampling", "fractions", st])))
        .collect::<Vec<_>>()
        .join(", ");
    let cal_size = h(&["sampling", "calibrationSize"])
        .filter(|v| !matches!(v, JsValue::Null))
        .map_or_else(
            || "every item".to_owned(),
            |v| format!("{} per stratum", v.js_string()),
        );
    out.push_str(&format!(
        "- Label fractions: {fractions}.\n- Calibration sample: {cal_size}.\n\n"
    ));
    out.push_str("## Calibration\n\nAgreement with `addressed` dispositions (every one is a real defect), so this is the judge's sensitivity: how often it recognises a real defect.\n\n");
    out.push_str("| Mode | n | Agree | Rate | 95% interval (Wilson) | Unlabelled | Distinct reviews |\n|---|---|---|---|---|---|---|\n");
    for mode in ["code", "plan"] {
        let c = h(&["calibration", mode, "addressed"]);
        let (rate, ci) = rate_cells(c);
        out.push_str(&format!(
            "| {mode} | {} | {} | {rate} | {ci} | {} | {} |\n",
            count_of(c.and_then(|c| c.get("n"))),
            count_of(c.and_then(|c| c.get("agree"))),
            count_of(c.and_then(|c| c.get("unlabelled"))),
            count_of(c.and_then(|c| c.get("reviews"))),
        ));
    }
    out.push_str("\nThe judge's defect rate on `wont-fix` findings, reported apart because `wont-fix` mixes valid-but-deferred findings with rejected ones:\n\n");
    out.push_str("| Mode | n | Called defect | Rate | 95% interval (Wilson) | Unlabelled |\n|---|---|---|---|---|---|\n");
    for mode in ["code", "plan"] {
        let c = h(&["calibration", mode, "wontFix"]);
        let (rate, ci) = rate_cells(c);
        out.push_str(&format!(
            "| {mode} | {} | {} | {rate} | {ci} | {} |\n",
            count_of(c.and_then(|c| c.get("n"))),
            count_of(c.and_then(|c| c.get("agree"))),
            count_of(c.and_then(|c| c.get("unlabelled"))),
        ));
    }
    out.push_str("\n## Labels by stratum\n\n| Stratum | Population | Inclusion probability | Selected | Defect | Not defect | Unlabelled | Context |\n|---|---|---|---|---|---|---|---|\n");
    for st in LABEL_STRATA.iter().chain(CALIBRATION_STRATA.iter()) {
        let e = h(&["strata", st]);
        let g = |k: &str| count_of(e.and_then(|e| e.get(k)));
        let p = e
            .and_then(|e| e.get("inclusionProbability"))
            .and_then(JsValue::as_f64)
            .map_or_else(|| "n/a".to_owned(), |p| format!("{p:.3}"));
        let mut mix: Vec<String> = CONTEXTS
            .iter()
            .filter_map(|c| {
                let n = num(e.and_then(|e| e.get("context")).and_then(|x| x.get(c)));
                (n > 0.0).then(|| format!("{c} {}", to_locale_en_us(n)))
            })
            .collect();
        let errors = num(e.and_then(|e| e.get("checkoutErrors")));
        if errors > 0.0 {
            mix.push(format!("checkout errors {}", to_locale_en_us(errors)));
        }
        out.push_str(&format!(
            "| `{st}` | {} | {p} | {} | {} | {} | {} | {} |\n",
            g("population"),
            g("selected"),
            g("defect"),
            g("notDefect"),
            g("unlabelled"),
            if mix.is_empty() {
                "none".to_owned()
            } else {
                mix.join(", ")
            }
        ));
    }
    out.push_str("\n## Tokens\n\n| Set | Calls | Input | Output | Cache read | Cache write | Cost (USD, list) |\n|---|---|---|---|---|---|---|\n");
    for set in ["label", "calibration", "total"] {
        let t = h(&["tokens", set]);
        let g = |k: &str| count_of(t.and_then(|t| t.get(k)));
        out.push_str(&format!(
            "| {set} | {} | {} | {} | {} | {} | {} |\n",
            g("calls"),
            g("input"),
            g("output"),
            g("cacheRead"),
            g("cacheWrite"),
            cost_cell(t.and_then(|t| t.get("costUsd")))
        ));
    }
    out.push_str("\n## Limits\n\nCalibration measures the judge's sensitivity only: every `addressed` finding is a real defect, so agreement there says how often the judge misses one, and no disposition measures how often it calls a non-defect a defect (its specificity). The judge shares a provider with the refuter, and for some items its model, so it may share the refuter's blind spots. The Wilson interval treats items as independent and ignores clustering within reviews; the distinct-review count shows how clustered each sample is.\n");
    out
}

fn line(w: &mut dyn Write, text: &str) {
    let _ = writeln!(w, "{text}");
}

fn validate(o: &LabelOptions) -> Result<(), String> {
    if !is_legal_tier(&o.judge.model) {
        return Err(format!(
            "--judge-model \"{}\" is not a tier alias (opus|sonnet|haiku) or a claude-* model id",
            o.judge.model
        ));
    }
    if let Some(e) = &o.judge.effort
        && !is_legal_effort(e)
    {
        return Err(format!(
            "--judge-effort \"{e}\" is not one of {}",
            super::dispatch::EFFORTS.join(", ")
        ));
    }
    if o.calibration_size == Some(0) {
        return Err("--calibration-size must be at least 1".to_owned());
    }
    for (k, f) in &o.fractions {
        if !LABEL_STRATA.contains(&k.as_str()) || !(0.0..=1.0).contains(f) {
            return Err(format!(
                "--fraction {k}={f} is not a label stratum in [0, 1]"
            ));
        }
    }
    Ok(())
}

/// Where an item's judge runs.
#[derive(Debug, Clone)]
enum Placement {
    /// A code item: its repository at its head (or why it has none).
    Code(Result<CheckoutKey, String>),
    /// A plan item: its source pin's checkout when it has one.
    Plan(Option<Result<CheckoutKey, String>>),
}

impl Placement {
    fn key(&self) -> Option<&CheckoutKey> {
        match self {
            Self::Code(Ok(k)) | Self::Plan(Some(Ok(k))) => Some(k),
            _ => None,
        }
    }
}

fn placement(item: &JsValue) -> Placement {
    let s = |v: Option<&JsValue>, k: &str| {
        v.and_then(|v| v.get(k))
            .and_then(JsValue::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    if item.get("mode").and_then(JsValue::as_str) == Some("code") {
        return Placement::Code(match (s(Some(item), "repository"), s(Some(item), "head")) {
            (Some(repo), Some(head)) => Ok((PathBuf::from(repo), head)),
            _ => Err("the item names no repository and head".to_owned()),
        });
    }
    let source = item.get("source").filter(|v| v.is_object());
    let Some(source) = source else {
        return Placement::Plan(None);
    };
    Placement::Plan(Some(match (s(Some(source), "path"), s(Some(source), "head")) {
        (Some(path), Some(head)) => resolve_repository(&path)
            .map(|repo| (repo, head))
            .ok_or_else(|| {
                "the source pin resolves to no git checkout (neither the recorded path nor its main checkout)"
                    .to_owned()
            }),
        _ => Err("the source pin names no path and head".to_owned()),
    }))
}

/// Reads `<out>.journal`: the reusable (labelled) records by id.
fn read_journal(path: &Path, key: &JsValue) -> Result<BTreeMap<String, JsValue>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(e) => return Err(format!("cannot read the journal {}: {e}", path.display())),
    };
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let Some(first) = lines.next() else {
        return Ok(BTreeMap::new());
    };
    let theirs = JsValue::parse(first)
        .map(|v| v.stringify())
        .unwrap_or_else(|_| first.to_owned());
    let ours = key.stringify();
    if theirs != ours {
        return Err(format!(
            "the journal {} was written by a run with key {theirs}, but this run's key is {ours}; re-run with that run's flags to resume it, or remove the journal",
            path.display()
        ));
    }
    let mut out = BTreeMap::new();
    for l in lines {
        // A line cut short by a crash is skipped; its item is re-dispatched.
        let Ok(r) = JsValue::parse(l) else { continue };
        if rec_str(&r, "verdict").is_some()
            && let Some(id) = rec_str(&r, "id")
        {
            out.insert(id.to_owned(), r);
        }
    }
    Ok(out)
}

/// The stderr summary line.
pub fn summary_line(header: &JsValue) -> String {
    let h = header.get("header").unwrap_or(header);
    let sets = |set: &[&str]| -> (f64, f64) {
        set.iter().fold((0.0, 0.0), |(l, u), st| {
            let e = h.get("strata").and_then(|s| s.get(st));
            let g = |k: &str| num(e.and_then(|e| e.get(k)));
            (l + g("defect") + g("notDefect"), u + g("unlabelled"))
        })
    };
    let (ll, lu) = sets(&LABEL_STRATA);
    let (cl, cu) = sets(&CALIBRATION_STRATA);
    let cal = ["code", "plan"]
        .iter()
        .map(|m| {
            let c = h
                .get("calibration")
                .and_then(|c| c.get(m))
                .and_then(|c| c.get("addressed"));
            let (rate, ci) = rate_cells(c);
            format!(
                "{m} {rate} {ci} (n={})",
                count_of(c.and_then(|c| c.get("n")))
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    let t = h.get("tokens").and_then(|t| t.get("total"));
    let total: f64 = ["input", "output", "cacheRead", "cacheWrite"]
        .iter()
        .map(|k| num(t.and_then(|t| t.get(k))))
        .sum();
    format!(
        "label-refuter-corpus: label {} labelled / {} unlabelled, calibration {} labelled / {} unlabelled; addressed agreement: {cal}; tokens {} over {} call(s), cost {}",
        to_locale_en_us(ll),
        to_locale_en_us(lu),
        to_locale_en_us(cl),
        to_locale_en_us(cu),
        to_locale_en_us(total),
        count_of(t.and_then(|t| t.get("calls"))),
        cost_cell(t.and_then(|t| t.get("costUsd")))
    )
}

/// Prints the report of the labels file at `path` (its header line only).
///
/// # Errors
///
/// When the file cannot be read or its first line is not a labels header.
pub fn report(path: &Path, stdout: &mut dyn Write) -> Result<u8, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read --report {}: {e}", path.display()))?;
    let header = text
        .lines()
        .next()
        .and_then(|l| JsValue::parse(l).ok())
        .and_then(|v| v.get("header").cloned())
        .filter(|h| h.get("instrument").and_then(JsValue::as_str) == Some(INSTRUMENT))
        .ok_or_else(|| format!("{} is not a labels file (no header line)", path.display()))?;
    let _ = stdout.write_all(render_report(&header).as_bytes());
    Ok(0)
}

/// Runs the labelling command.
///
/// # Errors
///
/// A fatal error: bad options, an unreadable corpus, a journal from other
/// flags, a missing `claude`, or an unwritable labels file. Per-item
/// failures are recorded, never fatal.
pub fn run(o: &LabelOptions, stdout: &mut dyn Write, stderr: &mut dyn Write) -> Result<u8, String> {
    validate(o)?;
    let text = std::fs::read_to_string(&o.corpus)
        .map_err(|e| format!("cannot read the corpus {}: {e}", o.corpus.display()))?;
    let corpus = load_corpus(&text)?;
    let selection = select(&corpus.items, o.seed, &o.fractions, o.calibration_size);

    if o.dry_run {
        let label_n: usize = LABEL_STRATA.iter().map(|s| selection.selected_in(s)).sum();
        let addressed: usize = ["code:addressed", "plan:addressed"]
            .iter()
            .map(|s| selection.selected_in(s))
            .sum();
        let wont_fix: usize = ["code:wont-fix", "plan:wont-fix"]
            .iter()
            .map(|s| selection.selected_in(s))
            .sum();
        line(
            stdout,
            &format!(
                "DRY RUN — judge {} at effort {}, seed {}: {} call(s) ({label_n} label, {} calibration: {addressed} addressed, {wont_fix} wont-fix). Nothing extracted or dispatched.",
                o.judge.model,
                o.judge.effort.as_deref().unwrap_or("default"),
                o.seed,
                selection.selected.len(),
                addressed + wont_fix,
            ),
        );
        for st in LABEL_STRATA.iter().chain(CALIBRATION_STRATA.iter()) {
            let p = selection
                .inclusion
                .get(*st)
                .copied()
                .flatten()
                .map_or_else(|| "n/a".to_owned(), |p| p.to_string());
            line(
                stdout,
                &format!(
                    "  {st}: population {}, inclusion probability {p}, selected {}",
                    selection.population.get(*st).copied().unwrap_or(0),
                    selection.selected_in(st)
                ),
            );
        }
        return Ok(0);
    }

    let out = o.out.clone().unwrap_or_else(|| default_out(&o.corpus));
    let journal = journal_path(&out);
    let key = run_key(o, &corpus.sha256);
    let reused = read_journal(&journal, &key)?;
    let journal_is_fresh = std::fs::metadata(&journal).map_or(true, |m| m.len() == 0);
    let mut journal_file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&journal)
        .map_err(|e| format!("cannot open the journal {}: {e}", journal.display()))?;
    if journal_is_fresh {
        journal_file
            .write_all(format!("{}\n", key.stringify()).as_bytes())
            .map_err(|e| format!("cannot write the journal {}: {e}", journal.display()))?;
    }
    let journal_file = Mutex::new(journal_file);

    let placements: Vec<Placement> = selection
        .selected
        .iter()
        .map(|s| placement(&corpus.items[s.index]))
        .collect();
    let mut order: Vec<usize> = (0..selection.selected.len())
        .filter(|&i| !reused.contains_key(&selection.selected[i].id))
        .collect();
    order.sort_by(|&a, &b| {
        placements[a]
            .key()
            .cmp(&placements[b].key())
            .then_with(|| selection.selected[a].id.cmp(&selection.selected[b].id))
    });
    let mut uses: BTreeMap<CheckoutKey, usize> = BTreeMap::new();
    for &i in &order {
        if let Some(k) = placements[i].key() {
            *uses.entry(k.clone()).or_insert(0) += 1;
        }
    }
    let work_dir = o.work_dir.clone().unwrap_or_else(std::env::temp_dir);
    let cache = CheckoutCache::new(&work_dir, &uses)?;
    let total = order.len();
    let done = std::sync::atomic::AtomicUsize::new(0);
    let fresh = run_pool(total, o.concurrency, &|n| {
        let i = order[n];
        let sel = &selection.selected[i];
        let item = &corpus.items[sel.index];
        let place = &placements[i];
        // The checkout, or why there is none.
        let checkout: Option<Result<PathBuf, String>> = match place {
            Placement::Code(Err(e)) | Placement::Plan(Some(Err(e))) => Some(Err(e.clone())),
            Placement::Code(Ok(k)) | Placement::Plan(Some(Ok(k))) => Some(cache.acquire(k)),
            Placement::Plan(None) => None,
        };
        let is_code = matches!(place, Placement::Code(_));
        let has_checkout = matches!(checkout, Some(Ok(_)));
        let context = match (is_code, has_checkout) {
            (true, _) => "checkout",
            (false, true) => "document+checkout",
            (false, false) => "document",
        };
        let (cwd, checkout_error) = match checkout {
            Some(Ok(dir)) => (dir, None),
            Some(Err(e)) => (cache.empty_dir().to_owned(), Some(e)),
            None => (cache.empty_dir().to_owned(), None),
        };
        let fields = if is_code && !has_checkout {
            RecordFields {
                context,
                verdict: None,
                rationale: None,
                error: Some(
                    "not dispatched: the item's checkout could not be extracted".to_owned(),
                ),
                checkout_error,
                tokens: zero_tokens(),
                cost_usd: None,
            }
        } else {
            let dispatcher = Dispatcher {
                claude_bin: o.claude_bin.clone(),
                cwd,
                projects_root: PathBuf::new(),
                extra_args: judge_args(has_checkout),
            };
            let prompt = judge_prompt(item, sel.answer_order, has_checkout);
            let called = dispatcher.dispatch_json(&o.judge, &prompt);
            if let Some(k) = place.key() {
                cache.release(k);
            }
            match called? {
                Ok(body) => {
                    let parsed = parse_judge_result(&body);
                    RecordFields {
                        context,
                        verdict: parsed.answer.and_then(|a| sel.answer_order.is_defect(a)),
                        rationale: parsed.rationale,
                        error: parsed.error,
                        checkout_error,
                        tokens: parsed.tokens,
                        cost_usd: parsed.cost_usd,
                    }
                }
                Err(e) => RecordFields {
                    context,
                    verdict: None,
                    rationale: None,
                    error: Some(e),
                    checkout_error,
                    tokens: zero_tokens(),
                    cost_usd: None,
                },
            }
        };
        if is_code
            && !has_checkout
            && let Some(k) = place.key()
        {
            cache.release(k);
        }
        let rec = record(sel, &o.judge, fields);
        if let Ok(mut f) = journal_file.lock() {
            // One write per line; a failed append only costs a re-dispatch.
            let _ = f.write_all(format!("{}\n", rec.stringify()).as_bytes());
        }
        let k = done.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        let _ = writeln!(
            std::io::stderr().lock(),
            "[{k}/{total}] {}: {}",
            sel.id,
            rec_str(&rec, "verdict").unwrap_or("unlabelled")
        );
        Ok((i, rec))
    })?;
    drop(cache);
    let mut by_index: BTreeMap<usize, JsValue> = fresh.into_iter().collect();
    let records: Vec<JsValue> = selection
        .selected
        .iter()
        .enumerate()
        .map(|(i, s)| {
            by_index
                .remove(&i)
                .or_else(|| reused.get(&s.id).cloned())
                .unwrap_or(JsValue::Null)
        })
        .collect();
    let header = build_header(&corpus, o, &selection, &records);
    let mut body = format!("{}\n", header.stringify());
    for r in &records {
        body.push_str(&r.stringify());
        body.push('\n');
    }
    std::fs::write(&out, body)
        .map_err(|e| format!("cannot write the labels file {}: {e}", out.display()))?;
    let unlabelled = records
        .iter()
        .filter(|r| rec_str(r, "verdict").is_none())
        .count();
    drop(journal_file);
    if unlabelled == 0 {
        let _ = std::fs::remove_file(&journal);
    } else {
        line(
            stderr,
            &format!(
                "{unlabelled} judged item(s) are unlabelled; the journal {} is kept, so re-running with the same flags re-dispatches only those",
                journal.display()
            ),
        );
    }
    line(stderr, &summary_line(&header));
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn item(id: &str, mode: &str, refuted: bool, disposition: Option<&str>) -> JsValue {
        let mut fields: Vec<(&str, JsValue)> = vec![
            ("id", id.into()),
            ("project", "p".into()),
            ("mode", mode.into()),
            ("reviewId", "r1".into()),
            (
                "refuter",
                obj([
                    ("model", "claude-opus-5-5".into()),
                    ("effort", "high".into()),
                ]),
            ),
            ("dim", obj([("key", "correctness".into())])),
            ("target", "plan/demo".into()),
            (
                "finding",
                obj([
                    ("id", "F-1".into()),
                    ("severity", "high".into()),
                    ("confidence", JsValue::Number(80.0)),
                    ("what_fails", "FINDING-MARKER".into()),
                ]),
            ),
            (
                "verdict",
                obj([
                    ("refuted", refuted.into()),
                    ("inScope", true.into()),
                    ("confidence", JsValue::Number(70.0)),
                    ("rationale", "REFUTER-RATIONALE".into()),
                ]),
            ),
            (
                "disposition",
                disposition.map_or(JsValue::Null, |d| obj([("status", d.into())])),
            ),
        ];
        if mode == "plan" {
            fields.push((
                "document",
                obj([
                    ("ref", "plan/demo".into()),
                    ("commit", "c0".into()),
                    ("text", "DOCUMENT-TEXT-MARKER".into()),
                ]),
            ));
            fields.push(("source", JsValue::Null));
        }
        obj(fields)
    }

    #[test]
    fn strata_cover_every_disposition() {
        assert_eq!(
            stratum_of(&item("a", "code", true, None)).as_deref(),
            Some("code:refuted")
        );
        for (d, s) in [
            ("open", "plan:survived"),
            ("unpersisted", "plan:survived"),
            ("addressed", "plan:addressed"),
            ("wont-fix", "plan:wont-fix"),
        ] {
            assert_eq!(
                stratum_of(&item("a", "plan", false, Some(d))).as_deref(),
                Some(s)
            );
        }
    }

    #[test]
    fn judge_prompt_is_blind_to_refuter_decision_and_disposition() {
        let a = item("a", "plan", true, None);
        let mut b = item("b", "plan", false, Some("addressed"));
        if let JsValue::Object(o) = &mut b {
            o.insert("reviewId", "other-review".into());
            o.insert("project", "other".into());
            o.insert(
                "refuter",
                obj([
                    ("model", "claude-fable-5-2".into()),
                    ("effort", "max".into()),
                ]),
            );
            o.insert(
                "verdict",
                obj([
                    ("refuted", false.into()),
                    ("inScope", false.into()),
                    ("confidence", JsValue::Number(10.0)),
                    ("rationale", "ANOTHER-RATIONALE".into()),
                ]),
            );
        }
        for order in [AnswerOrder::DefectFirst, AnswerOrder::DefectSecond] {
            for checkout in [true, false] {
                let pa = judge_prompt(&a, order, checkout);
                assert_eq!(pa, judge_prompt(&b, order, checkout));
                assert!(!pa.contains("REFUTER-RATIONALE") && !pa.contains("F-1"));
            }
        }
    }

    #[test]
    fn plan_prompt_carries_the_document_text() {
        let p = judge_prompt(
            &item("a", "plan", true, None),
            AnswerOrder::DefectFirst,
            false,
        );
        assert!(
            p.contains("DOCUMENT-TEXT-MARKER") && p.contains("FINDING-MARKER"),
            "{p}"
        );
        let first = judge_prompt(
            &item("a", "plan", true, None),
            AnswerOrder::DefectFirst,
            false,
        );
        let second = judge_prompt(
            &item("a", "plan", true, None),
            AnswerOrder::DefectSecond,
            false,
        );
        assert!(first.contains(&format!("A: {DEFECT_OPTION}")));
        assert!(second.contains(&format!("B: {DEFECT_OPTION}")));
    }

    #[test]
    fn answer_order_is_seeded_and_both_orders_occur() {
        let ids: Vec<String> = (0..100).map(|i| format!("run/agent-{i}")).collect();
        let orders = |seed| -> Vec<AnswerOrder> {
            ids.iter().map(|id| AnswerOrder::drawn(seed, id)).collect()
        };
        assert_eq!(orders(0), orders(0), "no RNG state");
        assert!(orders(0).contains(&AnswerOrder::DefectFirst));
        assert!(orders(0).contains(&AnswerOrder::DefectSecond));
        assert_ne!(orders(0), orders(1), "another seed reorders some item");
        for o in [AnswerOrder::DefectFirst, AnswerOrder::DefectSecond] {
            assert_eq!(AnswerOrder::from_name(o.name()), Some(o));
        }
        assert_eq!(AnswerOrder::DefectFirst.is_defect('A'), Some(true));
        assert_eq!(AnswerOrder::DefectSecond.is_defect('A'), Some(false));
        assert_eq!(AnswerOrder::DefectSecond.is_defect('B'), Some(true));
        assert_eq!(AnswerOrder::DefectFirst.is_defect('C'), None);
        for id in &ids {
            let d = draw(7, "sample", id);
            assert!((0.0..1.0).contains(&d));
        }
    }

    #[test]
    fn parse_judge_result_reads_structured_output_tool_use_and_result_and_never_coerces() {
        let usage = json!({"input_tokens": 3, "output_tokens": 4, "cache_read_input_tokens": 5, "cache_creation_input_tokens": 6});
        let structured = parse_judge_result(&json!({
            "structured_output": {"answer": "B", "rationale": "r1"},
            "result": "{\"answer\": \"A\"}",
            "usage": usage, "total_cost_usd": 0.25
        }));
        assert_eq!(structured.answer, Some('B'), "structured_output wins");
        assert_eq!(structured.rationale.as_deref(), Some("r1"));
        assert_eq!(
            structured.tokens.stringify(),
            r#"{"input":3,"output":4,"cacheRead":5,"cacheWrite":6}"#
        );
        assert_eq!(structured.cost_usd, Some(0.25));
        assert_eq!(structured.error, None);
        let tool = parse_judge_result(&json!({"messages": [
            {"message": {"content": [{"type": "tool_use", "name": "StructuredOutput", "input": {"answer": "B"}}]}},
            {"message": {"content": [{"type": "tool_use", "name": "StructuredOutput", "input": {"answer": "A", "rationale": "last"}}]}}
        ], "result": "{\"answer\": \"B\"}"}));
        assert_eq!(
            tool.answer,
            Some('A'),
            "the last StructuredOutput wins over result"
        );
        assert_eq!(tool.rationale.as_deref(), Some("last"));
        let bare = parse_judge_result(&json!({"result": "{\"answer\":\"B\",\"rationale\":\"x\"}"}));
        assert_eq!(bare.answer, Some('B'));
        let prose = parse_judge_result(
            &json!({"result": "Verdict:\n```json\n{\"answer\": \"A\", \"rationale\": \"a } brace\"}\n```"}),
        );
        assert_eq!(prose.answer, Some('A'));
        let invalid = parse_judge_result(&json!({"structured_output": {"answer": "C"}}));
        assert_eq!(invalid.answer, None, "never coerced to an answer");
        assert!(
            invalid
                .error
                .as_deref()
                .is_some_and(|e| e.contains("\"C\""))
        );
        let none = parse_judge_result(&json!({"result": "I think it is fine."}));
        assert_eq!(none.answer, None);
        assert_eq!(none.error.as_deref(), Some("no `answer` in the response"));
        assert_eq!(none.tokens, zero_tokens());
        assert_eq!(none.cost_usd, None);
    }

    #[test]
    fn wilson_matches_reference_values() {
        let r = |x: f64| (x * 10_000.0).round() / 10_000.0;
        let (lo, hi) = wilson(8, 10).unwrap_or_default();
        assert_eq!((r(lo), r(hi)), (0.4902, 0.9433));
        let (lo, hi) = wilson(176, 200).unwrap_or_default();
        assert_eq!((r(lo), r(hi)), (0.8277, 0.9180));
        for n in [1, 7, 200] {
            assert_eq!(wilson(0, n).map(|c| c.0), Some(0.0));
            assert_eq!(wilson(n, n).map(|c| c.1), Some(1.0));
        }
        assert_eq!(wilson(0, 0), None);
    }

    #[test]
    fn fractions_parse_and_reject() {
        let f = parse_fractions(&["code:survived=0.5".to_owned()]).unwrap_or_default();
        assert_eq!(f.get("code:survived"), Some(&0.5));
        assert_eq!(f.get("plan:refuted"), Some(&1.0));
        assert_eq!(f.len(), 4);
        for bad in [
            vec!["code:addressed=0.5"],
            vec!["code:refuted=1.5"],
            vec!["code:refuted=-0.1"],
            vec!["code:refuted"],
            vec!["code:refuted=x"],
            vec!["code:refuted=0.2", "code:refuted=0.3"],
        ] {
            let v: Vec<String> = bad.iter().map(|s| (*s).to_owned()).collect();
            assert!(parse_fractions(&v).is_err(), "{bad:?}");
        }
    }
}
