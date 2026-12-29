//! The full rdm lane arm's host side: the prompt's rdm placeholders, the
//! plan-repo copy out of SCBench's output, and each checkpoint's lane
//! classification.
//!
//! The arm drives one roadmap ([`ROADMAP`]) per problem, one phase per
//! checkpoint. In the container the wrapper (`bench/scbench/agent/claude-rdm.sh`)
//! tars the plan repo after every agent invocation into
//! `$HOME/.claude/<PLAN_EXPORT_SUBDIR>/<n>.tar`, under SCBench's Claude trace
//! directory, so SCBench copies each new tar into the checkpoint's
//! `agent/workspace/` ([`AGENT_WORKSPACE`]). After the arm's run, `collect`
//! extracts each checkpoint's latest tar to
//! `<out>/<arm>/plan-repos/<problem>/<checkpoint>/`, reads its phases through
//! rdm-core ([`read_phases`]), [`classify`]s the checkpoint and records the
//! rdm config the plan repo resolved to ([`resolved_config`]).
//!
//! An arm with a roadmap per checkpoint ([`RoadmapPer::Checkpoint`]) goes the
//! same way, but its checkpoint is every phase of the roadmaps it made
//! ([`read_roadmaps`], [`classify_roadmaps`]), and its record also counts them
//! ([`PhaseCounts`]). Which roadmaps are older comes from the wrapper alone: it
//! lists them before the checkpoint, decides by that list when the checkpoint
//! has settled, and exports it beside each tar
//! (`<n>.`[`BASELINE_EXTENSION`]). The previous checkpoint's plan repo cannot
//! say it, because its export may be missing or unreadable.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use rdm_core::document::Document;
use rdm_ext_roadmaps::model::{Phase, PhaseStatus};
use serde::{Deserialize, Serialize};

use super::exec::Ran;
use super::manifest::{Arm, DispatchFlags, Rdm, RoadmapPer};
use super::plan::CommandSpec;
use super::rdm_image::{PLAN_EXPORT_SUBDIR, ROADMAP_PER_ENV};

/// The roadmap every problem's plan repo holds (one plan repo per problem),
/// unless the arm has a roadmap per checkpoint.
pub const ROADMAP: &str = "solution";
/// SCBench's per-checkpoint config file (`CHECKPOINT_CONFIG_NAME`), which
/// carries the checkpoint's `order`.
pub const CHECKPOINT_FILE: &str = "checkpoint.yaml";
/// Where SCBench copies the Claude trace files inside a checkpoint's output
/// directory (`<checkpoint>/agent/workspace/projects/-workspace/...`).
pub const AGENT_WORKSPACE: &str = "agent/workspace";
/// The extension of the file the wrapper writes beside a plan-repo tar for an
/// arm with a roadmap per checkpoint: the slugs of the roadmaps that were
/// there before the checkpoint, one per line.
pub const BASELINE_EXTENSION: &str = "baseline";

/// The placeholder a manifest prompt marks the `rdm:dispatch-phase`
/// invocation's flags with ([`dispatch_flags`]).
pub const DISPATCH_FLAGS_PLACEHOLDER: &str = "@RDM_DISPATCH_FLAGS@";
/// The placeholder a manifest prompt names the arm's verify command with
/// ([`Arm::verify`]).
pub const VERIFY_PLACEHOLDER: &str = "@RDM_VERIFY@";
/// The design rules document, beside the manifest: the only copy of the rules.
pub const DESIGN_RULES: &str = "design-rules.md";
/// The placeholder a manifest prompt marks the place of the design rules with
/// ([`fill_design_rules`]).
pub const DESIGN_RULES_PLACEHOLDER: &str = "@RDM_DESIGN_RULES@";
/// The placeholder for the whole [`DESIGN_RULES`] document, frontmatter
/// included, in a manifest prompt that has the session write it as a file
/// ([`fill_design_rules`]). It stands on a line of its own.
pub const DESIGN_RULES_FILE_PLACEHOLDER: &str = "@RDM_DESIGN_RULES_FILE@";

/// Puts the design rules of `document` (the text of [`DESIGN_RULES`]) in place
/// of the two placeholders in `template`:
///
/// - [`DESIGN_RULES_PLACEHOLDER`] gets the rules alone. The document's
///   frontmatter is left out, because it is addressed to rdm and a control arm
///   shows no trace of rdm (`bench/scbench/README.md#design-rules-arm`).
/// - [`DESIGN_RULES_FILE_PLACEHOLDER`] gets the whole document, because rdm
///   reads the file the session writes
///   (`bench/scbench/README.md#full-lane-with-design-rules`). Only its one
///   final newline is left out: the line break after the placeholder stands
///   for it.
///
/// Either text goes into a Jinja `raw` block, so SCBench copies it and
/// evaluates nothing in it. The one text it cannot hold is a literal
/// `{% endraw %}`.
///
/// # Errors
///
/// When `document` has no frontmatter, which `rdm guidance` would refuse too.
pub fn fill_design_rules(template: &str, document: &str) -> Result<String, String> {
    let (_, rules) =
        rdm_kernel::markdown::split_frontmatter(document).map_err(|e| e.to_string())?;
    let file = document.strip_suffix('\n').unwrap_or(document);
    let raw = |text: &str| format!("{{% raw %}}{text}{{% endraw %}}");
    Ok(template
        .replace(DESIGN_RULES_PLACEHOLDER, &raw(rules.trim()))
        .replace(DESIGN_RULES_FILE_PLACEHOLDER, &raw(file)))
}

