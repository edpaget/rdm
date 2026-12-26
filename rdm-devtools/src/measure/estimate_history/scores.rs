//! The scores of items, and the file that keeps them.
//!
//! The file is a journal: a finished call is appended at once, and an answer
//! that it holds is not asked for again. A line is found by three things: the
//! hash of the scorer's definition, the hash of the prompt and the repeat. The
//! prompt is the one that is built first, before any shortening that the
//! server asked for, so that whoever builds the prompts again finds the line.
//! No line names an item or holds any text of one.
//!
//! The scorer is a model on this machine, or a shell command, which is how a
//! hosted model is asked.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::corpus::CorpusItem;
use super::forms::{FormPrompt, input_of};
use super::formula::{ScorerId, Scores};
use super::generate::{Generate, read_scores};
use super::local_scorer::{LocalScorer, RequestForm, ScorerError};
use super::memory::Gauge;
use super::prompt::build_prompts;
use super::rate::{Said, Spent, Usage, blind_call, millis, projection};
use super::scorer::Input;
use super::study::{Split, Study, StudyError};
use super::target::Target;
use crate::measure::jsnum::to_locale_en_us;
use crate::measure::refuter_agreement::dispatch::{EXIT_STOPPED, FailureStop, Journal, run_pool};
use crate::process::end_by_default_on_signals;

/// One answer of a scorer, or a call that gave none.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    /// The scorer's definition, as [`ScorerId::definition_sha256`].
    pub definition_sha256: String,
    /// The hash of the prompt as it was built first.
    pub prompt_sha256: String,
    /// Which of the prompt's answers this is, from 1.
    pub repeat: usize,
    /// The scores; `null` when the call failed.
    pub scores: Option<Scores>,
    /// Why it failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The limit at which the scorer took the text, in characters.
    pub max_input_chars: usize,
    /// The models that answered.
    pub models: Vec<String>,
    /// How long it took.
    pub seconds: f64,
    /// What the call used.
    pub usage: Usage,
    /// What it cost, when the scorer said.
    pub cost_usd: Option<f64>,
    /// The peak memory of the model's server by then, in bytes, where it was
    /// measured.
    pub peak_memory_bytes: Option<u64>,
}

/// A line of the file.
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Line {
    /// The scorer that the lines after it may name.
    Definition {
        definition: ScorerId,
    },
    Record(Record),
}

/// What a scores file holds.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Cache {
    definitions: BTreeMap<String, ScorerId>,
    records: BTreeMap<(String, String, usize), Record>,
}

impl Cache {
    /// Reads the file at `path`. Of two lines for one call, the one with
    /// scores counts, and else the later one.
    ///
    /// # Errors
    ///
    /// When it cannot be read, or a line is not one of a scores file. A last
    /// line that a crash cut short is passed over instead.
    pub fn load(path: &Path) -> Result<Self, String> {
        let bytes = std::fs::read(path)
            .map_err(|e| format!("cannot read the scores {}: {e}", path.display()))?;
        let mut cache = Self::default();
        let mut lines = bytes.split(|b| *b == b'\n').enumerate().peekable();
        while let Some((i, line)) = lines.next() {
            if line.trim_ascii().is_empty() {
                continue;
            }
            match serde_json::from_slice(line) {
                Ok(Line::Definition { definition }) => {
                    let of = definition.definition_sha256.clone();
                    cache.definitions.insert(of, definition);
                }
                Ok(Line::Record(record)) => cache.add(record),
                Err(_) if lines.peek().is_none() => break,
                Err(_) => {
                    return Err(format!(
                        "{}: line {} is not one of a scores file",
                        path.display(),
                        i + 1
                    ));
                }
            }
        }
        Ok(cache)
    }

    fn add(&mut self, record: Record) {
        let key = (
            record.definition_sha256.clone(),
            record.prompt_sha256.clone(),
            record.repeat,
        );
        let scored = self.records.get(&key).is_some_and(|r| r.scores.is_some());
        if !scored || record.scores.is_some() {
            self.records.insert(key, record);
        }
    }

    /// What a scorer answered to a prompt; `None` when it was not asked.
    #[must_use]
    pub fn get(&self, definition: &str, prompt: &str, repeat: usize) -> Option<&Record> {
        let key = (definition.to_owned(), prompt.to_owned(), repeat);
        self.records.get(&key)
    }

