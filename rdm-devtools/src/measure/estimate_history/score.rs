//! Pure scoring: the burden composite, Spearman rank correlation, and the
//! score of a file of blind ratings against what happened to the items.
//!
//! Each [`Target`] is scored alone. A stratum is one project in one era, and
//! items are compared only within one: the models and the review pipeline
//! changed between eras, and projects are reviewed differently, so a
//! comparison across them would mostly measure that.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::Serialize;

use super::corpus::{CorpusItem, DIFFICULTIES, Outcome, StageOutcome, item_label};
use super::dispatch_index::DispatchRecord;
use super::rate::{Rating, load_ratings};
use super::stats::{
    Agreement, Aucs, Row, StrataStats, Stratum, agreement, median_rating, score_strata,
};
use super::study::{Place, Split, Study, StudyError};
use super::target::{Target, UNKNOWN_EFFORT, planning_stopped_without_rework};
use crate::measure::refuter_agreement::dispatch::EFFORTS;

/// The rework/escalation burden of an outcome:
/// `planChangesRequested + codeChangesRequested + reviewBounces +
/// 2 * (parks + escalations)`.
///
/// The components stay in the corpus, so a different weighting is a pure
/// recomputation over it.
#[must_use]
pub fn burden(o: &Outcome) -> u32 {
    o.plan_changes_requested
        + o.code_changes_requested
        + o.review_bounces
        + 2 * (o.parks + o.escalations)
}

/// The [`burden`] of one stage, by the same weights:
/// `changesRequested + reviewBounces + 2 * (parks + escalations)`.
///
/// `None` for a stage that was not observed: nothing is known of it, which is
/// not a burden of zero.
#[must_use]
pub fn stage_burden(s: &StageOutcome) -> Option<u32> {
    s.observed
        .then(|| s.changes_requested + s.review_bounces + 2 * (s.parks + s.escalations))
}

/// The ordinal of a difficulty: trivial=0, easy=1, moderate=2, hard=3;
/// `None` for anything else.
#[must_use]
pub fn difficulty_ordinal(d: &str) -> Option<u8> {
    DIFFICULTIES
        .iter()
        .position(|x| *x == d)
        .and_then(|p| u8::try_from(p).ok())
}

/// Average (1-based) ranks, ties sharing the mean of their positions.
pub(super) fn ranks(xs: &[f64]) -> Vec<f64> {
    let mut order: Vec<usize> = (0..xs.len()).collect();
    order.sort_by(|&a, &b| xs[a].total_cmp(&xs[b]));
    let mut out = vec![0.0; xs.len()];
    let mut i = 0;
    while i < order.len() {
        let mut j = i;
        while j + 1 < order.len() && xs[order[j + 1]] == xs[order[i]] {
            j += 1;
        }
        #[allow(clippy::cast_precision_loss)]
        let avg = (i + j) as f64 / 2.0 + 1.0;
        for &k in &order[i..=j] {
            out[k] = avg;
        }
        i = j + 1;
    }
    out
}

/// Spearman's rho: the Pearson correlation of average ranks (so ties are
/// handled). `None` when the lengths differ, n < 3, or either side has no
/// variance.
#[must_use]
pub fn spearman(xs: &[f64], ys: &[f64]) -> Option<f64> {
    if xs.len() != ys.len() || xs.len() < 3 {
        return None;
    }
    let (rx, ry) = (ranks(xs), ranks(ys));
    #[allow(clippy::cast_precision_loss)]
    let n = xs.len() as f64;
    let (mx, my) = (rx.iter().sum::<f64>() / n, ry.iter().sum::<f64>() / n);
    let (mut sxy, mut sxx, mut syy) = (0.0, 0.0, 0.0);
    for (a, b) in rx.iter().zip(&ry) {
        sxy += (a - mx) * (b - my);
        sxx += (a - mx) * (a - mx);
        syy += (b - my) * (b - my);
    }
    if sxx == 0.0 || syy == 0.0 {
        return None;
    }
    Some(sxy / (sxx * syy).sqrt())
}