/// Fills an rdm prompt template's `@RDM_ROADMAP@` ([`ROADMAP`]),
/// `@RDM_PROJECT@` (`rdm.project`), `@RDM_VERIFY@` (`arm`'s effective verify,
/// [`Arm::verify`]) and `@RDM_DISPATCH_FLAGS@` (`arm`'s dispatch flags,
/// [`dispatch_flags`]), leaving SCBench's Jinja untouched.
///
/// It reads no file and cannot fail. A placeholder whose text comes from a
/// file is filled earlier, where the template is read, so that a missing file
/// stops the run before anything is spawned ([`fill_design_rules`]). That
/// text passes through here too, and the placeholders above are filled in it.
pub fn render_prompt(template: &str, rdm: &Rdm, arm: &Arm) -> String {
    template
        .replace(DISPATCH_FLAGS_PLACEHOLDER, &dispatch_flags(&arm.dispatch))
        .replace("@RDM_ROADMAP@", ROADMAP)
        .replace("@RDM_PROJECT@", &rdm.project)
        .replace(VERIFY_PLACEHOLDER, arm.verify(rdm))
}

/// `flags` as they follow the dispatch invocation's other arguments: each
/// flag and value with a leading space, in [`DispatchFlags::args`] order
/// (` --max-plan-revise 1 --models fable`); empty when none is set.
pub fn dispatch_flags(flags: &DispatchFlags) -> String {
    flags.args().iter().map(|a| format!(" {a}")).collect()
}

/// One rdm config key the plan repo resolved to, as `rdm config get`
/// would report it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ResolvedSetting {
    /// The resolved value.
    pub value: String,
    /// Where it came from (`repo config`, `project config`,
    /// `environment variable`, ...).
    pub source: String,
}

/// Every project-scopable rdm config key the plan repo at `dir` resolves to
/// for `project`, under the agent's environment `env` and no global config
/// (a fresh container `HOME` has none), through rdm-core's own resolver;
/// keys that resolve to nothing are left out. `None` when the plan repo's
/// `rdm.toml` cannot be read.
pub fn resolved_config(
    dir: &Path,
    project: &str,
    env: &BTreeMap<String, String>,
) -> Option<BTreeMap<String, ResolvedSetting>> {
    use rdm_core::config::{GlobalConfig, PROJECT_SCOPABLE_KEYS, resolve_scoped_value};
    let store = rdm_store_fs::FsStore::new(dir).with_kinds(crate::kinds());
    let repo = rdm_core::io::load_config(&store).ok()?;
    let global = GlobalConfig::default();
    let mut out = BTreeMap::new();
    for key in PROJECT_SCOPABLE_KEYS {
        if let Ok(Some(v)) =
            resolve_scoped_value(key, Some(project), &repo, &global, |k| env.get(k).cloned())
        {
            out.insert(
                (*key).to_owned(),
                ResolvedSetting {
                    value: v.value,
                    source: v.source.to_string(),
                },
            );
        }
    }
    Some(out)
}

/// One phase, as a checkpoint's plan repo records it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhaseState {
    /// The phase number.
    pub number: u32,
    /// The phase stem (`phase-<n>-<slug>`).
    pub stem: String,
    /// The phase status.
    pub status: PhaseStatus,
    /// Why the phase is blocked, when recorded.
    pub blocked_reason: Option<String>,
}

/// One roadmap with its phases, as a checkpoint's plan repo records them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoadmapState {
    /// The roadmap's slug.
    pub slug: String,
    /// Its phases, by number.
    pub phases: Vec<PhaseState>,
}

/// How many phases a checkpoint had, of an arm with a roadmap per checkpoint.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhaseCounts {
    /// Every phase of the checkpoint's roadmaps.
    pub total: u64,
    /// Those that are `done`.
    pub landed: u64,
    /// Those that are `blocked`.
    pub parked: u64,
}

/// Whether a checkpoint landed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Outcome {
    /// The checkpoint's phase reached `done`; for an arm with a roadmap per
    /// checkpoint, every phase of the checkpoint did.
    Landed,
    /// The lane did not finish the checkpoint; see [`Reason`].
    LaneFailure,
}

/// Why a checkpoint is a lane failure. "The phase" is the one that decides:
/// the checkpoint's only one, or, for an arm with a roadmap per checkpoint,
/// the one [`classify_roadmaps`] picks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reason {
    /// No new phase appeared in the checkpoint's plan repo; for an arm with a
    /// roadmap per checkpoint, the checkpoint made no roadmap, or none with a
    /// phase.
    PhaseMissing,
    /// The phase is `blocked` (dispatch-phase parked it).
    Parked,
    /// The phase is `reviewed` but not `done`: `rdm:land` escalated or did
    /// not run.
    Escalated,
    /// The phase stopped short of `reviewed` (e.g. at the step limit).
    Unfinished,
    /// The phase is `wont-fix`.
    Abandoned,
    /// The checkpoint holds no plan-repo export.
    PlanRepoMissing,
    /// The checkpoint's plan repo could not be read.
    PlanRepoUnreadable,
    /// For an arm with a roadmap per checkpoint: no readable baseline
    /// ([`BASELINE_EXTENSION`]) came with the plan repo, so the checkpoint's
    /// roadmaps cannot be told from earlier ones. How it ended is unknown.
    RoadmapsUnknown,
}

impl Reason {
    /// The reason as every lane record spells it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PhaseMissing => "phase-missing",
            Self::Parked => "parked",
            Self::Escalated => "escalated",
            Self::Unfinished => "unfinished",
            Self::Abandoned => "abandoned",
            Self::PlanRepoMissing => "plan-repo-missing",
            Self::PlanRepoUnreadable => "plan-repo-unreadable",
            Self::RoadmapsUnknown => "roadmaps-unknown",
        }
    }
}

/// One checkpoint's classification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Classification {
    /// The phase that decides the checkpoint, when one was found: its stem,
    /// or `<roadmap>/<stem>` for an arm with a roadmap per checkpoint.
    pub phase: Option<String>,
    /// That phase's status.
    pub status: Option<String>,
    /// Whether the checkpoint landed.
    pub outcome: Outcome,
    /// Why it did not, for a lane failure.
    pub reason: Option<Reason>,
    /// The failure's detail (a blocked reason, a status or an error).
    pub detail: Option<String>,
}

