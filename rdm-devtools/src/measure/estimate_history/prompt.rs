//! What an estimator is asked for each item, built by the estimator module's
//! own functions, never copied.
//!
//! [`NodeEstimatorPrompt`] imports an estimator module (by default the
//! canonical `.claude/workflows/lib/estimate.mjs`) through the workflow
//! binding. A candidate is a copy of that file with an edited
//! `buildEstimatorPrompt`, and optionally a `buildImplementationEstimatorPrompt`
//! beside it, passed with `--estimator-lib`.
//!
//! [`build_prompts`] refuses a module whose own text names a held-out item.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::corpus::{CorpusItem, PlanRound, item_label};
use super::study::{Place, Split, Study, StudyError};
use super::target::Target;
use crate::measure::checkout_root;
use crate::measure::refuter_agreement::corpus::sha256;
use crate::workflow::{Host, HostConfig, WorkflowError};

/// The canonical estimator source: `<checkout>/.claude/workflows/lib/estimate.mjs`.
#[must_use]
pub fn default_estimator_lib() -> PathBuf {
    checkout_root().join(".claude/workflows/lib/estimate.mjs")
}

/// The export that builds the prompt from an item's body.
const FROM_BODY: &str = "buildEstimatorPrompt";
/// The export, if the module has it, that builds the implementation target's
/// prompt from the approved plan and its reviews.
const FROM_PLAN: &str = "buildImplementationEstimatorPrompt";

/// Builds an estimator's prompts.
pub trait EstimatorPrompt {
    /// The prompt for an item's body.
    ///
    /// # Errors
    ///
    /// When the estimator module throws, returns no string, or cannot be
    /// reached.
    fn body_prompt(&mut self, body: &str) -> Result<String, String>;

    /// The implementation prompt for a plan and its reviews, oldest first;
    /// `None` when the estimator has no such prompt and reads the body.
    ///
    /// # Errors
    ///
    /// When the estimator module throws, returns no string, or cannot be
    /// reached.
    fn plan_prompt(&mut self, plan: &str, reviews: &[PlanRound]) -> Result<Option<String>, String>;
}

/// [`EstimatorPrompt`] over a real estimator module, executed by Node.
pub struct NodeEstimatorPrompt {
    host: Host,
    from_body: Value,
    from_plan: Option<Value>,
    lib: PathBuf,
}

impl std::fmt::Debug for NodeEstimatorPrompt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NodeEstimatorPrompt")
            .field("lib", &self.lib)
            .finish_non_exhaustive()
    }
}

impl NodeEstimatorPrompt {
    /// Starts a host and imports `lib`'s prompt builders.
    ///
    /// # Errors
    ///
    /// When `lib` does not exist or cannot be imported, when Node cannot be
    /// started, or when the module's exports cannot be read or lack
    /// `buildEstimatorPrompt`.
    pub fn start(lib: &Path, timeout: Duration) -> Result<Self, String> {
        if !lib.is_file() {
            return Err(format!(
                "the estimator source {} does not exist; pass --estimator-lib <path to estimate.mjs>",
                lib.display()
            ));
        }
        let mut host = Host::start(&HostConfig::new().timeout(timeout))
            .map_err(|e| format!("could not start the estimator host: {e}"))?;
        let module = host
            .import(lib)
            .map_err(|e| format!("importing {} failed: {e}", lib.display()))?;
        let from_body = host
            .export(&module, FROM_BODY)
            .map_err(|e| format!("{} has no {FROM_BODY}: {e}", lib.display()))?;
        let from_plan = match host.export(&module, FROM_PLAN) {
            Ok(function) => Some(function),
            Err(WorkflowError::MissingMember(_)) => None,
            Err(e) => return Err(format!("reading {FROM_PLAN} of {}: {e}", lib.display())),
        };
        Ok(Self {
            host,
            from_body,
            from_plan,
            lib: lib.to_owned(),
        })
    }

    fn call(&mut self, name: &str, function: &Value, argument: Value) -> Result<String, String> {
        let v = self
            .host
            .call(function, vec![argument])
            .map_err(|e| format!("{name} in {} failed: {e}", self.lib.display()))?;
        v.as_str()
            .map(str::to_owned)
            .ok_or_else(|| format!("{name} returned a non-string: {v}"))
    }

    /// Ends the host.
    ///
    /// # Errors
    ///
    /// When the runtime did not exit cleanly.
    pub fn shutdown(self) -> Result<(), String> {
        self.host
            .shutdown()
            .map_err(|e| format!("the estimator host did not shut down cleanly: {e}"))
    }
}