    /// The same if it gave scores.
    #[must_use]
    pub fn scored(&self, definition: &str, prompt: &str, repeat: usize) -> Option<&Record> {
        self.get(definition, prompt, repeat)
            .filter(|r| r.scores.is_some())
    }

    /// How often this scorer was asked about the inputs of `jobs`: the largest
    /// repeat it gave one of them scores for.
    #[must_use]
    pub fn repeats<'j>(
        &self,
        definition: &str,
        jobs: impl IntoIterator<Item = &'j Job<'j>>,
    ) -> usize {
        let prompts: BTreeSet<&str> = jobs.into_iter().map(|j| j.prompt_sha256.as_str()).collect();
        self.records
            .values()
            .filter(|r| r.definition_sha256 == definition && r.scores.is_some())
            .filter(|r| prompts.contains(r.prompt_sha256.as_str()))
            .map(|r| r.repeat)
            .max()
            .unwrap_or(0)
    }

    /// The scorer of this file, when it holds the scores of only one. The
    /// model of a command is the one that answered.
    ///
    /// # Errors
    ///
    /// When it holds those of none, or of several.
    pub fn only_scorer(&self) -> Result<ScorerId, String> {
        let mut all = self.definitions.values();
        let (Some(id), None) = (all.next(), all.next()) else {
            return Err(format!(
                "it holds the scores of {} scorers, and must hold those of one",
                self.definitions.len()
            ));
        };
        Ok(self.named(id.clone()))
    }

    /// `id` with the name of the models that answered, when it has none.
    #[must_use]
    pub fn named(&self, mut id: ScorerId) -> ScorerId {
        if id.model.is_empty() {
            let of = |r: &&Record| r.definition_sha256 == id.definition_sha256;
            let models: BTreeSet<&str> = self
                .records
                .values()
                .filter(of)
                .flat_map(|r| r.models.iter().map(String::as_str))
                .collect();
            id.model = models.into_iter().collect::<Vec<_>>().join(", ");
        }
        id
    }
}

/// Who gives the scores.
#[derive(Debug)]
pub enum Scorer {
    /// A model on this machine.
    Local {
        /// It.
        scorer: Box<LocalScorer>,
        /// How the memory of its server is measured.
        gauge: Gauge,
    },
    /// A shell command. It gets the prompt of a general model on its stdin,
    /// and runs as a rater does.
    Command {
        /// The command.
        command: String,
        /// The longest input it is shown, in characters.
        max_input_chars: usize,
        /// How long a call may take.
        timeout: Duration,
    },
}

/// The form in which a command is asked.
const OF_A_COMMAND: Generate = Generate { can_think: false };

impl Scorer {
    /// The form in which it is asked.
    #[must_use]
    pub fn form(&self) -> &dyn RequestForm {
        match self {
            Self::Local { scorer, .. } => scorer.form(),
            Self::Command { .. } => &OF_A_COMMAND,
        }
    }

    /// Who it is. The model of a command is not known before it answers, and
    /// is empty.
    #[must_use]
    pub fn id(&self) -> ScorerId {
        match self {
            Self::Local { scorer, .. } => scorer.id(),
            Self::Command {
                command,
                max_input_chars,
                ..
            } => ScorerId {
                definition_sha256: OF_A_COMMAND.definition_sha256(command, "", *max_input_chars),
                digest: None,
                max_input_chars: *max_input_chars,
                model: String::new(),
                num_ctx: None,
                prompt_sha256: OF_A_COMMAND.prompt_hashes(),
                seed: None,
            },
        }
    }

    /// Checks that it can start.
    fn begin(&self) -> Result<(), String> {
        let Self::Local { scorer, .. } = self else {
            return Ok(());
        };
        let model = scorer.model();
        let loaded = model.loaded().map_err(|e| e.to_string())?;
        // Both would count towards the peak, and might not fit together.
        if let Some(other) = loaded.iter().find(|l| !model.is_name(&l.name)) {
            return Err(format!(
                "the server has {0} in memory, which would count towards this model's; unload it with `ollama stop {0}`, or use a server of its own",
                other.name
            ));
        }
        // Without it Ctrl-C would do nothing after the first measurement, and
        // most of a run is spent waiting for the server.
        end_by_default_on_signals().map_err(|e| format!("cannot handle signals: {e}"))
    }

