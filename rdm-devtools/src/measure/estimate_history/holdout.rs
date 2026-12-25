//! The held-out set: who may be scored on it and how often, the committed
//! ledger of its runs, and the rule that adopts a candidate or not.
//!
//! A held-out set tells something about a prompt only while the prompt was not
//! chosen by it. So [`score`] refuses a run that is not registered or not the
//! first, [`append`] enters every run in the ledger before its result is
//! shown, and [`decide`] is a pure function of the statistics, fixed before
//! any candidate was rated.

use std::fs::OpenOptions;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use jiff::civil::Date;
use serde::{Deserialize, Serialize};

use super::corpus::{CorpusItem, to_jsonl};
use super::dispatch_index::DispatchRecord;
use super::prompt::default_estimator_lib;
use super::score::{Side, TargetScore, load_sides, score_target};
use super::stats::{Aucs, Estimate, Figure, StrataStats, round4};
use super::study::{
    CANDIDATES_FILE, Candidate, Place, Role, Split, Study, StudyError, load_candidates,
};
use super::target::Target;
use crate::measure::refuter_agreement::corpus::sha256;

/// The registry file each held-out run is entered in.
pub const LEDGER_FILE: &str = "holdout-ledger.jsonl";

/// The fewest times an item is rated for a held-out run.
pub const MIN_REPEATS: usize = 3;

const LEDGER: &str = "held-out ledger";

/// What the rule says of a candidate for one target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Decision {
    /// It takes the baseline's place.
    Adopt,
    /// The baseline stays.
    Keep,
}

impl Decision {
    /// `adopt` or `keep`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Adopt => "adopt",
            Self::Keep => "keep",
        }
    }
}

/// A condition of the rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Condition {
    /// The combined interval of the tuning projects lies entirely above 0.
    CombinedBetter,
    /// The interval of a tuning stratum does not lie entirely below 0.
    NoStratumWorse,
    /// Nor does the combined interval of the held-out projects.
    HeldoutProjectsNotWorse,
}

/// A condition held against a paired difference.
#[derive(Debug, Clone, PartialEq)]
pub struct Check {
    /// The condition.
    pub condition: Condition,
    /// The stratum, for [`Condition::NoStratumWorse`].
    pub stratum: Option<String>,
    /// The difference; `None` when nothing was compared.
    pub difference: Option<Estimate>,
}

/// The decision, and the conditions that explain it.
#[derive(Debug, Clone, PartialEq)]
pub struct Ruling {
    /// The decision.
    pub decision: Decision,
    /// The conditions that do not hold.
    pub failed: Vec<Check>,
    /// Those that could not be tested, because the difference has no interval.
    pub untested: Vec<Check>,
}

/// Applies the rule to the paired differences of the tuning projects' held-out
/// items and of the held-out projects.
// docs/estimator-history-eval.md#the-decision-rule: `adopt` needs every
// condition, on unrounded values. Without an interval the first one fails and
// the two others count as met.
#[must_use]
pub fn decide(tuning: &StrataStats, heldout_projects: &StrataStats) -> Ruling {
    let combined = Check {
        condition: Condition::CombinedBetter,
        stratum: None,
        difference: tuning.combined.difference,
    };
    let strata = tuning.strata.iter().map(|s| Check {
        condition: Condition::NoStratumWorse,
        stratum: Some(s.name.clone()),
        difference: s.aucs.difference,
    });
    let projects = Check {
        condition: Condition::HeldoutProjectsNotWorse,
        stratum: None,
        difference: heldout_projects.combined.difference,
    };
    let mut ruling = Ruling {
        decision: Decision::Adopt,
        failed: Vec::new(),
        untested: Vec::new(),
    };
    for check in std::iter::once(combined).chain(strata).chain([projects]) {
        let interval = check.difference.and_then(|d| d.interval);
        let holds = match (check.condition, interval) {
            (Condition::CombinedBetter, None) => false,
            (Condition::CombinedBetter, Some((low, _))) => low > 0.0,
            (_, None) => true,
            (_, Some((_, high))) => high >= 0.0,
        };
        if interval.is_none() {
            ruling.untested.push(check.clone());
        }
        if !holds {
            ruling.decision = Decision::Keep;
            ruling.failed.push(check);
        }
    }
    ruling
}