impl EstimatorPrompt for NodeEstimatorPrompt {
    fn body_prompt(&mut self, body: &str) -> Result<String, String> {
        let function = self.from_body.clone();
        self.call(FROM_BODY, &function, body.into())
    }

    fn plan_prompt(&mut self, plan: &str, reviews: &[PlanRound]) -> Result<Option<String>, String> {
        let Some(function) = self.from_plan.clone() else {
            return Ok(None);
        };
        let reviews: Vec<Value> = reviews
            .iter()
            .map(|r| json!({"verdict": r.verdict, "summary": r.summary, "comments": r.comments}))
            .collect();
        self.call(
            FROM_PLAN,
            &function,
            json!({"plan": plan, "reviews": reviews}),
        )
        .map(Some)
    }
}

/// What a prompt was built from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Input {
    /// The item's body as it was before its dispatch.
    Body,
    /// The approved plan and its reviews.
    Plan,
}

/// One prompt to rate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptRecord {
    /// The corpus item's project.
    pub project: String,
    /// The corpus item id.
    pub id: String,
    /// The targets its rating is for.
    pub targets: Vec<Target>,
    /// What it was built from.
    pub input: Input,
    /// The full prompt.
    pub prompt: String,
    /// sha256 of [`prompt`](Self::prompt).
    pub prompt_sha256: String,
    /// sha256 of the estimator module the prompt was built with.
    pub estimator_lib_sha256: String,
}

/// The items one target got prompts for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetPrompts {
    /// How many.
    pub items: usize,
    /// What its prompts were built from.
    pub input: Input,
}

/// The items that got no prompt, by reason.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Skipped {
    /// Of a tuning project, in the split not asked for.
    pub other_split: usize,
    /// Of a held-out project, on dev.
    pub held_out_project: usize,
    /// Of a project the study does not use.
    pub left_out_project: usize,
    /// In the split, but not eligible for any target asked for.
    pub not_eligible: usize,
}

/// How many names of held-out items the prompt's own text was searched for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LeakSearch {
    /// Held-out items.
    pub items: usize,
    /// Of those, the ones whose stem, less its `phase-N-`, has no hyphen. It
    /// was not searched for, being an ordinary word.
    pub stems_not_searched: usize,
    /// Of those, the ones with a title of one word, which was not searched
    /// for either.
    pub titles_not_searched: usize,
}

/// The JSON summary printed beside the prompts: counts only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptSummary {
    /// The prompts.
    pub prompts: usize,
    /// What each target got.
    pub targets: BTreeMap<Target, TargetPrompts>,
    /// What got none.
    pub skipped: Skipped,
    /// The search for held-out items.
    pub leak_search: LeakSearch,
}

/// The prompts of one split, and their summary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prompts {
    /// One per item and distinct prompt, in corpus order.
    pub records: Vec<PromptRecord>,
    /// The counts.
    pub summary: PromptSummary,
}