fn failure(reason: Reason, phase: Option<&PhaseState>, detail: Option<String>) -> Classification {
    Classification {
        phase: phase.map(|p| p.stem.clone()),
        status: phase.map(|p| p.status.to_string()),
        outcome: Outcome::LaneFailure,
        reason: Some(reason),
        detail,
    }
}

/// Classifies a checkpoint whose plan repo holds `cur`, against the previous
/// checkpoint's `prev` (empty for the first).
///
/// The checkpoint's phase is the one new in `cur` (its stem is not in
/// `prev`), the highest-numbered when several are; no new phase is
/// [`Reason::PhaseMissing`]. A `done` phase is [`Outcome::Landed`]; every
/// other status is a lane failure with its [`Reason`].
pub fn classify(prev: &[PhaseState], cur: &[PhaseState]) -> Classification {
    let new = cur
        .iter()
        .filter(|c| !prev.iter().any(|p| p.stem == c.stem))
        .max_by_key(|c| c.number);
    let Some(phase) = new else {
        return failure(Reason::PhaseMissing, None, None);
    };
    classify_phase(phase)
}

/// The classification of the checkpoint that `phase` decides.
fn classify_phase(phase: &PhaseState) -> Classification {
    match phase.status {
        PhaseStatus::Done => Classification {
            phase: Some(phase.stem.clone()),
            status: Some(phase.status.to_string()),
            outcome: Outcome::Landed,
            reason: None,
            detail: None,
        },
        PhaseStatus::Blocked => failure(Reason::Parked, Some(phase), phase.blocked_reason.clone()),
        PhaseStatus::Reviewed => failure(
            Reason::Escalated,
            Some(phase),
            Some("reviewed but not landed: rdm:land escalated or did not run".to_owned()),
        ),
        PhaseStatus::NotStarted | PhaseStatus::InProgress | PhaseStatus::NeedsReview => failure(
            Reason::Unfinished,
            Some(phase),
            Some(phase.status.to_string()),
        ),
        PhaseStatus::WontFix => failure(Reason::Abandoned, Some(phase), None),
    }
}

/// Classifies a checkpoint of an arm with a roadmap per checkpoint, whose plan
/// repo holds `cur`, and counts its phases. The checkpoint's phases are those
/// of every roadmap that `earlier`, the slugs from before the checkpoint,
/// lacks; none is [`Reason::PhaseMissing`].
///
/// One phase decides, as in [`classify`]: the first `blocked` one, else the
/// first `reviewed`, else the first other open one, else the first `wont-fix`,
/// else the last, which is `done` like all others. [`Classification::phase`]
/// names it `<roadmap>/<stem>`. The counts show what a checkpoint delivered
/// that is a lane failure because of a later phase.
///
/// This decides the order that `bench/scbench/README.md#roadmap-arm` gives.
pub fn classify_roadmaps(
    earlier: &BTreeSet<String>,
    cur: &[RoadmapState],
) -> (Classification, PhaseCounts) {
    let new: Vec<(&str, &PhaseState)> = cur
        .iter()
        .filter(|r| !earlier.contains(&r.slug))
        .flat_map(|r| r.phases.iter().map(|p| (r.slug.as_str(), p)))
        .collect();
    let mut counts = PhaseCounts::default();
    for (_, phase) in &new {
        counts.total += 1;
        match phase.status {
            PhaseStatus::Done => counts.landed += 1,
            PhaseStatus::Blocked => counts.parked += 1,
            _ => {}
        }
    }
    let rank = |s: PhaseStatus| match s {
        PhaseStatus::Blocked => 0,
        PhaseStatus::Reviewed => 1,
        PhaseStatus::NotStarted | PhaseStatus::InProgress | PhaseStatus::NeedsReview => 2,
        PhaseStatus::WontFix => 3,
        PhaseStatus::Done => 4,
    };
    let deciding = new
        .iter()
        .filter(|(_, p)| p.status != PhaseStatus::Done)
        .min_by_key(|(_, p)| rank(p.status))
        .or(new.last());
    let classification = match deciding {
        None => failure(Reason::PhaseMissing, None, None),
        Some((roadmap, phase)) => Classification {
            phase: Some(format!("{roadmap}/{}", phase.stem)),
            ..classify_phase(phase)
        },
    };
    (classification, counts)
}

/// Reads [`ROADMAP`]'s phases from the plan repo at `dir` through rdm-core
/// (as `rdm phase list` does); a plan repo without the roadmap has none.
///
/// # Errors
///
/// rdm-core's error when the plan repo cannot be read.
pub fn read_phases(dir: &Path, project: &str) -> Result<Vec<PhaseState>, String> {
    let store = rdm_store_fs::FsStore::new(dir).with_kinds(crate::kinds());
    match rdm_ext_roadmaps::io::list_phases(&store, project, ROADMAP) {
        Ok(phases) => Ok(phase_states(phases)),
        Err(rdm_ext_roadmaps::Error::RoadmapNotFound(_)) => Ok(Vec::new()),
        Err(e) => Err(e.to_string()),
    }
}

fn phase_states(phases: Vec<(String, Document<Phase>)>) -> Vec<PhaseState> {
    phases
        .into_iter()
        .map(|(stem, doc)| PhaseState {
            number: doc.frontmatter.phase,
            stem,
            status: doc.frontmatter.status,
            blocked_reason: doc.frontmatter.blocked_reason,
        })
        .collect()
}

