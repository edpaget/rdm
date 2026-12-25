//! `rdm-measure fit-estimator`: from the history of plan repos to the
//! coefficients of the formula, and a report on them.
//!
//! The history comes from plan repos that are mined here, or from corpora that
//! were mined before. Only projects with a label are read, and everywhere from
//! there on a project goes by its label.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};

use rdm_kernel::store::VersionedStore;

use super::corpus::CorpusItem;
use super::fit::report::{Recorded, Report, Scored, Section};
use super::fit::{Census, FitItem, Fitted, Observed, OutOfFold, fit};
use super::forms::form_with;
use super::formula::{Coefficients, FORMAT, RATED_AT, ScorerId, Scores, TargetFormula};
use super::local_scorer::RequestForm;
use super::miner::{EraBounds, MineOptions, mine};
use super::rate::{Rating, Usage};
use super::score::{difficulty_ordinal, unit};
use super::scorer::sha256;
use super::scores::{Cache, Figures, Job, Run, ScoreOptions, Scorer, jobs, score};
use super::stats::{Row, StrataStats, Stratum, score_strata};
use super::study::{Labels, Place, Split, Study, load_corpora};
use super::target::Target;

/// The items of one source. Those of a project without a label are left out.
#[derive(Debug, Clone, Default)]
pub struct Source {
    /// The items, each with its project's label for the project.
    items: Vec<CorpusItem>,
    /// The name of each project, by its label.
    names: BTreeMap<String, String>,
}

impl Source {
    /// Mines the plan repo that the command calls `repo`. A label is looked up
    /// for `<repo>/<project>` first, then for the project alone.
    ///
    /// # Errors
    ///
    /// When the plan repo cannot be read.
    pub fn mined(
        store: &(impl VersionedStore + Sync),
        repo: &str,
        labels: &Labels,
    ) -> Result<Self, String> {
        let label = |project: &str| {
            labels
                .get(&format!("{repo}/{project}"))
                .or_else(|| labels.get(project))
        };
        let projects: Vec<String> = rdm_core::ops::project::list_projects(store)
            .map_err(|e| format!("cannot list the projects of the plan repo {repo}: {e}"))?
            .into_iter()
            .filter(|p| label(p).is_some())
            .collect();
        if projects.is_empty() {
            return Ok(Self::default());
        }
        // docs/guides/refit-estimator.md#what-you-need: a plan repo that needs
        // other settings is mined on its own first, and given as a corpus.
        let mined = mine(
            store,
            &MineOptions {
                projects,
                exclusions: Vec::new(),
                eras: EraBounds::default(),
                index: Vec::new(),
                tokens: None,
                concurrency: 6,
            },
        )?;
        Ok(Self::labelled(mined.items, &label))
    }

    /// Reads corpora that were mined before.
    ///
    /// # Errors
    ///
    /// As for [`load_corpora`].
    pub fn corpora(paths: &[PathBuf], labels: &Labels) -> Result<Self, String> {
        let items = load_corpora(paths).map_err(|e| e.to_string())?;
        Ok(Self::labelled(items, &|project| labels.get(project)))
    }

    fn labelled<'l>(items: Vec<CorpusItem>, label: &dyn Fn(&str) -> Option<&'l str>) -> Self {
        let mut source = Self::default();
        for item in items {
            if let Some(label) = label(&item.project) {
                source.names.insert(label.to_owned(), item.project.clone());
                source.items.push(CorpusItem {
                    project: label.to_owned(),
                    ..item
                });
            }
        }
        source
    }
}

/// All the items a formula may be fitted on.
#[derive(Debug, Clone)]
pub struct History {
    study: Study,
    /// The projects that the committed selection does not know.
    new: BTreeSet<String>,
    names: BTreeMap<String, String>,
}

impl History {
    /// Puts the `sources` together, and sorts their projects by the selection
    /// in `registry`.
    ///
    /// # Errors
    ///
    /// When two sources have a project with the same label, when none has a
    /// project with a label, and as for [`Study::of_labels`].
    pub fn new(sources: Vec<Source>, registry: &Path) -> Result<Self, String> {
        let mut items = Vec::new();
        let mut names = BTreeMap::new();
        for source in sources {
            items.extend(source.items);
            for (label, name) in source.names {
                if names.insert(label.clone(), name).is_some() {
                    return Err(format!(
                        "two sources have a project labelled {label:?}; give each a label of its own in the --projects file, under \"<name>/<project>\" where two plan repos have projects of the same name"
                    ));
                }
            }
        }
        if items.is_empty() {
            return Err(
                "no finished item belongs to a project with a label; name the projects to use in the --projects file".to_owned(),
            );
        }
        let (study, new) = Study::of_labels(items, registry).map_err(|e| e.to_string())?;
        Ok(Self { study, new, names })
    }
}