/// The ratings one estimator gave to the items of a study.
#[derive(Debug, Clone)]
pub struct Side {
    /// The estimator module its prompts were built with.
    pub estimator_lib_sha256: String,
    /// The rater command. It can hold a local path, so no report prints it.
    pub rater: String,
    /// The models that answered.
    pub models: BTreeSet<String>,
    /// How often each item was rated: the largest repeat in the file.
    pub repeats: usize,
    ratings: BTreeMap<(Target, String, String), Vec<Rating>>,
}

impl Side {
    /// Reads the ratings at `path` of the items of `split`.
    ///
    /// # Errors
    ///
    /// [`StudyError::Ratings`] when the file cannot be read, has a line that is
    /// no rating, or holds none;
    /// [`StudyError::UnknownItem`] and [`StudyError::OutsideSplit`] for a
    /// rating of an item the study does not have or that is not in `split`; and
    /// [`StudyError::MixedRatings`] when the ratings are of more than one
    /// estimator module or rater, or of two prompts for one estimate.
    // docs/estimator-history-eval.md#scoring-a-candidate: what `score` refuses.
    pub fn load(path: &Path, study: &Study, split: Split) -> Result<Self, StudyError> {
        let read = load_ratings(path).map_err(StudyError::Ratings)?;
        let Some(first) = read.first() else {
            let message = format!("{} holds no rating", path.display());
            return Err(StudyError::Ratings(message));
        };
        let mixed = |what| StudyError::MixedRatings {
            path: path.to_owned(),
            what,
        };
        let places: BTreeMap<_, Place> = study
            .items
            .iter()
            .map(|i| (key(i), study.place(i)))
            .collect();
        let mut side = Self {
            estimator_lib_sha256: first.estimator_lib_sha256.clone(),
            rater: first.rater.clone(),
            models: BTreeSet::new(),
            repeats: 0,
            ratings: BTreeMap::new(),
        };
        for rating in &read {
            let item = || item_label(&rating.project, &rating.id);
            match places.get(&(rating.project.as_str(), rating.id.as_str())) {
                None => return Err(StudyError::UnknownItem(item())),
                Some(place) if !split.holds(*place) => {
                    return Err(StudyError::OutsideSplit {
                        item: item(),
                        place: *place,
                    });
                }
                Some(_) => {}
            }
            if rating.estimator_lib_sha256 != side.estimator_lib_sha256 {
                return Err(mixed("estimator modules"));
            }
            if rating.rater != side.rater {
                return Err(mixed("rater commands"));
            }
            side.repeats = side.repeats.max(rating.repeat);
            side.models.extend(rating.models.iter().cloned());
            for target in &rating.targets {
                let of = (*target, rating.project.clone(), rating.id.clone());
                let same = side.ratings.entry(of).or_default();
                if same
                    .first()
                    .is_some_and(|r| r.prompt_sha256 != rating.prompt_sha256)
                {
                    return Err(mixed("prompts for one item"));
                }
                same.push(rating.clone());
            }
        }
        Ok(side)
    }

    /// The targets it has ratings for.
    #[must_use]
    pub fn targets(&self) -> Vec<Target> {
        let rated = |t: &Target| self.ratings.keys().any(|(of, ..)| of == t);
        Target::ALL.into_iter().filter(rated).collect()
    }

    /// The ratings of `item` for `target`, one per repeat.
    fn of(&self, target: Target, item: &CorpusItem) -> &[Rating] {
        self.ratings
            .get(&(target, item.project.clone(), item.id.clone()))
            .map_or(&[], Vec::as_slice)
    }

    /// The levels `item` was given for `target`, a failed call giving none.
    fn levels(&self, target: Target, item: &CorpusItem) -> Vec<f64> {
        let level = |r: &Rating| r.difficulty.as_deref().and_then(difficulty_ordinal);
        let given = self.of(target, item).iter().filter_map(level);
        given.map(f64::from).collect()
    }

