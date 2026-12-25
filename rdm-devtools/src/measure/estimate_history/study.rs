//! A study: the corpora an estimator is judged on, which project serves what,
//! and the checks that everything read belongs to it.
//!
//! The rule that sorts the projects depends on the corpora's counts alone
//! ([`select`]). What it gave is committed as `heldout-projects.json`, and a
//! study does not load without it. A project is named by its label everywhere
//! outside the local files, because the projects are private.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use jiff::civil::Date;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use super::corpus::{CorpusItem, item_label, load_corpus};
use super::target::Target;
use crate::measure::checkout_root;

/// The project that always tunes, and needs no label.
pub const RDM: &str = "rdm";

/// The registry file [`select`]'s result is committed as.
pub const SELECTION_FILE: &str = "heldout-projects.json";

/// The registry file that names who may be scored on the held-out set.
pub const CANDIDATES_FILE: &str = "holdout-candidates.json";

/// The committed registry: `<checkout>/tests/fixtures/estimate-history`.
#[must_use]
pub fn default_registry() -> PathBuf {
    checkout_root().join("tests/fixtures/estimate-history")
}

/// Why a study cannot be used as asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StudyError {
    /// A corpus cannot be read, or holds a record that is not valid.
    Corpus(String),
    /// A file of the study cannot be read, or is not what it should be.
    File {
        /// What the file is for.
        what: &'static str,
        /// The file.
        path: PathBuf,
        /// What is wrong with it.
        message: String,
    },
    /// An item occurs twice in the corpora.
    DuplicateItem(String),
    /// A project of the corpora has no label.
    NoLabel(String),
    /// Two projects have the same label.
    SharedLabel(String),
    /// The committed selection does not exist.
    NoSelection(PathBuf),
    /// The committed selection is not what the rule gives.
    SelectionDiffers {
        /// The file.
        path: PathBuf,
        /// Each difference.
        differences: Vec<String>,
    },
    /// The estimator module could not build a prompt.
    Estimator(String),
    /// The estimator's own text names a held-out item.
    NamesHeldOutItem {
        /// The item.
        item: String,
        /// The stem or title found.
        name: String,
    },
    /// A ratings file cannot be read, or holds nothing to score.
    Ratings(String),
    /// A rating is of an item the corpora do not have.
    UnknownItem(String),
    /// A rating is of an item outside the split that is scored.
    OutsideSplit {
        /// The item.
        item: String,
        /// Where it stands.
        place: Place,
    },
    /// The ratings of one file cannot be scored as one.
    MixedRatings {
        /// The file.
        path: PathBuf,
        /// What it has more than one of.
        what: &'static str,
    },
    /// A ratings file has no rating for a target that is scored.
    NoTarget {
        /// The file.
        path: PathBuf,
        /// The target.
        target: Target,
    },
    /// The misrated items of the held-out set were asked for.
    HeldOutTails,
    /// A held-out run does not say whose it is.
    NoCandidate,
    /// The candidate is not one of those named in advance.
    UnknownCandidate {
        /// The name given.
        name: String,
        /// The file that names the candidates.
        path: PathBuf,
    },
    /// Held-out items lack some of their ratings.
    Incomplete {
        /// The ratings.
        path: PathBuf,
        /// Whether they are the baseline's.
        baseline: bool,
        /// The target.
        target: Target,
        /// How often the items were rated.
        repeats: usize,
        /// The fewest repeats there must be.
        needed: usize,
        /// The ratings that are missing or ungraded.
        missing: usize,
    },
    /// The candidate has had its run for a target.
    AlreadyScored {
        /// The candidate.
        candidate: String,
        /// The target.
        target: Target,
        /// When.
        date: Date,
    },
    /// The ledger has no baseline to compare with.
    NoBaselineInPlace(Target),
    /// The baseline given is not the one in place, or none was given.
    NotTheBaseline {
        /// The target.
        target: Target,
        /// The ratings given.
        given: Option<PathBuf>,
        /// The candidate whose ratings are the baseline.
        in_place: String,
        /// Whether the targets that are scored have different ones.
        targets_differ: bool,
    },
    /// The baseline was scored against another one.
    BaselineWithBaseline,
    /// A baseline's prompts are not from the estimator in use.
    NotTheEstimatorInUse {
        /// The ratings.
        path: PathBuf,
        /// The estimator in use.
        estimator: PathBuf,
    },
    /// The baseline's estimator and rater have had their run for a target.
    BaselineAlreadyScored {
        /// The candidate that run was of.
        candidate: String,
        /// The target.
        target: Target,
        /// When.
        date: Date,
    },
}

