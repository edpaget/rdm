//! `rdm-measure scbench run --resume <out>`: continues a stopped run in its
//! own directory.
//!
//! Everything that decides what the run measures comes from the run's own
//! record (`<out>/rdm-scbench-run.json`, [`exec::RunRecord`]): the manifest
//! pins, arms, problems, seeds and the rdm SHA. The environment is the run's
//! own copy (`<out>/environment.yaml`), or the SCBench checkout's config for a
//! run recorded on a name, whatever the checkout's manifest names now. Each
//! unit (arm x seed) is classified (`classify_unit`) as
//!
//! - **skip**: it finished (run, eval and any dependency-trap re-score);
//! - **rescore**: it finished, but its re-score is still pending;
//! - **continue**: its `slop-code run` finished, but its lane, eval or
//!   re-score did not;
//! - **resume**: its run started but was cut off: SlopCodeBench continues it
//!   with `slop-code run --resume <run_dir>` ([`plan::resume_command`]),
//!   keeping every finished checkpoint and re-running the rest
//!   (`checkpoints_left` previews which);
//! - **start**: it never started, so it runs from the start.
//!
//! Units that spawn an agent run in the image named from the record's rdm
//! SHA, never the checkout's HEAD; a missing image is refused before any
//! spend. The record gains one [`exec::ResumeEntry`] per resume, and a
//! resume that is itself stopped can be resumed again. `--dry-run` prints the
//! classification and spawns nothing.
//!
//! A resumed checkpoint of an rdm arm starts on a fresh plan repo: the
//! cut-off checkpoint's container, which held the live plan repo, is gone,
//! and only the code of the last finished checkpoint is restored. Such
//! checkpoints are recorded in `ArmRecord.plan_repo_restarts` and marked
//! `plan_repo_fresh` in the lane record.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::environment;
use super::exec::{
    self, ArmRecord, Executor, Io, ProblemLeft, ResumeEntry, ResumedUnit, RunRecord, RunStep,
    UnitCtx, UnitRef, UnitWork,
};
use super::lane;
use super::manifest::{Agent, ArmImage, Pin, Problems, Rdm};
use super::outputs::SNAPSHOT_DIR;
use super::plan::{self, CommandSpec, RescoreStep, Tools};
use super::pyjson;
use super::rdm_image;
use super::redact;
use super::rescore;
use crate::process::Interrupts;

/// SCBench's per-problem run summary, beside the problem's checkpoints.
pub const RUN_INFO_FILE: &str = "run_info.yaml";
/// SCBench's saved run config, which `slop-code run --resume` loads; its
/// presence marks a unit whose run started.
pub const SAVED_CONFIG_FILE: &str = "config.yaml";
/// A checkpoint's agent result, written once the checkpoint ends.
pub const INFERENCE_RESULT_FILE: &str = "inference_result.json";

/// What the dry run says about whose resume point decides.
const NOTE: &str = "slop-code run --resume decides the final resume point; a checkpoint that \
                    errored is re-run";

/// Options for [`run`].
#[derive(Debug, Clone)]
pub struct ResumeOptions {
    /// The run directory to continue (the stopped run's `--out`).
    pub out: PathBuf,
    /// The executables to invoke.
    pub tools: Tools,
    /// How many problems of one unit SCBench runs at once; `None` keeps the
    /// run's own `workers`.
    pub workers: Option<u64>,
    /// Print what would run; spawn nothing and write nothing.
    pub dry_run: bool,
    /// How long a stopped resume waits for `slop-code` to exit after
    /// forwarding the signal, before killing its process group.
    pub stop_grace: Duration,
}

/// The parts of the recorded manifest a resume needs. Each unit carries its
/// own image, agent config and run config, so the arms are not read.
#[derive(Debug, Deserialize)]
struct ResumeManifest {
    scbench: Pin,
    problems: Problems,
    agent: Agent,
    #[serde(default)]
    rdm: Option<Rdm>,
}

/// How a resume handles one unit (`classify_unit`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum UnitAction {
    /// Finished; left alone.
    Skip,
    /// Finished, its dependency-trap re-score pending; only that runs.
    #[serde(rename = "rescore")]
    RescoreOnly,
    /// Its run finished; the lane, eval and re-score run.
    Continue,
    /// Its run was cut off; `slop-code run --resume` continues it.
    Resume,
    /// It never started; it runs from the start.
    #[serde(rename = "start")]
    StartFresh,
}

impl UnitAction {
    /// Whether the unit spawns an agent.
    fn spawns_agent(self) -> bool {
        matches!(self, Self::Resume | Self::StartFresh)
    }
}

/// Reads the run record of `out`.
fn read_record(out: &Path) -> Result<RunRecord, String> {
    let path = out.join(plan::RECORD_FILE);
    let text = std::fs::read_to_string(&path).map_err(|e| {
        format!(
            "--resume {}: cannot read the run record {}: {e}",
            out.display(),
            path.display()
        )
    })?;
    serde_json::from_str(&text).map_err(|e| {
        format!(
            "--resume {}: cannot read the run record {}: {e}",
            out.display(),
            path.display()
        )
    })
}