/// Reads every roadmap of the plan repo at `dir` with its phases through
/// rdm-core, as `rdm roadmap list` and `rdm phase list` do.
///
/// # Errors
///
/// rdm-core's error when the project or any roadmap or phase cannot be read.
pub fn read_roadmaps(dir: &Path, project: &str) -> Result<Vec<RoadmapState>, String> {
    use rdm_ext_roadmaps::io::{list_phases, list_roadmaps};
    let store = rdm_store_fs::FsStore::new(dir).with_kinds(crate::kinds());
    let roadmaps = list_roadmaps(&store, project).map_err(|e| e.to_string())?;
    roadmaps
        .into_iter()
        .map(|doc| {
            let slug = doc.frontmatter.roadmap;
            let phases = list_phases(&store, project, &slug).map_err(|e| e.to_string())?;
            Ok(RoadmapState {
                slug,
                phases: phase_states(phases),
            })
        })
        .collect()
}

/// The lane record of one rdm arm (`ArmRecord.lane`).
#[derive(Debug, Clone, Serialize)]
pub struct LaneRecord {
    /// One entry per problem in the manifest subset, in order.
    pub problems: Vec<ProblemRecord>,
}

impl LaneRecord {
    /// `(landed, total)` checkpoints across every problem.
    pub fn landed(&self) -> (usize, usize) {
        let all = self.problems.iter().flat_map(|p| &p.checkpoints);
        let total = all.clone().count();
        let landed = all
            .filter(|c| c.classification.outcome == Outcome::Landed)
            .count();
        (landed, total)
    }
}

/// One problem's checkpoints.
#[derive(Debug, Clone, Serialize)]
pub struct ProblemRecord {
    /// The problem name.
    pub problem: String,
    /// The last extracted plan repo (the problem's final plan repo).
    pub plan_repo: Option<PathBuf>,
    /// Its checkpoints in SCBench's `(order, name)` order; empty when the
    /// problem has no output directory.
    pub checkpoints: Vec<CheckpointRecord>,
}

/// One checkpoint's plan repo and classification.
#[derive(Debug, Clone, Serialize)]
pub struct CheckpointRecord {
    /// The checkpoint's directory name.
    pub checkpoint: String,
    /// Its `checkpoint.yaml` `order`.
    pub order: i64,
    /// Where its plan repo was extracted; `null` with no export.
    pub plan_repo: Option<PathBuf>,
    /// The rdm config that plan repo resolved to under the agent's
    /// environment ([`resolved_config`]); `null` with no export or an
    /// unreadable `rdm.toml`.
    pub rdm_config: Option<BTreeMap<String, ResolvedSetting>>,
    /// Its classification.
    #[serde(flatten)]
    pub classification: Classification,
    /// Whether the checkpoint began on a fresh plan repo because a resume
    /// restarted the problem there (`ArmRecord.plan_repo_restarts`): no
    /// earlier phase was there to classify it against. Left out when false.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub plan_repo_fresh: bool,
    /// How many phases it had, for an arm with a roadmap per checkpoint. Left
    /// out for any other arm, and without a readable plan repo and baseline.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phases: Option<PhaseCounts>,
}

#[derive(Deserialize)]
struct CheckpointYaml {
    order: i64,
}

/// The checkpoints under `<run_dir>/<problem>`, sorted by `(order, name)`.
pub(super) fn checkpoints(problem_dir: &Path) -> Result<Vec<(i64, String, PathBuf)>, String> {
    let entries = match std::fs::read_dir(problem_dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("cannot read {}: {e}", problem_dir.display())),
    };
    let mut found = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| format!("cannot read {}: {e}", problem_dir.display()))?;
        let dir = entry.path();
        let config = dir.join(CHECKPOINT_FILE);
        if !config.is_file() {
            continue;
        }
        let text = std::fs::read_to_string(&config)
            .map_err(|e| format!("cannot read {}: {e}", config.display()))?;
        let parsed: CheckpointYaml = serde_saphyr::from_str(&text)
            .map_err(|e| format!("cannot parse {}: {e}", config.display()))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        found.push((parsed.order, name, dir));
    }
    found.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    Ok(found)
}

/// The greatest-named `*.tar` export in a checkpoint, if any.
fn latest_export(checkpoint_dir: &Path) -> Result<Option<PathBuf>, String> {
    let dir = checkpoint_dir
        .join(AGENT_WORKSPACE)
        .join(PLAN_EXPORT_SUBDIR);
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("cannot read {}: {e}", dir.display())),
    };
    let mut tars = Vec::new();
    for entry in entries {
        let path = entry
            .map_err(|e| format!("cannot read {}: {e}", dir.display()))?
            .path();
        if path.extension().is_some_and(|x| x == "tar") && path.is_file() {
            tars.push(path);
        }
    }
    tars.sort();
    Ok(tars.pop())
}

/// The slugs in the baseline exported beside `tar`.
fn read_baseline(tar: &Path) -> Result<BTreeSet<String>, String> {
    let path = tar.with_extension(BASELINE_EXTENSION);
    let text = std::fs::read_to_string(&path)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    Ok(text
        .lines()
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect())
}

/// Classifies the checkpoint of an arm with a roadmap per checkpoint whose
/// export `tar` was extracted to `dir`, and counts its phases when its
/// roadmaps are known.
fn classify_export(tar: &Path, dir: &Path, project: &str) -> (Classification, Option<PhaseCounts>) {
    let cur = match read_roadmaps(dir, project) {
        Ok(cur) => cur,
        Err(e) => return (failure(Reason::PlanRepoUnreadable, None, Some(e)), None),
    };
    match read_baseline(tar) {
        Ok(earlier) => {
            let (classification, counts) = classify_roadmaps(&earlier, &cur);
            (classification, Some(counts))
        }
        Err(e) => (failure(Reason::RoadmapsUnknown, None, Some(e)), None),
    }
}