/// A stratum of the tuning projects in the ledger.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StratumEntry {
    /// Its name.
    pub stratum: String,
    /// Its items.
    pub items: usize,
    /// Those with rework.
    pub rework: usize,
    /// The candidate's AUC.
    pub auc: Figure,
    /// The baseline's.
    pub baseline_auc: Option<Figure>,
    /// The candidate's minus the baseline's.
    pub difference: Option<Figure>,
    /// Rho of the candidate's rating against the burden.
    pub rho: Figure,
}

/// The combined figures of a group of projects in the ledger.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CombinedEntry {
    /// The candidate's AUC.
    pub auc: Figure,
    /// The baseline's.
    pub baseline_auc: Option<Figure>,
    /// The candidate's minus the baseline's.
    pub difference: Option<Figure>,
    /// The smallest true difference the items would show.
    pub minimum_detectable: Option<f64>,
}

impl CombinedEntry {
    fn of(stats: &StrataStats) -> Self {
        let Aucs {
            auc,
            baseline,
            difference,
            ..
        } = stats.combined;
        Self {
            auc: auc.into(),
            baseline_auc: baseline.map(Figure::from),
            difference: difference.map(Figure::from),
            minimum_detectable: stats.minimum_detectable.map(round4),
        }
    }
}

/// A condition that a run could not test.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UntestedCondition {
    /// The condition.
    pub condition: Condition,
    /// The stratum, for [`Condition::NoStratumWorse`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stratum: Option<String>,
}

/// One held-out run for one target. It holds aggregates only, because the
/// ledger is committed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    /// When it was scored.
    pub date: Date,
    /// The candidate's name.
    pub candidate: String,
    /// What it is for.
    pub role: Role,
    /// The target.
    pub target: Target,
    /// The hash of what makes the ratings: see [`definition_sha256`].
    pub definition_sha256: String,
    /// The estimator module.
    pub estimator_lib_sha256: String,
    /// The models that answered.
    pub rater_models: Vec<String>,
    /// How often each item was rated.
    pub repeats: usize,
    /// The seconds that a rating took, on average.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seconds_per_item: Option<f64>,
    /// The highest peak memory of a local scorer, in bytes; `None` where it
    /// was not measured at every rating.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peak_memory_bytes: Option<u64>,
    /// What it was compared with; `None` for a baseline.
    pub baseline_definition_sha256: Option<String>,
    /// The strata of the tuning projects.
    pub strata: Vec<StratumEntry>,
    /// Those strata combined.
    pub combined: CombinedEntry,
    /// The held-out projects combined.
    pub heldout_projects: CombinedEntry,
    /// The strata of either that have no AUC.
    pub no_auc: Vec<String>,
    /// The conditions of the rule that could not be tested.
    pub untested_conditions: Vec<UntestedCondition>,
    /// The decision; `None` for a candidate the rule is not applied to.
    pub decision: Option<Decision>,
}

/// The hash of what makes a side's ratings: its estimator module and its rater
/// command, or for a formula its coefficients file and its scorer. The command itself can hold a local path, so the ledger leaves it
/// out.
///
/// # Errors
///
/// [`StudyError::Ratings`] when it cannot be serialized.
pub fn definition_sha256(side: &Side) -> Result<String, StudyError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Definition<'a> {
        estimator_lib_sha256: &'a str,
        rater: &'a str,
    }
    serde_json::to_string(&Definition {
        estimator_lib_sha256: &side.estimator_lib_sha256,
        rater: &side.rater,
    })
    .map(|json| sha256(&json))
    .map_err(|e| StudyError::Ratings(e.to_string()))
}

fn ledger_error(path: &Path, message: String) -> StudyError {
    StudyError::File {
        what: LEDGER,
        path: path.to_owned(),
        message,
    }
}

/// Reads the ledger in `registry`; one that does not exist yet is empty.
///
/// # Errors
///
/// [`StudyError::File`] when it cannot be read or a line is no entry. No line
/// is skipped: a run that is not seen could be made again.
pub fn load_ledger(registry: &Path) -> Result<Vec<Entry>, StudyError> {
    let path = registry.join(LEDGER_FILE);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(ledger_error(&path, e.to_string())),
    };
    let entry = |(i, line): (usize, &str)| {
        serde_json::from_str(line)
            .map_err(|e| ledger_error(&path, format!("line {} is no entry: {e}", i + 1)))
    };
    let lines = text.lines().enumerate();
    lines
        .filter(|(_, line)| !line.trim().is_empty())
        .map(entry)
        .collect()
}