/// One line of text, in lower case.
fn flat(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Whether `word` stands in `text` with no letter or digit against it.
fn has_word(text: &str, word: &str) -> bool {
    let part_of_word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    text.match_indices(word).any(|(at, _)| {
        !part_of_word(text[..at].chars().next_back())
            && !part_of_word(text[at + word.len()..].chars().next())
    })
}

/// `phase-3-count-the-crates` without its `phase-3-`.
fn without_number(stem: &str) -> &str {
    stem.strip_prefix("phase-")
        .and_then(|rest| rest.split_once('-'))
        .filter(|(number, _)| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
        .map_or(stem, |(_, slug)| slug)
}

/// Searches `templates`, the prompts without an item in them, for the names of
/// the held-out items.
// docs/estimator-history-eval.md#a-prompt-that-names-a-held-out-item: what is
// searched for, and the ordinary words that are only counted.
fn search_for_leaks(study: &Study, templates: &[String]) -> Result<LeakSearch, StudyError> {
    let templates: Vec<String> = templates.iter().map(|t| flat(t)).collect();
    let mut search = LeakSearch::default();
    let held_out = |i: &&CorpusItem| Split::Heldout.holds(study.place(i));
    for item in study.items.iter().filter(held_out) {
        search.items += 1;
        let stem = item.id.rsplit('/').next().unwrap_or(&item.id);
        let slug = without_number(stem);
        let title = flat(&item.title);
        let mut found = None;
        for name in [stem, slug] {
            if name.contains('-') && templates.iter().any(|t| has_word(t, &flat(name))) {
                found = Some(name.to_owned());
            }
        }
        search.stems_not_searched += usize::from(!slug.contains('-'));
        if title.contains(' ') {
            if templates.iter().any(|t| t.contains(&title)) {
                found = Some(item.title.clone());
            }
        } else {
            search.titles_not_searched += 1;
        }
        if let Some(name) = found {
            return Err(StudyError::NamesHeldOutItem {
                item: item_label(&item.project, &item.id),
                name,
            });
        }
    }
    Ok(search)
}

/// Builds the prompts of the items of `split` that are eligible for one of
/// `targets`, in corpus order.
///
/// # Errors
///
/// [`StudyError::Estimator`] when the estimator fails, and
/// [`StudyError::NamesHeldOutItem`] when its own text names a held-out item,
/// whichever split is built.
pub fn build_prompts(
    study: &Study,
    split: Split,
    targets: &[Target],
    estimator: &mut dyn EstimatorPrompt,
    estimator_lib_sha256: &str,
) -> Result<Prompts, StudyError> {
    let body_template = estimator.body_prompt("").map_err(StudyError::Estimator)?;
    let plan_template = estimator
        .plan_prompt("", &[])
        .map_err(StudyError::Estimator)?;
    let plan_input = match plan_template {
        Some(_) => Input::Plan,
        None => Input::Body,
    };
    let templates: Vec<String> = [Some(body_template), plan_template]
        .into_iter()
        .flatten()
        .collect();
    let mut summary = PromptSummary {
        prompts: 0,
        targets: targets
            .iter()
            .map(|&t| {
                let input = match t {
                    Target::Planning => Input::Body,
                    Target::Implementation => plan_input,
                };
                (t, TargetPrompts { items: 0, input })
            })
            .collect(),
        skipped: Skipped::default(),
        leak_search: search_for_leaks(study, &templates)?,
    };
    let mut records: Vec<PromptRecord> = Vec::new();
    for item in &study.items {
        let place = study.place(item);
        if !split.holds(place) {
            match place {
                Place::Dev | Place::HeldOutItem => summary.skipped.other_split += 1,
                Place::HeldOutProject => summary.skipped.held_out_project += 1,
                Place::LeftOut => summary.skipped.left_out_project += 1,
            }
            continue;
        }
        let first = records.len();
        for (&target, counted) in &mut summary.targets {
            if target.burden(item).is_none() {
                continue;
            }
            counted.items += 1;
            let prompt = match (counted.input, &item.plan) {
                (Input::Plan, Some(plan)) => estimator
                    .plan_prompt(&plan.body, &item.plan_rounds)
                    .and_then(|p| p.ok_or_else(|| format!("{FROM_PLAN} is gone"))),
                _ => estimator.body_prompt(&item.pre_dispatch_body),
            }
            .map_err(StudyError::Estimator)?;
            // docs/estimator-history-eval.md#scoring-a-candidate: one prompt
            // for both targets is one line, so that it is rated once.
            if let Some(same) = records[first..].iter_mut().find(|r| r.prompt == prompt) {
                same.targets.push(target);
                continue;
            }
            records.push(PromptRecord {
                project: item.project.clone(),
                id: item.id.clone(),
                targets: vec![target],
                input: counted.input,
                prompt_sha256: sha256(&prompt),
                prompt,
                estimator_lib_sha256: estimator_lib_sha256.to_owned(),
            });
        }
        summary.skipped.not_eligible += usize::from(records.len() == first);
    }
    summary.prompts = records.len();
    Ok(Prompts { records, summary })
}

/// Reads a prompts JSONL file.
///
/// # Errors
///
/// When the file cannot be read or a line is not a prompt record.
pub fn load_prompts(path: &Path) -> Result<Vec<PromptRecord>, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read prompts {}: {e}", path.display()))?;
    text.lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty())
        .map(|(i, l)| {
            serde_json::from_str(l)
                .map_err(|e| format!("prompts line {} is not a prompt record: {e}", i + 1))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_is_found_only_whole() {
        for text in [
            "see count-the-crates.",
            "count-the-crates",
            "phase-9-count-the-crates",
        ] {
            assert!(has_word(text, "count-the-crates"), "{text}");
        }
        for text in [
            "recount-the-crates",
            "count-the-crates2",
            "count the crates",
            "",
        ] {
            assert!(!has_word(text, "count-the-crates"), "{text}");
        }
        assert!(has_word("a-bx a-b", "a-b"), "a later one counts");
    }

    #[test]
    fn a_stem_loses_only_its_phase_number() {
        assert_eq!(without_number("phase-12-count-crates"), "count-crates");
        assert_eq!(without_number("phase-out-crates"), "phase-out-crates");
        assert_eq!(without_number("count-crates"), "count-crates");
    }
}