/// Copies and classifies every checkpoint of `problems` for arm `arm`:
/// `run_dir` is SCBench's output directory for the arm, `plan_repos_dir`
/// receives `<problem>/<checkpoint>/`, `project` is the plan repo's project
/// `env` is the agent's environment (the agent config's `env`), which each
/// checkpoint's resolved rdm config ([`resolved_config`]) is read under and
/// whose [`ROADMAP_PER_ENV`] says how a checkpoint's phases are found,
/// `restarts` maps a problem to the checkpoints that began on a fresh plan
/// repo (a resume restarted the problem there; each is marked
/// [`CheckpointRecord::plan_repo_fresh`], and [`classify`] compares it with no
/// earlier phases), and `spawn` runs (and records) each `tar -xf` extraction.
///
/// # Errors
///
/// When an output directory or `checkpoint.yaml` cannot be read, a
/// destination cannot be created, or an extraction fails
/// (`arm <name>: extracting <tar> exited <n>`).
#[allow(clippy::too_many_arguments)]
pub(super) fn collect(
    arm: &str,
    problems: &[String],
    run_dir: &Path,
    plan_repos_dir: &Path,
    project: &str,
    env: &BTreeMap<String, String>,
    restarts: &BTreeMap<String, Vec<String>>,
    spawn: &mut dyn FnMut(&CommandSpec) -> Result<Ran, String>,
) -> Result<LaneRecord, String> {
    let per_checkpoint =
        env.get(ROADMAP_PER_ENV).map(String::as_str) == Some(RoadmapPer::Checkpoint.as_str());
    let mut records = Vec::new();
    for problem in problems {
        let mut prev: Vec<PhaseState> = Vec::new();
        let mut plan_repo = None;
        let mut out = Vec::new();
        let restarted = restarts.get(problem);
        for (order, name, dir) in checkpoints(&run_dir.join(problem))? {
            let plan_repo_fresh = restarted.is_some_and(|r| r.contains(&name));
            if plan_repo_fresh {
                prev.clear();
            }
            let Some(tar) = latest_export(&dir)? else {
                out.push(CheckpointRecord {
                    checkpoint: name,
                    order,
                    plan_repo: None,
                    rdm_config: None,
                    classification: failure(Reason::PlanRepoMissing, None, None),
                    plan_repo_fresh,
                    phases: None,
                });
                continue;
            };
            let dest = plan_repos_dir.join(problem).join(&name);
            std::fs::create_dir_all(&dest)
                .map_err(|e| format!("cannot create {}: {e}", dest.display()))?;
            let extract = CommandSpec {
                program: "tar".to_owned(),
                args: vec![
                    "-xf".to_owned(),
                    tar.display().to_string(),
                    "-C".to_owned(),
                    dest.display().to_string(),
                ],
                cwd: None,
                env: BTreeMap::new(),
            };
            let ran = spawn(&extract)?;
            if !ran.ok() {
                return Err(format!(
                    "arm {arm}: extracting {} {}",
                    tar.display(),
                    ran.describe()
                ));
            }
            let (classification, phases) = if per_checkpoint {
                classify_export(&tar, &dest, project)
            } else {
                let classification = match read_phases(&dest, project) {
                    Ok(cur) => {
                        let c = classify(&prev, &cur);
                        prev = cur;
                        c
                    }
                    Err(e) => failure(Reason::PlanRepoUnreadable, None, Some(e)),
                };
                (classification, None)
            };
            plan_repo = Some(dest.clone());
            out.push(CheckpointRecord {
                checkpoint: name,
                order,
                rdm_config: resolved_config(&dest, project, env),
                plan_repo: Some(dest),
                classification,
                plan_repo_fresh,
                phases,
            });
        }
        records.push(ProblemRecord {
            problem: problem.clone(),
            plan_repo,
            checkpoints: out,
        });
    }
    Ok(LaneRecord { problems: records })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn phase(number: u32, status: PhaseStatus, reason: Option<&str>) -> PhaseState {
        PhaseState {
            number,
            stem: format!("phase-{number}-checkpoint-{number}"),
            status,
            blocked_reason: reason.map(str::to_owned),
        }
    }

    fn reason_of(prev: &[PhaseState], cur: &[PhaseState]) -> (Outcome, Option<Reason>) {
        let c = classify(prev, cur);
        (c.outcome, c.reason)
    }

    fn rdm() -> Rdm {
        Rdm {
            plan_root: "/rdm-plan".to_owned(),
            project: "bench".to_owned(),
            verify: "pytest -q && ruff check".to_owned(),
            session_effort: None,
        }
    }

    fn manifest_arm() -> Arm {
        Arm {
            name: "lane".to_owned(),
            base: None,
            prompt: "prompts/l.jinja".to_owned(),
            prompt_from: crate::measure::scbench::manifest::PromptFrom::Manifest,
            image: crate::measure::scbench::manifest::ArmImage::Rdm,
            group: None,
            step_limit: None,
            cost_limit: None,
            net_cost_limit: None,
            config: Default::default(),
            dispatch: DispatchFlags::default(),
            models: None,
            opt_in: false,
            roadmap_per: RoadmapPer::Problem,
        }
    }

    const TEMPLATE: &str = "rdm:dispatch-phase @RDM_ROADMAP@ N --project @RDM_PROJECT@@RDM_DISPATCH_FLAGS@ \
                            run `@RDM_VERIFY@` {{ spec }}";

    #[test]
    fn render_prompt_fills_every_placeholder() {
        assert_eq!(
            render_prompt(TEMPLATE, &rdm(), &manifest_arm()),
            "rdm:dispatch-phase solution N --project bench \
             run `pytest -q && ruff check` {{ spec }}"
        );
    }

    #[test]
    fn render_prompt_fills_every_dispatch_flag_in_order_and_the_effective_verify() {
        let mut arm = manifest_arm();
        arm.dispatch = DispatchFlags {
            max_plan_revise: Some(1),
            models: Some("fable".to_owned()),
        };
        arm.config.dispatch = Some(crate::measure::scbench::manifest::ConfigDispatch {
            verify: Some("pytest -x".to_owned()),
        });
        assert_eq!(
            render_prompt(TEMPLATE, &rdm(), &arm),
            "rdm:dispatch-phase solution N --project bench --max-plan-revise 1 \
             --models fable run `pytest -x` {{ spec }}"
        );
        assert_eq!(dispatch_flags(&DispatchFlags::default()), "");
    }

    #[test]
    fn design_rules_reach_the_agent_character_for_character_without_their_frontmatter() {
        let rules = "Intro.\n\n### R-1 — One\n\n{{ spec }} {% if x %} {# note #} `{{`";
        let document = format!("---\ntitle: T\nkind: architecture\n---\n\n{rules}\n");
        let filled = fill_design_rules("<@RDM_DESIGN_RULES@>\n{{ spec }}", &document)
            .expect("the document has frontmatter");
        let shown = minijinja::Environment::new()
            .render_str(&filled, minijinja::context! { spec => "SPEC" })
            .expect("renders");
        assert_eq!(shown, format!("<{rules}>\nSPEC"));
    }

    #[test]
    fn the_design_rules_file_reaches_the_agent_character_for_character() {
        let document = "---\ntitle: T\nkind: architecture\n---\n\n### R-1 — One\n\n\
                        {{ spec }} {% if x %} {# note #} $HOME `ls` 'one' \"two\"\n";
        let filled = fill_design_rules("<@RDM_DESIGN_RULES_FILE@\n>", document)
            .expect("the document has frontmatter");
        let shown = minijinja::Environment::new()
            .render_str(&filled, minijinja::context! { spec => "SPEC" })
            .expect("renders");
        assert_eq!(shown, format!("<{document}>"));
    }

    #[test]
    fn design_rules_without_frontmatter_are_refused() {
        for placeholder in ["@RDM_DESIGN_RULES@", "@RDM_DESIGN_RULES_FILE@"] {
            assert!(
                fill_design_rules(placeholder, "### R-1 — One\n").is_err(),
                "{placeholder}"
            );
        }
    }

    fn write_plan_repo(dir: &Path, toml: &str) {
        std::fs::create_dir_all(dir).expect("mkdir");
        std::fs::write(dir.join("rdm.toml"), toml).expect("rdm.toml");
    }

    #[test]
    fn resolved_config_reads_the_plan_repo_under_the_agent_env() {
        let tmp = tempfile::tempdir().expect("tempdir");
        write_plan_repo(
            tmp.path(),
            "default_branch = \"trunk\"\n[dispatch]\nverify = \"pytest -q\"\n",
        );
        let got = resolved_config(tmp.path(), "bench", &BTreeMap::new()).expect("readable");
        let setting = |value: &str, source: &str| ResolvedSetting {
            value: value.to_owned(),
            source: source.to_owned(),
        };
        assert_eq!(
            got,
            BTreeMap::from([
                ("default_branch".to_owned(), setting("trunk", "repo config")),
                (
                    "dispatch.verify".to_owned(),
                    setting("pytest -q", "repo config")
                ),
            ])
        );
        let env = BTreeMap::from([("RDM_DEFAULT_BRANCH".to_owned(), "main".to_owned())]);
        let got = resolved_config(tmp.path(), "bench", &env).expect("readable");
        assert_eq!(
            got["default_branch"],
            setting("main", "environment variable")
        );
    }

    #[test]
    fn resolved_config_of_a_repo_without_rdm_toml_is_none() {
        let tmp = tempfile::tempdir().expect("tempdir");
        assert_eq!(resolved_config(tmp.path(), "bench", &BTreeMap::new()), None);
    }

    #[test]
    fn done_phase_is_landed() {
        let c = classify(&[], &[phase(1, PhaseStatus::Done, None)]);
        assert_eq!(c.outcome, Outcome::Landed);
        assert_eq!(c.reason, None);
        assert_eq!(c.phase.as_deref(), Some("phase-1-checkpoint-1"));
        assert_eq!(c.status.as_deref(), Some("done"));
    }

    #[test]
    fn blocked_phase_is_parked_with_its_reason() {
        let prev = [phase(1, PhaseStatus::Done, None)];
        let cur = [
            phase(1, PhaseStatus::Done, None),
            phase(2, PhaseStatus::Blocked, Some("[plan] escalated")),
        ];
        let c = classify(&prev, &cur);
        assert_eq!(c.reason, Some(Reason::Parked));
        assert_eq!(c.detail.as_deref(), Some("[plan] escalated"));
        assert_eq!(c.phase.as_deref(), Some("phase-2-checkpoint-2"));
    }

    #[test]
    fn every_unlanded_status_has_its_reason() {
        let lf = Outcome::LaneFailure;
        for (status, reason) in [
            (PhaseStatus::Reviewed, Reason::Escalated),
            (PhaseStatus::NotStarted, Reason::Unfinished),
            (PhaseStatus::InProgress, Reason::Unfinished),
            (PhaseStatus::NeedsReview, Reason::Unfinished),
            (PhaseStatus::WontFix, Reason::Abandoned),
        ] {
            assert_eq!(
                reason_of(&[], &[phase(1, status, None)]),
                (lf, Some(reason)),
                "{status}"
            );
        }
        let c = classify(&[], &[phase(1, PhaseStatus::NeedsReview, None)]);
        assert_eq!(c.detail.as_deref(), Some("needs-review"));
    }

    #[test]
    fn no_new_phase_is_phase_missing() {
        assert_eq!(
            reason_of(&[], &[]),
            (Outcome::LaneFailure, Some(Reason::PhaseMissing))
        );
        let prev = [phase(1, PhaseStatus::Reviewed, None)];
        // A re-dispatched old phase that has since landed is still not new.
        let cur = [phase(1, PhaseStatus::Done, None)];
        let c = classify(&prev, &cur);
        assert_eq!(c.reason, Some(Reason::PhaseMissing));
        assert_eq!(c.phase, None);
    }

    #[test]
    fn highest_numbered_new_phase_is_the_checkpoints() {
        let cur = [
            phase(2, PhaseStatus::Blocked, Some("x")),
            phase(3, PhaseStatus::Done, None),
        ];
        let c = classify(&[], &cur);
        assert_eq!(c.outcome, Outcome::Landed);
        assert_eq!(c.phase.as_deref(), Some("phase-3-checkpoint-3"));
    }

    fn roadmap(slug: &str, statuses: &[PhaseStatus]) -> RoadmapState {
        RoadmapState {
            slug: slug.to_owned(),
            phases: (1..)
                .zip(statuses)
                .map(|(n, &s)| phase(n, s, (s == PhaseStatus::Blocked).then_some("[code] why")))
                .collect(),
        }
    }

    /// The classification of a checkpoint that made one roadmap, `new`.
    fn classify_new(statuses: &[PhaseStatus]) -> (Classification, PhaseCounts) {
        classify_roadmaps(&BTreeSet::new(), &[roadmap("new", statuses)])
    }

    #[test]
    fn a_roadmap_with_every_phase_done_is_landed() {
        let (c, n) = classify_new(&[PhaseStatus::Done, PhaseStatus::Done]);
        assert_eq!((c.outcome, c.reason), (Outcome::Landed, None));
        assert_eq!(c.phase.as_deref(), Some("new/phase-2-checkpoint-2"));
        assert_eq!(c.status.as_deref(), Some("done"));
        assert_eq!((n.total, n.landed, n.parked), (2, 2, 0));
    }

    #[test]
    fn the_first_phase_of_the_worst_kind_decides_a_roadmaps_checkpoint() {
        use PhaseStatus::*;
        for (statuses, reason, number, counts) in [
            (
                &[Done, WontFix, InProgress, Reviewed, Blocked][..],
                Reason::Parked,
                5,
                (5, 1, 1),
            ),
            (
                &[Done, WontFix, InProgress, Reviewed],
                Reason::Escalated,
                4,
                (4, 1, 0),
            ),
            (
                &[Done, WontFix, NeedsReview, NotStarted],
                Reason::Unfinished,
                3,
                (4, 1, 0),
            ),
            (&[WontFix, WontFix, Done], Reason::Abandoned, 1, (3, 1, 0)),
        ] {
            let (c, n) = classify_new(statuses);
            assert_eq!(c.outcome, Outcome::LaneFailure, "{statuses:?}");
            assert_eq!(c.reason, Some(reason), "{statuses:?}");
            let want = format!("new/phase-{number}-checkpoint-{number}");
            assert_eq!(c.phase, Some(want), "{statuses:?}");
            assert_eq!((n.total, n.landed, n.parked), counts, "{statuses:?}");
        }
        let (c, _) = classify_new(&[Done, Blocked, NotStarted]);
        assert_eq!(c.detail.as_deref(), Some("[code] why"));
    }

    #[test]
    fn an_earlier_roadmap_never_decides_a_later_checkpoint() {
        use PhaseStatus::*;
        let before = BTreeSet::from(["old".to_owned()]);
        for old in [Done, Blocked, InProgress] {
            let earlier = roadmap("old", &[Done, old]);
            let (c, n) =
                classify_roadmaps(&before, &[earlier.clone(), roadmap("new", &[Done, Done])]);
            assert_eq!(c.outcome, Outcome::Landed, "{old}");
            assert_eq!((n.total, n.landed, n.parked), (2, 2, 0), "{old}");

            for cur in [vec![earlier.clone()], vec![earlier, roadmap("new", &[])]] {
                let (c, n) = classify_roadmaps(&before, &cur);
                assert_eq!(c.reason, Some(Reason::PhaseMissing), "{old}");
                assert_eq!(c.phase, None, "{old}");
                assert_eq!(n, PhaseCounts::default(), "{old}");
            }
        }
    }

    #[test]
    fn the_phases_of_two_new_roadmaps_are_counted_together() {
        let (c, n) = classify_roadmaps(
            &BTreeSet::new(),
            &[
                roadmap("a", &[PhaseStatus::Done, PhaseStatus::NotStarted]),
                roadmap("b", &[PhaseStatus::Blocked]),
            ],
        );
        assert_eq!(c.phase.as_deref(), Some("b/phase-1-checkpoint-1"));
        assert_eq!((n.total, n.landed, n.parked), (3, 1, 1));
    }

    #[test]
    fn each_reason_names_itself_as_its_record_does() {
        use Reason::*;
        for r in [
            PhaseMissing,
            Parked,
            Escalated,
            Unfinished,
            Abandoned,
            PlanRepoMissing,
            PlanRepoUnreadable,
            RoadmapsUnknown,
        ] {
            let spelled = serde_json::to_value(r).expect("serialize");
            assert_eq!(spelled, r.as_str(), "{r:?}");
            assert_eq!(serde_json::from_value::<Reason>(spelled).ok(), Some(r));
        }
        for o in [Outcome::Landed, Outcome::LaneFailure] {
            let spelled = serde_json::to_value(o).expect("serialize");
            assert_eq!(serde_json::from_value::<Outcome>(spelled).ok(), Some(o));
        }
    }

    /// A plan repo at `dir` holding `roadmap` with each `(n, status)` as
    /// `phase-<n>-checkpoint-<n>`.
    fn plan_repo(dir: &Path, roadmap: &str, phases: &[(u32, PhaseStatus)]) {
        use rdm_extkit::test_support::seed::{
            SeedPhase, SeedRoadmap, seed_phase, seed_roadmap, set_phase_status,
        };
        use rdm_kernel::store::Store;
        std::fs::create_dir_all(dir).expect("mkdir");
        let mut store = rdm_store_fs::FsStore::new(dir);
        rdm_core::ops::init::init(&mut store).expect("init");
        rdm_core::ops::project::create_project(&mut store, "bench", "bench").expect("project");
        seed_roadmap(
            &mut store,
            SeedRoadmap {
                project: "bench",
                slug: roadmap,
                title: "Solution",
                ..Default::default()
            },
        )
        .expect("roadmap");
        for &(n, status) in phases {
            let slug = format!("checkpoint-{n}");
            seed_phase(
                &mut store,
                SeedPhase {
                    project: "bench",
                    roadmap,
                    slug: &slug,
                    title: &slug,
                    number: Some(n),
                    ..Default::default()
                },
            )
            .expect("phase");
            set_phase_status(
                &mut store,
                crate::kinds(),
                "bench",
                roadmap,
                &format!("phase-{n}-checkpoint-{n}"),
                &status.to_string(),
            )
            .expect("update");
        }
        store.commit().expect("flush");
    }

    /// What a checkpoint left: a plan repo with phase 1 of the named roadmap
    /// landed, and the baseline exported beside it.
    struct Left {
        roadmap: &'static str,
        baseline: Option<&'static str>,
    }

    /// Collects problem `p`, whose checkpoints left `left` (`None` is a
    /// checkpoint without an export), without a restart and then with one at
    /// the last checkpoint.
    fn collect_around_a_restart(
        left: &[Option<Left>],
        env: &BTreeMap<String, String>,
    ) -> [Vec<CheckpointRecord>; 2] {
        let tmp = tempfile::tempdir().expect("tempdir");
        let run_dir = tmp.path().join("output");
        for (order, left) in (1..).zip(left) {
            let cp = run_dir.join(format!("p/checkpoint_{order}"));
            let exports = cp.join(AGENT_WORKSPACE).join(PLAN_EXPORT_SUBDIR);
            std::fs::create_dir_all(&exports).expect("mkdir");
            std::fs::write(cp.join(CHECKPOINT_FILE), format!("order: {order}\n")).expect("yaml");
            let Some(left) = left else { continue };
            let source = tmp.path().join(format!("sources/{order}"));
            plan_repo(&source, left.roadmap, &[(1, PhaseStatus::Done)]);
            std::fs::write(exports.join("000001.tar"), source.display().to_string())
                .expect("tar stand-in");
            if let Some(baseline) = left.baseline {
                std::fs::write(exports.join("000001.baseline"), baseline).expect("baseline");
            }
        }
        // The stand-in "tar" copies the plan repo its tar file names.
        let mut extract = |spec: &CommandSpec| -> Result<Ran, String> {
            let source = std::fs::read_to_string(&spec.args[1]).expect("tar stand-in");
            let dest = PathBuf::from(&spec.args[3]);
            let status = std::process::Command::new("cp")
                .arg("-R")
                .arg(format!("{source}/."))
                .arg(&dest)
                .status()
                .expect("cp");
            Ok(Ran::spawned(status.code(), String::new()))
        };
        let problems = ["p".to_owned()];
        let collect_with =
            |restarts: &BTreeMap<String, Vec<String>>,
             out: &str,
             extract: &mut dyn FnMut(&CommandSpec) -> Result<Ran, String>| {
                collect(
                    "lane",
                    &problems,
                    &run_dir,
                    &tmp.path().join(out),
                    "bench",
                    env,
                    restarts,
                    extract,
                )
                .expect("collected")
                .problems
                .remove(0)
                .checkpoints
            };
        let last = format!("checkpoint_{}", left.len());
        let restarts = BTreeMap::from([("p".to_owned(), vec![last])]);
        [
            collect_with(&BTreeMap::new(), "plain", &mut extract),
            collect_with(&restarts, "resumed", &mut extract),
        ]
    }

    #[test]
    fn collect_classifies_a_restart_checkpoint_against_a_fresh_plan_repo() {
        // checkpoint_1 landed phase 1; the resumed checkpoint_2 began on a
        // fresh plan repo and landed its own phase 1.
        let left = || {
            Some(Left {
                roadmap: ROADMAP,
                baseline: None,
            })
        };
        let [plain, cps] = collect_around_a_restart(&[left(), left()], &BTreeMap::new());
        let cp2 = &plain[1];
        assert_eq!(cp2.classification.reason, Some(Reason::PhaseMissing));
        assert!(!cp2.plan_repo_fresh);

        assert!(!cps[0].plan_repo_fresh);
        assert_eq!(cps[1].classification.outcome, Outcome::Landed);
        assert_eq!(
            cps[1].classification.phase.as_deref(),
            Some("phase-1-checkpoint-1")
        );
        assert!(cps[1].plan_repo_fresh);
        let spelled = serde_json::to_value(&cps[1]).expect("serialize");
        assert_eq!(spelled["plan_repo_fresh"], true);
        let first = serde_json::to_value(&cps[0]).expect("serialize");
        assert!(first.get("plan_repo_fresh").is_none(), "{first}");
        assert!(first.get("phases").is_none(), "{first}");
    }

    #[test]
    fn a_restart_after_a_gap_counts_a_roadmap_whose_slug_was_used_before() {
        let env = BTreeMap::from([(ROADMAP_PER_ENV.to_owned(), "checkpoint".to_owned())]);
        // The resumed checkpoint_3 began on a fresh plan repo, so nothing kept
        // it from the slug of checkpoint_1.
        let left = || {
            Some(Left {
                roadmap: "cp",
                baseline: Some("\n"),
            })
        };
        let [_, resumed] = collect_around_a_restart(&[left(), None, left()], &env);
        assert_eq!(
            resumed[1].classification.reason,
            Some(Reason::PlanRepoMissing)
        );
        let last = &resumed[2];
        assert!(last.plan_repo_fresh);
        assert_eq!(last.classification.outcome, Outcome::Landed);
        assert_eq!(
            last.classification.phase.as_deref(),
            Some("cp/phase-1-checkpoint-1")
        );
        let n = last.phases.expect("counts");
        assert_eq!((n.total, n.landed, n.parked), (1, 1, 0));
    }

    #[test]
    fn read_phases_without_roadmap_is_empty() {
        let tmp = tempfile::tempdir().expect("tempdir");
        assert_eq!(read_phases(tmp.path(), "bench"), Ok(Vec::new()));
    }
}
