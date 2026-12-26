//! `rdm-measure estimate-eval apply-formula`: a fitted formula applied to
//! scores that were made before, as ratings for `estimate-eval score`. It asks
//! nobody.

use std::collections::BTreeMap;

use super::forms::form_with;
use super::formula::Coefficients;
use super::rate::Rating;
use super::scores::{Cache, Figures, Job, Record, jobs};
use super::study::{Split, Study};
use super::target::Target;

/// The rating of an item for one target by a formula.
pub(super) struct FormulaRating<'a> {
    /// The item's project, by its own name.
    pub(super) project: &'a str,
    /// What was scored.
    pub(super) job: &'a Job<'a>,
    /// Which of its scores this is, from 1.
    pub(super) repeat: usize,
    /// The scorer's answer; `None` when it was not asked.
    pub(super) record: Option<&'a Record>,
    /// The level, if there are scores.
    pub(super) level: Option<String>,
    /// The hash of the coefficients file.
    pub(super) coefficients_sha256: &'a str,
    /// Who rated.
    pub(super) rater: &'a str,
}

impl FormulaRating<'_> {
    /// It as a line of a ratings file.
    pub(super) fn line(self) -> Rating {
        let scores = self.record.and_then(|r| r.scores);
        // docs/guides/judge-a-formula.md#what-a-rating-holds: the size is
        // passed on beside the implementation rating, and moves none.
        let size = scores
            .filter(|_| self.job.target == Target::Implementation)
            .map(|s| s.size.nearest());
        let error = match (&self.level, self.record) {
            (Some(_), _) => None,
            (None, None) => Some("it was not scored".to_owned()),
            (None, Some(record)) => record.error.clone(),
        };
        Rating {
            project: self.project.to_owned(),
            id: self.job.item.id.clone(),
            targets: vec![self.job.target],
            prompt_sha256: self.job.prompt_sha256.clone(),
            estimator_lib_sha256: self.coefficients_sha256.to_owned(),
            rater: self.rater.to_owned(),
            repeat: self.repeat,
            difficulty: self.level,
            size,
            size_error: None,
            error,
            models: self.record.map(|r| r.models.clone()).unwrap_or_default(),
            usage: self.record.map(|r| r.usage).unwrap_or_default(),
            cost_usd: self.record.and_then(|r| r.cost_usd),
            seconds: self.record.map(|r| r.seconds).unwrap_or_default(),
            peak_memory_bytes: self.record.and_then(|r| r.peak_memory_bytes),
        }
    }
}

/// What is known of the ratings for one target.
#[derive(Debug, Clone, Copy)]
pub struct TargetApplied {
    /// The items.
    pub items: usize,
    /// The ratings that have no difficulty.
    pub missing: usize,
    /// The figures of the scorer.
    pub figures: Figures,
}

/// The ratings of a split, and what is known of the scoring behind them.
#[derive(Debug)]
pub struct Applied {
    /// One for each item, target and repeat.
    pub ratings: Vec<Rating>,
    /// How often each item was scored: the most that one of them was.
    pub repeats: usize,
    /// The figures of each target.
    pub targets: BTreeMap<Target, TargetApplied>,
}

impl Applied {
    /// The counts, the times and the memory in words. Nothing in it says how
    /// an item was rated.
    #[must_use]
    pub fn summary(&self) -> String {
        let mut out = String::new();
        for (target, applied) in &self.targets {
            let TargetApplied {
                items,
                missing,
                figures,
            } = applied;
            let seconds = figures
                .seconds
                .map_or_else(|| "unknown".to_owned(), |s| format!("{s:.2}"));
            out.push_str(&format!(
                "{target}: {items} items, {} repeat(s), {missing} rating(s) missing, {} answer(s) to a shortened text, {seconds} seconds an item, peak memory {}\n",
                self.repeats,
                figures.shortened,
                figures.peak()
            ));
        }
        out
    }
}

/// Rates the items of `split` with the formula of each target in
/// `coefficients`, over the scores in `cache` that its scorer gave.
/// `coefficients_sha256` is the hash of the coefficients file.
///
/// # Errors
///
/// - when the coefficients were fitted on the answers to other questions than
///   are asked now;
/// - when the cache has no scores of their scorer for any of the items;
/// - as for [`jobs`].
///
/// An item without scores gets a rating without a difficulty.
pub fn apply(
    study: &Study,
    split: Split,
    coefficients: &Coefficients,
    coefficients_sha256: &str,
    cache: &Cache,
) -> Result<Applied, String> {
    let id = &coefficients.scorer;
    let form = form_with(&id.prompt_sha256).ok_or(
        "the coefficients were fitted on the answers to other questions than are asked now; fit them again",
    )?;
    let mut wanted = Vec::new();
    for target in Target::ALL {
        if let Some(formula) = coefficients.targets.get(target.name()) {
            let jobs = jobs(study, split, &[target], form.as_ref(), id.max_input_chars)
                .map_err(|e| e.to_string())?;
            wanted.push((target, formula, jobs));
        }
    }
    // The file may hold other items too, which were scored more often.
    let repeats = cache.repeats(
        &id.definition_sha256,
        wanted.iter().flat_map(|(_, _, jobs)| jobs),
    );
    if repeats == 0 {
        return Err(format!(
            "the scores file has no answer of the scorer {:?} that the coefficients name, by its definition {}, to any of these items",
            id.model, id.definition_sha256
        ));
    }
    let rater = format!("formula over {} {}", id.model, id.definition_sha256);
    let mut applied = Applied {
        ratings: Vec::new(),
        repeats,
        targets: BTreeMap::new(),
    };
    for (target, formula, jobs) in &wanted {
        let mut missing = 0;
        for job in jobs {
            for repeat in 1..=repeats {
                // docs/guides/judge-a-formula.md#what-a-rating-holds: found by
                // the prompt as it was built first, however much of the text
                // the scorer took in the end.
                let record = cache.get(&id.definition_sha256, &job.prompt_sha256, repeat);
                let scores = record.and_then(|r| r.scores);
                missing += usize::from(scores.is_none());
                applied.ratings.push(
                    FormulaRating {
                        project: &job.item.project,
                        job,
                        repeat,
                        record,
                        level: scores.map(|s| formula.level(&s).to_string()),
                        coefficients_sha256,
                        rater: &rater,
                    }
                    .line(),
                );
            }
        }
        let figures = Figures::of(cache, &id.definition_sha256, jobs, repeats);
        let of = TargetApplied {
            items: jobs.len(),
            missing,
            figures,
        };
        applied.targets.insert(*target, of);
    }
    Ok(applied)
}