    /// Asks about one input.
    ///
    /// # Errors
    ///
    /// When no further call makes sense. One that failed is a record without
    /// scores.
    fn ask(&self, job: &Job<'_>, unmeasured: &Mutex<Option<String>>) -> Result<Record, String> {
        let id = self.id();
        let mut record = Record {
            definition_sha256: id.definition_sha256,
            prompt_sha256: job.prompt_sha256.clone(),
            repeat: 1,
            scores: None,
            error: None,
            max_input_chars: id.max_input_chars,
            models: Vec::new(),
            seconds: 0.0,
            usage: Usage::default(),
            cost_usd: None,
            peak_memory_bytes: None,
        };
        match self {
            Self::Local { scorer, gauge } => {
                let started = std::time::Instant::now();
                match scorer.score(&job.input) {
                    Ok(scored) => {
                        record.scores = Some(scored.answer.scores);
                        record.max_input_chars = scored.max_input_chars;
                        record.models = vec![id.model];
                        record.usage.input = scored.answer.input_tokens;
                        record.usage.output = scored.answer.output_tokens;
                    }
                    Err(e @ ScorerError::Remote(_)) => return Err(e.to_string()),
                    Err(e) => record.error = Some(e.to_string()),
                }
                record.seconds = millis(started.elapsed());
                match gauge.peak() {
                    Ok(peak) => record.peak_memory_bytes = peak,
                    Err(e) => {
                        let mut first = unmeasured.lock().unwrap_or_else(|e| e.into_inner());
                        first.get_or_insert(e);
                    }
                }
                // An item keeps its scores when only this fails; the next
                // request shows whether the server is still there.
                let _ = scorer.settle();
            }
            Self::Command {
                command, timeout, ..
            } => {
                let prompt = self.form().prompt(&job.input, id.max_input_chars);
                let (printed, seconds) =
                    blind_call("the scorer command", command, &prompt, *timeout)?;
                record.seconds = seconds;
                let said = printed
                    .map(|stdout| Said::read(&stdout, &|v| v.get(Scores::NAMES[0]).is_some()));
                let scores = said.and_then(|said| {
                    record.models = said.models;
                    record.usage = said.usage;
                    record.cost_usd = said.cost_usd;
                    said.answer
                        .ok_or_else(|| "no JSON answer in the scorer's output".to_owned())
                        .and_then(|answer| read_scores(&answer.to_string()))
                });
                match scores {
                    Ok(scores) => record.scores = Some(scores),
                    Err(e) => record.error = Some(e),
                }
            }
        }
        Ok(record)
    }

    /// Takes a local model out of memory.
    // docs/guides/refit-estimator.md#running-the-fit: the model is unloaded
    // after a run, also after one that failed.
    fn end(&self) -> Result<(), String> {
        match self {
            Self::Local { scorer, .. } => scorer
                .model()
                .unload()
                .map_err(|e| format!("the model could not be unloaded: {e}")),
            Self::Command { .. } => Ok(()),
        }
    }
}

/// An input to be scored.
#[derive(Debug, Clone, PartialEq)]
pub struct Job<'a> {
    /// The item it is of.
    pub item: &'a CorpusItem,
    /// The target it is for.
    pub target: Target,
    /// The input.
    pub input: Input<'a>,
    /// The hash of its prompt.
    pub prompt_sha256: String,
}

/// The inputs of the items of `split` that are eligible for one of `targets`,
/// to be asked in `form` with at most `max_input_chars` each.
///
/// # Errors
///
/// As for [`build_prompts`].
pub fn jobs<'a>(
    study: &'a Study,
    split: Split,
    targets: &[Target],
    form: &dyn RequestForm,
    max_input_chars: usize,
) -> Result<Vec<Job<'a>>, StudyError> {
    let mut prompt = FormPrompt {
        form,
        max_input_chars,
    };
    let built = build_prompts(study, split, targets, &mut prompt, "")?;
    let items: BTreeMap<(&str, &str), &CorpusItem> = study
        .items
        .iter()
        .map(|i| ((i.project.as_str(), i.id.as_str()), i))
        .collect();
    let mut jobs = Vec::new();
    for record in built.records {
        // Every record is of an item of the study, and only one with a plan
        // has a prompt of its plan.
        let Some(item) = items.get(&(record.project.as_str(), record.id.as_str())) else {
            continue;
        };
        for target in record.targets {
            if let Some(input) = input_of(item, record.input) {
                jobs.push(Job {
                    item,
                    target,
                    input,
                    prompt_sha256: record.prompt_sha256.clone(),
                });
            }
        }
    }
    Ok(jobs)
}