    /// How many of the first `repeats` ratings of `item` for `target` are
    /// missing or ungraded.
    #[must_use]
    pub fn missing(&self, target: Target, item: &CorpusItem, repeats: usize) -> usize {
        let graded = |r: &&Rating| r.difficulty.is_some() && (1..=repeats).contains(&r.repeat);
        repeats - self.of(target, item).iter().filter(graded).count()
    }

    fn sizes(&self, target: Target, item: &CorpusItem) -> Vec<f64> {
        let given = self.of(target, item).iter().filter_map(|r| r.size);
        given.map(f64::from).collect()
    }

    fn median(&self, target: Target, item: &CorpusItem) -> Option<f64> {
        median_rating(&self.levels(target, item), self.repeats)
    }
}

/// The items of a stratum, or of all of them, that its statistics leave out,
/// and how well the repeats agree.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Coverage {
    /// Eligible items without a rating: never rated, or too many of their
    /// repeats failed.
    pub ungraded: usize,
    /// In a comparison, items that only one side has a rating for.
    pub uncompared: usize,
    /// How well the repeats agree; `None` when no item has two.
    pub agreement: Option<Agreement>,
}

/// The items whose agent was given one effort level.
#[derive(Debug, Clone, PartialEq)]
pub struct EffortScore {
    /// The effort, or [`UNKNOWN_EFFORT`].
    pub effort: &'static str,
    /// The items.
    pub items: usize,
    /// Those with rework.
    pub rework: usize,
    /// Their strata combined, those that have an AUC.
    pub combined: Aucs,
}

/// How the size ratings of a stratum follow the size of the work.
#[derive(Debug, Clone, PartialEq)]
pub struct SizeScore {
    /// The stratum.
    pub stratum: String,
    /// Its items that have both a size and an implementer's context.
    pub items: usize,
    /// Spearman's rho of the two.
    pub rho: Option<f64>,
}

/// An item that was misrated.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TailEntry {
    /// Its project.
    pub project: String,
    /// Its id.
    pub id: String,
    /// Its title.
    pub title: String,
    /// The rating of each repeat; `null` where a call failed.
    pub ratings: Vec<Option<String>>,
    /// Its burden for the target.
    pub burden: u32,
    /// How the stage the target is about went.
    pub outcome: StageOutcome,
}

/// The misrated items of one target. They name items, so they are for a local
/// file only.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tails {
    /// Rated `easy` or below, with rework: the highest burden first.
    pub underrated: Vec<TailEntry>,
    /// Rated `hard`, without rework.
    pub overrated: Vec<TailEntry>,
}

/// The score for one target, unrounded.
#[derive(Debug, Clone, PartialEq)]
pub struct TargetScore {
    /// The target.
    pub target: Target,
    /// The statistics of each stratum, by name, and of all combined.
    pub stats: StrataStats,
    /// What each stratum leaves out, in the same order.
    pub coverage: Vec<Coverage>,
    /// The same over all strata.
    pub overall: Coverage,
    /// By the effort the agent was given.
    pub effort: Vec<EffortScore>,
    /// By stratum; `None` when no rating has a size or there is no index.
    pub size: Option<Vec<SizeScore>>,
    /// The items eligible for planning that count as clean although their
    /// planning was parked or escalated.
    pub stopped_without_rework: usize,
    /// The misrated items.
    pub tails: Tails,
}

/// What identifies a corpus item: its id alone may exist in two projects.
fn key(item: &CorpusItem) -> (&str, &str) {
    (&item.project, &item.id)
}

/// What is resampled as a whole with `item`: its roadmap, or the task itself.
// docs/estimator-history-eval.md#bootstrap
fn unit(item: &CorpusItem) -> &str {
    if item.id.starts_with("phase/") {
        item.id
            .rsplit_once('/')
            .map_or(&item.id, |(roadmap, _)| roadmap)
    } else {
        &item.id
    }
}