/// The `--cache-dir` the run used: the record's `cache_dir`; else the one
/// the installed model file lies in
/// (`<cache>/slop-code-bench/configs/models/<file>`); else the parent of the
/// `SCBENCH_HOME` the first recorded `slop-code` command ran with.
///
/// # Errors
///
/// When the record says none of these.
pub(super) fn cache_dir(record: &RunRecord) -> Result<PathBuf, String> {
    if let Some(dir) = &record.cache_dir {
        return Ok(dir.clone());
    }
    if let Some(dir) = record
        .model_file
        .as_ref()
        .and_then(|m| m.installed.ancestors().nth(4))
    {
        return Ok(dir.to_path_buf());
    }
    record
        .commands
        .iter()
        .filter(|c| c.argv.iter().any(|a| a == "slop-code"))
        .find_map(|c| c.env.get("SCBENCH_HOME"))
        .and_then(|home| Path::new(home).parent().map(Path::to_path_buf))
        .ok_or_else(|| {
            "--resume: the run record does not say which --cache-dir it used and no slop-code \
             command ran; start a fresh run"
                .to_owned()
        })
}

/// Whether `argv` is `arm`'s `slop-code run`: `--seed <n> run` with
/// `--config <seed dir>/run.yaml` or `--resume <run dir>`.
fn is_run_argv(argv: &[String], arm: &ArmRecord) -> bool {
    let seed = arm.seed.to_string();
    let seed_run = argv
        .windows(3)
        .any(|w| w[0] == "--seed" && w[1] == seed && w[2] == "run");
    let pair = |flag: &str, value: &Path| {
        argv.windows(2)
            .any(|w| w[0] == flag && Path::new(&w[1]) == value)
    };
    let config = arm.run_dir.parent().map(|d| d.join("run.yaml"));
    seed_run && (config.is_some_and(|c| pair("--config", &c)) || pair("--resume", &arm.run_dir))
}