/// The `n` longest inputs of each target, longest first, by their length before
/// anything is left out.
#[must_use]
pub fn longest(mut jobs: Vec<Job<'_>>, n: usize) -> Vec<Job<'_>> {
    // No input is as long as that.
    const WHOLE: usize = 1 << 40;
    jobs.sort_by_cached_key(|j| std::cmp::Reverse(j.input.shown(WHOLE).text.chars().count()));
    let mut taken: BTreeMap<Target, usize> = BTreeMap::new();
    jobs.retain(|j| {
        let taken = taken.entry(j.target).or_default();
        *taken += 1;
        *taken <= n
    });
    jobs
}

/// How to score.
#[derive(Debug, Clone)]
pub struct ScoreOptions {
    /// The scores file.
    pub cache: PathBuf,
    /// How often each input is scored.
    pub repeats: usize,
    /// Parallel calls of a command. A local model answers one at a time.
    pub concurrency: usize,
    /// The most calls to make, if there is a limit.
    pub max_calls: Option<usize>,
    /// Stop after so many failed calls in a row.
    pub max_consecutive_failures: usize,
}

/// What a run did.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    /// The scores file as it is now.
    pub cache: Cache,
    /// The calls it made.
    pub calls: usize,
    /// Of those, the ones that failed.
    pub failed: usize,
    /// The calls that were not needed, because the file had their scores.
    pub cached: usize,
    /// Why it stopped before the end.
    pub stopped: Option<String>,
}

impl Run {
    /// A run that only read a scores file.
    #[must_use]
    pub fn of_file(cache: Cache) -> Self {
        Self {
            cache,
            calls: 0,
            failed: 0,
            cached: 0,
            stopped: None,
        }
    }

    /// The exit code that says whether failures ended it.
    #[must_use]
    pub fn exit_code(&self) -> u8 {
        if self.stopped.is_some() {
            EXIT_STOPPED
        } else {
            0
        }
    }
}

/// The calls that `jobs` need, a whole pass before the next. Two items with
/// the same prompt share a call.
fn planned<'j, 'a>(jobs: &'j [Job<'a>], repeats: usize) -> Vec<(usize, &'j Job<'a>)> {
    let mut seen = BTreeSet::new();
    let distinct: Vec<&Job<'_>> = jobs
        .iter()
        .filter(|j| seen.insert(j.prompt_sha256.as_str()))
        .collect();
    (1..=repeats)
        .flat_map(|repeat| distinct.iter().map(move |j| (repeat, *j)))
        .collect()
}

fn load_if_there(path: &Path) -> Result<Cache, String> {
    if path.exists() {
        Cache::load(path)
    } else {
        Ok(Cache::default())
    }
}

