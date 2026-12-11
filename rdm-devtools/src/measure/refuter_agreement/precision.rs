//! `rdm-measure mine-refuter-corpus --corpus precision`: the refuter-precision
//! corpus, mined from a transcript archive (see `archive-transcripts`) and
//! joined to what each finding's reviewer later did with it.
//!
//! The miner walks every refute record of the `rdm-wf-review-refute-fix` and
//! `rdm-wf-plan-review` runs under `--root`, across every project whose slug
//! starts with an include prefix (`--project-slug`; none given: every slug)
//! and with no `--exclude-project-slug` prefix, in both modes. A run whose
//! recorded `args.source` slugifies to an excluded prefix is dropped before
//! any of its transcripts are read, and an excluded project directory is
//! never opened.
//!
//! Each record resolves, in order, to one item or to one named skip:
//!
//! 0. **Group** `(project, mode)`. The project is the run's `args.project`,
//!    else the longest `--fallback-project` prefix matching the session slug
//!    (then the slugified `args.source`); without one the record skips as
//!    `no-project`. The mode is the label's mode segment, else `args.mode`,
//!    else `plan` for `rdm-wf-plan-review`, else the stance the prompt
//!    reconstructs to; without one, `unrecoverable-mode`.
//! 1. **Transcript**: `no-transcript`, `no-prompt` (a user-request relay turn
//!    is never the prompt), `unparseable-finding`, `no-verdict`.
//! 2. **Code mode**: the review's base/head pin (`result.source`, else
//!    `args.base`/`args.expectedHead`; `no-source-pin`); the review, from
//!    `rdm review list --on change/<head> --format json --project <p>` with
//!    the same base (`review-unavailable` on a failing command, `no-review`
//!    without a candidate); the repository, `args.source` when it is a git
//!    checkout, else for a `<parent>/<repo>__worktrees/<item>` worktree the
//!    main checkout `<parent>/<repo>` (`no-repository`); the head, present in
//!    it (`head-unavailable`); and the excerpt, exactly the cited lines of
//!    `git show <head>:<path>` (`no-excerpt-path`, `excerpt-unavailable`,
//!    `no-excerpt-anchor`).
//! 3. **Plan mode**: the document ref, the first token of the reconstructed
//!    target (`plan/<slug>`, `roadmap/<slug>`, `task/<slug>` or
//!    `phase/<roadmap>/<stem>`; `no-document-ref`); the review, from
//!    `rdm review list --on <ref>` (`review-unavailable`, `no-review`); its
//!    `created_commit`, the plan-repo commit it graded (`no-review-commit`);
//!    and the document text, the `body` of
//!    `rdm <kind> show <ref> --at <commit> --format json --project <p>`
//!    (`document-unavailable`).
//! 4. **Disposition**: `null` for a refuted finding; otherwise the review
//!    comment carrying `finding-id: <id>` in
//!    `rdm review show <id> --format json --project <p>` (`addressed` with its
//!    applied commit, `wont-fix`, `open`, or `unpersisted` when no comment
//!    carries it); a failing command skips as `review-unavailable`.
//!
//! The skip reasons are [`SKIP_REASONS`]. The header counts records, items,
//! verdicts, `inScope`, dispositions and skips per `(project, mode)` group
//! and in total, with `items + Σ skips == refuteRecords` in each.
//!
//! Findings and rationales are emitted verbatim (a replay feeds them back to
//! the refuter), so items may carry local paths: the corpus is a local
//! artifact, written wherever `--out` names, and never committed. Output is
//! deterministic: no clock (the window comes from the runs' own start
//! times), no archive path, fixed key order, so re-mining the same archive,
//! or the projects root it was archived from, is byte-identical.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::Value;

use super::miner::{
    INSTRUMENT, RefuteWalk, RefuterRecord, SessionWalk, read_refuter_record, select_refute_records,
};
use super::prompt::{reconstruct_refute_inputs, unframe};
use crate::measure::jsjson::{JsValue, js_str_cmp, obj};
use crate::measure::sidecar::{AgentRecord, SlugFilter, read_text, slugify, transcript_path_for};

/// The workflows whose refuters are walked: code-mode review and plan review.
pub const PRECISION_WORKFLOWS: [&str; 2] = ["rdm-wf-review-refute-fix", "rdm-wf-plan-review"];

/// The workflow whose refuters are plan-mode unless their label says
/// otherwise.
pub const PLAN_REVIEW_WORKFLOW: &str = "rdm-wf-plan-review";

/// The header's `corpus` value.
pub const CORPUS: &str = "refuter-precision";

/// The header's `schemaVersion`.
pub const SCHEMA_VERSION: f64 = 2.0;

/// The disposition labels the header tallies, in order (`none`: refuted).
pub const DISPOSITIONS: [&str; 5] = ["addressed", "wont-fix", "open", "unpersisted", "none"];