/// How a resume handles unit `arm` of `record` (whose problems are
/// `problems`). It only reads disk:
///
/// - `finished`: [`UnitAction::RescoreOnly`] when a checkpoint hits the
///   dependency trap and the re-scored copy has no marker, else
///   [`UnitAction::Skip`];
/// - `run_finished`, or in a record before schema 3 a recorded command that
///   is this unit's run and exited 0: [`UnitAction::Continue`];
/// - SCBench's saved config in the run directory: [`UnitAction::Resume`];
/// - otherwise [`UnitAction::StartFresh`].
///
/// # Errors
///
/// When the unit's output or re-score marker cannot be read.
pub(super) fn classify_unit(
    arm: &ArmRecord,
    record: &RunRecord,
    problems: &[String],
) -> Result<UnitAction, String> {
    if arm.finished.is_some() {
        let trapped = rescore::find_traps(&arm.run_dir, problems)?;
        let pending = !trapped.is_empty()
            && rescore::read_marker(&rescore::rescored_dir(&arm.run_dir))?.is_none();
        return Ok(if pending {
            UnitAction::RescoreOnly
        } else {
            UnitAction::Skip
        });
    }
    let ran = arm.run_finished.is_some()
        || (record.schema < 3
            && record
                .commands
                .iter()
                .any(|c| c.exit == Some(0) && is_run_argv(&c.argv, arm)));
    if ran {
        return Ok(UnitAction::Continue);
    }
    if arm.run_dir.join(SAVED_CONFIG_FILE).is_file() {
        return Ok(UnitAction::Resume);
    }
    Ok(UnitAction::StartFresh)
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct RunInfo {
    summary: RunInfoSummary,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct RunInfoSummary {
    checkpoints: BTreeMap<String, String>,
}

/// A problem's `run_info.yaml`, when it has one that parses.
fn read_run_info(problem_dir: &Path) -> Option<RunInfo> {
    let text = std::fs::read_to_string(problem_dir.join(RUN_INFO_FILE)).ok()?;
    serde_saphyr::from_str(&text).ok()
}

/// Whether the checkpoint at `dir` finished, by SCBench's artifact rule: it
/// has a snapshot and a readable inference result without
/// `had_error: true`. A non-finite value does not make the result
/// unreadable, since SlopCodeBench reads its own file back ([`pyjson`]).
fn checkpoint_finished(dir: &Path) -> bool {
    if !dir.join(SNAPSHOT_DIR).is_dir() {
        return false;
    }
    let Ok(text) = std::fs::read_to_string(dir.join(INFERENCE_RESULT_FILE)) else {
        return false;
    };
    pyjson::from_str::<Value>(&text)
        .is_ok_and(|v| v.get("had_error").and_then(Value::as_bool) != Some(true))
}

/// Each of `problems`' checkpoints under the cut-off unit's output `run_dir`,
/// mirroring SlopCodeBench's resume detection: a problem whose
/// `run_info.yaml` lists at least its `expected` checkpoint count in state
/// `ran`, each with a snapshot, is done; otherwise its checkpoints, in
/// `(order, name)` order, are finished while each has a snapshot and a
/// readable inference result without `had_error: true`, and the first that
/// is not is where it resumes. SlopCodeBench's own detection (which also
/// re-runs a checkpoint whose prompt changed) decides in the end.
///
/// # Errors
///
/// When a problem's directory or a `checkpoint.yaml` cannot be read.
pub(super) fn checkpoints_left(
    run_dir: &Path,
    problems: &[String],
    expected: &BTreeMap<String, u64>,
) -> Result<Vec<ProblemLeft>, String> {
    let mut out = Vec::new();
    for problem in problems {
        let dir = run_dir.join(problem);
        let checkpoints = lane::checkpoints(&dir)?;
        let want = expected.get(problem).copied().unwrap_or(0);
        if let Some(info) = read_run_info(&dir) {
            let ran: Vec<String> = checkpoints
                .iter()
                .filter(|(_, name, d)| {
                    info.summary
                        .checkpoints
                        .get(name)
                        .is_some_and(|s| s == "ran")
                        && d.join(SNAPSHOT_DIR).is_dir()
                })
                .map(|(_, name, _)| name.clone())
                .collect();
            if ran.len() as u64 >= want {
                out.push(ProblemLeft {
                    problem: problem.clone(),
                    finished: ran,
                    left: 0,
                    resume_from: None,
                });
                continue;
            }
        }
        let mut finished = Vec::new();
        let mut resume_from = None;
        for (_, name, d) in &checkpoints {
            if checkpoint_finished(d) {
                finished.push(name.clone());
            } else {
                resume_from = Some(name.clone());
                break;
            }
        }
        out.push(ProblemLeft {
            problem: problem.clone(),
            left: want.saturating_sub(finished.len() as u64),
            finished,
            resume_from,
        });
    }
    Ok(out)
}

/// The checkpoints of `left` that will begin on a fresh plan repo: the
/// resume point of each problem that has finished checkpoints and some left.
fn restarts(left: &[ProblemLeft]) -> BTreeMap<String, Vec<String>> {
    left.iter()
        .filter(|p| !p.finished.is_empty() && p.left > 0)
        .filter_map(|p| Some((p.problem.clone(), vec![p.resume_from.clone()?])))
        .collect()
}

/// One unit as the resume found it.
struct Classified {
    index: usize,
    action: UnitAction,
    left: Vec<ProblemLeft>,
    run: Option<CommandSpec>,
}

/// SHA-256 of the file at `path`, when it can be read.
fn sha256_of(path: &Path) -> Option<(String, Vec<u8>)> {
    let bytes = std::fs::read(path).ok()?;
    let hex = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    Some((hex, bytes))
}

/// Runs `scbench run --resume`, returning the process exit code. Installs
/// SIGINT, SIGTERM and SIGHUP handling, then runs [`run_with`].
///
/// # Errors
///
/// When the signal handling cannot be installed, or any failure [`run_with`]
/// returns.
pub fn run(
    opts: &ResumeOptions,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> Result<u8, String> {
    let interrupts = Interrupts::install()
        .map_err(|e| format!("cannot install SIGINT/SIGTERM handling: {e}"))?;
    run_with(opts, &interrupts, stdout, stderr)
}

/// Runs `scbench run --resume` under the caller's `interrupts`.
///
/// # Errors
///
/// Every refusal comes before the first `slop-code` spawn: a missing or
/// unreadable run record (`--resume <out>: cannot read the run record ...`),
/// one before schema 2, one that never resolved the rdm SHA, an unknown cache
/// directory, a model file that is gone, a missing arm file of a unit that
/// never started, a plan root inside the graded directory, and a missing
/// agent image for the record's rdm SHA (naming the `scbench image build`
/// that makes it). Then any failure of a unit, as `scbench run` reports it;
/// a signal is recorded on the unit, and the resume's entry stays
/// unfinished, so the run can be resumed again.
pub fn run_with(
    opts: &ResumeOptions,
    interrupts: &Interrupts,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> Result<u8, String> {
    let out = std::path::absolute(&opts.out).unwrap_or(opts.out.clone());
    let record = read_record(&out)?;
    if record.schema < 2 {
        return Err(format!(
            "--resume: the run record predates per-seed units (schema {}); start a fresh run",
            record.schema
        ));
    }
    let Some(sha) = record.rdm.sha.clone() else {
        return Err(
            "--resume: the run stopped before it resolved the rdm SHA, so no unit ran; start a \
             fresh run"
                .to_owned(),
        );
    };
    let manifest: ResumeManifest = serde_json::from_value(record.manifest.clone())
        .map_err(|e| format!("--resume: the run record's manifest does not parse: {e}"))?;
    let cache = cache_dir(&record)?;
    let workers = opts.workers.unwrap_or(record.workers);
    let problems = &manifest.problems.subset;
    let uv = &opts.tools.uv;

    let mut units = Vec::new();
    for (index, arm) in record.arms.iter().enumerate() {
        let action = classify_unit(arm, &record, problems)?;
        let left = if action == UnitAction::Resume {
            checkpoints_left(&arm.run_dir, problems, &manifest.problems.checkpoints)?
        } else {
            Vec::new()
        };
        let seed_dir = arm.run_dir.parent().unwrap_or(&arm.run_dir);
        let run = match action {
            UnitAction::Resume => Some(plan::resume_command(
                uv,
                &cache,
                arm.seed,
                &arm.run_dir,
                workers,
            )),
            UnitAction::StartFresh => Some(plan::run_command(
                uv,
                &cache,
                arm.seed,
                &seed_dir.join("run.yaml"),
                workers,
            )),
            _ => None,
        };
        units.push(Classified {
            index,
            action,
            left,
            run,
        });
    }
    let spawns_rdm = units
        .iter()
        .any(|u| u.action.spawns_agent() && record.arms[u.index].image == ArmImage::Rdm);
    let env_path = record.environment_path(&plan::scbench_dir(&cache), &manifest.agent.environment);
    let image_for = |env: &environment::Environment| {
        rdm_image::agent_image_name(&manifest.agent.claude_code_version, &sha, &env.name)
    };

    if opts.dry_run {
        let image = spawns_rdm
            .then(|| environment::load(&env_path).ok())
            .flatten()
            .map(|env| image_for(&env));
        let listed: Vec<Value> = units
            .iter()
            .map(|u| {
                let arm = &record.arms[u.index];
                let mut unit = json!({
                    "arm": arm.name,
                    "seed": arm.seed,
                    "action": u.action,
                    "run": u.run.as_ref().map(CommandSpec::argv),
                });
                if u.action == UnitAction::Resume {
                    unit["checkpoints"] = u
                        .left
                        .iter()
                        .map(|p| {
                            (
                                p.problem.clone(),
                                json!({
                                    "finished": p.finished,
                                    "left": p.left,
                                    "resume_from": p.resume_from,
                                }),
                            )
                        })
                        .collect::<serde_json::Map<_, _>>()
                        .into();
                }
                unit
            })
            .collect();
        let body = serde_json::to_string_pretty(&json!({
            "run": out,
            "rdm": { "sha": sha },
            "cache_dir": cache,
            "workers": workers,
            "image": image,
            "units": listed,
            "note": NOTE,
        }))
        .map_err(|e| e.to_string())?;
        let _ = writeln!(stdout, "{body}");
        return Ok(0);
    }
    if units.iter().all(|u| u.action == UnitAction::Skip) {
        let _ = writeln!(
            stderr,
            "scbench run --resume: every unit of {} is finished; nothing to resume",
            out.display()
        );
        return Ok(0);
    }
    if let Some(sig) = interrupts.received() {
        return Err(format!(
            "interrupted by {} before the resume started; nothing was spawned",
            exec::signal_name(sig)
        ));
    }

    // Every unit's work, built before the record moves into the executor.
    let unit_ref = |i: usize| UnitRef {
        arm: record.arms[i].name.clone(),
        seed: record.arms[i].seed,
    };
    let of = |action: UnitAction| -> Vec<UnitRef> {
        units
            .iter()
            .filter(|u| u.action == action)
            .map(|u| unit_ref(u.index))
            .collect()
    };
    let entry = ResumeEntry {
        started: exec::now(),
        finished: None,
        workers,
        observed: exec::Observed::default(),
        skipped: of(UnitAction::Skip),
        rescored: of(UnitAction::RescoreOnly),
        continued: of(UnitAction::Continue),
        resumed: units
            .iter()
            .filter(|u| u.action == UnitAction::Resume)
            .map(|u| {
                let r = unit_ref(u.index);
                ResumedUnit {
                    arm: r.arm,
                    seed: r.seed,
                    problems: u.left.clone(),
                }
            })
            .collect(),
        started_fresh: of(UnitAction::StartFresh),
    };
    let policy = &manifest.agent.pass_policy;
    let mut works: Vec<(UnitWork, BTreeMap<String, Vec<String>>)> = Vec::new();
    for u in units.iter().filter(|u| u.action != UnitAction::Skip) {
        let arm = &record.arms[u.index];
        let seed_dir = arm.run_dir.parent().unwrap_or(&arm.run_dir);
        let rescored = rescore::rescored_dir(&arm.run_dir);
        let run = match (u.action, &u.run) {
            (UnitAction::StartFresh, Some(spec)) => RunStep::Fresh(spec.clone()),
            (UnitAction::Resume, Some(spec)) => RunStep::Resume(spec.clone()),
            (UnitAction::Continue, _) => RunStep::Done,
            _ => RunStep::RescoreOnly,
        };
        works.push((
            UnitWork {
                index: u.index,
                arm: arm.name.clone(),
                seed: arm.seed,
                run_dir: arm.run_dir.clone(),
                run_config_path: seed_dir.join("run.yaml"),
                run_config: arm.run_config.clone(),
                agent_env: exec::agent_env(&arm.agent_config),
                plan_repos_dir: (arm.image == ArmImage::Rdm).then(|| seed_dir.join("plan-repos")),
                run,
                eval: plan::eval_command(uv, &cache, arm.seed, &arm.run_dir, policy),
                rescore: RescoreStep {
                    when: plan::RESCORE_WHEN,
                    eval: plan::eval_command(uv, &cache, arm.seed, &rescored, policy),
                    dir: rescored,
                },
            },
            restarts(&u.left),
        ));
    }
    let fresh: Vec<usize> = units
        .iter()
        .filter(|u| u.action == UnitAction::StartFresh)
        .map(|u| u.index)
        .collect();
    let rdm_arms: Vec<String> = units
        .iter()
        .filter(|u| u.action.spawns_agent() && record.arms[u.index].image == ArmImage::Rdm)
        .map(|u| record.arms[u.index].name.clone())
        .collect();

    let path = out.join(plan::RECORD_FILE);
    let mut ex = Executor {
        record,
        path: path.clone(),
        interrupts,
        stop_grace: opts.stop_grace,
        docker: opts.tools.docker.clone(),
    };
    ex.record.resumes.push(entry);
    let e = ex.record.resumes.len() - 1;
    ex.save()?;

    let probes = plan::probes(&opts.tools);
    ex.record.resumes[e].observed.uv = Some(ex.probe("uv", &probes.uv)?);
    ex.save()?;
    ex.record.resumes[e].observed.docker = Some(ex.probe("docker", &probes.docker)?);
    ex.save()?;
    ex.record.resumes[e].observed.claude = Some(ex.probe("claude", &probes.claude)?);
    ex.save()?;

    std::fs::create_dir_all(&cache)
        .map_err(|e| format!("cannot create --cache-dir {}: {e}", cache.display()))?;
    let scbench = plan::checkout(
        &manifest.scbench.repo,
        &manifest.scbench.sha,
        plan::scbench_dir(&cache),
    );
    let problems_checkout = plan::checkout(
        &manifest.problems.repo,
        &manifest.problems.sha,
        cache.join("scb-problems"),
    );
    exec::provision("slop-code-bench", &scbench, &mut |spec| {
        ex.spawn(spec, Io::Quiet)
    })?;
    exec::provision("scb-problems", &problems_checkout, &mut |spec| {
        ex.spawn(spec, Io::Quiet)
    })?;

    let Some(model) = &ex.record.model_file else {
        return Err(
            "--resume: the run record has no installed model file, so no unit ran; start a \
             fresh run"
                .to_owned(),
        );
    };
    match sha256_of(&model.installed) {
        Some((hex, _)) if hex == model.sha256 => {}
        _ => match sha256_of(&model.source) {
            Some((hex, bytes)) if hex == model.sha256 => {
                exec::write_file(&model.installed, &bytes)
                    .map_err(|e| format!("cannot install model file: {e}"))?;
            }
            _ => {
                return Err(format!(
                    "--resume: neither the installed model file {} nor its source {} has the \
                     run's SHA-256 {}; nothing was spent",
                    model.installed.display(),
                    model.source.display(),
                    model.sha256
                ));
            }
        },
    }

    if !rdm_arms.is_empty() {
        let rdm = manifest
            .rdm
            .as_ref()
            .ok_or("--resume: the run record has rdm arms but its manifest has no [rdm] table")?;
        let env = environment::load(&env_path)?;
        for arm in &rdm_arms {
            environment::refuse_graded_plan_root(
                &format!("arm {arm}"),
                &rdm.plan_root,
                &env.docker.workdir,
            )?;
        }
        let image = image_for(&env);
        let ran = ex.spawn(
            &rdm_image::inspect_image(&opts.tools.docker, &image),
            Io::Capture,
        )?;
        if !ran.ok() {
            return Err(format!(
                "the agent image {image} for this run's rdm SHA {sha} is missing; nothing was \
                 spent. Build it from a checkout at {sha}, e.g. git worktree add <dir> {sha}, \
                 then rdm-measure scbench image build --manifest \
                 <dir>/bench/scbench/manifest.toml --cache-dir {}, and resume again",
                cache.display()
            ));
        }
    }

    // A unit that never started needs its arm's files; a fresh run writes
    // every arm's up front, an older one only each arm's before its first
    // unit.
    let mut missing_agent = Vec::new();
    for &i in &fresh {
        let arm = &ex.record.arms[i];
        let arm_dir = out.join(&arm.name);
        if arm.image == ArmImage::Rdm
            && let Some(t) = arm.agent_config["docker_template"].as_str()
            && !Path::new(t).is_file()
        {
            return Err(format!(
                "arm {}: {t} was never written (the run predates writing every arm's files up \
                 front); this arm cannot be resumed",
                arm.name
            ));
        }
        if let Some(p) = arm.run_config["prompt"].as_str()
            && Path::new(p).starts_with(&arm_dir)
            && !Path::new(p).is_file()
        {
            return Err(format!(
                "arm {}: {p} was never written (the run predates writing every arm's files up \
                 front); this arm cannot be resumed",
                arm.name
            ));
        }
        let agent = arm.run_config["agent"]
            .as_str()
            .map_or_else(|| arm_dir.join("agent.yaml"), PathBuf::from);
        if !agent.is_file() {
            missing_agent.push((agent, arm.agent_config.clone()));
        }
    }
    for (path, config) in &missing_agent {
        exec::write_json(path, config)?;
    }

    let secret = redact::Secret::for_provider(&manifest.agent.provider);
    let ctx = UnitCtx {
        problems,
        rdm: manifest.rdm.as_ref(),
        out: &out,
        secret: secret.as_ref(),
    };
    for (work, restarted) in &works {
        let arm = &mut ex.record.arms[work.index];
        if let Some(i) = arm.interrupted.take() {
            arm.previous_interruptions.push(i);
        }
        for (problem, checkpoints) in restarted {
            let have = arm.plan_repo_restarts.entry(problem.clone()).or_default();
            for c in checkpoints {
                if !have.contains(c) {
                    have.push(c.clone());
                }
            }
        }
        ex.save()?;
        exec::run_unit(&mut ex, work, &ctx, stderr)?;
    }
    ex.record.resumes[e].finished = Some(exec::now());
    ex.save()?;
    let _ = writeln!(
        stderr,
        "scbench run --resume: {} unit(s) picked up and finished; run record {}",
        works.len(),
        path.display()
    );
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        std::fs::write(path, text).expect("write");
    }

    /// A pilot-shaped schema-2 run record with one unit per `(seed,
    /// run_dir)`, extended by `edit`.
    fn record(units: &[(u64, &Path)], edit: impl FnOnce(&mut Value)) -> RunRecord {
        let arms: Vec<Value> = units
            .iter()
            .map(|(seed, run_dir)| {
                json!({
                    "name": "full-lane",
                    "base": null,
                    "overrides": { "config": {}, "dispatch": {} },
                    "seed": seed,
                    "image": "rdm",
                    "group": "rdm",
                    "opt_in": false,
                    "verify": "pytest -q",
                    "graded_dir": "/workspace",
                    "agent_config": { "version": "2.1.322-rdm.S", "env": { "RDM_ROOT": "/rdm-plan" } },
                    "run_config": { "prompt": "/o/full-lane/prompt.jinja" },
                    "run_dir": run_dir,
                    "lane": null,
                    "finished": null,
                })
            })
            .collect();
        let mut v = json!({
            "schema": 2,
            "manifest": {
                "scbench": { "repo": "R1", "sha": "1111111111111111111111111111111111111111" },
                "problems": {
                    "repo": "R2",
                    "sha": "2222222222222222222222222222222222222222",
                    "subset": ["p"],
                    "checkpoints": { "p": 3 },
                },
                "agent": {
                    "provider": "claude_code_oauth", "model": "opus-5.5",
                    "model_file": "models/opus-5.5.yaml", "thinking": "xhigh",
                    "claude_code_version": "2.1.322", "pass_policy": "all-cases",
                    "environment": "docker-python3.12-uv", "step_limit": 100,
                    "cost_limit": 0.0, "net_cost_limit": 0.0,
                },
                "arm": [],
                "rdm": { "plan_root": "/rdm-plan", "project": "bench", "verify": "pytest -q" },
            },
            "manifest_path": "/wt/bench/scbench/manifest.toml",
            "rdm": { "sha": "S" },
            "observed": { "uv": "uv 1", "docker": "29", "claude": "2.1.322" },
            "model_file": {
                "source": "/wt/bench/scbench/models/opus-5.5.yaml",
                "installed": "/cache/slop-code-bench/configs/models/opus-5.5.yaml",
                "sha256": "abc",
            },
            "seeds": [1, 2],
            "workers": 10,
            "selected_arms": ["full-lane"],
            "problems_filter": ["p"],
            "arms": arms,
            "commands": [],
        });
        edit(&mut v);
        serde_json::from_value(v).expect("a schema-2 record deserializes")
    }

    #[test]
    fn a_pilot_shaped_schema_2_record_deserializes() {
        let r = record(&[(1, Path::new("/o/full-lane/seed-1/output"))], |v| {
            v["arms"][0]["interrupted"] = json!({
                "signal": "SIGINT", "step": "run", "at": "2026-12-14T12:00:00.000Z",
                "killed": false, "removed_containers": ["a", "b"],
            });
            v["commands"] = json!([{
                "argv": ["uv", "run", "slop-code"], "cwd": "/cache/slop-code-bench",
                "env": { "SCBENCH_HOME": "/cache/scbench-home" }, "exit": 130,
                "started": "t0", "finished": "t1", "interrupted": "SIGINT",
                "tmpdir": "/tmp/scbX",
            }]);
        });
        assert_eq!(r.schema, 2);
        assert_eq!(r.rdm.sha.as_deref(), Some("S"));
        assert_eq!(r.cache_dir, None);
        assert!(r.environment_file.is_none());
        assert_eq!(
            r.environment_path(Path::new("/sc"), "docker-python3.12-uv"),
            Path::new("/sc/configs/environments/docker-python3.12-uv.yaml")
        );
        assert!(r.resumes.is_empty());
        let arm = &r.arms[0];
        assert_eq!(arm.image, ArmImage::Rdm);
        assert_eq!(arm.run_finished, None);
        assert!(arm.previous_interruptions.is_empty());
        assert_eq!(
            arm.interrupted.as_ref().map(|i| i.removed_containers.len()),
            Some(2)
        );
        assert_eq!(r.commands[0].exit, Some(130));
        assert!(!r.commands[0].killed);
        let m: ResumeManifest = serde_json::from_value(r.manifest.clone()).expect("manifest");
        assert_eq!(m.problems.checkpoints["p"], 3);
        assert_eq!(m.rdm.map(|r| r.project), Some("bench".to_owned()));
    }

    #[test]
    fn cache_dir_comes_from_the_record_then_the_model_file_then_scbench_home() {
        let dir = Path::new("/o/full-lane/seed-1/output");
        let r = record(&[(1, dir)], |v| v["cache_dir"] = json!("/explicit"));
        assert_eq!(cache_dir(&r), Ok(PathBuf::from("/explicit")));
        let r = record(&[(1, dir)], |_| {});
        assert_eq!(cache_dir(&r), Ok(PathBuf::from("/cache")));
        let r = record(&[(1, dir)], |v| {
            v["model_file"] = Value::Null;
            v["commands"] = json!([
                { "argv": ["git", "clone"], "env": {}, "exit": 0, "started": "", "finished": "" },
                {
                    "argv": ["uv", "run", "slop-code"], "env": { "SCBENCH_HOME": "/home-cache/scbench-home" },
                    "exit": 0, "started": "", "finished": "",
                },
            ]);
        });
        assert_eq!(cache_dir(&r), Ok(PathBuf::from("/home-cache")));
        let r = record(&[(1, dir)], |v| v["model_file"] = Value::Null);
        let e = cache_dir(&r).expect_err("unknown");
        assert!(e.contains("start a fresh run"), "{e}");
    }

    /// A checkpoint of problem `p` under `run_dir`: `snapshot/` when
    /// `snapshot`, and an inference result `result` when given.
    fn checkpoint(run_dir: &Path, name: &str, order: u32, snapshot: bool, result: Option<&str>) {
        let dir = run_dir.join("p").join(name);
        write(&dir.join("checkpoint.yaml"), &format!("order: {order}\n"));
        if snapshot {
            write(&dir.join("snapshot/main.py"), "print(1)\n");
        }
        if let Some(text) = result {
            write(&dir.join(INFERENCE_RESULT_FILE), text);
        }
    }

    const OK: &str = r#"{"had_error": false}"#;

    fn left(run_dir: &Path) -> ProblemLeft {
        let expected = BTreeMap::from([("p".to_owned(), 3)]);
        checkpoints_left(run_dir, &["p".to_owned()], &expected)
            .expect("readable")
            .remove(0)
    }

    #[test]
    fn checkpoints_left_counts_leading_finished_checkpoints() {
        let tmp = tempfile::tempdir().expect("tempdir");
        checkpoint(tmp.path(), "checkpoint_1", 1, true, Some(OK));
        checkpoint(tmp.path(), "checkpoint_2", 2, true, None);
        // A finished-looking checkpoint after the cut-off one still re-runs.
        checkpoint(tmp.path(), "checkpoint_3", 3, true, Some(OK));
        let got = left(tmp.path());
        assert_eq!(got.finished, ["checkpoint_1"]);
        assert_eq!(got.left, 2);
        assert_eq!(got.resume_from.as_deref(), Some("checkpoint_2"));
        assert_eq!(
            restarts(&[got]),
            BTreeMap::from([("p".to_owned(), vec!["checkpoint_2".to_owned()])])
        );
    }

    #[test]
    fn an_errored_checkpoint_is_not_finished() {
        let tmp = tempfile::tempdir().expect("tempdir");
        checkpoint(tmp.path(), "checkpoint_1", 1, true, Some(OK));
        checkpoint(
            tmp.path(),
            "checkpoint_2",
            2,
            true,
            Some(r#"{"had_error": true}"#),
        );
        let got = left(tmp.path());
        assert_eq!(got.finished, ["checkpoint_1"]);
        assert_eq!(got.resume_from.as_deref(), Some("checkpoint_2"));
    }

    #[test]
    fn a_non_finite_value_leaves_a_checkpoint_finished() {
        let tmp = tempfile::tempdir().expect("tempdir");
        checkpoint(
            tmp.path(),
            "checkpoint_1",
            1,
            true,
            Some(r#"{"had_error": false, "elapsed": Infinity}"#),
        );
        checkpoint(
            tmp.path(),
            "checkpoint_2",
            2,
            true,
            Some(r#"{"had_error": true, "elapsed": Infinity}"#),
        );
        let got = left(tmp.path());
        assert_eq!(got.finished, ["checkpoint_1"]);
        assert_eq!(got.resume_from.as_deref(), Some("checkpoint_2"));
    }

    #[test]
    fn a_checkpoint_without_its_snapshot_or_a_readable_result_is_not_finished() {
        let tmp = tempfile::tempdir().expect("tempdir");
        checkpoint(tmp.path(), "checkpoint_1", 1, false, Some(OK));
        let got = left(tmp.path());
        assert!(got.finished.is_empty());
        assert_eq!(got.left, 3);
        assert_eq!(got.resume_from.as_deref(), Some("checkpoint_1"));
        assert!(restarts(&[got]).is_empty(), "nothing finished, no restart");

        let tmp = tempfile::tempdir().expect("tempdir");
        checkpoint(tmp.path(), "checkpoint_1", 1, true, Some("not json"));
        assert_eq!(
            left(tmp.path()).resume_from.as_deref(),
            Some("checkpoint_1")
        );
    }

    #[test]
    fn a_problem_with_no_output_has_every_checkpoint_left() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let got = left(tmp.path());
        assert_eq!((got.finished.len(), got.left), (0, 3));
        assert_eq!(got.resume_from, None);
    }

    #[test]
    fn a_complete_run_info_marks_the_problem_done() {
        let tmp = tempfile::tempdir().expect("tempdir");
        for (n, name) in ["checkpoint_1", "checkpoint_2", "checkpoint_3"]
            .iter()
            .enumerate()
        {
            // No inference result: run_info alone says they ran.
            checkpoint(tmp.path(), name, n as u32 + 1, true, None);
        }
        write(
            &tmp.path().join("p").join(RUN_INFO_FILE),
            "seed: 1\nsummary:\n  checkpoints:\n    checkpoint_1: ran\n    checkpoint_2: ran\n    \
             checkpoint_3: ran\n  state: completed\n",
        );
        let got = left(tmp.path());
        assert_eq!(got.finished.len(), 3);
        assert_eq!(got.left, 0);
        assert_eq!(got.resume_from, None);
        assert!(restarts(&[got]).is_empty());
    }

    #[test]
    fn classify_unit_covers_every_action() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let dir = |n: u64| tmp.path().join(format!("full-lane/seed-{n}/output"));
        let (d1, d2, d3, d4, d5, d6) = (dir(1), dir(2), dir(3), dir(4), dir(5), dir(6));
        // Seed 2 finished but hit the dependency trap with no re-score yet.
        let snap = d2.join("p/checkpoint_1/snapshot");
        write(&d2.join("p/checkpoint_1/checkpoint.yaml"), "order: 1\n");
        write(
            &snap.join("pyproject.toml"),
            "[tool.pytest.ini_options]\nx = 1\n",
        );
        write(&snap.join("requirements.txt"), "lxml\n");
        // Seed 5 was cut off: SCBench saved its config.
        write(&d5.join(SAVED_CONFIG_FILE), "c\n");
        let seed4_run = d4.parent().expect("seed dir").join("run.yaml");
        let r = record(
            &[(1, &d1), (2, &d2), (3, &d3), (4, &d4), (5, &d5), (6, &d6)],
            |v| {
                v["arms"][0]["finished"] = json!("t");
                v["arms"][1]["finished"] = json!("t");
                v["arms"][2]["run_finished"] = json!("t");
                v["commands"] = json!([{
                    "argv": ["uv", "run", "slop-code", "--seed", "4", "run", "--config", seed4_run,
                             "--no-evaluate"],
                    "env": {}, "exit": 0, "started": "", "finished": "",
                }, {
                    "argv": ["uv", "run", "slop-code", "--seed", "5", "run", "--config", "x"],
                    "env": {}, "exit": 0, "started": "", "finished": "",
                }]);
            },
        );
        let problems = ["p".to_owned()];
        let got: Vec<UnitAction> = r
            .arms
            .iter()
            .map(|a| classify_unit(a, &r, &problems).expect("classified"))
            .collect();
        assert_eq!(
            got,
            [
                UnitAction::Skip,
                UnitAction::RescoreOnly,
                UnitAction::Continue,
                UnitAction::Continue,
                UnitAction::Resume,
                UnitAction::StartFresh,
            ]
        );
        // Once its re-score marker exists, seed 2 is skipped.
        write(&rescore::rescored_dir(&d2).join(rescore::MARKER_FILE), "{}");
        let marked = classify_unit(&r.arms[1], &r, &problems);
        assert!(marked.is_err(), "an unparseable marker is an error");
        let eval = plan::eval_command("uv", Path::new("/c"), 2, &d2, "all-cases");
        rescore::write_marker(&rescore::rescored_dir(&d2), &[], &eval).expect("marker");
        assert_eq!(
            classify_unit(&r.arms[1], &r, &problems),
            Ok(UnitAction::Skip)
        );
        // A schema-3 record trusts run_finished alone, not the commands.
        let mut r3 = r;
        r3.schema = 3;
        assert_eq!(
            classify_unit(&r3.arms[3], &r3, &problems),
            Ok(UnitAction::StartFresh)
        );
    }
}