impl std::fmt::Display for StudyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Corpus(message) | Self::Estimator(message) | Self::Ratings(message) => {
                f.write_str(message)
            }
            Self::File {
                what,
                path,
                message,
            } => write!(f, "cannot use the {what} {}: {message}", path.display()),
            Self::DuplicateItem(item) => write!(
                f,
                "{item} occurs twice in the corpora; give each --corpus once, and each project in one of them"
            ),
            Self::NoLabel(project) => write!(
                f,
                "the project {project:?} has no label; add one to the --projects file"
            ),
            Self::SharedLabel(label) => write!(
                f,
                "two projects have the label {label:?}; give each its own in the --projects file"
            ),
            Self::NoSelection(path) => write!(
                f,
                "{} does not exist; write it with `estimate-eval select --out`, and commit it before any rating",
                path.display()
            ),
            Self::SelectionDiffers { path, differences } => write!(
                f,
                "{} is not what the rule gives for this corpus: {}",
                path.display(),
                differences.join("; ")
            ),
            Self::NamesHeldOutItem { item, name } => write!(
                f,
                "the estimator's prompt contains {name:?}, the name of the held-out item {item}; take the example out, or its ratings of the held-out items prove nothing"
            ),
            Self::UnknownItem(item) => write!(
                f,
                "there is a rating of {item}, which is not in the corpora; give every --corpus the prompts were built from"
            ),
            Self::OutsideSplit { item, place } => match place {
                Place::LeftOut => write!(
                    f,
                    "there is a rating of {item}, whose project is left out of the study"
                ),
                Place::Dev => write!(
                    f,
                    "there is a rating of {item}, a dev item; --holdout scores the ratings of the prompts of --split heldout only"
                ),
                Place::HeldOutItem | Place::HeldOutProject => write!(
                    f,
                    "there is a rating of {item}, which is held out; pass --holdout to score a registered candidate on the held-out set, which it may do once"
                ),
            },
            Self::MixedRatings { path, what } => write!(
                f,
                "{} has ratings of two {what}; rate each into a file of its own",
                path.display()
            ),
            Self::NoTarget { path, target } => write!(
                f,
                "{} has no rating for the {target} target; score the targets it has with --target",
                path.display()
            ),
            Self::HeldOutTails => f.write_str(
                "--tails is for the dev split; a prompt that was mended by its misrated held-out items could not be judged on them",
            ),
            Self::NoCandidate => f.write_str(
                "--holdout needs --candidate, the name of who is scored",
            ),
            Self::UnknownCandidate { name, path } => write!(
                f,
                "{name:?} is not among the candidates in {}; they are named there before any is scored",
                path.display()
            ),
            Self::Incomplete {
                path,
                baseline,
                target,
                repeats,
                needed,
                missing,
            } => write!(
                f,
                "the {} ratings in {} have {repeats} repeat(s), and {missing} of their ratings for the {target} target are missing or ungraded; run `estimate-eval rate` into it again with --repeats {needed}",
                if *baseline { "baseline's" } else { "candidate's" },
                path.display()
            ),
            Self::AlreadyScored {
                candidate,
                target,
                date,
            } => write!(
                f,
                "{candidate} was scored on the held-out set for the {target} target on {date}; it has one run for each target"
            ),
            Self::NoBaselineInPlace(target) => write!(
                f,
                "the ledger has no baseline for the {target} target; score the estimator in use with --candidate baseline first"
            ),
            Self::NotTheBaseline {
                target,
                given,
                in_place,
                targets_differ,
            } => {
                match given {
                    Some(path) => write!(
                        f,
                        "{} does not have the ratings of the baseline in place for the {target} target; pass those of {in_place:?} as --baseline",
                        path.display()
                    )?,
                    None => write!(
                        f,
                        "the {target} target is compared with the baseline in place; pass the ratings of {in_place:?} as --baseline"
                    )?,
                }
                if *targets_differ {
                    f.write_str(
                        ". The two targets have different baselines, so score each in a command of its own with --target",
                    )?;
                }
                Ok(())
            }
            Self::BaselineWithBaseline => f.write_str(
                "the baseline is compared with nothing; leave out --baseline",
            ),
            Self::NotTheEstimatorInUse { path, estimator } => write!(
                f,
                "the prompts of {} were not built with {}, the estimator in use, so they cannot be the baseline's",
                path.display(),
                estimator.display()
            ),
            Self::BaselineAlreadyScored {
                candidate,
                target,
                date,
            } => write!(
                f,
                "the ledger has this estimator and rater for the {target} target already, scored as {candidate:?} on {date}"
            ),
        }
    }
}