/// Where the scores come from.
pub enum Answers<'a> {
    /// A scorer, which is made only once there is something to score.
    Scorer {
        /// Makes it.
        make: &'a dyn Fn() -> Result<Scorer, String>,
        /// How it is run.
        options: ScoreOptions,
    },
    /// A file that holds those of one scorer.
    File(Cache),
}

/// The source of the scores once it is known who gives them.
enum Ready<'a> {
    Asked(Scorer, &'a ScoreOptions),
    Read(ScorerId, Box<dyn RequestForm>, &'a Cache),
}

impl<'a> Ready<'a> {
    fn new(answers: &'a Answers<'_>) -> Result<Self, String> {
        match answers {
            Answers::Scorer { make, options } => Ok(Self::Asked(make()?, options)),
            Answers::File(cache) => {
                let id = cache.only_scorer().map_err(|e| format!("--scores: {e}"))?;
                let form = form_with(&id.prompt_sha256).ok_or(
                    "--scores: its scorer was asked something else than is asked now, so its scores belong to other prompts",
                )?;
                Ok(Self::Read(id, form, cache))
            }
        }
    }

    fn id(&self) -> ScorerId {
        match self {
            Self::Asked(scorer, _) => scorer.id(),
            Self::Read(id, ..) => id.clone(),
        }
    }

    fn form(&self) -> &dyn RequestForm {
        match self {
            Self::Asked(scorer, _) => scorer.form(),
            Self::Read(_, form, _) => form.as_ref(),
        }
    }

    fn run(&self, jobs: &[Job<'_>], stderr: &mut (dyn Write + Send)) -> Result<Run, String> {
        match self {
            Self::Asked(scorer, options) => score(scorer, jobs, options, stderr),
            Self::Read(_, _, cache) => Ok(Run::of_file((*cache).clone())),
        }
    }
}

/// What to fit.
#[derive(Debug, Clone)]
pub struct Options {
    /// The targets.
    pub targets: Vec<Target>,
    /// The seed of the folds.
    pub seed: u64,
    /// Whether the formula is compared with the difficulty that the held-out
    /// items of new projects carried.
    pub compare_recorded: bool,
}

/// What a fit gave.
#[derive(Debug)]
pub enum Outcome {
    /// Failed calls stopped it before anything was fitted, for this reason.
    Stopped(String),
    /// It ran to its end.
    Done(Box<Done>),
}

/// The results of a fit.
#[derive(Debug)]
pub struct Done {
    /// The coefficients; `None` when no target could be fitted.
    pub coefficients: Option<Coefficients>,
    /// The report.
    pub report: Report,
    /// Each fitted item rated by a formula that had not seen its roadmap.
    pub out_of_fold: Vec<Rating>,
}

/// An item of `study` that is fitted on for `target`, before it is scored.
fn observe(study: &Study, target: Target, item: &CorpusItem) -> Option<Observed> {
    let burden = target.burden(item)?;
    Some(Observed {
        project: item.project.clone(),
        id: item.id.clone(),
        unit: unit(item).to_owned(),
        stratum: study.stratum(item).ok()?,
        effort: target.effort(item).parse().ok(),
        rework: burden > 0,
    })
}

/// The statistics of ratings, each beside its item and perhaps another rating
/// of it.
fn statistics(
    study: &Study,
    target: Target,
    rated: impl Iterator<Item = (CorpusItem, f64, Option<f64>)>,
) -> StrataStats {
    let mut strata: BTreeMap<String, Vec<Row>> = BTreeMap::new();
    for (item, rating, baseline) in rated {
        if let (Ok(stratum), Some(burden)) = (study.stratum(&item), target.burden(&item)) {
            strata.entry(stratum).or_default().push(Row {
                unit: unit(&item).to_owned(),
                burden,
                rating,
                baseline,
            });
        }
    }
    let strata: Vec<Stratum> = strata
        .into_iter()
        .map(|(name, rows)| Stratum { name, rows })
        .collect();
    score_strata(target.name(), &strata)
}

fn ordinal(level: impl ToString) -> Option<f64> {
    difficulty_ordinal(&level.to_string()).map(f64::from)
}

/// The answers of one scorer to some jobs.
struct Given<'a> {
    cache: &'a Cache,
    definition: &'a str,
}

impl Given<'_> {
    fn scores(&self, job: &Job<'_>) -> Option<Scores> {
        self.cache
            .scored(self.definition, &job.prompt_sha256, 1)?
            .scores
    }
}