/// The largest context an implementer of each item's earliest indexed unit
/// worked in.
fn peak_contexts(index: &[DispatchRecord]) -> BTreeMap<(&str, &str), f64> {
    let mut earliest: BTreeMap<(&str, &str), &DispatchRecord> = BTreeMap::new();
    for record in index {
        let seen = earliest
            .entry((&record.project, &record.item))
            .or_insert(record);
        if record.started_at < seen.started_at {
            *seen = record;
        }
    }
    let peak = |r: &DispatchRecord| r.implementers.iter().map(|i| i.peak_context_tokens).max();
    #[allow(clippy::cast_precision_loss)]
    earliest
        .into_iter()
        .filter_map(|(item, r)| Some((item, peak(r)? as f64)))
        .collect()
}

/// Scores the ratings `side` gave for `target` to `items`, which are of one
/// split, and compares them with those of `baseline`. `index` gives the
/// contexts the sizes are held against.
///
/// # Errors
///
/// [`StudyError::NoLabel`] for an item of a project the study does not have.
// docs/estimator-history-eval.md#two-targets: only the items the target is
// observed for are read, and nothing of the other target's.
pub fn score_target(
    study: &Study,
    items: &[&CorpusItem],
    target: Target,
    side: &Side,
    baseline: Option<&Side>,
    index: Option<&[DispatchRecord]>,
) -> Result<TargetScore, StudyError> {
    let mut by_stratum: BTreeMap<String, Vec<(&CorpusItem, u32)>> = BTreeMap::new();
    for item in items {
        if let Some(burden) = target.burden(item) {
            let of = by_stratum.entry(study.stratum(item)?).or_default();
            of.push((item, burden));
        }
    }

    let mut scored: Vec<(Stratum, Vec<&CorpusItem>)> = Vec::new();
    let mut coverage = Vec::new();
    let mut every_level = Vec::new();
    for (name, eligible) in &by_stratum {
        let mut stratum = (
            Stratum {
                name: name.clone(),
                rows: Vec::new(),
            },
            Vec::new(),
        );
        let mut left_out = Coverage::default();
        let mut levels = Vec::new();
        for (item, burden) in eligible {
            levels.push(side.levels(target, item));
            let rating = side.median(target, item);
            let theirs = baseline.map(|b| b.median(target, item));
            left_out.ungraded += usize::from(rating.is_none());
            // docs/estimator-history-eval.md#comparing-with-a-baseline: both
            // sides are scored on the items both have a rating for.
            left_out.uncompared +=
                usize::from(theirs.is_some_and(|t| t.is_some() != rating.is_some()));
            if let (Some(rating), None | Some(Some(_))) = (rating, theirs) {
                stratum.0.rows.push(Row {
                    unit: unit(item).to_owned(),
                    burden: *burden,
                    rating,
                    baseline: theirs.flatten(),
                });
                stratum.1.push(*item);
            }
        }
        left_out.agreement = agreement(&levels);
        coverage.push(left_out);
        every_level.extend(levels);
        scored.push(stratum);
    }

    let strata: Vec<Stratum> = scored.iter().map(|(s, _)| s.clone()).collect();
    let overall = Coverage {
        ungraded: coverage.iter().map(|c| c.ungraded).sum(),
        uncompared: coverage.iter().map(|c| c.uncompared).sum(),
        agreement: agreement(&every_level),
    };
    Ok(TargetScore {
        target,
        stats: score_strata(target.name(), &strata),
        coverage,
        overall,
        effort: by_effort(target, &scored),
        size: index.and_then(|index| by_size(target, &by_stratum, side, index)),
        stopped_without_rework: match target {
            Target::Planning => by_stratum
                .values()
                .flatten()
                .filter(|(item, _)| planning_stopped_without_rework(item))
                .count(),
            Target::Implementation => 0,
        },
        tails: tails(target, by_stratum.values().flatten(), side),
    })
}