/// Adds `entries` to the ledger in `registry`, in one write that is on disk
/// when this returns.
///
/// # Errors
///
/// [`StudyError::File`] when the entries cannot be serialized or the ledger
/// cannot be written. The result of the run must then not be shown, because
/// nothing would keep it from being made again.
// docs/estimator-history-eval.md#the-held-out-set-and-its-ledger
pub fn append(registry: &Path, entries: &[Entry]) -> Result<(), StudyError> {
    let path = registry.join(LEDGER_FILE);
    let fail = |message: String| ledger_error(&path, message);
    let mut text = to_jsonl(entries).map_err(fail)?;
    // An editor may have left the last line without its end.
    if std::fs::read(&path).is_ok_and(|held| held.last().is_some_and(|b| *b != b'\n')) {
        text.insert(0, '\n');
    }
    let write = || -> std::io::Result<()> {
        let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()
    };
    write().map_err(|e| fail(e.to_string()))
}

/// What a held-out run was asked to do.
#[derive(Debug, Clone, Copy)]
pub struct Request<'a> {
    /// The directory of the committed study files.
    pub registry: &'a Path,
    /// Who is scored.
    pub candidate: Option<&'a str>,
    /// Its ratings of the held-out set.
    pub ratings: &'a Path,
    /// Those of the baseline in place.
    pub baseline: Option<&'a Path>,
    /// The targets to score; every one the ratings are for when empty.
    pub targets: &'a [Target],
    /// The contexts that sizes are held against.
    pub index: Option<&'a [DispatchRecord]>,
    /// Whether the misrated items were asked for, which is refused here.
    pub tails: bool,
}

/// The result of a held-out run for one target.
#[derive(Debug, Clone)]
pub struct SealedTarget {
    /// Over the held-out items of the tuning projects.
    pub tuning: TargetScore,
    /// Over the held-out projects.
    pub heldout_projects: TargetScore,
    /// The decision, for a candidate that is decided on.
    pub ruling: Option<Ruling>,
}

/// The result of a held-out run. It is shown only after its
/// [`entries`](Self::entries) are in the ledger.
#[derive(Debug, Clone)]
pub struct Sealed {
    /// Who was scored.
    pub candidate: Candidate,
    /// Its ratings.
    pub side: Side,
    /// The baseline's.
    pub baseline: Option<Side>,
    /// One result for each target.
    pub targets: Vec<SealedTarget>,
}

/// The baseline in place for `target`: the last run of a baseline, or of a
/// candidate that was adopted.
fn in_place(ledger: &[Entry], target: Target) -> Option<&Entry> {
    ledger.iter().rfind(|e| {
        e.target == target && (e.role == Role::Baseline || e.decision == Some(Decision::Adopt))
    })
}

/// Checks that every eligible held-out item has all its repeats rated.
fn check_complete(
    items: &[&CorpusItem],
    targets: &[Target],
    side: &Side,
    path: &Path,
    baseline: bool,
) -> Result<(), StudyError> {
    let needed = side.repeats.max(MIN_REPEATS);
    for target in targets {
        let eligible = items.iter().filter(|i| target.burden(i).is_some());
        let missing = eligible.map(|i| side.missing(*target, i, needed)).sum();
        if missing > 0 {
            return Err(StudyError::Incomplete {
                path: path.to_owned(),
                baseline,
                target: *target,
                repeats: side.repeats,
                needed,
                missing,
            });
        }
    }
    Ok(())
}

/// Checks that a baseline run is of the estimator in use and the first of it.
fn check_baseline_run(
    request: &Request,
    targets: &[Target],
    side: &Side,
    ledger: &[Entry],
) -> Result<(), StudyError> {
    if request.baseline.is_some() {
        return Err(StudyError::BaselineWithBaseline);
    }
    let estimator = default_estimator_lib();
    let text = std::fs::read_to_string(&estimator).map_err(|e| StudyError::File {
        what: "estimator in use",
        path: estimator.clone(),
        message: e.to_string(),
    })?;
    if sha256(&text) != side.estimator_lib_sha256 {
        return Err(StudyError::NotTheEstimatorInUse {
            path: request.ratings.to_owned(),
            estimator,
        });
    }
    let ours = definition_sha256(side)?;
    let entered = ledger
        .iter()
        .find(|e| targets.contains(&e.target) && e.definition_sha256 == ours);
    match entered {
        Some(entry) => Err(StudyError::BaselineAlreadyScored {
            candidate: entry.candidate.clone(),
            target: entry.target,
            date: entry.date,
        }),
        None => Ok(()),
    }
}