impl std::error::Error for StudyError {}

fn read_json<T: DeserializeOwned>(what: &'static str, path: &Path) -> Result<T, StudyError> {
    let file = |message: String| StudyError::File {
        what,
        path: path.to_owned(),
        message,
    };
    let text = std::fs::read_to_string(path).map_err(|e| file(e.to_string()))?;
    serde_json::from_str(&text).map_err(|e| file(e.to_string()))
}

/// What a project serves for, in both targets alike.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Group {
    /// Prompts are tuned on its dev items and judged on its held-out items.
    Tuning,
    /// All its items are held out.
    HeldOut,
    /// It is not used: too little of it was reviewed.
    LeftOut,
}

/// The eligible items of a project for one target.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Counts {
    /// Those with rework.
    pub rework: usize,
    /// Those without.
    pub no_rework: usize,
}

impl Counts {
    fn total(self) -> usize {
        self.rework + self.no_rework
    }
}

/// The numbers of the rule that sorts the projects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Rule {
    /// The fewest rework items a project qualifies with, for each target.
    pub min_rework: usize,
    /// The fewest no-rework items.
    pub min_no_rework: usize,
    /// How many projects tune, rdm included.
    pub tuning_projects: usize,
}

/// The rule.
pub const RULE: Rule = Rule {
    min_rework: 5,
    min_no_rework: 5,
    tuning_projects: 2,
};

impl Rule {
    fn qualifies(self, counts: Counts) -> bool {
        counts.rework >= self.min_rework && counts.no_rework >= self.min_no_rework
    }
}

/// One project of a [`Selection`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SelectedProject {
    /// Its label.
    pub label: String,
    /// What it serves for.
    pub group: Group,
    /// Its eligible items for [`Target::Planning`].
    pub planning: Counts,
    /// Its eligible items for [`Target::Implementation`].
    pub implementation: Counts,
}

/// What the rule gives for a set of corpora.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Selection {
    /// The rule.
    pub rule: Rule,
    /// The projects, by group and label.
    pub projects: Vec<SelectedProject>,
}

/// The label of each project of a study.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Labels(BTreeMap<String, String>);

impl Labels {
    /// Reads the local JSON object that maps a project's name to its label.
    ///
    /// # Errors
    ///
    /// [`StudyError::File`] when it cannot be read or is no such object, and
    /// [`StudyError::SharedLabel`] when two projects have the same label.
    pub fn load(path: &Path) -> Result<Self, StudyError> {
        Self::new(read_json("project labels", path)?)
    }

    fn new(mut labels: BTreeMap<String, String>) -> Result<Self, StudyError> {
        labels
            .entry(RDM.to_owned())
            .or_insert_with(|| RDM.to_owned());
        let mut seen = BTreeSet::new();
        for label in labels.values() {
            if !seen.insert(label) {
                return Err(StudyError::SharedLabel(label.clone()));
            }
        }
        Ok(Self(labels))
    }