/// Says what [`score`] would do, and what it would take by the calls that the
/// scores file holds.
///
/// # Errors
///
/// As for [`Cache::load`].
pub fn dry_run(id: &ScorerId, jobs: &[Job<'_>], opts: &ScoreOptions) -> Result<String, String> {
    let cache = load_if_there(&opts.cache)?;
    let planned = planned(jobs, opts.repeats);
    let is_done = |(repeat, job): &(usize, &Job<'_>)| {
        cache
            .scored(&id.definition_sha256, &job.prompt_sha256, *repeat)
            .is_some()
    };
    let pending = planned.iter().filter(|c| !is_done(c)).count();
    let now = pending.min(opts.max_calls.unwrap_or(usize::MAX));
    let mut said = format!(
        "DRY RUN: planned {} call(s), done {}, pending {pending}, of which this command would make {now}. Nothing was called.",
        planned.len(),
        planned.len() - pending
    );
    // An implementation input is several times as long as a planning one.
    for target in Target::ALL {
        let of: Vec<_> = planned.iter().filter(|(_, j)| j.target == target).collect();
        let done: Vec<Spent> = of
            .iter()
            .filter_map(|(r, j)| cache.scored(&id.definition_sha256, &j.prompt_sha256, *r))
            .map(|r| Spent {
                usage: r.usage,
                cost_usd: r.cost_usd,
                seconds: r.seconds,
            })
            .collect();
        let pending = of.len() - done.len();
        if of.is_empty() {
            continue;
        }
        let taking = match projection(&done, pending, opts.concurrency) {
            None => ", and no finished call to go by".to_owned(),
            Some(all) => format!(" would take, by {} finished: {all}", done.len()),
        };
        said.push_str(&format!("\n{target}: {pending} pending{taking}"));
    }
    Ok(said)
}

/// Scores every one of `jobs` as often as asked, except where the scores file
/// has the answer, and unloads a local model. It says on `stderr` how it goes,
/// and names no item.
///
/// # Errors
///
/// - As for [`Cache::load`] and [`Journal::open`];
/// - when another model is loaded, or the server cannot be asked whether;
/// - when a remote model answered, a command could not be run at all, signals
///   could not be handled, or the model could not be unloaded.
///
/// A failed call is a record without scores, and no error.
///
/// # Panics
///
/// With a model on this machine, as for
/// [`LocalModel::connect`](super::local_scorer::LocalModel::connect).
pub fn score(
    scorer: &Scorer,
    jobs: &[Job<'_>],
    opts: &ScoreOptions,
    stderr: &mut (dyn Write + Send),
) -> Result<Run, String> {
    let cache = load_if_there(&opts.cache)?;
    let id = scorer.id();
    let planned = planned(jobs, opts.repeats);
    let mut pending = planned.clone();
    pending.retain(|(repeat, job)| {
        cache
            .scored(&id.definition_sha256, &job.prompt_sha256, *repeat)
            .is_none()
    });
    let cached = planned.len() - pending.len();
    pending.truncate(opts.max_calls.unwrap_or(usize::MAX));
    if pending.is_empty() {
        return Ok(Run {
            cache,
            calls: 0,
            failed: 0,
            cached,
            stopped: None,
        });
    }

    scorer.begin()?;
    let journal = Journal::open(&opts.cache, "the scores", None)?;
    if !cache.definitions.contains_key(&id.definition_sha256) {
        let line = Line::Definition {
            definition: id.clone(),
        };
        journal.append(&serde_json::to_string(&line).map_err(|e| e.to_string())?);
    }
    let failures = FailureStop::new(opts.max_consecutive_failures);
    let calls = AtomicUsize::new(0);
    let unmeasured = Mutex::new(None);
    let concurrency = match scorer {
        Scorer::Local { .. } => 1,
        Scorer::Command { .. } => opts.concurrency,
    };
    let progress = Mutex::new(&mut *stderr);
    let ran = run_pool(pending.len(), concurrency, &|i| {
        if failures.stopped() {
            return Ok(());
        }
        let (repeat, job) = pending[i];
        let record = Record {
            repeat,
            ..scorer.ask(job, &unmeasured)?
        };
        journal.append(&serde_json::to_string(&record).map_err(|e| e.to_string())?);
        match &record.error {
            None => failures.succeeded(),
            Some(e) => failures.failed(e),
        }
        let mut progress = progress.lock().unwrap_or_else(|e| e.into_inner());
        let _ = writeln!(
            progress,
            "[{}/{}] {} r{repeat}: {} in {:.1} s",
            calls.fetch_add(1, Ordering::SeqCst) + 1,
            pending.len(),
            job.target,
            record.error.as_deref().unwrap_or("scored"),
            record.seconds
        );
        Ok(())
    });
    drop(journal);
    let ended = scorer.end();
    // Why the run broke off says more than that the model stayed loaded.
    ran?;
    ended?;
    if let Some(why) = unmeasured.into_inner().unwrap_or_else(|e| e.into_inner()) {
        let _ = writeln!(
            stderr,
            "warning: the peak memory of some calls is not measured: {why}"
        );
    }
    let calls = calls.into_inner();
    Ok(Run {
        cache: Cache::load(&opts.cache)?,
        calls,
        failed: failures.count(),
        cached,
        stopped: failures.message(&opts.cache),
    })
}

/// What the records of some items say of the scorer.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Figures {
    /// The answers with scores.
    pub scored: usize,
    /// Those to a text that was shortened.
    pub shortened: usize,
    /// The seconds of one, on average; `None` without any.
    pub seconds: Option<f64>,
    /// The highest peak memory.
    pub peak_memory_bytes: Option<u64>,
    /// The answers whose peak memory is not known.
    pub unmeasured: usize,
}

impl Figures {
    /// Sums up the answers to `jobs`.
    #[must_use]
    #[allow(
        clippy::cast_precision_loss,
        reason = "a count of calls is far below 2^52"
    )]
    pub fn of(cache: &Cache, definition: &str, jobs: &[Job<'_>], repeats: usize) -> Self {
        let mut figures = Self::default();
        let mut seconds = 0.0;
        for (repeat, job) in planned(jobs, repeats) {
            let Some(record) = cache.scored(definition, &job.prompt_sha256, repeat) else {
                continue;
            };
            figures.scored += 1;
            seconds += record.seconds;
            let shown = job.input.shown(record.max_input_chars);
            figures.shortened += usize::from(shown.shortened);
            figures.unmeasured += usize::from(record.peak_memory_bytes.is_none());
            figures.peak_memory_bytes = figures.peak_memory_bytes.max(record.peak_memory_bytes);
        }
        figures.seconds = (figures.scored > 0).then(|| seconds / figures.scored as f64);
        figures
    }

    /// The peak memory in words.
    #[must_use]
    pub fn peak(&self) -> String {
        match (self.peak_memory_bytes, self.unmeasured) {
            (None, _) => "not measured".to_owned(),
            #[allow(
                clippy::cast_precision_loss,
                reason = "a count of bytes is far below 2^52"
            )]
            (Some(bytes), n) => {
                let whole = to_locale_en_us(bytes as f64);
                match n {
                    0 => format!("{whole} bytes"),
                    n => format!("{whole} bytes, not measured for {n} answer(s)"),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake_scorer::{FakeModel, FakeScorer, Reply};
    use crate::measure::estimate_history::corpus::Outcome;
    use crate::measure::estimate_history::corpus::tests::item;
    use crate::measure::estimate_history::forms::form_of;
    use crate::measure::estimate_history::local_scorer::{LocalModel, ScorerAddress};
    use crate::measure::estimate_history::scorer::MAX_INPUT_CHARS;
    use crate::measure::refuter_agreement::corpus::sha256;

    fn local(server: &FakeScorer, memory: &str) -> Scorer {
        let address = ScorerAddress::new(&server.url(), "m:4b").expect("an address");
        let model = LocalModel::connect(address, Duration::from_secs(20)).expect("a model");
        let form = form_of(model.capabilities()).expect("a form");
        Scorer::Local {
            scorer: Box::new(model.scorer(form, MAX_INPUT_CHARS)),
            gauge: Gauge::Command(memory.to_owned()),
        }
    }

    fn items(bodies: &[&str]) -> Vec<CorpusItem> {
        let item = |body: &&str| CorpusItem {
            pre_dispatch_body: (*body).to_owned(),
            ..item("task/a-job", "effort", Outcome::default())
        };
        bodies.iter().map(item).collect()
    }

    fn jobs<'a>(scorer: &Scorer, items: &'a [CorpusItem]) -> Vec<Job<'a>> {
        let job = |item: &'a CorpusItem| {
            let input = Input::Body(&item.pre_dispatch_body);
            Job {
                item,
                target: Target::Planning,
                prompt_sha256: sha256(&scorer.form().prompt(&input, MAX_INPUT_CHARS)),
                input,
            }
        };
        items.iter().map(job).collect()
    }

    fn options(dir: &Path) -> ScoreOptions {
        ScoreOptions {
            cache: dir.join("scores.jsonl"),
            repeats: 1,
            concurrency: 1,
            max_calls: None,
            max_consecutive_failures: 8,
        }
    }

    #[test]
    fn a_line_that_a_crash_cut_short_is_scored_again() {
        let server = FakeScorer::start(FakeModel::local("m:4b"), |_| Reply::Scores([3.0; 5]));
        let scorer = local(&server, "echo 7");
        let dir = tempfile::tempdir().expect("tempdir");
        let opts = options(dir.path());
        let items = items(&["Paint the shed.", "Mend the gate."]);
        let jobs = jobs(&scorer, &items);
        let first = score(&scorer, &jobs, &opts, &mut Vec::new()).expect("a run");
        assert_eq!((first.calls, first.cached), (2, 0));
        let written = std::fs::read_to_string(&opts.cache).expect("scores");
        assert!(!written.contains("shed"), "{written}");

        std::fs::write(&opts.cache, &written[..written.len() - 30]).expect("cut");
        let second = score(&scorer, &jobs, &opts, &mut Vec::new()).expect("a run");
        assert_eq!((second.calls, second.cached), (1, 1));
        let id = scorer.id().definition_sha256;
        let figures = Figures::of(&second.cache, &id, &jobs, 1);
        assert_eq!((figures.scored, figures.unmeasured), (2, 0));
        assert_eq!(figures.peak_memory_bytes, Some(7));

        // In the middle, a broken line is no accident.
        std::fs::write(&opts.cache, format!("{{\n{written}")).expect("broken");
        let e = Cache::load(&opts.cache).expect_err("refused");
        assert!(e.contains("line 1"), "{e}");
    }

    #[test]
    fn the_model_is_unloaded_after_failures_too() {
        let server = FakeScorer::start(FakeModel::local("m:4b"), |_| {
            Reply::Status(500, "out of memory".to_owned())
        });
        let scorer = local(&server, "echo 7");
        let dir = tempfile::tempdir().expect("tempdir");
        let opts = ScoreOptions {
            max_consecutive_failures: 2,
            ..options(dir.path())
        };
        let items = items(&["a", "b", "c", "d"]);
        let jobs = jobs(&scorer, &items);
        let run = score(&scorer, &jobs, &opts, &mut Vec::new()).expect("a run");
        assert_eq!(
            (run.calls, run.failed, run.exit_code()),
            (2, 2, EXIT_STOPPED)
        );
        assert!(!server.is_loaded());
        assert!(server.requests().last().expect("requests").unloads());

        // A failed call is made again, and an answer replaces it.
        let server = FakeScorer::start(FakeModel::local("m:4b"), |_| Reply::Scores([3.0; 5]));
        let scorer = local(&server, "echo 7");
        let run = score(&scorer, &jobs, &opts, &mut Vec::new()).expect("a run");
        assert_eq!((run.calls, run.failed, run.exit_code()), (4, 0, 0));
    }

    #[test]
    fn the_memory_is_measured_before_the_model_is_unloaded() {
        // On MLX it is unloaded after every answer. The command that measures
        // asks the server what it has in memory.
        let mlx = FakeModel {
            runner: "mlx".to_owned(),
            ..FakeModel::local("m:4b")
        };
        let server = FakeScorer::start(mlx, |_| Reply::Scores([3.0; 5]));
        let ask = format!(
            "curl -s {}/api/ps | grep -c '\"name\"' || true",
            server.url()
        );
        let scorer = local(&server, &ask);
        let dir = tempfile::tempdir().expect("tempdir");
        let items = items(&["a", "b"]);
        let jobs = jobs(&scorer, &items);
        let run = score(&scorer, &jobs, &options(dir.path()), &mut Vec::new()).expect("a run");
        let id = scorer.id().definition_sha256;
        let figures = Figures::of(&run.cache, &id, &jobs, 1);
        assert_eq!(figures.peak_memory_bytes, Some(1));
        let unloaded = server.requests().iter().filter(|r| r.unloads()).count();
        assert_eq!(unloaded, 3, "after each answer, and at the end");
    }

    #[test]
    fn a_failed_measurement_costs_no_item_its_scores() {
        let server = FakeScorer::start(FakeModel::local("m:4b"), |_| Reply::Scores([3.0; 5]));
        let scorer = local(&server, "exit 1");
        let dir = tempfile::tempdir().expect("tempdir");
        let items = items(&["a", "b", "c"]);
        let jobs = jobs(&scorer, &items);
        let mut stderr = Vec::new();
        let run = score(&scorer, &jobs, &options(dir.path()), &mut stderr).expect("a run");
        assert_eq!((run.calls, run.failed, run.exit_code()), (3, 0, 0));
        let id = scorer.id().definition_sha256;
        for job in &jobs {
            let record = run.cache.scored(&id, &job.prompt_sha256, 1);
            assert_eq!(record.expect("scores").peak_memory_bytes, None);
        }
        let figures = Figures::of(&run.cache, &id, &jobs, 1);
        assert_eq!((figures.scored, figures.unmeasured), (3, 3));
        let said = String::from_utf8(stderr).expect("utf-8");
        let warned = said
            .matches("the peak memory of some calls is not measured")
            .count();
        assert_eq!(warned, 1, "{said}");
    }

    #[test]
    fn nothing_is_scored_while_another_model_is_loaded() {
        let busy = FakeModel {
            other_loaded: Some("other:70b".to_owned()),
            ..FakeModel::local("m:4b")
        };
        let server = FakeScorer::start(busy, |_| Reply::Scores([3.0; 5]));
        let scorer = local(&server, "echo 7");
        let dir = tempfile::tempdir().expect("tempdir");
        let items = items(&["a"]);
        let jobs = jobs(&scorer, &items);
        let e = score(&scorer, &jobs, &options(dir.path()), &mut Vec::new()).expect_err("refused");
        assert!(e.contains("`ollama stop other:70b`"), "{e}");
        assert_eq!(server.texts(), [""; 0]);
    }

    #[test]
    fn a_shortened_text_is_found_by_its_first_prompt() {
        let long = "word ".repeat(20_000);
        let refusals = AtomicUsize::new(0);
        let server = FakeScorer::start(FakeModel::decides("m:4b"), move |_| {
            if refusals.fetch_add(1, Ordering::SeqCst) == 0 {
                Reply::Status(413, "text and schema must not exceed 64 KiB".to_owned())
            } else {
                Reply::Scores([3.0; 5])
            }
        });
        let scorer = local(&server, "echo 7");
        let dir = tempfile::tempdir().expect("tempdir");
        let opts = options(dir.path());
        let items = items(&[&long]);
        let jobs = jobs(&scorer, &items);
        let run = score(&scorer, &jobs, &opts, &mut Vec::new()).expect("a run");
        let id = scorer.id().definition_sha256;
        let record = run.cache.scored(&id, &jobs[0].prompt_sha256, 1);
        assert_eq!(record.map(|r| r.max_input_chars), Some(MAX_INPUT_CHARS / 2));
        assert_eq!(Figures::of(&run.cache, &id, &jobs, 1).shortened, 1);
        let again = score(&scorer, &jobs, &opts, &mut Vec::new()).expect("a run");
        assert_eq!((again.calls, again.cached), (0, 1));
    }

    #[test]
    fn a_command_is_asked_blind_and_its_model_is_the_one_that_answered() {
        let dir = tempfile::tempdir().expect("tempdir");
        let answer = r#"{"type":"result","result":"{\"ambiguity\":1,\"subtlety\":2,\"verification\":3,\"coupling\":4,\"size\":5}","modelUsage":{"a-model":{}},"total_cost_usd":0.5}"#;
        let scorer = Scorer::Command {
            command: format!("cat > /dev/null; test -z \"$(ls)\" && echo '{answer}'"),
            max_input_chars: 11_250,
            timeout: Duration::from_secs(20),
        };
        let items = items(&["a", "b"]);
        let jobs = jobs(&scorer, &items);
        let opts = options(dir.path());
        let run = score(&scorer, &jobs, &opts, &mut Vec::new()).expect("a run");
        assert_eq!((run.calls, run.failed), (2, 0));
        let id = run.cache.only_scorer().expect("one scorer");
        assert_eq!((id.model.as_str(), id.digest), ("a-model", None));
        assert_eq!(id.max_input_chars, 11_250);
        let said = dry_run(&scorer.id(), &jobs, &ScoreOptions { repeats: 3, ..opts });
        let said = said.expect("a dry run");
        assert!(
            said.contains("planned 6 call(s), done 2, pending 4"),
            "{said}"
        );
        assert!(said.contains("$2.00"), "{said}");
    }

    #[test]
    fn the_error_of_a_scorer_command_names_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        let scorer = Scorer::Command {
            command: "exit 3".to_owned(),
            max_input_chars: MAX_INPUT_CHARS,
            timeout: Duration::from_secs(20),
        };
        let items = items(&["a"]);
        let jobs = jobs(&scorer, &items);
        let run = score(&scorer, &jobs, &options(dir.path()), &mut Vec::new()).expect("a run");
        let id = scorer.id().definition_sha256;
        let record = run.cache.get(&id, &jobs[0].prompt_sha256, 1);
        let error = record.and_then(|r| r.error.as_deref()).expect("an error");
        assert!(error.starts_with("the scorer command failed: "), "{error}");
    }
}