// docs/estimator-history-eval.md#effort-and-size: the strata are kept apart
// within a level as they are over all of them.
fn by_effort(target: Target, scored: &[(Stratum, Vec<&CorpusItem>)]) -> Vec<EffortScore> {
    let levels = EFFORTS.into_iter().chain([UNKNOWN_EFFORT]);
    let of = |effort: &'static str| {
        let given = |(stratum, items): &(Stratum, Vec<&CorpusItem>)| Stratum {
            name: stratum.name.clone(),
            rows: stratum
                .rows
                .iter()
                .zip(items)
                .filter(|(_, item)| target.effort(item) == effort)
                .map(|(row, _)| row.clone())
                .collect(),
        };
        let strata: Vec<Stratum> = scored
            .iter()
            .map(given)
            .filter(|s| !s.rows.is_empty())
            .collect();
        let rows = || strata.iter().flat_map(|s| &s.rows);
        (!strata.is_empty()).then(|| EffortScore {
            effort,
            items: rows().count(),
            rework: rows().filter(|r| r.burden > 0).count(),
            combined: score_strata(target.name(), &strata).combined,
        })
    };
    levels.filter_map(of).collect()
}

fn by_size(
    target: Target,
    by_stratum: &BTreeMap<String, Vec<(&CorpusItem, u32)>>,
    side: &Side,
    index: &[DispatchRecord],
) -> Option<Vec<SizeScore>> {
    let sized = |item: &CorpusItem| !side.sizes(target, item).is_empty();
    if !by_stratum.values().flatten().any(|(item, _)| sized(item)) {
        return None;
    }
    let peaks = peak_contexts(index);
    let of = |(stratum, items): (&String, &Vec<(&CorpusItem, u32)>)| {
        let (sizes, contexts): (Vec<f64>, Vec<f64>) = items
            .iter()
            .filter_map(|(item, _)| {
                let size = median_rating(&side.sizes(target, item), side.repeats)?;
                Some((size, *peaks.get(&key(item))?))
            })
            .unzip();
        SizeScore {
            stratum: stratum.clone(),
            items: sizes.len(),
            rho: spearman(&sizes, &contexts),
        }
    };
    Some(by_stratum.iter().map(of).collect())
}

fn tails<'a>(
    target: Target,
    eligible: impl Iterator<Item = &'a (&'a CorpusItem, u32)>,
    side: &Side,
) -> Tails {
    let mut tails = Tails::default();
    for (item, burden) in eligible {
        let tail = match side.median(target, item) {
            Some(m) if m <= 1.0 && *burden > 0 => &mut tails.underrated,
            Some(m) if m >= 3.0 && *burden == 0 => &mut tails.overrated,
            _ => continue,
        };
        let ratings = side.of(target, item);
        tail.push(TailEntry {
            project: item.project.clone(),
            id: item.id.clone(),
            title: item.title.clone(),
            ratings: ratings.iter().map(|r| r.difficulty.clone()).collect(),
            burden: *burden,
            outcome: match target {
                Target::Planning => item.planning,
                Target::Implementation => item.implementation,
            },
        });
    }
    let by_name = |t: &TailEntry| (t.project.clone(), t.id.clone());
    tails
        .underrated
        .sort_by_key(|t| (std::cmp::Reverse(t.burden), by_name(t)));
    tails.overrated.sort_by_key(by_name);
    tails
}

/// A ratings file scored, and compared with a baseline's.
#[derive(Debug, Clone)]
pub struct Scored {
    /// The ratings.
    pub side: Side,
    /// The baseline's.
    pub baseline: Option<Side>,
    /// One score for each target.
    pub targets: Vec<TargetScore>,
}