/// Fits the formula of each target on the dev items of `history`.
///
/// The items are counted first. Without enough of them for any target, nobody
/// is asked for a score.
///
/// # Errors
///
/// - when the scorer cannot be made or run, as for [`score`];
/// - when a scores file holds those of several scorers, or of one that was
///   asked something else than is asked now;
/// - as for [`jobs`].
///
/// A target that cannot be fitted is no error. The report says why.
pub fn refit(
    history: &History,
    answers: &Answers<'_>,
    options: &Options,
    stderr: &mut (dyn Write + Send),
) -> Result<Outcome, String> {
    let study = &history.study;
    let census = |target: Target| {
        let dev = study.items.iter().filter(|i| study.place(i) == Place::Dev);
        let observed: Vec<Observed> = dev.filter_map(|i| observe(study, target, i)).collect();
        Census::of(&observed)
    };
    let censuses: BTreeMap<Target, Census> =
        options.targets.iter().map(|t| (*t, census(*t))).collect();
    let enough: Vec<Target> = censuses
        .iter()
        .filter(|(_, c)| c.check().is_ok())
        .map(|(t, _)| *t)
        .collect();
    let mut sections: BTreeMap<Target, Section> = censuses
        .iter()
        .map(|(target, census)| {
            let section = Section {
                census: census.clone(),
                scored: None,
                fitted: census.check().map(|()| None),
                out_of_fold: None,
                uncut: None,
                recorded: None,
            };
            (*target, section)
        })
        .collect();
    // docs/guides/refit-estimator.md#reading-the-report: too few items are
    // reported before any text is sent.
    if enough.is_empty() {
        return Ok(Outcome::Done(Box::new(Done {
            coefficients: None,
            report: Report {
                scorer: None,
                seed: options.seed,
                run: None,
                compared: options.compare_recorded,
                sections,
            },
            out_of_fold: Vec::new(),
        })));
    }

    let source = Ready::new(answers)?;
    let id = source.id();
    let build = |split| {
        jobs(study, split, &enough, source.form(), id.max_input_chars).map_err(|e| e.to_string())
    };
    let mut wanted = build(Split::Dev)?;
    wanted.retain(|j| {
        study
            .stratum(j.item)
            .is_ok_and(|s| censuses[&j.target].uses(&s))
    });
    // docs/estimator-history-eval.md#the-held-out-set-and-its-ledger: the
    // held-out items of the study are judged there only. Those of a project
    // that the study does not have belong to whoever fits on it.
    let mut carried = Vec::new();
    if options.compare_recorded {
        carried = build(Split::Heldout)?;
        carried.retain(|j| {
            history.new.contains(&j.item.project) && j.item.recorded_difficulty.is_some()
        });
    }

    let all: Vec<Job<'_>> = wanted.iter().chain(&carried).cloned().collect();
    let run = source.run(&all, stderr)?;
    if let Some(why) = run.stopped {
        return Ok(Outcome::Stopped(why));
    }
    let given = Given {
        cache: &run.cache,
        definition: &id.definition_sha256,
    };

    let mut formulas: BTreeMap<String, TargetFormula> = BTreeMap::new();
    let mut fits: BTreeMap<Target, Fitted> = BTreeMap::new();
    for target in enough {
        let ours: Vec<Job<'_>> = wanted
            .iter()
            .filter(|j| j.target == target)
            .cloned()
            .collect();
        let items: Vec<FitItem> = ours
            .iter()
            .filter_map(|j| {
                Some(FitItem {
                    observed: observe(study, target, j.item)?,
                    scores: given.scores(j)?,
                })
            })
            .collect();
        let Some(section) = sections.get_mut(&target) else {
            continue;
        };
        section.scored = Some(Scored {
            items: ours.len(),
            figures: Figures::of(&run.cache, &id.definition_sha256, &ours, 1),
            scores: items.iter().map(|i| i.scores).collect(),
        });
        let fitted = match fit(&items, options.seed) {
            Ok(fitted) => fitted,
            Err(e) => {
                section.fitted = Err(e);
                continue;
            }
        };
        let of_item: BTreeMap<(&str, &str), &CorpusItem> = ours
            .iter()
            .map(|j| ((j.item.project.as_str(), j.item.id.as_str()), j.item))
            .collect();
        let rated = |rating: &dyn Fn(&OutOfFold) -> Option<f64>| {
            let rows: Vec<_> = fitted
                .out_of_fold
                .iter()
                .filter_map(|r| {
                    let item = *of_item.get(&(r.project.as_str(), r.id.as_str()))?;
                    Some((item.clone(), rating(r)?, None))
                })
                .collect();
            statistics(study, target, rows.into_iter())
        };
        section.out_of_fold = Some(rated(&|r| ordinal(r.level)));
        section.uncut = Some(rated(&|r| Some(r.difficulty)));
        if options.compare_recorded {
            let formula = &fitted.formula;
            let rows: Vec<_> = carried
                .iter()
                .filter(|j| j.target == target)
                .filter_map(|j| {
                    let recorded = j.item.recorded_difficulty.as_ref()?;
                    let level = formula.level(&given.scores(j)?);
                    Some((j.item.clone(), ordinal(level)?, ordinal(recorded)))
                })
                .collect();
            section.recorded = Some(Recorded {
                items: rows.len(),
                stats: statistics(study, target, rows.into_iter()),
            });
        }
        formulas.insert(target.name().to_owned(), fitted.formula);
        section.fitted = Ok(Some(fitted.clone()));
        fits.insert(target, fitted);
    }

    let scorer = run.cache.named(id);
    let coefficients = (!formulas.is_empty()).then(|| Coefficients {
        effort: RATED_AT,
        format: FORMAT,
        scorer: scorer.clone(),
        targets: formulas,
    });
    let out_of_fold = match &coefficients {
        Some(c) => ratings(history, c, &fits, &wanted, &run.cache)?,
        None => Vec::new(),
    };
    Ok(Outcome::Done(Box::new(Done {
        coefficients,
        report: Report {
            scorer: Some(scorer),
            seed: options.seed,
            run: Some((run.calls, run.failed, run.cached)),
            compared: options.compare_recorded,
            sections,
        },
        out_of_fold,
    })))
}