/// Checks that a candidate has not had its run, and is compared with the
/// baseline in place.
fn check_candidate_run(
    request: &Request,
    candidate: &Candidate,
    targets: &[Target],
    baseline: Option<&Side>,
    ledger: &[Entry],
) -> Result<(), StudyError> {
    let entered = ledger
        .iter()
        .find(|e| targets.contains(&e.target) && e.candidate == candidate.name);
    if let Some(entry) = entered {
        return Err(StudyError::AlreadyScored {
            candidate: candidate.name.clone(),
            target: entry.target,
            date: entry.date,
        });
    }
    let placed = targets
        .iter()
        .map(|t| in_place(ledger, *t).ok_or(StudyError::NoBaselineInPlace(*t)))
        .collect::<Result<Vec<&Entry>, _>>()?;
    let theirs = baseline.map(definition_sha256).transpose()?;
    let other = |e: &&&Entry| theirs.as_ref() != Some(&e.definition_sha256);
    match placed.iter().find(other) {
        Some(entry) => Err(StudyError::NotTheBaseline {
            target: entry.target,
            given: request.baseline.map(PathBuf::from),
            in_place: entry.candidate.clone(),
            targets_differ: placed
                .iter()
                .any(|e| e.definition_sha256 != entry.definition_sha256),
        }),
        None => Ok(()),
    }
}

/// Scores a registered candidate on the held-out set of `study`, once every
/// check passed for every target. It writes nothing: enter
/// [`Sealed::entries`] with [`append`] before the result is shown.
///
/// # Errors
///
/// - [`StudyError::HeldOutTails`] when the misrated items are asked for;
/// - [`StudyError::NoCandidate`] and [`StudyError::UnknownCandidate`] when the
///   candidate is not given or not registered;
/// - [`StudyError::File`] when the registry's candidates or its ledger cannot
///   be read or are not what they should be, and for a baseline when the
///   estimator in use cannot be read;
/// - as for [`load_sides`] and [`definition_sha256`], for the ratings of either
///   side;
/// - [`StudyError::Incomplete`] when a side has fewer than [`MIN_REPEATS`]
///   repeats, or lacks one of them for an eligible item;
/// - for a candidate, [`StudyError::AlreadyScored`] when it has a ledger entry
///   for a target, [`StudyError::NoBaselineInPlace`] when the ledger has no
///   baseline for one, and [`StudyError::NotTheBaseline`] when no baseline is
///   given or another than the one in place;
/// - for a baseline, [`StudyError::BaselineWithBaseline`] when one is given to
///   compare it with, [`StudyError::NotTheEstimatorInUse`] when its prompts are
///   of another estimator, and [`StudyError::BaselineAlreadyScored`] when its
///   estimator and rater have a ledger entry for a target.
// docs/estimator-history-eval.md#the-held-out-set-and-its-ledger: what is
// refused, so that no run can be chosen by its result.
pub fn score(study: &Study, request: &Request) -> Result<Sealed, StudyError> {
    if request.tails {
        return Err(StudyError::HeldOutTails);
    }
    let name = request.candidate.ok_or(StudyError::NoCandidate)?;
    let candidate = load_candidates(request.registry)?
        .into_iter()
        .find(|c| c.name == name)
        .ok_or_else(|| StudyError::UnknownCandidate {
            name: name.to_owned(),
            path: request.registry.join(CANDIDATES_FILE),
        })?;
    let ledger = load_ledger(request.registry)?;
    let (side, baseline, targets) = load_sides(
        study,
        Split::Heldout,
        request.ratings,
        request.baseline,
        request.targets,
    )?;
    match candidate.role {
        Role::Baseline => check_baseline_run(request, &targets, &side, &ledger)?,
        Role::Decide | Role::Reference => {
            check_candidate_run(request, &candidate, &targets, baseline.as_ref(), &ledger)?;
        }
    }
    let at = |place: Place| -> Vec<&CorpusItem> {
        let items = study.items.iter();
        items.filter(|i| study.place(i) == place).collect()
    };
    let (tuning, projects) = (at(Place::HeldOutItem), at(Place::HeldOutProject));
    let held_out = [tuning.as_slice(), &projects].concat();
    check_complete(&held_out, &targets, &side, request.ratings, false)?;
    if let (Some(theirs), Some(path)) = (&baseline, request.baseline) {
        check_complete(&held_out, &targets, theirs, path, true)?;
    }

    let targets = targets
        .into_iter()
        .map(|target| {
            let of = |items: &[&CorpusItem]| {
                score_target(
                    study,
                    items,
                    target,
                    &side,
                    baseline.as_ref(),
                    request.index,
                )
            };
            let (tuning, heldout_projects) = (of(&tuning)?, of(&projects)?);
            let ruling = (candidate.role == Role::Decide)
                .then(|| decide(&tuning.stats, &heldout_projects.stats));
            Ok(SealedTarget {
                tuning,
                heldout_projects,
                ruling,
            })
        })
        .collect::<Result<_, StudyError>>()?;
    Ok(Sealed {
        candidate,
        side,
        baseline,
        targets,
    })
}