    /// The label of `project`, if it has one.
    #[must_use]
    pub fn get(&self, project: &str) -> Option<&str> {
        self.0.get(project).map(String::as_str)
    }

    /// The label of `project`.
    ///
    /// # Errors
    ///
    /// [`StudyError::NoLabel`] when it has none.
    pub fn of(&self, project: &str) -> Result<&str, StudyError> {
        self.0
            .get(project)
            .map(String::as_str)
            .ok_or_else(|| StudyError::NoLabel(project.to_owned()))
    }
}

/// Reads the corpora into one list, in the order given.
///
/// # Errors
///
/// [`StudyError::Corpus`] when one cannot be read or holds a record that is not
/// valid, and [`StudyError::DuplicateItem`] when an item occurs twice.
pub fn load_corpora(paths: &[PathBuf]) -> Result<Vec<CorpusItem>, StudyError> {
    let mut items: Vec<CorpusItem> = Vec::new();
    for path in paths {
        items.extend(load_corpus(path).map_err(StudyError::Corpus)?);
    }
    let mut seen = BTreeSet::new();
    for item in &items {
        if !seen.insert((&item.project, &item.id)) {
            return Err(StudyError::DuplicateItem(item_label(
                &item.project,
                &item.id,
            )));
        }
    }
    drop(seen);
    Ok(items)
}

/// Sorts the projects of `items` into groups, counting every eligible item of
/// both splits.
///
/// # Errors
///
/// [`StudyError::NoLabel`] when a project has no label.
// docs/estimator-history-eval.md#project-groups: the rule reads counts only,
// never a rating, and is the same for both targets.
pub fn select(items: &[CorpusItem], labels: &Labels) -> Result<Selection, StudyError> {
    let mut counted: BTreeMap<&str, [Counts; 2]> = BTreeMap::new();
    for item in items {
        let counts = counted.entry(&item.project).or_default();
        for (target, count) in Target::ALL.into_iter().zip(counts) {
            match target.burden(item) {
                Some(0) => count.no_rework += 1,
                Some(_) => count.rework += 1,
                None => {}
            }
        }
    }
    let mut projects = Vec::new();
    for (project, [planning, implementation]) in counted {
        let qualifies = RULE.qualifies(planning) && RULE.qualifies(implementation);
        projects.push(SelectedProject {
            label: labels.of(project)?.to_owned(),
            group: match (project == RDM, qualifies) {
                (true, _) => Group::Tuning,
                (false, true) => Group::HeldOut,
                (false, false) => Group::LeftOut,
            },
            planning,
            implementation,
        });
    }
    // The other tuning projects: of those that qualify the ones with the most
    // rework, then the most items, then the first label.
    let mut others: Vec<&mut SelectedProject> = projects
        .iter_mut()
        .filter(|p| p.group == Group::HeldOut)
        .collect();
    others.sort_by_key(|p| {
        let rework = p.planning.rework + p.implementation.rework;
        let items = p.planning.total() + p.implementation.total();
        (std::cmp::Reverse((rework, items)), p.label.clone())
    });
    for p in others.into_iter().take(RULE.tuning_projects - 1) {
        p.group = Group::Tuning;
    }
    projects.sort_by(|a, b| (a.group, &a.label).cmp(&(b.group, &b.label)));
    Ok(Selection {
        rule: RULE,
        projects,
    })
}

fn describe(p: Option<&SelectedProject>) -> String {
    p.map_or_else(
        || "absent".to_owned(),
        |p| {
            let group = match p.group {
                Group::Tuning => "tuning",
                Group::HeldOut => "held-out",
                Group::LeftOut => "left-out",
            };
            let counts = |c: Counts| format!("{}/{}", c.rework, c.no_rework);
            format!(
                "{group}, planning {}, implementation {}",
                counts(p.planning),
                counts(p.implementation)
            )
        },
    )
}

/// Reads the selection committed at `path`.
fn read_selection(path: &Path) -> Result<Selection, StudyError> {
    if !path.exists() {
        return Err(StudyError::NoSelection(path.to_owned()));
    }
    read_json("selection of held-out projects", path)
}