/// Every reason a refute record can be skipped for, in pipeline order.
pub const SKIP_REASONS: [&str; 17] = [
    "no-project",
    "unrecoverable-mode",
    "no-transcript",
    "no-prompt",
    "unparseable-finding",
    "no-verdict",
    "no-source-pin",
    "review-unavailable",
    "no-review",
    "no-repository",
    "head-unavailable",
    "no-excerpt-path",
    "excerpt-unavailable",
    "no-excerpt-anchor",
    "no-document-ref",
    "no-review-commit",
    "document-unavailable",
];

/// Mining options.
#[derive(Debug, Clone, Default)]
pub struct PrecisionOptions {
    /// The archive root (laid out like `~/.claude/projects`).
    pub root: PathBuf,
    /// Project-slug include prefixes (empty: every slug).
    pub include: Vec<String>,
    /// Project-slug exclude prefixes, also matched against each run's
    /// slugified `args.source`.
    pub exclude: Vec<String>,
    /// `(slug prefix, project)` for runs that record no project.
    pub fallback_projects: Vec<(String, String)>,
    /// Ignore runs starting after this instant.
    pub until: Option<String>,
    /// The `rdm` executable reviews and documents are read through.
    pub rdm_bin: PathBuf,
}

/// Parses `--fallback-project SLUG_PREFIX=PROJECT` values.
///
/// # Errors
///
/// When a value is not `PREFIX=PROJECT` with both parts non-empty, or a
/// prefix is given twice.
pub fn parse_fallback_projects(values: &[String]) -> Result<Vec<(String, String)>, String> {
    let mut out: Vec<(String, String)> = Vec::new();
    for v in values {
        let (prefix, project) = v
            .split_once('=')
            .filter(|(p, q)| !p.is_empty() && !q.is_empty())
            .ok_or_else(|| {
                format!("--fallback-project must be SLUG_PREFIX=PROJECT, got \"{v}\"")
            })?;
        if out.iter().any(|(p, _)| p == prefix) {
            return Err(format!(
                "--fallback-project prefix \"{prefix}\" is given more than once"
            ));
        }
        out.push((prefix.to_owned(), project.to_owned()));
    }
    Ok(out)
}

/// One header group: `(project, mode)`, either possibly unresolved.
pub type GroupKey = (Option<String>, Option<String>);

/// A group's record count and skips (its items are counted from the items).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GroupCounts {
    /// Refute records assigned to the group.
    pub refute_records: usize,
    /// Skip reason → count.
    pub skips: BTreeMap<String, usize>,
}

/// The mining result.
#[derive(Debug, Clone, PartialEq)]
pub struct PrecisionResult {
    /// Refute records walked (after the slug, source, workflow and `--until`
    /// filters).
    pub refute_records: usize,
    /// Per-group records and skips.
    pub groups: BTreeMap<GroupKey, GroupCounts>,
    /// Earliest start time (epoch ms) of a run carrying a refute record.
    pub window_from: Option<f64>,
    /// Latest such start time.
    pub window_to: Option<f64>,
    /// The `--until` bound, as given.
    pub until: Option<String>,
    /// The include prefixes, as given.
    pub include: Vec<String>,
    /// The exclude prefixes, as given.
    pub exclude: Vec<String>,
    /// The items, in stable order.
    pub items: Vec<JsValue>,
}

/// Runs `rdm <args> --project <project>` (stdin null) and parses its JSON:
/// `Ok(None)` when it exits non-zero or prints no JSON.
///
/// # Errors
///
/// When the executable cannot be started.
fn rdm_json(bin: &Path, project: &str, args: &[&str]) -> Result<Option<Value>, String> {
    let out = Command::new(bin)
        .args(args)
        .args(["--project", project])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("cannot run {}: {e}", bin.display()))?;
    if !out.status.success() {
        return Ok(None);
    }
    Ok(serde_json::from_slice(&out.stdout).ok())
}

/// `git -C <dir> <args>`, quietly: stdout when it succeeds.
fn git(dir: &Path, args: &[&str]) -> Option<Vec<u8>> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    out.status.success().then_some(out.stdout)
}

