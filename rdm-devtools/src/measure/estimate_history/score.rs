//! Pure scoring: the burden composite, Spearman rank correlation, and the
//! per-era score of a set of blind ratings against the corpus outcomes.
//!
//! Eras are never pooled: the models and the review pipeline changed between
//! them, so a correlation across eras would mostly measure the era.

use std::collections::BTreeMap;

use serde::Serialize;

use super::corpus::{CorpusItem, DIFFICULTIES, ERAS, Outcome, StageOutcome, item_label};
use super::rate::Rating;
use super::stats::median_rating;

/// The `instrument` value of a score report.
pub const INSTRUMENT: &str = "rdm-measure estimate-eval score";

/// The rework/escalation burden of an outcome:
/// `planChangesRequested + codeChangesRequested + reviewBounces +
/// 2 * (parks + escalations)`.
///
/// The components stay in every report, so a different weighting is a pure
/// recomputation over the same corpus.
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

/// Rounds to four decimals, so reports and goldens are stable.
fn round4(x: f64) -> f64 {
    (x * 10_000.0).round() / 10_000.0
}

/// One entry of a misrated tail.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TailEntry {
    /// The item's project.
    pub project: String,
    /// The item id.
    pub id: String,
    /// The item title.
    pub title: String,
    /// The candidate's rating.
    pub rating: String,
    /// The difficulty recorded at dispatch, if any.
    pub recorded_difficulty: Option<String>,
    /// The item's burden.
    pub burden: u32,
    /// The burden's components.
    pub outcome: Outcome,
}

/// The score within one era.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EraScore {
    /// The era.
    pub era: String,
    /// Corpus items in the era that were rated with a valid difficulty.
    pub n_rated: usize,
    /// Corpus items in the era whose rating is `null` (ungraded).
    pub n_ungraded: usize,
    /// rho(candidate rating, burden) over the rated items.
    pub rho_burden: Option<f64>,
    /// Rated items with a token count.
    pub n_tokens: usize,
    /// rho(candidate rating, tokens) over those.
    pub rho_tokens: Option<f64>,
    /// Rated items with a recorded difficulty.
    pub n_reference: usize,
    /// rho(recorded difficulty, burden) over those: the historical rater, on
    /// the same items. `None` when fewer than three have one (always so in
    /// `pre-tier`, which predates difficulty).
    pub reference_rho_burden: Option<f64>,
    /// The 75th-percentile burden of the rated items (nearest rank).
    pub p75_burden: Option<u32>,
    /// Rated trivial/easy with burden >= `p75_burden` and > 0, burden desc.
    pub underrated: Vec<TailEntry>,
    /// Rated hard with burden 0 and no parks or escalations, by project and
    /// id.
    pub overrated: Vec<TailEntry>,
}

/// The full score of one ratings file against a corpus.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScoreReport {
    /// Always [`INSTRUMENT`].
    pub instrument: &'static str,
    /// Ratings read.
    pub n_ratings: usize,
    /// Ratings with no corpus item (ignored), each as `<project> <id>`.
    pub unmatched_ratings: Vec<String>,
    /// One score per era, in [`ERAS`] order.
    pub eras: Vec<EraScore>,
}

/// The nearest-rank 75th percentile of `values` (`None` when empty).
#[must_use]
pub fn p75(values: &[u32]) -> Option<u32> {
    if values.is_empty() {
        return None;
    }
    let mut v = values.to_vec();
    v.sort_unstable();
    let rank = (v.len() * 3).div_ceil(4);
    Some(v[rank.max(1) - 1])
}

/// What identifies a corpus item: its id alone may exist in two projects.
fn key(item: &CorpusItem) -> (&str, &str) {
    (&item.project, &item.id)
}

fn tail_entry(item: &CorpusItem, rating: &str) -> TailEntry {
    TailEntry {
        project: item.project.clone(),
        id: item.id.clone(),
        title: item.title.clone(),
        rating: rating.to_owned(),
        recorded_difficulty: item.recorded_difficulty.clone(),
        burden: item.burden,
        outcome: item.outcome.clone(),
    }
}