/// Checks that the selection committed at `path` is `computed`.
fn check_selection(path: &Path, computed: &Selection) -> Result<(), StudyError> {
    let committed = read_selection(path)?;
    if committed == *computed {
        return Ok(());
    }
    let mut differences = Vec::new();
    if committed.rule != computed.rule {
        differences.push("it has another rule".to_owned());
    }
    let labels: BTreeSet<&String> = committed
        .projects
        .iter()
        .chain(&computed.projects)
        .map(|p| &p.label)
        .collect();
    for label in labels {
        let of = |s: &'_ Selection| describe(s.projects.iter().find(|p| p.label == *label));
        let (has, gives) = (of(&committed), of(computed));
        if has != gives {
            differences.push(format!(
                "{label} is [{has}] there and [{gives}] by the rule"
            ));
        }
    }
    if differences.is_empty() {
        differences.push("it lists the projects in another order or twice".to_owned());
    }
    Err(StudyError::SelectionDiffers {
        path: path.to_owned(),
        differences,
    })
}

/// Where an item stands in a study.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Place {
    /// A dev item of a tuning project.
    Dev,
    /// A held-out item of a tuning project.
    HeldOutItem,
    /// Any item of a held-out project.
    HeldOutProject,
    /// Any item of a project that is not used.
    LeftOut,
}

/// The two sets of items that may be rated and scored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Split {
    /// The dev items of the tuning projects, which prompts are tuned on.
    Dev,
    /// The held-out items of the tuning projects and every item of the
    /// held-out projects, which a finished candidate is judged on once.
    Heldout,
}

impl Split {
    /// Whether an item at `place` is in the split.
    #[must_use]
    pub fn holds(self, place: Place) -> bool {
        match self {
            Self::Dev => place == Place::Dev,
            Self::Heldout => matches!(place, Place::HeldOutItem | Place::HeldOutProject),
        }
    }
}

/// The corpora, their projects' labels, and the groups.
#[derive(Debug, Clone)]
pub struct Study {
    /// Every item, in corpus order.
    pub items: Vec<CorpusItem>,
    labels: Labels,
    groups: BTreeMap<String, Group>,
}

impl Study {
    /// Loads a study and checks it against the committed selection in
    /// `registry`.
    ///
    /// # Errors
    ///
    /// As for [`load_corpora`], [`Labels::load`] and [`select`];
    /// [`StudyError::NoSelection`] when there is no committed selection,
    /// [`StudyError::File`] when it cannot be read or is no selection, and
    /// [`StudyError::SelectionDiffers`] when it is not what the rule gives.
    pub fn load(corpora: &[PathBuf], projects: &Path, registry: &Path) -> Result<Self, StudyError> {
        let labels = Labels::load(projects)?;
        let items = load_corpora(corpora)?;
        let selection = select(&items, &labels)?;
        check_selection(&registry.join(SELECTION_FILE), &selection)?;
        Self::new(items, labels, &selection)
    }

    /// The study of `items` whose projects are named by their labels, to fit a
    /// formula on. They may be more or fewer than those the selection in
    /// `registry` was made of, so it is not checked against them. A project it
    /// does not name tunes. The labels of those are given beside the study.
    ///
    /// # Errors
    ///
    /// [`StudyError::NoSelection`] when there is no committed selection, and
    /// [`StudyError::File`] when it cannot be read or is no selection.
    // docs/estimator-history-eval.md#project-groups: what is held out from the
    // tuning of a prompt is held out from a fit too.
    pub fn of_labels(
        items: Vec<CorpusItem>,
        registry: &Path,
    ) -> Result<(Self, BTreeSet<String>), StudyError> {
        let selection = read_selection(&registry.join(SELECTION_FILE))?;
        let labels: BTreeSet<&String> = items.iter().map(|i| &i.project).collect();
        let named: BTreeMap<&str, Group> = selection
            .projects
            .iter()
            .map(|p| (p.label.as_str(), p.group))
            .collect();
        let group = |label: &str| named.get(label).copied().unwrap_or(Group::Tuning);
        let groups = labels.iter().map(|l| ((*l).clone(), group(l))).collect();
        let is_new = |label: &&&String| !named.contains_key(label.as_str());
        let new = labels.iter().filter(is_new).map(|l| (*l).clone()).collect();
        let labels = labels
            .iter()
            .map(|l| ((*l).clone(), (*l).clone()))
            .collect();
        let study = Self {
            items,
            labels: Labels(labels),
            groups,
        };
        Ok((study, new))
    }