/// Reads the ratings at `ratings` and `baseline`, both of `split`, and the
/// targets to score: `targets`, or every one `ratings` has when that is empty.
///
/// # Errors
///
/// As for [`Side::load`], and [`StudyError::NoTarget`] when a side has no
/// ratings for a target that is scored.
pub fn load_sides(
    study: &Study,
    split: Split,
    ratings: &Path,
    baseline: Option<&Path>,
    targets: &[Target],
) -> Result<(Side, Option<Side>, Vec<Target>), StudyError> {
    let side = Side::load(ratings, study, split)?;
    let theirs = baseline
        .map(|path| Side::load(path, study, split))
        .transpose()?;
    let targets = if targets.is_empty() {
        side.targets()
    } else {
        Target::chosen(targets)
    };
    for (path, side) in [(Some(ratings), Some(&side)), (baseline, theirs.as_ref())] {
        let (Some(path), Some(side)) = (path, side) else {
            continue;
        };
        let rated = side.targets();
        if let Some(target) = targets.iter().find(|t| !rated.contains(t)) {
            return Err(StudyError::NoTarget {
                path: path.to_owned(),
                target: *target,
            });
        }
    }
    Ok((side, theirs, targets))
}

/// Scores the ratings at `ratings` of the dev items of `study` for `targets`,
/// or for every target they have when that is empty.
///
/// # Errors
///
/// As for [`load_sides`].
pub fn score_dev(
    study: &Study,
    ratings: &Path,
    baseline: Option<&Path>,
    targets: &[Target],
    index: Option<&[DispatchRecord]>,
) -> Result<Scored, StudyError> {
    let (side, theirs, targets) = load_sides(study, Split::Dev, ratings, baseline, targets)?;
    let dev: Vec<&CorpusItem> = study
        .items
        .iter()
        .filter(|i| Split::Dev.holds(study.place(i)))
        .collect();
    let targets = targets
        .into_iter()
        .map(|t| score_target(study, &dev, t, &side, theirs.as_ref(), index))
        .collect::<Result<_, _>>()?;
    Ok(Scored {
        side,
        baseline: theirs,
        targets,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::measure::estimate_history::corpus::tests::item;

    #[test]
    fn the_phases_of_one_roadmap_are_resampled_together() {
        let unit_of = |id: &str| unit(&item(id, "tier", Outcome::default())).to_owned();
        let phase = unit_of("phase/a-roadmap/phase-1-x");
        assert_eq!(phase, unit_of("phase/a-roadmap/phase-2-y"));
        assert_ne!(phase, unit_of("phase/another/phase-1-x"));
        assert_ne!(unit_of("task/a"), unit_of("task/b"));
    }

    #[test]
    fn burden_weights_parks_and_escalations_double() {
        let o = Outcome {
            plan_changes_requested: 1,
            code_changes_requested: 2,
            review_bounces: 3,
            parks: 1,
            escalations: 2,
            blocking_findings: 99,
            ..Outcome::default()
        };
        assert_eq!(burden(&o), 1 + 2 + 3 + 2 * 3);
    }

    #[test]
    fn ordinals_follow_the_difficulty_scale() {
        assert_eq!(difficulty_ordinal("trivial"), Some(0));
        assert_eq!(difficulty_ordinal("hard"), Some(3));
        assert_eq!(difficulty_ordinal("medium"), None);
    }

    #[test]
    fn spearman_known_values() {
        let up = [1.0, 2.0, 3.0, 4.0, 5.0];
        assert_eq!(spearman(&up, &[2.0, 4.0, 6.0, 8.0, 10.0]), Some(1.0));
        assert_eq!(spearman(&up, &[5.0, 4.0, 3.0, 2.0, 1.0]), Some(-1.0));
        // Hand-computed tie case: x ranks [1.5,1.5,3,4], y ranks [1,2,3,4];
        // Pearson of those = 4.5 / sqrt(4.5 * 5) = 0.948683...
        let rho = spearman(&[1.0, 1.0, 2.0, 3.0], &[1.0, 2.0, 3.0, 4.0]).unwrap();
        assert!((rho - 0.948_683_298).abs() < 1e-6, "{rho}");
    }

    #[test]
    fn spearman_is_none_for_tiny_or_constant_inputs() {
        assert_eq!(spearman(&[1.0, 2.0], &[1.0, 2.0]), None);
        assert_eq!(spearman(&[1.0, 1.0, 1.0], &[1.0, 2.0, 3.0]), None);
        assert_eq!(spearman(&[1.0, 2.0, 3.0], &[1.0, 2.0]), None);
    }
}