#[allow(clippy::cast_precision_loss)]
fn score_era(era: &str, rated: &[(&CorpusItem, &str)], n_ungraded: usize, tail: usize) -> EraScore {
    let ord = |d: &str| f64::from(difficulty_ordinal(d).unwrap_or(0));
    let xs: Vec<f64> = rated.iter().map(|(_, r)| ord(r)).collect();
    let burdens: Vec<f64> = rated.iter().map(|(i, _)| f64::from(i.burden)).collect();

    let with_tokens: Vec<_> = rated
        .iter()
        .filter_map(|(i, r)| i.outcome.tokens.map(|t| (ord(r), t as f64)))
        .collect();
    let reference: Vec<_> = rated
        .iter()
        .filter_map(|(i, _)| {
            i.recorded_difficulty
                .as_deref()
                .and_then(difficulty_ordinal)
                .map(|d| (f64::from(d), f64::from(i.burden)))
        })
        .collect();
    let split = |v: &[(f64, f64)]| -> (Vec<f64>, Vec<f64>) { v.iter().copied().unzip() };
    let (tx, ty) = split(&with_tokens);
    let (refx, refy) = split(&reference);

    let p = p75(&rated.iter().map(|(i, _)| i.burden).collect::<Vec<_>>());
    let mut underrated: Vec<&(&CorpusItem, &str)> = rated
        .iter()
        .filter(|(i, r)| {
            matches!(*r, "trivial" | "easy") && i.burden > 0 && p.is_some_and(|p| i.burden >= p)
        })
        .collect();
    underrated.sort_by_key(|(i, _)| (std::cmp::Reverse(i.burden), key(i)));
    let mut overrated: Vec<&(&CorpusItem, &str)> = rated
        .iter()
        .filter(|(i, r)| {
            *r == "hard" && i.burden == 0 && i.outcome.parks == 0 && i.outcome.escalations == 0
        })
        .collect();
    overrated.sort_by_key(|(i, _)| key(i));
    let entries = |rows: &[&(&CorpusItem, &str)]| {
        rows.iter()
            .take(tail)
            .map(|(i, r)| tail_entry(i, r))
            .collect()
    };

    EraScore {
        era: era.to_owned(),
        n_rated: rated.len(),
        n_ungraded,
        rho_burden: spearman(&xs, &burdens).map(round4),
        n_tokens: with_tokens.len(),
        rho_tokens: spearman(&tx, &ty).map(round4),
        n_reference: reference.len(),
        reference_rho_burden: spearman(&refx, &refy).map(round4),
        p75_burden: p,
        underrated: entries(&underrated),
        overrated: entries(&overrated),
    }
}

/// One rating per item, in order of first appearance: the median of its
/// repeats, rounded down to a difficulty.
fn medians(ratings: &[Rating]) -> Vec<Rating> {
    let repeats = ratings.iter().map(|r| r.repeat).max().unwrap_or(0);
    let mut items: Vec<Rating> = Vec::new();
    let mut graded: Vec<Vec<f64>> = Vec::new();
    for r in ratings {
        let same = |i: &Rating| (&i.project, &i.id) == (&r.project, &r.id);
        let at = items.iter().position(same).unwrap_or_else(|| {
            items.push(r.clone());
            graded.push(Vec::new());
            items.len() - 1
        });
        let ordinal = r.difficulty.as_deref().and_then(difficulty_ordinal);
        graded[at].extend(ordinal.map(f64::from));
    }
    for (item, graded) in items.iter_mut().zip(&graded) {
        // A median lies on the scale of the difficulties.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let level = median_rating(graded, repeats).map(|m| m as usize);
        item.difficulty = level.map(|l| DIFFICULTIES[l].to_owned());
    }
    items
}