    fn new(
        items: Vec<CorpusItem>,
        labels: Labels,
        selection: &Selection,
    ) -> Result<Self, StudyError> {
        let by_label: BTreeMap<&str, Group> = selection
            .projects
            .iter()
            .map(|p| (p.label.as_str(), p.group))
            .collect();
        let mut groups = BTreeMap::new();
        for item in &items {
            let group = by_label.get(labels.of(&item.project)?).copied();
            groups.insert(item.project.clone(), group.unwrap_or(Group::LeftOut));
        }
        Ok(Self {
            items,
            labels,
            groups,
        })
    }

    /// Where `item` stands.
    // docs/estimator-history-eval.md#project-groups: a held-out project is
    // held out whole, whatever split its items have in the corpus.
    #[must_use]
    pub fn place(&self, item: &CorpusItem) -> Place {
        match self.groups.get(&item.project) {
            Some(Group::Tuning) if item.split == "heldout" => Place::HeldOutItem,
            Some(Group::Tuning) => Place::Dev,
            Some(Group::HeldOut) => Place::HeldOutProject,
            Some(Group::LeftOut) | None => Place::LeftOut,
        }
    }

    /// The stratum of `item`: its project's label and its era.
    ///
    /// # Errors
    ///
    /// [`StudyError::NoLabel`] for an item of a project the study does not
    /// have.
    pub fn stratum(&self, item: &CorpusItem) -> Result<String, StudyError> {
        Ok(format!("{}/{}", self.labels.of(&item.project)?, item.era))
    }
}

/// What a candidate on the held-out set is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Role {
    /// The estimator in place, which others are compared with.
    Baseline,
    /// It is adopted or not by the decision rule.
    Decide,
    /// It is measured and never adopted.
    Reference,
}

/// Who may be scored on the held-out set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Candidate {
    /// Its name.
    pub name: String,
    /// What it is for.
    pub role: Role,
}