fn is_git_checkout(dir: &Path) -> bool {
    dir.is_dir() && git(dir, &["rev-parse", "--git-dir"]).is_some()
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

/// Whole lines `first ..= last` of `blob` (1-based), byte-for-byte as in
/// the blob. `None` when the range is empty, starts at 0 or runs past the
/// end.
pub fn excerpt_lines(blob: &str, first: usize, last: usize) -> Option<String> {
    let lines: Vec<&str> = blob.split_inclusive('\n').collect();
    if first == 0 || first > last || last > lines.len() {
        return None;
    }
    Some(lines[first - 1..last].concat())
}

fn line_number(v: Option<&JsValue>) -> Option<usize> {
    let n = v?.as_f64()?;
    // Line numbers are small positive integers.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    (n.is_finite() && n >= 1.0 && n.fract() == 0.0).then_some(n as usize)
}

/// The cited line range of `finding` in `blob`: `start_line..=end_line`
/// when it lies inside the blob, else the quote's span.
fn cited_range(blob: &str, finding: &JsValue) -> Option<(usize, usize)> {
    let by_lines = line_number(finding.get("start_line")).and_then(|start| {
        let end = line_number(finding.get("end_line")).unwrap_or(start);
        excerpt_lines(blob, start, end).map(|_| (start, end))
    });
    by_lines.or_else(|| {
        let quote = finding.get("quote").and_then(JsValue::as_str)?;
        quote_lines(blob, quote)
    })
}

/// A finding's path relative to the repository: an absolute path under one
/// of `roots` loses that prefix; anything else is returned as is.
fn repo_relative<'a>(path: &'a str, roots: &[&str]) -> &'a str {
    if !path.starts_with('/') {
        return path;
    }
    roots
        .iter()
        .map(|r| r.trim_end_matches('/'))
        .filter(|r| !r.is_empty())
        .find_map(|r| path.strip_prefix(r).and_then(|p| p.strip_prefix('/')))
        .unwrap_or(path)
}

/// A reviewed rdm document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocumentRef {
    /// `plan/<slug>`.
    Plan(String),
    /// `roadmap/<slug>`.
    Roadmap(String),
    /// `task/<slug>`.
    Task(String),
    /// `phase/<roadmap>/<stem>`.
    Phase {
        /// The roadmap slug.
        roadmap: String,
        /// The phase stem.
        stem: String,
    },
}

impl DocumentRef {
    /// The ref as rdm spells it.
    pub fn as_ref_string(&self) -> String {
        match self {
            Self::Plan(s) => format!("plan/{s}"),
            Self::Roadmap(s) => format!("roadmap/{s}"),
            Self::Task(s) => format!("task/{s}"),
            Self::Phase { roadmap, stem } => format!("phase/{roadmap}/{stem}"),
        }
    }

    /// The `rdm … show` arguments naming it (without `--at`/`--format`).
    fn show_args(&self) -> Vec<&str> {
        match self {
            Self::Plan(s) => vec!["plan", "show", s],
            Self::Roadmap(s) => vec!["roadmap", "show", s],
            Self::Task(s) => vec!["task", "show", s],
            Self::Phase { roadmap, stem } => vec!["phase", "show", stem, "--roadmap", roadmap],
        }
    }
}