/// The out-of-fold levels as ratings that `estimate-eval score` reads.
fn ratings(
    history: &History,
    coefficients: &Coefficients,
    fits: &BTreeMap<Target, Fitted>,
    wanted: &[Job<'_>],
    cache: &Cache,
) -> Result<Vec<Rating>, String> {
    let text = coefficients.render().map_err(|e| e.to_string())?;
    let estimator_lib_sha256 = sha256(&text);
    let id = &coefficients.scorer;
    let mut ratings = Vec::new();
    for (target, fitted) in fits {
        let levels: BTreeMap<(&str, &str), String> = fitted
            .out_of_fold
            .iter()
            .map(|r| ((r.project.as_str(), r.id.as_str()), r.level.to_string()))
            .collect();
        for job in wanted.iter().filter(|j| j.target == *target) {
            let item = job.item;
            let level = levels.get(&(item.project.as_str(), item.id.as_str()));
            let record = cache.scored(&id.definition_sha256, &job.prompt_sha256, 1);
            let (Some(level), Some(record)) = (level, record) else {
                continue;
            };
            ratings.push(Rating {
                project: history.names[&item.project].clone(),
                id: item.id.clone(),
                targets: vec![*target],
                prompt_sha256: job.prompt_sha256.clone(),
                estimator_lib_sha256: estimator_lib_sha256.clone(),
                rater: format!("out of fold, {} {}", id.model, id.definition_sha256),
                repeat: 1,
                difficulty: Some(level.clone()),
                size: None,
                size_error: None,
                error: None,
                models: record.models.clone(),
                usage: Usage::default(),
                cost_usd: None,
                seconds: record.seconds,
            });
        }
    }
    Ok(ratings)
}