/// Reads the candidates named in `registry`.
///
/// # Errors
///
/// [`StudyError::File`] when the file cannot be read or is no list of
/// candidates.
pub fn load_candidates(registry: &Path) -> Result<Vec<Candidate>, StudyError> {
    read_json("held-out candidates", &registry.join(CANDIDATES_FILE))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::measure::estimate_history::corpus::tests::{item, plan_snapshot};
    use crate::measure::estimate_history::corpus::{Outcome, StageOutcome};

    fn labels(of: &[(&str, &str)]) -> Labels {
        let of = of.iter().map(|(p, l)| ((*p).to_owned(), (*l).to_owned()));
        Labels::new(of.collect()).expect("labels")
    }

    /// Items of `project`, `n` of each: with rework in both stages, and
    /// without.
    fn project(project: &str, rework: usize, clean: usize) -> Vec<CorpusItem> {
        (0..rework + clean)
            .map(|i| {
                let n = u32::from(i < rework);
                let stage = StageOutcome {
                    observed: true,
                    review_rounds: 1,
                    changes_requested: n,
                    burden: Some(n),
                    ..StageOutcome::default()
                };
                CorpusItem {
                    project: project.to_owned(),
                    plan: Some(plan_snapshot("p")),
                    plan_absent: None,
                    planning: stage,
                    implementation: stage,
                    ..item(&format!("task/t{i}"), "effort", Outcome::default())
                }
            })
            .collect()
    }

    fn groups(items: &[CorpusItem], labels: &Labels) -> Vec<(String, Group)> {
        let s = select(items, labels).expect("selection");
        s.projects.into_iter().map(|p| (p.label, p.group)).collect()
    }

    #[test]
    fn ties_for_the_tuning_project_go_to_more_items_then_the_first_label() {
        let of = labels(&[("x", "A"), ("y", "B"), ("z", "C")]);
        let want = |tuning: &str, held: [&str; 2]| {
            vec![
                (tuning.to_owned(), Group::Tuning),
                (held[0].to_owned(), Group::HeldOut),
                (held[1].to_owned(), Group::HeldOut),
            ]
        };
        let more_items = [project("x", 6, 9), project("y", 6, 10), project("z", 5, 50)];
        assert_eq!(groups(&more_items.concat(), &of), want("B", ["A", "C"]));
        let same = [project("z", 6, 9), project("y", 6, 9), project("x", 5, 50)];
        assert_eq!(groups(&same.concat(), &of), want("B", ["A", "C"]));
    }

    #[test]
    fn rdm_tunes_whatever_its_counts_and_beside_it_one_more() {
        let of = labels(&[("x", "A"), ("y", "B")]);
        let items = [
            project("rdm", 0, 2),
            project("x", 5, 5),
            project("y", 4, 90),
        ];
        assert_eq!(
            groups(&items.concat(), &of),
            [
                ("A".to_owned(), Group::Tuning),
                ("rdm".to_owned(), Group::Tuning),
                ("B".to_owned(), Group::LeftOut),
            ]
        );
    }

    #[test]
    fn a_held_out_project_is_held_out_whole() {
        let of = labels(&[("x", "A"), ("y", "B"), ("z", "C")]);
        let items = [
            project("rdm", 9, 9),
            project("x", 9, 9),
            project("y", 5, 5),
            project("z", 1, 1),
        ]
        .concat();
        let selection = select(&items, &of).expect("selection");
        let study = Study::new(items, of, &selection).expect("study");
        let mut seen = BTreeMap::<_, BTreeSet<_>>::new();
        for item in &study.items {
            let stratum = study.stratum(item).expect("a label");
            seen.entry(stratum)
                .or_default()
                .insert((item.split.clone(), study.place(item)));
        }
        let both = |dev, held: Place| {
            BTreeSet::from([("dev".to_owned(), dev), ("heldout".to_owned(), held)])
        };
        assert_eq!(seen["rdm/effort"], both(Place::Dev, Place::HeldOutItem));
        assert_eq!(seen["A/effort"], both(Place::Dev, Place::HeldOutItem));
        let held = both(Place::HeldOutProject, Place::HeldOutProject);
        assert_eq!(seen["B/effort"], held);
        assert!(seen["C/effort"].iter().all(|(_, p)| *p == Place::LeftOut));
        assert!(!Split::Dev.holds(Place::LeftOut) && !Split::Heldout.holds(Place::LeftOut));
    }

    #[test]
    fn two_projects_cannot_share_a_label() {
        let shared = |of: &[(&str, &str)]| {
            Labels::new(
                of.iter()
                    .map(|(p, l)| ((*p).to_owned(), (*l).to_owned()))
                    .collect(),
            )
        };
        let error = |l: &str| Err(StudyError::SharedLabel(l.to_owned()));
        assert_eq!(shared(&[("x", "A"), ("y", "A")]), error("A"));
        assert_eq!(shared(&[("x", "rdm")]), error("rdm"));
    }

    #[test]
    fn the_candidates_are_read_with_their_roles() {
        let dir = tempfile::tempdir().expect("tempdir");
        let write = |text: &str| {
            std::fs::write(dir.path().join(CANDIDATES_FILE), text).expect("write");
            load_candidates(dir.path())
        };
        let got = write(r#"[{"name":"now","role":"baseline"},{"name":"new","role":"decide"}]"#);
        let named = |name: &str, role| Candidate {
            name: name.to_owned(),
            role,
        };
        assert_eq!(
            got,
            Ok(vec![
                named("now", Role::Baseline),
                named("new", Role::Decide)
            ])
        );
        let e = write(r#"[{"name":"new","role":"winner"}]"#).expect_err("no such role");
        assert!(e.to_string().contains("winner"), "{e}");
    }
}