/// Scores `ratings` against `corpus`, per era, joining the two on project and
/// id together. A rating whose difficulty is
/// `null` or outside [`DIFFICULTIES`] counts as ungraded, never as a rating;
/// `tail` caps each misrated list.
#[must_use]
pub fn score(corpus: &[CorpusItem], ratings: &[Rating], tail: usize) -> ScoreReport {
    let ratings = &medians(ratings);
    let by_key: BTreeMap<_, &CorpusItem> = corpus.iter().map(|i| (key(i), i)).collect();
    let mut unmatched = Vec::new();
    let mut rated: BTreeMap<&str, Vec<(&CorpusItem, &str)>> = BTreeMap::new();
    let mut ungraded: BTreeMap<&str, usize> = BTreeMap::new();
    for r in ratings {
        let Some(item) = by_key.get(&(r.project.as_str(), r.id.as_str())) else {
            unmatched.push(item_label(&r.project, &r.id));
            continue;
        };
        match r
            .difficulty
            .as_deref()
            .filter(|d| difficulty_ordinal(d).is_some())
        {
            Some(d) => rated.entry(item.era.as_str()).or_default().push((item, d)),
            None => *ungraded.entry(item.era.as_str()).or_default() += 1,
        }
    }
    for v in rated.values_mut() {
        v.sort_by(|a, b| key(a.0).cmp(&key(b.0)));
    }
    let eras = ERAS
        .iter()
        .map(|era| {
            score_era(
                era,
                rated.get(era).map_or(&[][..], Vec::as_slice),
                ungraded.get(era).copied().unwrap_or(0),
                tail,
            )
        })
        .collect();
    ScoreReport {
        instrument: INSTRUMENT,
        n_ratings: ratings.len(),
        unmatched_ratings: unmatched,
        eras,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::measure::estimate_history::corpus::tests::item;
    use crate::measure::estimate_history::rate::Usage;

    fn rating(id: &str, d: Option<&str>) -> Rating {
        Rating {
            project: "p".to_owned(),
            id: id.to_owned(),
            targets: Vec::new(),
            prompt_sha256: String::new(),
            estimator_lib_sha256: String::new(),
            rater: String::new(),
            repeat: 1,
            difficulty: d.map(str::to_owned),
            size: None,
            size_error: None,
            error: None,
            models: Vec::new(),
            usage: Usage::default(),
            cost_usd: None,
            seconds: 0.0,
        }
    }

    fn bounces(n: u32) -> Outcome {
        Outcome {
            review_bounces: n,
            ..Outcome::default()
        }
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

    #[test]
    fn p75_is_nearest_rank() {
        assert_eq!(p75(&[]), None);
        assert_eq!(p75(&[5]), Some(5));
        assert_eq!(p75(&[1, 2, 3, 4]), Some(3));
        assert_eq!(p75(&[4, 3, 2, 1, 0]), Some(3));
    }

    #[test]
    fn eras_never_pool() {
        let corpus = vec![
            item("a", "tier", bounces(0)),
            item("b", "tier", bounces(1)),
            item("c", "tier", bounces(2)),
            item("z", "effort", bounces(9)),
        ];
        let base = vec![
            rating("a", Some("trivial")),
            rating("b", Some("easy")),
            rating("c", Some("hard")),
        ];
        let alone = score(&corpus, &base, 10);
        let mut with_other = base.clone();
        with_other.push(rating("z", Some("trivial")));
        let both = score(&corpus, &with_other, 10);
        assert_eq!(alone.eras[1], both.eras[1]);
        assert_eq!(alone.eras[1].rho_burden, Some(1.0));
        assert_eq!(both.eras[2].n_rated, 1);
        assert_eq!(both.eras[0].n_rated, 0);
    }

    #[test]
    fn ungraded_and_unmatched_ratings_are_not_counted_as_rated() {
        let corpus = vec![item("a", "tier", bounces(0)), item("b", "tier", bounces(1))];
        let ratings = vec![
            rating("a", None),
            rating("b", Some("medium")),
            rating("nope", Some("easy")),
        ];
        let r = score(&corpus, &ratings, 10);
        assert_eq!(r.eras[1].n_rated, 0);
        assert_eq!(r.eras[1].n_ungraded, 2);
        assert_eq!(r.unmatched_ratings, ["p nope"]);
        assert_eq!(r.n_ratings, 3);
    }

    #[test]
    fn a_rating_reaches_only_the_item_of_its_own_project() {
        let of = |project: &str, burden| CorpusItem {
            project: project.to_owned(),
            ..item("task/same", "tier", bounces(burden))
        };
        let corpus = vec![of("p", 1), of("q", 7)];
        let rated = |project: &str, d| Rating {
            project: project.to_owned(),
            ..rating("task/same", Some(d))
        };
        let r = score(&corpus, &[rated("q", "easy"), rated("r", "easy")], 10);
        assert_eq!(r.eras[1].n_rated, 1);
        assert_eq!(r.eras[1].p75_burden, Some(7));
        assert_eq!(r.eras[1].underrated[0].project, "q");
        assert_eq!(r.unmatched_ratings, ["r task/same"]);
    }

    #[test]
    fn tails_select_at_the_boundaries() {
        // Burdens 0,1,2,3 -> P75 (nearest rank) = 2.
        let mut parked_hard = item("e", "tier", Outcome::default());
        parked_hard.outcome.parks = 1; // burden left at 0 to isolate the park rule
        let corpus = vec![
            item("a", "tier", bounces(0)),
            item("b", "tier", bounces(1)),
            item("c", "tier", bounces(2)),
            item("d", "tier", bounces(3)),
            parked_hard,
        ];
        let ratings = vec![
            rating("a", Some("hard")),    // clean hard: overrated
            rating("b", Some("easy")),    // below P75: not underrated
            rating("c", Some("trivial")), // exactly P75: underrated
            rating("d", Some("easy")),    // above P75: underrated, first
            rating("e", Some("hard")),    // zero burden but parked: excluded
        ];
        let r = score(&corpus, &ratings, 10);
        let era = &r.eras[1];
        assert_eq!(era.p75_burden, Some(2));
        let under: Vec<&str> = era.underrated.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(under, ["d", "c"]);
        let over: Vec<&str> = era.overrated.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(over, ["a"]);
        assert_eq!(score(&corpus, &ratings, 1).eras[1].underrated.len(), 1);
    }

    #[test]
    fn reference_rho_uses_the_recorded_difficulty_of_the_rated_items() {
        let mut corpus = vec![
            item("a", "effort", bounces(0)),
            item("b", "effort", bounces(1)),
            item("c", "effort", bounces(2)),
        ];
        for (it, d) in corpus.iter_mut().zip(["hard", "moderate", "easy"]) {
            it.recorded_difficulty = Some(d.to_owned());
        }
        let ratings = vec![
            rating("a", Some("trivial")),
            rating("b", Some("easy")),
            rating("c", Some("moderate")),
        ];
        let era = &score(&corpus, &ratings, 10).eras[2];
        assert_eq!(era.rho_burden, Some(1.0));
        assert_eq!(era.reference_rho_burden, Some(-1.0));
        assert_eq!(era.n_reference, 3);
    }
}