impl Sealed {
    /// The ledger entries of the run, scored on `date`: one for each target.
    ///
    /// # Errors
    ///
    /// As for [`definition_sha256`].
    pub fn entries(&self, date: Date) -> Result<Vec<Entry>, StudyError> {
        let ours = definition_sha256(&self.side)?;
        let theirs = self.baseline.as_ref().map(definition_sha256).transpose()?;
        let entry = |t: &SealedTarget| {
            let stats = &t.tuning.stats;
            let untested = t.ruling.iter().flat_map(|r| &r.untested);
            Entry {
                date,
                candidate: self.candidate.name.clone(),
                role: self.candidate.role,
                target: t.tuning.target,
                definition_sha256: ours.clone(),
                estimator_lib_sha256: self.side.estimator_lib_sha256.clone(),
                rater_models: self.side.models.iter().cloned().collect(),
                repeats: self.side.repeats,
                seconds_per_item: self.side.seconds_per_item(t.tuning.target).map(round4),
                peak_memory_bytes: self.side.peak_memory_bytes(t.tuning.target),
                baseline_definition_sha256: theirs.clone(),
                strata: stats
                    .strata
                    .iter()
                    .map(|s| StratumEntry {
                        stratum: s.name.clone(),
                        items: s.aucs.items,
                        rework: s.aucs.rework,
                        auc: s.aucs.auc.into(),
                        baseline_auc: s.aucs.baseline.map(Figure::from),
                        difference: s.aucs.difference.map(Figure::from),
                        rho: s.rho.into(),
                    })
                    .collect(),
                combined: CombinedEntry::of(stats),
                heldout_projects: CombinedEntry::of(&t.heldout_projects.stats),
                no_auc: [stats, &t.heldout_projects.stats]
                    .iter()
                    .flat_map(|s| s.no_auc.clone())
                    .collect(),
                untested_conditions: untested
                    .map(|c| UntestedCondition {
                        condition: c.condition,
                        stratum: c.stratum.clone(),
                    })
                    .collect(),
                decision: t.ruling.as_ref().map(|r| r.decision),
            }
        };
        Ok(self.targets.iter().map(entry).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::measure::estimate_history::stats::StratumStats;

    fn difference(interval: Option<(f64, f64)>) -> Option<Estimate> {
        Some(Estimate {
            value: Some(0.1),
            interval,
            se: Some(0.1),
        })
    }

    /// Strata with these intervals of the paired difference, and `combined`.
    fn stats(combined: Option<(f64, f64)>, strata: &[Option<(f64, f64)>]) -> StrataStats {
        let aucs = |interval| Aucs {
            difference: difference(interval),
            ..Aucs::default()
        };
        let strata = strata.iter().enumerate().map(|(i, s)| StratumStats {
            name: format!("s{i}"),
            aucs: aucs(*s),
            rho: Estimate::default(),
        });
        StrataStats {
            strata: strata.collect(),
            combined: aucs(combined),
            no_auc: Vec::new(),
            minimum_detectable: None,
        }
    }

    const ABOVE: Option<(f64, f64)> = Some((0.000_01, 0.4));
    const ACROSS: Option<(f64, f64)> = Some((-0.2, 0.2));
    const BELOW: Option<(f64, f64)> = Some((-0.4, -0.000_01));

    /// The decision, and which conditions failed and were not tested.
    fn ruling(tuning: &StrataStats, projects: &StrataStats) -> (Decision, String, String) {
        let r = decide(tuning, projects);
        let names = |checks: &[Check]| {
            let name = |c: &Check| {
                match (c.condition, c.stratum.as_deref()) {
                    (Condition::CombinedBetter, None) => "combined",
                    (Condition::NoStratumWorse, Some(stratum)) => stratum,
                    (Condition::HeldoutProjectsNotWorse, None) => "projects",
                    _ => panic!("{c:?}"),
                }
                .to_owned()
            };
            checks.iter().map(name).collect::<Vec<_>>().join(" ")
        };
        (r.decision, names(&r.failed), names(&r.untested))
    }

    #[test]
    fn a_candidate_is_adopted_only_when_every_condition_holds() {
        let is = |tuning: StrataStats, projects: StrataStats, decision, failed: &str| {
            assert_eq!(
                ruling(&tuning, &projects),
                (decision, failed.to_owned(), String::new())
            );
        };
        let across = || stats(ACROSS, &[ACROSS]);
        is(
            stats(ABOVE, &[ACROSS, ABOVE]),
            across(),
            Decision::Adopt,
            "",
        );
        is(
            stats(ACROSS, &[ABOVE]),
            across(),
            Decision::Keep,
            "combined",
        );
        // An interval that ends at zero is not entirely above or below it.
        is(
            stats(Some((0.0, 0.3)), &[ABOVE]),
            across(),
            Decision::Keep,
            "combined",
        );
        is(
            stats(ABOVE, &[Some((-0.3, 0.0))]),
            stats(Some((-0.3, 0.0)), &[]),
            Decision::Adopt,
            "",
        );
        is(
            stats(ABOVE, &[ABOVE, BELOW]),
            across(),
            Decision::Keep,
            "s1",
        );
        is(
            stats(ABOVE, &[ABOVE]),
            stats(BELOW, &[]),
            Decision::Keep,
            "projects",
        );
        // A stratum of the held-out projects has no condition of its own.
        is(
            stats(ABOVE, &[ABOVE]),
            stats(ACROSS, &[BELOW]),
            Decision::Adopt,
            "",
        );
        is(
            stats(BELOW, &[BELOW]),
            stats(BELOW, &[]),
            Decision::Keep,
            "combined s0 projects",
        );
    }

    #[test]
    fn a_condition_that_cannot_be_tested_is_named_and_does_not_decide() {
        let got = ruling(&stats(ABOVE, &[ABOVE, None]), &stats(None, &[]));
        assert_eq!(
            got,
            (Decision::Adopt, String::new(), "s1 projects".to_owned())
        );
        // The first is the exception: a better candidate has to be shown.
        let got = ruling(&stats(None, &[ABOVE]), &stats(ACROSS, &[]));
        assert_eq!(
            got,
            (Decision::Keep, "combined".to_owned(), "combined".to_owned())
        );
        let mut nothing_compared = stats(ABOVE, &[ABOVE]);
        nothing_compared.combined.difference = None;
        assert_eq!(
            ruling(&nothing_compared, &stats(ACROSS, &[])).0,
            Decision::Keep
        );
    }

    #[test]
    fn the_ledger_keeps_every_line_and_refuses_one_it_cannot_read() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert_eq!(load_ledger(dir.path()), Ok(Vec::new()), "not there yet");
        let combined = CombinedEntry::of(&stats(ABOVE, &[]));
        let entry = |candidate: &str| Entry {
            date: jiff::civil::date(2026, 1, 2),
            candidate: candidate.to_owned(),
            role: Role::Decide,
            target: Target::Planning,
            definition_sha256: "definition".to_owned(),
            estimator_lib_sha256: "lib".to_owned(),
            rater_models: vec!["a-model".to_owned()],
            repeats: 3,
            seconds_per_item: None,
            peak_memory_bytes: None,
            baseline_definition_sha256: None,
            strata: Vec::new(),
            combined: combined.clone(),
            heldout_projects: combined.clone(),
            no_auc: vec!["A/effort".to_owned()],
            untested_conditions: vec![UntestedCondition {
                condition: Condition::NoStratumWorse,
                stratum: Some("A/effort".to_owned()),
            }],
            decision: Some(Decision::Keep),
        };
        append(dir.path(), &[entry("one"), entry("two")]).expect("append");
        // An editor that leaves out the last newline.
        let path = dir.path().join(LEDGER_FILE);
        let text = std::fs::read_to_string(&path).expect("ledger");
        std::fs::write(&path, text.trim_end()).expect("write");
        append(dir.path(), &[entry("three")]).expect("append");
        assert_eq!(
            load_ledger(dir.path()),
            Ok(vec![entry("one"), entry("two"), entry("three")])
        );

        let text = std::fs::read_to_string(&path).expect("ledger");
        std::fs::write(&path, format!("{text}{{\"candidate\":\"four\"}}")).expect("write");
        let e = load_ledger(dir.path()).expect_err("a line cut short");
        assert!(e.to_string().contains("line 4 is no entry"), "{e}");
    }
}