/// Parses the first whitespace-delimited token of a refuter target as a
/// document ref; anything else (`change/…`, free text) is `None`.
pub fn parse_document_ref(target: &str) -> Option<DocumentRef> {
    let token = target.split_whitespace().next()?;
    let parts: Vec<&str> = token.split('/').collect();
    if parts.iter().any(|p| p.is_empty()) {
        return None;
    }
    match parts.as_slice() {
        ["plan", s] => Some(DocumentRef::Plan((*s).to_owned())),
        ["roadmap", s] => Some(DocumentRef::Roadmap((*s).to_owned())),
        ["task", s] => Some(DocumentRef::Task((*s).to_owned())),
        ["phase", r, stem] => Some(DocumentRef::Phase {
            roadmap: (*r).to_owned(),
            stem: (*stem).to_owned(),
        }),
        _ => None,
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
    base: Option<String>,
    created_commit: Option<String>,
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

/// Picks the review for one finding among the candidates on its target.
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
struct RunInfo {
    session_dir: PathBuf,
    project_slug: String,
    workflow: String,
    project: Option<String>,
    mode: Option<String>,
    /// The review pin: `result.source`, else the args.
    base: Option<String>,
    head: Option<String>,
    /// `args.source`, `args.base`, `args.expectedHead` as recorded.
    args_source: Option<String>,
    args_base: Option<String>,
    args_head: Option<String>,
    /// The checkout: `args.source`, else `result.source.path`.
    source: Option<String>,
    effort: Option<String>,
    start: Option<f64>,
}

fn read_run(file: &Path, session_dir: &Path, project_slug: &str, start: Option<f64>) -> RunInfo {
    let data: Value = read_text(file)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or(Value::Null);
    let s = |p: &[&str]| str_at(&data, p).map(str::to_owned);
    RunInfo {
        session_dir: session_dir.to_owned(),
        project_slug: project_slug.to_owned(),
        workflow: s(&["workflowName"]).unwrap_or_default(),
        project: s(&["args", "project"]),
        mode: s(&["args", "mode"]).filter(|m| m == "code" || m == "plan"),
        base: s(&["result", "source", "base"]).or_else(|| s(&["args", "base"])),
        head: s(&["result", "source", "head"]).or_else(|| s(&["args", "expectedHead"])),
        args_source: s(&["args", "source"]),
        args_base: s(&["args", "base"]),
        args_head: s(&["args", "expectedHead"]),
        source: s(&["args", "source"]).or_else(|| s(&["result", "source", "path"])),
        effort: s(&["args", "verifyEffort"]),
        start,
    }
}

/// The project for a run that records none: the longest `--fallback-project`
/// prefix of the session slug, else of the slugified `args.source`.
fn fallback_project(
    fallbacks: &[(String, String)],
    session_slug: &str,
    source: Option<&str>,
) -> Option<String> {
    let longest = |slug: &str| {
        fallbacks
            .iter()
            .filter(|(p, _)| slug.starts_with(p.as_str()))
            .max_by_key(|(p, _)| p.len())
            .map(|(_, project)| project.clone())
    };
    longest(session_slug).or_else(|| source.and_then(|s| longest(&slugify(s))))
}

/// The label's mode segment (`refute:code:x` → `code`).
fn label_mode(label: &str) -> Option<&str> {
    label
        .split(':')
        .nth(1)
        .filter(|m| *m == "code" || *m == "plan")
}

/// Per-project lookups, memoised (a failed lookup is memoised too).
struct Lookups<'o> {
    opts: &'o PrecisionOptions,
    reviews: BTreeMap<(String, String), Option<Vec<ReviewSummary>>>,
    shown: BTreeMap<(String, String), Option<Value>>,
    documents: BTreeMap<(String, String, String), Option<String>>,
    repos: BTreeMap<String, Option<PathBuf>>,
    commits: BTreeMap<(PathBuf, String), bool>,
    blobs: BTreeMap<(PathBuf, String, String), Option<String>>,
}

impl<'o> Lookups<'o> {
    fn new(opts: &'o PrecisionOptions) -> Self {
        Self {
            opts,
            reviews: BTreeMap::new(),
            shown: BTreeMap::new(),
            documents: BTreeMap::new(),
            repos: BTreeMap::new(),
            commits: BTreeMap::new(),
            blobs: BTreeMap::new(),
        }
    }

    /// The reviews on `on`, or `None` when `review list` failed.
    fn reviews(&mut self, project: &str, on: &str) -> Result<Option<Vec<ReviewSummary>>, String> {
        let key = (project.to_owned(), on.to_owned());
        if !self.reviews.contains_key(&key) {
            let list = rdm_json(
                &self.opts.rdm_bin,
                project,
                &["review", "list", "--on", on, "--format", "json"],
            )?;
            let found = list.and_then(|l| {
                Some(
                    l.as_array()?
                        .iter()
                        .filter_map(|r| {
                            Some(ReviewSummary {
                                id: str_at(r, &["id"])?.to_owned(),
                                created: str_at(r, &["created"])
                                    .and_then(crate::measure::jsdate::parse),
                                base: str_at(r, &["target", "base"]).map(str::to_owned),
                                created_commit: str_at(r, &["created_commit"]).map(str::to_owned),
                                finding_ids: finding_ids(r),
                            })
                        })
                        .collect(),
                )
            });
            self.reviews.insert(key.clone(), found);
        }
        Ok(self.reviews.get(&key).cloned().flatten())
    }

    /// `review show <id>`, or `None` when it failed.
    fn show(&mut self, project: &str, id: &str) -> Result<Option<&Value>, String> {
        let key = (project.to_owned(), id.to_owned());
        if !self.shown.contains_key(&key) {
            let review = rdm_json(
                &self.opts.rdm_bin,
                project,
                &["review", "show", id, "--format", "json"],
            )?;
            self.shown.insert(key.clone(), review);
        }
        Ok(self.shown.get(&key).and_then(Option::as_ref))
    }

    /// The document's `body` at `commit`, or `None`.
    fn document(
        &mut self,
        project: &str,
        doc: &DocumentRef,
        commit: &str,
    ) -> Result<Option<String>, String> {
        let key = (project.to_owned(), doc.as_ref_string(), commit.to_owned());
        if !self.documents.contains_key(&key) {
            let mut args = doc.show_args();
            args.extend(["--at", commit, "--format", "json"]);
            let shown = rdm_json(&self.opts.rdm_bin, project, &args)?;
            let body = shown.and_then(|v| v.get("body")?.as_str().map(str::to_owned));
            self.documents.insert(key.clone(), body);
        }
        Ok(self.documents.get(&key).cloned().flatten())
    }

    /// The git checkout for a recorded source: itself, else the main
    /// checkout of a `<parent>/<repo>__worktrees/<item>` worktree.
    fn repository(&mut self, source: &str) -> Option<PathBuf> {
        self.repos
            .entry(source.to_owned())
            .or_insert_with(|| {
                let path = Path::new(source);
                if is_git_checkout(path) {
                    return Some(path.to_owned());
                }
                let parent = path.parent()?;
                let repo = parent.file_name()?.to_str()?.strip_suffix("__worktrees")?;
                let main = parent.parent()?.join(repo);
                is_git_checkout(&main).then_some(main)
            })
            .clone()
    }

    fn has_commit(&mut self, repo: &Path, head: &str) -> bool {
        *self
            .commits
            .entry((repo.to_owned(), head.to_owned()))
            .or_insert_with(|| {
                git(repo, &["cat-file", "-e", &format!("{head}^{{commit}}")]).is_some()
            })
    }

    fn blob(&mut self, repo: &Path, head: &str, path: &str) -> Option<String> {
        self.blobs
            .entry((repo.to_owned(), head.to_owned(), path.to_owned()))
            .or_insert_with(|| {
                git(repo, &["show", &format!("{head}:{path}")])
                    .and_then(|b| String::from_utf8(b).ok())
            })
            .clone()
    }
}

/// A record's resolution: an item, or the skip reason.
type Resolution = Result<JsValue, &'static str>;

/// The fields a refute record's transcript yields.
struct Recovered {
    item_id: String,
    model: String,
    effort: Option<String>,
    dim: JsValue,
    target: Option<String>,
    finding: JsValue,
    finding_id: String,
    verdict: JsValue,
    refuted: bool,
}

/// A mode's resolution: the review id and the item fields that follow
/// `disposition`, or the skip reason.
type ModeFields = Result<(String, Vec<(&'static str, JsValue)>), &'static str>;

/// The code-mode fields after `disposition`, and the review id.
fn code_fields(
    lookups: &mut Lookups<'_>,
    project: &str,
    run: &RunInfo,
    rec: &Recovered,
) -> Result<ModeFields, String> {
    let (Some(base), Some(head)) = (run.base.as_deref(), run.head.as_deref()) else {
        return Ok(Err("no-source-pin"));
    };
    let Some(all) = lookups.reviews(project, &format!("change/{head}"))? else {
        return Ok(Err("review-unavailable"));
    };
    let candidates: Vec<ReviewSummary> = all
        .into_iter()
        .filter(|r| r.base.as_deref() == Some(base))
        .collect();
    let Some(review) = pick_review(&candidates, &rec.finding_id, run.start) else {
        return Ok(Err("no-review"));
    };
    let Some(repo) = run.source.as_deref().and_then(|s| lookups.repository(s)) else {
        return Ok(Err("no-repository"));
    };
    if !lookups.has_commit(&repo, head) {
        return Ok(Err("head-unavailable"));
    }
    let Some(path) = rec
        .finding
        .get("path")
        .and_then(JsValue::as_str)
        .filter(|p| !p.is_empty())
    else {
        return Ok(Err("no-excerpt-path"));
    };
    let repo_str = repo.display().to_string();
    let path = repo_relative(path, &[run.source.as_deref().unwrap_or(""), &repo_str]).to_owned();
    let Some(blob) = lookups.blob(&repo, head, &path) else {
        return Ok(Err("excerpt-unavailable"));
    };
    let Some((first, last)) = cited_range(&blob, &rec.finding) else {
        return Ok(Err("no-excerpt-anchor"));
    };
    let Some(text) = excerpt_lines(&blob, first, last) else {
        return Ok(Err("no-excerpt-anchor"));
    };
    Ok(Ok((
        review.id.clone(),
        vec![
            ("repository", repo_str.into()),
            ("base", base.into()),
            ("head", head.into()),
            (
                "excerpt",
                obj([
                    ("path", path.into()),
                    ("startLine", first.into()),
                    ("endLine", last.into()),
                    ("text", text.into()),
                ]),
            ),
        ],
    )))
}

/// The plan-mode fields after `disposition`, and the review id.
fn plan_fields(
    lookups: &mut Lookups<'_>,
    project: &str,
    run: &RunInfo,
    rec: &Recovered,
) -> Result<ModeFields, String> {
    let Some(doc) = rec.target.as_deref().and_then(parse_document_ref) else {
        return Ok(Err("no-document-ref"));
    };
    let doc_ref = doc.as_ref_string();
    let Some(candidates) = lookups.reviews(project, &doc_ref)? else {
        return Ok(Err("review-unavailable"));
    };
    let Some(review) = pick_review(&candidates, &rec.finding_id, run.start) else {
        return Ok(Err("no-review"));
    };
    let Some(commit) = review.created_commit.clone() else {
        return Ok(Err("no-review-commit"));
    };
    let Some(text) = lookups.document(project, &doc, &commit)? else {
        return Ok(Err("document-unavailable"));
    };
    let source = match (run.args_source.as_deref(), run.args_head.as_deref()) {
        (Some(path), Some(head)) => obj([
            ("path", path.into()),
            ("base", run.args_base.clone().into()),
            ("head", head.into()),
        ]),
        _ => JsValue::Null,
    };
    Ok(Ok((
        review.id.clone(),
        vec![
            (
                "document",
                obj([
                    ("ref", doc_ref.into()),
                    ("commit", commit.into()),
                    ("text", text.into()),
                ]),
            ),
            ("source", source),
        ],
    )))
}

/// Resolves one refute record to its group and its item or skip reason.
fn resolve(
    lookups: &mut Lookups<'_>,
    r: &AgentRecord,
    run: &RunInfo,
) -> Result<(GroupKey, Resolution), String> {
    let mode0 = label_mode(&r.label)
        .map(str::to_owned)
        .or_else(|| run.mode.clone())
        .or_else(|| (run.workflow == PLAN_REVIEW_WORKFLOW).then(|| "plan".to_owned()));
    let project = run.project.clone().or_else(|| {
        fallback_project(
            &lookups.opts.fallback_projects,
            &run.project_slug,
            run.args_source.as_deref(),
        )
    });
    let Some(project) = project else {
        return Ok(((None, mode0), Err("no-project")));
    };
    let skip = |mode: Option<String>, reason: &'static str| (Some(project.clone()), mode, reason);
    let found = r
        .agent_id
        .as_deref()
        .map_or(RefuterRecord::Skipped("no-transcript"), |agent_id| {
            read_refuter_record(&transcript_path_for(&run.session_dir, &r.run_id, agent_id))
        });
    let (prompt, verdict, in_scope) = match found {
        RefuterRecord::Found {
            prompt,
            verdict,
            in_scope,
        } => (prompt, verdict, in_scope),
        RefuterRecord::Skipped(reason) => {
            let (p, m, reason) = skip(mode0, reason);
            return Ok(((p, m), Err(reason)));
        }
    };
    let inputs = reconstruct_refute_inputs(&unframe(&prompt));
    let Some(mode) = mode0.or_else(|| inputs.mode.map(str::to_owned)) else {
        let (p, m, reason) = skip(None, "unrecoverable-mode");
        return Ok(((p, m), Err(reason)));
    };
    let key: GroupKey = (Some(project.clone()), Some(mode.clone()));
    let Some(finding) = inputs.finding else {
        return Ok((key, Err("unparseable-finding")));
    };
    let Some(verdict) = verdict else {
        return Ok((key, Err("no-verdict")));
    };
    let refuted = verdict.get("refuted").and_then(JsValue::as_bool) == Some(true);
    let rec = Recovered {
        item_id: format!(
            "{}/{}",
            r.run_id,
            r.agent_id.as_deref().unwrap_or("undefined")
        ),
        model: r.model.clone(),
        effort: run.effort.clone(),
        dim: inputs
            .dim_key
            .map_or(JsValue::Null, |k| obj([("key", JsValue::String(k))])),
        target: inputs.target,
        finding_id: finding
            .get("id")
            .map(JsValue::js_string)
            .unwrap_or_default(),
        finding,
        verdict: obj([
            ("refuted", refuted.into()),
            ("inScope", in_scope.into()),
            (
                "confidence",
                verdict.get("confidence").cloned().unwrap_or(JsValue::Null),
            ),
            (
                "rationale",
                verdict.get("rationale").cloned().unwrap_or(JsValue::Null),
            ),
        ]),
        refuted,
    };
    let fields = if mode == "code" {
        code_fields(lookups, &project, run, &rec)?
    } else {
        plan_fields(lookups, &project, run, &rec)?
    };
    let (review_id, tail) = match fields {
        Ok(f) => f,
        Err(reason) => return Ok((key, Err(reason))),
    };
    let disposition = if rec.refuted {
        JsValue::Null
    } else {
        match lookups.show(&project, &review_id)? {
            Some(review) => disposition(review, &rec.finding_id),
            None => return Ok((key, Err("review-unavailable"))),
        }
    };
    let mut fields: Vec<(&str, JsValue)> = vec![
        ("id", rec.item_id.into()),
        ("project", project.clone().into()),
        ("mode", mode.into()),
        ("reviewId", review_id.into()),
        (
            "refuter",
            obj([("model", rec.model.into()), ("effort", rec.effort.into())]),
        ),
        ("dim", rec.dim),
        ("target", rec.target.into()),
        ("finding", rec.finding),
        ("verdict", rec.verdict),
        ("disposition", disposition),
    ];
    fields.extend(tail);
    Ok((key, Ok(obj(fields))))
}

/// Mines the precision corpus.
///
/// # Errors
///
/// When the root or a kept project directory cannot be read, `until` is not
/// a date, or the `rdm` executable cannot be started.
pub fn mine(opts: &PrecisionOptions) -> Result<PrecisionResult, String> {
    let until = opts.until.clone().filter(|u| !u.is_empty());
    let filter = SlugFilter {
        include: opts.include.clone(),
        exclude: opts.exclude.clone(),
    };
    let RefuteWalk { runs, records, .. } = select_refute_records(
        &opts.root,
        &PRECISION_WORKFLOWS,
        &filter,
        until.as_deref(),
        SessionWalk::Strict,
    )?;
    let run_info: BTreeMap<String, RunInfo> = runs
        .iter()
        .map(|rf| {
            (
                rf.run_key(),
                read_run(
                    &rf.run.file_path,
                    &rf.session_dir,
                    &rf.project_slug,
                    rf.run.start_time_ms,
                ),
            )
        })
        .collect();

    let mut lookups = Lookups::new(opts);
    let mut groups: BTreeMap<GroupKey, GroupCounts> = BTreeMap::new();
    let mut items = Vec::new();
    let (mut window_from, mut window_to): (Option<f64>, Option<f64>) = (None, None);
    for r in &records {
        let Some(run) = run_info.get(&r.run_key()) else {
            continue;
        };
        if let Some(t) = run.start {
            window_from = Some(window_from.map_or(t, |f| f.min(t)));
            window_to = Some(window_to.map_or(t, |x| x.max(t)));
        }
        let (key, resolution) = resolve(&mut lookups, r, run)?;
        let group = groups.entry(key).or_default();
        group.refute_records += 1;
        match resolution {
            Ok(item) => items.push(item),
            Err(reason) => *group.skips.entry(reason.to_owned()).or_insert(0) += 1,
        }
    }
    Ok(PrecisionResult {
        refute_records: records.len(),
        groups,
        window_from,
        window_to,
        until,
        include: opts.include.clone(),
        exclude: opts.exclude.clone(),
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

fn item_str<'a>(item: &'a JsValue, key: &str) -> Option<&'a str> {
    item.get(key).and_then(JsValue::as_str)
}

fn disposition_key(item: &JsValue) -> &str {
    item.get("disposition")
        .and_then(|d| d.get("status"))
        .and_then(JsValue::as_str)
        .unwrap_or("none")
}

fn verdict_field(item: &JsValue, key: &str) -> Option<bool> {
    item.get("verdict")
        .and_then(|v| v.get(key))
        .and_then(JsValue::as_bool)
}

/// The `G` counts object for `records` refute records, `items` and `skips`.
fn counts(
    records: usize,
    items: &[&JsValue],
    skips: &BTreeMap<String, usize>,
) -> Vec<(String, JsValue)> {
    let count = |f: &dyn Fn(&JsValue) -> bool| items.iter().filter(|i| f(i)).count();
    let refuted = count(&|i| verdict_field(i, "refuted") == Some(true));
    vec![
        ("refuteRecords".to_owned(), records.into()),
        ("items".to_owned(), items.len().into()),
        (
            "byVerdict".to_owned(),
            obj([
                ("survived", (items.len() - refuted).into()),
                ("refuted", refuted.into()),
            ]),
        ),
        (
            "byInScope".to_owned(),
            obj([
                (
                    "true",
                    count(&|i| verdict_field(i, "inScope") == Some(true)).into(),
                ),
                (
                    "false",
                    count(&|i| verdict_field(i, "inScope") == Some(false)).into(),
                ),
                (
                    "unknown",
                    count(&|i| verdict_field(i, "inScope").is_none()).into(),
                ),
            ]),
        ),
        (
            "byDisposition".to_owned(),
            obj(DISPOSITIONS
                .iter()
                .map(|d| (*d, count(&|i| disposition_key(i) == *d).into()))),
        ),
        (
            "skips".to_owned(),
            obj(skips.iter().map(|(k, v)| (k.clone(), (*v).into()))),
        ),
    ]
}

/// Orders optional group-key parts: `null` first, then JS string order.
fn cmp_opt(a: Option<&String>, b: Option<&String>) -> std::cmp::Ordering {
    match (a, b) {
        (None, None) => std::cmp::Ordering::Equal,
        (None, Some(_)) => std::cmp::Ordering::Less,
        (Some(_), None) => std::cmp::Ordering::Greater,
        (Some(a), Some(b)) => js_str_cmp(a, b),
    }
}

/// The header object.
pub fn header(result: &PrecisionResult) -> JsValue {
    let mut keys: Vec<&GroupKey> = result.groups.keys().collect();
    keys.sort_by(|a, b| {
        cmp_opt(a.0.as_ref(), b.0.as_ref()).then_with(|| cmp_opt(a.1.as_ref(), b.1.as_ref()))
    });
    let groups: Vec<JsValue> = keys
        .into_iter()
        .map(|key| {
            let g = &result.groups[key];
            let items: Vec<&JsValue> = result
                .items
                .iter()
                .filter(|i| {
                    item_str(i, "project") == key.0.as_deref()
                        && item_str(i, "mode") == key.1.as_deref()
                })
                .collect();
            let mut fields = vec![
                ("project".to_owned(), key.0.clone().into()),
                ("mode".to_owned(), key.1.clone().into()),
            ];
            fields.extend(counts(g.refute_records, &items, &g.skips));
            obj(fields)
        })
        .collect();
    let mut total_skips: BTreeMap<String, usize> = BTreeMap::new();
    for g in result.groups.values() {
        for (k, v) in &g.skips {
            *total_skips.entry(k.clone()).or_insert(0) += v;
        }
    }
    let all: Vec<&JsValue> = result.items.iter().collect();
    let strings = |v: &[String]| JsValue::Array(v.iter().map(|s| s.as_str().into()).collect());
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
                "projectSlugs",
                obj([
                    ("include", strings(&result.include)),
                    ("exclude", strings(&result.exclude)),
                ]),
            ),
            (
                "counts",
                obj([
                    (
                        "totals",
                        obj(counts(result.refute_records, &all, &total_skips)),
                    ),
                    ("groups", JsValue::Array(groups)),
                ]),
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

/// The stderr accounting line: items of records per mode, then the skips.
pub fn summary_line(result: &PrecisionResult) -> String {
    let mut per_mode: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    for ((_, mode), g) in &result.groups {
        per_mode
            .entry(mode.as_deref().unwrap_or("unknown-mode"))
            .or_default()
            .1 += g.refute_records;
    }
    for i in &result.items {
        per_mode
            .entry(item_str(i, "mode").unwrap_or("unknown-mode"))
            .or_default()
            .0 += 1;
    }
    let modes = per_mode
        .iter()
        .map(|(m, (items, records))| format!("{m} {items}/{records}"))
        .collect::<Vec<_>>()
        .join(", ");
    let mut skips: BTreeMap<&str, usize> = BTreeMap::new();
    for g in result.groups.values() {
        for (k, v) in &g.skips {
            *skips.entry(k.as_str()).or_insert(0) += v;
        }
    }
    let joined = skips
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join(" ");
    format!(
        "mine-refuter-corpus --corpus precision: {} item(s) of {} refute record(s){}{}",
        result.items.len(),
        result.refute_records,
        if modes.is_empty() {
            String::new()
        } else {
            format!(" ({modes})")
        },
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
    fn excerpt_lines_is_exactly_the_cited_range() {
        let blob = "a\nb\nc\n";
        assert_eq!(excerpt_lines(blob, 2, 2).as_deref(), Some("b\n"));
        assert_eq!(excerpt_lines(blob, 1, 3).as_deref(), Some(blob));
        assert_eq!(excerpt_lines(blob, 3, 4), None, "past the end");
        assert_eq!(excerpt_lines(blob, 9, 9), None);
        assert_eq!(excerpt_lines(blob, 0, 1), None);
        assert_eq!(excerpt_lines(blob, 3, 2), None);
        assert_eq!(
            excerpt_lines("x\ny", 2, 2).as_deref(),
            Some("y"),
            "no final newline"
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
    fn parse_document_ref_accepts_the_four_document_kinds_only() {
        assert_eq!(
            parse_document_ref("plan/p-1\n  VERIFY THE PINNED CHECKOUT"),
            Some(DocumentRef::Plan("p-1".to_owned()))
        );
        assert_eq!(
            parse_document_ref("roadmap/r"),
            Some(DocumentRef::Roadmap("r".to_owned()))
        );
        assert_eq!(
            parse_document_ref("task/t extra"),
            Some(DocumentRef::Task("t".to_owned()))
        );
        let phase = parse_document_ref("phase/r/phase-1-x");
        assert_eq!(
            phase,
            Some(DocumentRef::Phase {
                roadmap: "r".to_owned(),
                stem: "phase-1-x".to_owned()
            })
        );
        assert_eq!(
            phase.map(|p| p.as_ref_string()).as_deref(),
            Some("phase/r/phase-1-x")
        );
        for bad in [
            "change/abc",
            "plan/",
            "plan/a/b",
            "phase/r",
            "task//x",
            "garbage",
            "",
            "(the target described in your working directory)",
        ] {
            assert_eq!(parse_document_ref(bad), None, "{bad}");
        }
    }

    #[test]
    fn fallback_projects_parse_and_match_the_longest_prefix() {
        let parsed =
            parse_fallback_projects(&["-a=x".to_owned(), "-a-b=y".to_owned()]).unwrap_or_default();
        assert_eq!(
            fallback_project(&parsed, "-a-b-c", None).as_deref(),
            Some("y")
        );
        assert_eq!(
            fallback_project(&parsed, "-a-c", None).as_deref(),
            Some("x")
        );
        assert_eq!(
            fallback_project(&parsed, "-z", Some("/a/b/q")).as_deref(),
            Some("y"),
            "then the slugified source"
        );
        assert_eq!(fallback_project(&parsed, "-z", None), None);
        assert!(parse_fallback_projects(&["-a=x".to_owned(), "-a=y".to_owned()]).is_err());
        assert!(parse_fallback_projects(&["-a".to_owned()]).is_err());
        assert!(parse_fallback_projects(&["=x".to_owned()]).is_err());
    }

    #[test]
    fn pick_review_prefers_the_one_carrying_the_finding_then_the_earliest_after_start() {
        let r = |id: &str, created: f64, ids: &[&str]| ReviewSummary {
            id: id.to_owned(),
            created: Some(created),
            base: None,
            created_commit: None,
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
