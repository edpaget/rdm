//! Executes a [`RunPlan`]: spawns its commands in order and keeps the run
//! record current after every one.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::containers;
use super::environment;
use super::lane;
use super::manifest::{ArmGroup, ArmImage, Manifest, Rdm};
use super::models::RunModels;
use super::plan::{self, CommandSpec, Paths, RescoreStep, RunPlan, Tools};
use super::redact;
use super::rescore;
use crate::process::{self, Interrupts};

/// The run record's schema version: 2 records one [`ArmRecord`] per arm and
/// seed; 3 adds [`RunRecord::cache_dir`], [`RunRecord::resumes`],
/// [`ArmRecord::run_finished`], [`ArmRecord::previous_interruptions`] and
/// [`ArmRecord::plan_repo_restarts`] (`scbench run --resume`,
/// [`super::resume`]); 4 adds [`RunRecord::environment_file`]; 5 adds
/// [`RunRecord::models`]. A record without `schema` has one per arm, at seed
/// 1. Records from schema 2 on still load and resume.
pub const RECORD_SCHEMA: u32 = 5;

/// The run record written to `<out>/rdm-scbench-run.json`.
#[derive(Debug, Serialize, Deserialize)]
pub struct RunRecord {
    /// [`RECORD_SCHEMA`]; 0 when the record has none.
    #[serde(default)]
    pub schema: u32,
    /// Every pin, as parsed ([`Manifest`], serialized), with the selected
    /// arms and, under `--problems`, the selected problems
    /// (`problems.subset` and `problems.checkpoints` narrowed to them).
    pub manifest: Value,
    /// The manifest file the run loaded.
    pub manifest_path: PathBuf,
    /// The absolute `--cache-dir` the run's checkouts are in; `null` in a
    /// record before schema 3.
    #[serde(default)]
    pub cache_dir: Option<PathBuf>,
    /// The rdm checkout under test.
    pub rdm: RdmInfo,
    /// Tool versions the probes observed.
    pub observed: Observed,
    /// The installed model file, once copied.
    pub model_file: Option<CopiedFileRecord>,
    /// The run's own copy of the manifest's environment file, once copied;
    /// `null` when the manifest names an environment of the SCBench checkout
    /// and in a record before schema 4.
    #[serde(default)]
    pub environment_file: Option<CopiedFileRecord>,
    /// The lane models the run pinned and the prices it is reported at, as
    /// read when it started; `null` in a record before schema 5, whose lane
    /// aliases were not pinned. A resume keeps it, like the agent configs
    /// that carry the pins.
    #[serde(default)]
    pub models: Option<RunModels>,
    /// The seeds each selected arm runs with (`1..=n`).
    pub seeds: Vec<u64>,
    /// How many problems of one unit SCBench ran at once (`--workers`).
    pub workers: u64,
    /// The arms `--arms` selected, in manifest order.
    pub selected_arms: Vec<String>,
    /// The problems `--problems` selected, in manifest order; `null` without
    /// `--problems`.
    pub problems_filter: Option<Vec<String>>,
    /// Each unit's (arm and seed's) generated configs and SCBench run
    /// directory, in run order.
    pub arms: Vec<ArmRecord>,
    /// Every command spawned, in order; a resume appends its own.
    pub commands: Vec<CommandRecord>,
    /// One entry per `scbench run --resume` of the run, in order.
    #[serde(default)]
    pub resumes: Vec<ResumeEntry>,
}

impl RunRecord {
    /// The environment config this run uses: its own copy when it has one,
    /// else `environment` (the manifest's value, a name) in the SCBench
    /// checkout `scbench_dir`.
    pub fn environment_path(&self, scbench_dir: &Path, environment: &str) -> PathBuf {
        self.environment_file.as_ref().map_or_else(
            || environment::path(scbench_dir, environment),
            |f| f.installed.clone(),
        )
    }
}

/// The rdm checkout's identity.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct RdmInfo {
    /// `HEAD` of the checkout holding the manifest.
    #[serde(default)]
    pub sha: Option<String>,
}

/// The trimmed stdout of each version probe.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Observed {
    /// `uv --version`.
    #[serde(default)]
    pub uv: Option<String>,
    /// The Docker server version.
    #[serde(default)]
    pub docker: Option<String>,
    /// The host `claude --version`.
    #[serde(default)]
    pub claude: Option<String>,
}

/// A file the run copied from the manifest: its model file or its
/// environment file.
#[derive(Debug, Serialize, Deserialize)]
pub struct CopiedFileRecord {
    /// The manifest's file.
    pub source: PathBuf,
    /// Where it was copied: the SCBench checkout (the model file) or the
    /// run's directory (the environment file).
    pub installed: PathBuf,
    /// SHA-256 of its bytes.
    pub sha256: String,
}

/// One unit's configuration: an arm at one seed.
#[derive(Debug, Serialize, Deserialize)]
pub struct ArmRecord {
    /// The arm name.
    pub name: String,
    /// The plain arm this one is a variant of; `null` for a plain arm.
    pub base: Option<String>,
    /// The arm's fully resolved overrides: rdm config, dispatch flags and
    /// its own limits ([`super::manifest::Overrides`], serialized).
    pub overrides: Value,
    /// The unit's SCBench seed.
    pub seed: u64,
    /// The agent image the arm runs in.
    pub image: ArmImage,
    /// The arm's treatment group, which the ablation comparison keys on.
    pub group: ArmGroup,
    /// Whether the arm is opt-in: it ran only because `--arms` named it.
    pub opt_in: bool,
    /// The verify command the arm ran under (its `config.dispatch.verify`,
    /// else `[rdm] verify`), which the wrapper sets as `dispatch.verify` or
    /// the arm's prompt names; `null` for a stock arm whose prompt does not
    /// name it.
    pub verify: Option<String>,
    /// SCBench's graded directory (the environment's `docker.workdir`), read
    /// for an rdm arm; `null` for a stock arm.
    pub graded_dir: Option<String>,
    /// The agent config written for the arm.
    pub agent_config: Value,
    /// The run config written for the arm.
    pub run_config: Value,
    /// SCBench's output directory for the unit.
    pub run_dir: PathBuf,
    /// For an rdm arm, once its run finished: each checkpoint's copied plan
    /// repo and lane classification (`lane::collect`'s
    /// [`lane::LaneRecord`], serialized); `null` for a stock arm.
    pub lane: Option<Value>,
    /// RFC 3339 time at which the unit's `slop-code run` (fresh or
    /// `--resume`) exited 0; `null` until then, and in a record before
    /// schema 3.
    #[serde(default)]
    pub run_finished: Option<String>,
    /// RFC 3339 time at which the unit's eval exited 0; `null` until then, so
    /// a report skips a unit that never finished.
    pub finished: Option<String>,
    /// Set when a signal stopped the run during this unit; left out of the
    /// record otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interrupted: Option<Interruption>,
    /// Earlier interruptions of the unit, oldest first: a resume moves
    /// [`ArmRecord::interrupted`] here when it picks the unit up again. Left
    /// out when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub previous_interruptions: Vec<Interruption>,
    /// Problem -> the checkpoints that began on a fresh plan repo because a
    /// resume restarted the problem there (the cut-off checkpoint's live plan
    /// repo was lost with its container). Left out when empty.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub plan_repo_restarts: BTreeMap<String, Vec<String>>,
}

/// How a signal stopped a unit.
#[derive(Debug, Serialize, Deserialize)]
pub struct Interruption {
    /// `SIGINT`, `SIGTERM` or `SIGHUP`.
    pub signal: String,
    /// The step it arrived in: `run`, `lane`, `eval` or `rescore` (the
    /// dependency-trap re-score, [`super::rescore`], after the unit
    /// finished).
    pub step: String,
    /// RFC 3339 time the interruption was recorded.
    pub at: String,
    /// Whether `slop-code` outlived the grace period and was killed.
    #[serde(default)]
    pub killed: bool,
    /// The containers removed because they mounted the step's scratch
    /// directory.
    #[serde(default)]
    pub removed_containers: Vec<String>,
}

/// One spawned command.
#[derive(Debug, Serialize, Deserialize)]
pub struct CommandRecord {
    /// Program and arguments.
    pub argv: Vec<String>,
    /// Working directory, when set.
    #[serde(default)]
    pub cwd: Option<PathBuf>,
    /// The extra environment it was given.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// Its exit code (`null` when it failed to spawn or died by signal).
    #[serde(default)]
    pub exit: Option<i32>,
    /// RFC 3339 start time.
    pub started: String,
    /// RFC 3339 finish time.
    pub finished: String,
    /// The signal forwarded to it, when the run was interrupted while it ran.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interrupted: Option<String>,
    /// Whether it outlived the grace period and was killed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub killed: bool,
    /// For a `slop-code` run or eval, the scratch directory given to it as
    /// `TMPDIR`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tmpdir: Option<PathBuf>,
}

/// One `scbench run --resume` of the run ([`super::resume`]).
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct ResumeEntry {
    /// RFC 3339 time the resume started.
    pub started: String,
    /// RFC 3339 time every unit it picked up finished; `null` while it runs
    /// and when it stopped early, so the run can be resumed again.
    #[serde(default)]
    pub finished: Option<String>,
    /// How many problems of one unit SCBench ran at once during the resume.
    pub workers: u64,
    /// The probes this resume ran.
    #[serde(default)]
    pub observed: Observed,
    /// Finished units it left alone.
    #[serde(default)]
    pub skipped: Vec<UnitRef>,
    /// Finished units whose dependency-trap re-score it ran.
    #[serde(default)]
    pub rescored: Vec<UnitRef>,
    /// Units whose run had finished, continued from the lane, eval or
    /// re-score.
    #[serde(default)]
    pub continued: Vec<UnitRef>,
    /// Units whose run was cut off, resumed through `slop-code run
    /// --resume`.
    #[serde(default)]
    pub resumed: Vec<ResumedUnit>,
    /// Units that never started, run from the start.
    #[serde(default)]
    pub started_fresh: Vec<UnitRef>,
}

/// One unit: an arm at one seed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnitRef {
    /// The arm.
    pub arm: String,
    /// The seed.
    pub seed: u64,
}

/// A unit a resume picked up through `slop-code run --resume`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResumedUnit {
    /// The arm.
    pub arm: String,
    /// The seed.
    pub seed: u64,
    /// Each problem's checkpoints, as the resume found them.
    pub problems: Vec<ProblemLeft>,
}

/// One problem of a cut-off unit, as found on disk before the resume.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProblemLeft {
    /// The problem.
    pub problem: String,
    /// Its finished checkpoints, in `(order, name)` order.
    pub finished: Vec<String>,
    /// How many of its checkpoints are left to run.
    pub left: u64,
    /// The first checkpoint directory that is not finished; `null` when
    /// there is none.
    pub resume_from: Option<String>,
}

/// How a spawned command's stdio is wired.
#[derive(Clone, Copy)]
pub(super) enum Io {
    /// Null stdin, captured stdout, inherited stderr.
    Capture,
    /// Null stdin, inherited stdout/stderr.
    Quiet,
    /// Fully inherited stdio (the long SCBench runs the operator watches).
    Inherit,
}

/// The current time, RFC 3339 in UTC with milliseconds.
pub(super) fn now() -> String {
    format!("{:.3}", rdm_kernel::Timestamp::now())
}

/// `SIGINT`, `SIGTERM`, `SIGHUP`, or `signal <n>` for any other.
pub(super) fn signal_name(sig: i32) -> String {
    use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
    match sig {
        SIGINT => "SIGINT".to_owned(),
        SIGTERM => "SIGTERM".to_owned(),
        SIGHUP => "SIGHUP".to_owned(),
        n => format!("signal {n}"),
    }
}

/// Spawns a run's commands and keeps its record at `path` current.
pub(super) struct Executor<'a> {
    /// The run record.
    pub(super) record: RunRecord,
    /// `<out>/rdm-scbench-run.json`.
    pub(super) path: PathBuf,
    /// The signals the run watches for.
    pub(super) interrupts: &'a Interrupts,
    /// How long a stopped `slop-code` gets before its group is killed.
    pub(super) stop_grace: Duration,
    /// The `docker` executable (container teardown).
    pub(super) docker: String,
}

/// The outcome of one spawn.
pub(super) struct Ran {
    /// The exit code (`None` when it failed to spawn or died by signal).
    pub(super) exit: Option<i32>,
    /// Captured stdout (empty unless [`Io::Capture`]).
    pub(super) stdout: String,
    spawn_error: Option<String>,
    /// The signal forwarded to a `slop-code` spawn, when one arrived.
    pub(super) interrupted: Option<i32>,
    /// Whether that spawn outlived the grace period and was killed.
    pub(super) killed: bool,
    grace: Duration,
}

impl Ran {
    /// Whether it exited 0.
    pub(super) fn ok(&self) -> bool {
        self.exit == Some(0)
    }

    /// Whether the program could not be started at all.
    pub(super) fn spawn_failed(&self) -> bool {
        self.spawn_error.is_some()
    }

    /// `exited <n>`, `was killed by a signal`, `failed to spawn: <e>`, or
    /// for an interrupted spawn `was stopped by SIGTERM` / `was killed after
    /// the <n>s grace`.
    pub(super) fn describe(&self) -> String {
        match (&self.spawn_error, self.exit) {
            (Some(e), _) => format!("failed to spawn: {e}"),
            (None, _) if self.killed => {
                format!("was killed after the {}s grace", self.grace.as_secs())
            }
            (None, _) if self.interrupted.is_some() => format!(
                "was stopped by {}",
                signal_name(self.interrupted.unwrap_or_default())
            ),
            (None, Some(code)) => format!("exited {code}"),
            (None, None) => "was killed by a signal".to_owned(),
        }
    }

    pub(super) fn spawned(exit: Option<i32>, stdout: String) -> Self {
        Self {
            exit,
            stdout,
            spawn_error: None,
            interrupted: None,
            killed: false,
            grace: Duration::ZERO,
        }
    }

    fn spawn_failed_with(e: &std::io::Error) -> Self {
        Self {
            exit: None,
            stdout: String::new(),
            spawn_error: Some(e.to_string()),
            interrupted: None,
            killed: false,
            grace: Duration::ZERO,
        }
    }
}

impl Executor<'_> {
    /// Rewrites the record at [`Executor::path`] atomically.
    ///
    /// # Errors
    ///
    /// When it cannot be written, naming the file.
    pub(super) fn save(&self) -> Result<(), String> {
        let body = serde_json::to_string_pretty(&self.record).map_err(|e| e.to_string())?;
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, format!("{body}\n"))
            .map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
        std::fs::rename(&tmp, &self.path)
            .map_err(|e| format!("cannot write {}: {e}", self.path.display()))
    }

    /// Spawns `spec`, unless a signal has arrived: then it spawns nothing and
    /// fails `interrupted by <SIG> before `<argv>``. That stops probes,
    /// provisioning and the lane's git and tar steps once the run is being
    /// stopped.
    pub(super) fn spawn(&mut self, spec: &CommandSpec, io: Io) -> Result<Ran, String> {
        if let Some(sig) = self.interrupts.received() {
            return Err(format!(
                "interrupted by {} before `{}`",
                signal_name(sig),
                spec.argv().join(" ")
            ));
        }
        self.spawn_teardown(spec, io)
    }

    /// [`Executor::spawn`] without the signal check, for the docker calls
    /// that tear an interrupted step down.
    fn spawn_teardown(&mut self, spec: &CommandSpec, io: Io) -> Result<Ran, String> {
        let (ran, record) = spawn_command(spec, io);
        self.record.commands.push(record);
        self.save()?;
        Ok(ran)
    }

    /// Spawns a `slop-code` run or eval in its own process group with stdin
    /// at `/dev/null`, inherited stdout/stderr and `TMPDIR` at `scratch`,
    /// forwarding a signal to it ([`process::run_forwarding`]), and records
    /// it.
    fn spawn_slop_code(&mut self, spec: &CommandSpec, scratch: &Path) -> Result<Ran, String> {
        let started = now();
        let ran = forwarded(spec, scratch, self.interrupts, self.stop_grace);
        self.record.commands.push(CommandRecord {
            argv: spec.argv(),
            cwd: spec.cwd.clone(),
            env: spec.env.clone(),
            exit: ran.exit,
            started,
            finished: now(),
            interrupted: ran.interrupted.map(signal_name),
            killed: ran.killed,
            tmpdir: Some(scratch.to_path_buf()),
        });
        self.save()?;
        Ok(ran)
    }

    /// Runs one `slop-code` step (`run` or `eval`) of `stop`'s unit: refuses
    /// to start once a signal has arrived; spawns it with a fresh scratch
    /// `TMPDIR`; when it was interrupted, removes the containers mounting the
    /// scratch; scrubs the unit's `seed-<n>` directory whatever happened;
    /// removes the scratch; then records and returns an interruption as the
    /// error.
    fn slop_code_step(
        &mut self,
        stop: &Stop<'_>,
        step: &str,
        spec: &CommandSpec,
        secret: Option<&redact::Secret>,
        stderr: &mut dyn Write,
    ) -> Result<Ran, String> {
        if let Some(sig) = self.interrupts.received() {
            return Err(self.interrupted(stop, step, sig, None));
        }
        let scratch = scratch_dir().map_err(|e| format!("arm {}: {e}", stop.unit))?;
        let ran = self.spawn_slop_code(spec, scratch.path());
        let interrupted = match &ran {
            Ok(r) => r.interrupted,
            Err(_) => self.interrupts.received(),
        };
        let removed = if interrupted.is_some() {
            self.teardown_containers(scratch.path(), stderr)
        } else {
            Vec::new()
        };
        redact::scrub_tree(stop.seed_dir, secret, "scbench run", stderr);
        close_scratch(scratch, secret, "scbench run", stderr);
        let ran = ran?;
        if let Some(sig) = interrupted {
            let killed = ran.killed;
            return Err(self.interrupted(stop, step, sig, Some((killed, removed))));
        }
        Ok(ran)
    }

    /// Records that `sig` stopped `stop`'s unit during `step` and returns the
    /// error naming the unit. `slop` is `None` when no `slop-code` command
    /// was running, else whether it was killed and the containers removed.
    fn interrupted(
        &mut self,
        stop: &Stop<'_>,
        step: &str,
        sig: i32,
        slop: Option<(bool, Vec<String>)>,
    ) -> String {
        let signal = signal_name(sig);
        let what = match &slop {
            None => "no slop-code command was running".to_owned(),
            Some((killed, removed)) => {
                let how = if *killed {
                    format!(
                        "did not exit within the {}s grace and was killed",
                        self.stop_grace.as_secs()
                    )
                } else {
                    "exited on the signal".to_owned()
                };
                format!(
                    "slop-code {how}; removed {} container(s) this run started",
                    removed.len()
                )
            }
        };
        let (killed, removed_containers) = slop.unwrap_or_default();
        self.record.arms[stop.index].interrupted = Some(Interruption {
            signal: signal.clone(),
            step: step.to_owned(),
            at: now(),
            killed,
            removed_containers,
        });
        let after = if step == "rescore" {
            format!(
                "the unit's official output is complete and reported; its re-score did not \
                 finish (rdm-measure scbench rescore --run {} re-runs it)",
                stop.out.display()
            )
        } else {
            format!(
                "the partial output stays under {}; rdm-measure scbench report --run {} lists \
                 the unit as not finished; rdm-measure scbench run --resume {} continues it",
                stop.seed_dir.display(),
                stop.out.display(),
                stop.out.display()
            )
        };
        let mut message = format!(
            "arm {}: interrupted by {signal} during {step} (problems {}); {what}; {after}",
            stop.unit,
            stop.problems.join(", "),
        );
        if let Err(e) = self.save() {
            message.push_str(&format!("; the run record could not be updated: {e}"));
        }
        message
    }

    /// Removes the containers that mount `scratch` ([`teardown_containers`]),
    /// recording each docker call.
    fn teardown_containers(&mut self, scratch: &Path, stderr: &mut dyn Write) -> Vec<String> {
        let docker = self.docker.clone();
        teardown_containers(&docker, scratch, "scbench run", stderr, &mut |spec| {
            self.spawn_teardown(spec, Io::Capture)
        })
    }

    /// Runs version probe `spec` for `tool` and returns its trimmed stdout.
    ///
    /// # Errors
    ///
    /// When it does not exit 0, or a signal has arrived.
    pub(super) fn probe(&mut self, tool: &str, spec: &CommandSpec) -> Result<String, String> {
        let ran = self.spawn(spec, Io::Capture)?;
        if !ran.ok() {
            return Err(format!(
                "version probe for {tool} (`{}`) {}",
                spec.argv().join(" "),
                ran.describe()
            ));
        }
        Ok(ran.stdout.trim().to_owned())
    }
}

/// Reports a docker teardown step that could not `what` the containers.
fn teardown_note(stderr: &mut dyn Write, who: &str, what: &str, how: &str, scratch: &Path) {
    let _ = writeln!(
        stderr,
        "{who}: could not {what} containers ({how}); check `docker ps` for SlopCodeBench \
         containers mounting {}",
        scratch.display()
    );
}

/// Removes the containers that mount `scratch` (see [`containers`]) and
/// returns the ids actually removed, spawning each docker call with
/// `spawn`; `who` prefixes every note. A docker failure is reported on
/// `stderr` and the teardown carries on as far as it can; it never fails
/// the caller. A container that vanished between the listing and the
/// inspection, or a malformed inspect line, does not stop the others from
/// being attributed, and each attributed container is removed on its own.
pub(super) fn teardown_containers(
    docker: &str,
    scratch: &Path,
    who: &str,
    stderr: &mut dyn Write,
    spawn: &mut dyn FnMut(&CommandSpec) -> Result<Ran, String>,
) -> Vec<String> {
    let listed = match spawn(&containers::list(docker)) {
        Ok(r) if r.ok() => r
            .stdout
            .split_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>(),
        Ok(r) => {
            teardown_note(stderr, who, "list", &r.describe(), scratch);
            return Vec::new();
        }
        Err(e) => {
            teardown_note(stderr, who, "list", &e, scratch);
            return Vec::new();
        }
    };
    let mut ours = Vec::new();
    if !listed.is_empty() {
        let r = match spawn(&containers::inspect(docker, &listed)) {
            Ok(r) => r,
            Err(e) => {
                teardown_note(stderr, who, "inspect", &e, scratch);
                return Vec::new();
            }
        };
        if !r.ok() {
            if r.stdout.trim().is_empty() {
                teardown_note(stderr, who, "inspect", &r.describe(), scratch);
                return Vec::new();
            }
            // Exits non-zero when any listed container is gone by now,
            // but still prints the others.
            teardown_note(
                stderr,
                who,
                "inspect all the listed",
                &format!("{}; the ones it printed are still attributed", r.describe()),
                scratch,
            );
        }
        let found = containers::attributed(&r.stdout, scratch);
        if !found.malformed.is_empty() {
            let lines: Vec<String> = found.malformed.iter().map(usize::to_string).collect();
            teardown_note(
                stderr,
                who,
                "inspect",
                &format!(
                    "line(s) {} of the output were not `<id> <mounts JSON>` and were skipped",
                    lines.join(", ")
                ),
                scratch,
            );
        }
        ours = found.ours;
    }
    if ours.is_empty() {
        let _ = writeln!(
            stderr,
            "{who}: no container mounted the scratch directory {}; none removed",
            scratch.display()
        );
        return Vec::new();
    }
    let mut removed = Vec::new();
    let mut failures = Vec::new();
    for id in &ours {
        match spawn(&containers::remove(docker, id)) {
            Ok(r) if r.ok() => removed.push(id.clone()),
            Ok(r) => failures.push(format!("{id} {}", r.describe())),
            Err(e) => failures.push(format!("{id}: {e}")),
        }
    }
    if !failures.is_empty() {
        teardown_note(stderr, who, "remove", &failures.join("; "), scratch);
    }
    if !removed.is_empty() {
        let _ = writeln!(
            stderr,
            "{who}: removed {} container(s) mounting {}",
            removed.len(),
            scratch.display()
        );
    }
    removed
}

/// A fresh scratch directory under the system temp directory, given to one
/// `slop-code` spawn as `TMPDIR`.
fn scratch_dir() -> Result<tempfile::TempDir, String> {
    let base = std::env::temp_dir();
    tempfile::Builder::new()
        .prefix("scb")
        .rand_bytes(6)
        .tempdir_in(&base)
        .map_err(|e| {
            format!(
                "cannot create a scratch directory under {}: {e}",
                base.display()
            )
        })
}

/// Removes `scratch`; when it cannot, scrubs it and says so on `stderr`.
fn close_scratch(
    scratch: tempfile::TempDir,
    secret: Option<&redact::Secret>,
    who: &str,
    stderr: &mut dyn Write,
) {
    let path = scratch.path().to_path_buf();
    if let Err(e) = scratch.close() {
        redact::scrub_tree(&path, secret, who, stderr);
        let _ = writeln!(
            stderr,
            "{who}: could not remove scratch dir {} ({}); remove it by hand",
            path.display(),
            e.kind()
        );
    }
}

/// Spawns `spec` in its own process group with stdin at `/dev/null`,
/// inherited stdout/stderr and `TMPDIR` at `scratch`, forwarding a signal
/// `interrupts` records to it and killing the group `stop_grace` later
/// ([`process::run_forwarding`]).
fn forwarded(
    spec: &CommandSpec,
    scratch: &Path,
    interrupts: &Interrupts,
    stop_grace: Duration,
) -> Ran {
    let mut cmd = command(spec);
    cmd.stdin(Stdio::null()).env("TMPDIR", scratch);
    match process::run_forwarding(&mut cmd, interrupts, stop_grace) {
        Ok(f) => Ran {
            interrupted: f.interrupted,
            killed: f.killed,
            grace: stop_grace,
            ..Ran::spawned(f.status.code(), String::new())
        },
        Err(e) => Ran {
            interrupted: interrupts.received(),
            ..Ran::spawn_failed_with(&e)
        },
    }
}

/// Runs one `slop-code` command outside a run record (`scbench rescore`), as
/// a run's step runs one: refuses to start once a signal has arrived; spawns
/// it with a fresh scratch `TMPDIR`, forwarding a signal
/// ([`forwarded`]); when it was interrupted, removes the containers mounting
/// the scratch ([`teardown_containers`]); scrubs `scrub` of `secret`
/// whatever happened; removes the scratch. The caller reads an interruption
/// off the returned [`Ran`].
///
/// # Errors
///
/// When a signal arrived before the spawn, or the scratch directory cannot
/// be created.
#[allow(clippy::too_many_arguments)]
pub(super) fn slop_code_once(
    spec: &CommandSpec,
    docker: &str,
    interrupts: &Interrupts,
    stop_grace: Duration,
    scrub: &Path,
    secret: Option<&redact::Secret>,
    who: &str,
    stderr: &mut dyn Write,
) -> Result<Ran, String> {
    if let Some(sig) = interrupts.received() {
        return Err(format!(
            "interrupted by {} before `{}`",
            signal_name(sig),
            spec.argv().join(" ")
        ));
    }
    let scratch = scratch_dir()?;
    let ran = forwarded(spec, scratch.path(), interrupts, stop_grace);
    if ran.interrupted.is_some() {
        teardown_containers(docker, scratch.path(), who, stderr, &mut |s| {
            Ok(spawn_command(s, Io::Capture).0)
        });
    }
    redact::scrub_tree(scrub, secret, who, stderr);
    close_scratch(scratch, secret, who, stderr);
    Ok(ran)
}

/// The unit a step belongs to, for an interruption's record and message.
struct Stop<'a> {
    /// The unit's index in [`RunRecord::arms`].
    index: usize,
    /// `<arm> seed <n>`.
    unit: &'a str,
    /// The unit's `seed-<n>` directory.
    seed_dir: &'a Path,
    /// The manifest's problem subset (one `slop-code run` drives all of it).
    problems: &'a [String],
    /// The run's `--out`.
    out: &'a Path,
}

/// The [`Command`] for `spec`: program, arguments, extra environment and
/// working directory; stdio untouched.
fn command(spec: &CommandSpec) -> Command {
    let mut cmd = Command::new(&spec.program);
    cmd.args(&spec.args).envs(&spec.env);
    if let Some(cwd) = &spec.cwd {
        cmd.current_dir(cwd);
    }
    cmd
}

/// Spawns `spec` with `io` and waits for it, returning the outcome and its
/// record.
pub(super) fn spawn_command(spec: &CommandSpec, io: Io) -> (Ran, CommandRecord) {
    let mut cmd = command(spec);
    match io {
        Io::Capture => {
            cmd.stdin(Stdio::null()).stdout(Stdio::piped());
        }
        Io::Quiet => {
            cmd.stdin(Stdio::null());
        }
        Io::Inherit => {}
    }
    let started = now();
    let result = match io {
        Io::Capture => cmd.output().map(|o| {
            (
                o.status.code(),
                String::from_utf8_lossy(&o.stdout).into_owned(),
            )
        }),
        Io::Quiet | Io::Inherit => cmd.status().map(|s| (s.code(), String::new())),
    };
    let ran = match result {
        Ok((exit, stdout)) => Ran::spawned(exit, stdout),
        Err(e) => Ran::spawn_failed_with(&e),
    };
    let record = CommandRecord {
        argv: spec.argv(),
        cwd: spec.cwd.clone(),
        env: spec.env.clone(),
        exit: ran.exit,
        started,
        finished: now(),
        interrupted: None,
        killed: false,
        tmpdir: None,
    };
    (ran, record)
}

/// Provisions checkout `c` (named `name` in errors) at its pin: clone or
/// re-point, fetch, then detach at the SHA. `spawn` runs each step.
///
/// # Errors
///
/// When a step fails, naming it; or whatever `spawn` returns.
pub(super) fn provision(
    name: &str,
    c: &plan::Checkout,
    spawn: &mut dyn FnMut(&CommandSpec) -> Result<Ran, String>,
) -> Result<(), String> {
    let steps: Vec<&CommandSpec> = if c.dir.exists() {
        vec![&c.set_url, &c.fetch, &c.checkout]
    } else {
        vec![&c.clone, &c.fetch, &c.checkout]
    };
    for spec in steps {
        let ran = spawn(spec)?;
        if !ran.ok() {
            return Err(format!(
                "provisioning {name} (`{}`) {}",
                spec.argv().join(" "),
                ran.describe()
            ));
        }
    }
    Ok(())
}

/// Creates `path`'s parent directory, then writes `bytes` to `path`.
///
/// # Errors
///
/// When either fails, naming the path.
pub(super) fn write_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    }
    std::fs::write(path, bytes).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

/// Copies `source` to `installed` and returns its record; `what` names the
/// file in an error.
fn copy_recorded(what: &str, source: &Path, installed: &Path) -> Result<CopiedFileRecord, String> {
    let bytes = std::fs::read(source)
        .map_err(|e| format!("cannot read {what} {}: {e}", source.display()))?;
    write_file(installed, &bytes).map_err(|e| format!("cannot install {what}: {e}"))?;
    Ok(CopiedFileRecord {
        source: source.to_path_buf(),
        installed: installed.to_path_buf(),
        sha256: Sha256::digest(&bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect(),
    })
}

/// Writes `value` to `path` as pretty JSON (which YAML readers accept).
///
/// # Errors
///
/// When the file cannot be written, naming it.
pub(super) fn write_json(path: &Path, value: &Value) -> Result<(), String> {
    let body = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    write_file(path, format!("{body}\n").as_bytes())
}

/// Runs `manifest` (loaded from `manifest_path`, holding the selected arms)
/// against `paths` over `seeds` to completion, stopping at the first failing
/// step, and returns the plan it ran. The plan is built once the rdm SHA is
/// resolved, so rdm arms carry it;
/// `template` is the unrendered [`super::rdm_image::TEMPLATE`] and `prompts`
/// the templates of the manifest prompts (see [`plan::build_plan`]). `models` goes
/// into the plan and, unchanged, into the record. Between an rdm
/// arm's run and its eval, its plan repos are copied out and classified
/// (`lane::collect`) and a `<landed>/<total>` line goes to `stderr`. Every
/// arm's agent config, agent template and prompt are written once, before
/// the first unit (so a later `--resume` finds them all); each unit writes
/// its own run config (`run_unit`). After each unit's run and
/// eval, whatever its exit status, the unit's `seed-<n>` directory is
/// scrubbed of the provider's credential ([`redact::scrub_tree`]); the run
/// scrub comes before the plan repos are copied out, so their copies are
/// made from clean tars.
///
/// Each `slop-code` run and eval runs in its own process group, with stdin at
/// `/dev/null` and `TMPDIR` at a fresh scratch directory
/// ([`process::run_forwarding`]). When `interrupts` records a signal, it is
/// forwarded to that group; after `stop_grace` the group is killed; the
/// containers mounting the scratch directory, and only those, are removed
/// ([`containers`]); the unit is scrubbed; the interruption is recorded on
/// the unit ([`ArmRecord::interrupted`]) and returned as the error. A signal
/// between steps spawns nothing more and is recorded the same way.
///
/// # Errors
///
/// When a probe, provisioning step, arm command or plan-repo extraction
/// fails, the environment or model source file cannot be read, an rdm arm's
/// plan root lies in SCBench's graded directory, or a file cannot be written.
/// An arm failure reads
/// `arm <name> seed <n>: <run|eval> exited <code>`; an interruption reads
/// `arm <name> seed <n>: interrupted by <SIG> during <run|lane|eval> ...`.
#[allow(
    clippy::too_many_arguments,
    reason = "each is an independent input that the one caller holds"
)]
pub fn execute(
    manifest: &Manifest,
    manifest_path: &Path,
    paths: &Paths,
    tools: &Tools,
    seeds: &[u64],
    workers: u64,
    problems_filter: Option<&[String]>,
    template: Option<&str>,
    prompts: &BTreeMap<String, String>,
    models: &RunModels,
    interrupts: &Interrupts,
    stop_grace: Duration,
    stderr: &mut dyn Write,
) -> Result<RunPlan, String> {
    let secret = redact::Secret::for_provider(&manifest.agent.provider);
    let out_dir = &paths.out_dir;
    std::fs::create_dir_all(out_dir)
        .map_err(|e| format!("cannot create --out {}: {e}", out_dir.display()))?;
    let mut ex = Executor {
        record: RunRecord {
            schema: RECORD_SCHEMA,
            manifest: serde_json::to_value(manifest).map_err(|e| e.to_string())?,
            manifest_path: manifest_path.to_path_buf(),
            cache_dir: Some(paths.cache_dir.clone()),
            rdm: RdmInfo::default(),
            observed: Observed::default(),
            model_file: None,
            environment_file: None,
            models: Some(models.clone()),
            seeds: seeds.to_vec(),
            workers,
            selected_arms: manifest.arms.iter().map(|a| a.name.clone()).collect(),
            problems_filter: problems_filter.map(<[String]>::to_vec),
            arms: Vec::new(),
            commands: Vec::new(),
            resumes: Vec::new(),
        },
        path: out_dir.join(plan::RECORD_FILE),
        interrupts,
        stop_grace,
        docker: tools.docker.clone(),
    };
    ex.save()?;

    let rdm_sha = plan::rdm_sha_command(paths);
    let ran = ex.spawn(&rdm_sha, Io::Capture)?;
    if !ran.ok() {
        return Err(format!(
            "cannot resolve the rdm SHA (`{}`) {}",
            rdm_sha.argv().join(" "),
            ran.describe()
        ));
    }
    let sha = ran.stdout.trim().to_owned();
    let plan = plan::build_plan(
        manifest,
        paths,
        tools,
        seeds,
        workers,
        Some(&sha),
        template,
        prompts,
        models,
    );
    ex.record.rdm.sha = Some(sha);
    ex.record.arms = plan
        .arms
        .iter()
        .map(|a| ArmRecord {
            name: a.name.clone(),
            base: a.base.clone(),
            overrides: serde_json::to_value(&a.overrides).unwrap_or(Value::Null),
            seed: a.seed,
            image: a.image,
            group: a.group,
            opt_in: a.opt_in,
            verify: a.verify.clone(),
            graded_dir: None,
            agent_config: a.agent_config.clone(),
            run_config: a.run_config.clone(),
            run_dir: a.run_dir.clone(),
            lane: None,
            run_finished: None,
            finished: None,
            interrupted: None,
            previous_interruptions: Vec::new(),
            plan_repo_restarts: BTreeMap::new(),
        })
        .collect();
    ex.save()?;

    ex.record.observed.uv = Some(ex.probe("uv", &plan.probes.uv)?);
    ex.save()?;
    ex.record.observed.docker = Some(ex.probe("docker", &plan.probes.docker)?);
    ex.save()?;
    ex.record.observed.claude = Some(ex.probe("claude", &plan.probes.claude)?);
    ex.save()?;

    if let Some(parent) = plan.scbench.dir.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("cannot create --cache-dir {}: {e}", parent.display()))?;
    }
    provision("slop-code-bench", &plan.scbench, &mut |spec| {
        ex.spawn(spec, Io::Quiet)
    })?;
    provision("scb-problems", &plan.problems, &mut |spec| {
        ex.spawn(spec, Io::Quiet)
    })?;

    // Both files are recorded in one save, so a record with a model file
    // always has its environment copy too.
    let e = plan.environment_file.as_ref();
    ex.record.environment_file = e
        .map(|e| copy_recorded("environment file", &e.source, &e.installed))
        .transpose()?;
    let m = &plan.model_file;
    ex.record.model_file = Some(copy_recorded("model file", &m.source, &m.installed)?);
    ex.save()?;

    if let Some(rdm) = &manifest.rdm
        && plan.arms.iter().any(|a| a.image == ArmImage::Rdm)
    {
        let env = environment::load(
            &ex.record
                .environment_path(&plan.scbench.dir, &manifest.agent.environment),
        )?;
        for arm in &mut ex.record.arms {
            if arm.image == ArmImage::Rdm {
                arm.graded_dir = Some(env.docker.workdir.clone());
            }
        }
        ex.save()?;
        let rdm_arms: BTreeSet<&str> = plan
            .arms
            .iter()
            .filter(|a| a.image == ArmImage::Rdm)
            .map(|a| a.name.as_str())
            .collect();
        for arm in rdm_arms {
            environment::refuse_graded_plan_root(
                &format!("arm {arm}"),
                &rdm.plan_root,
                &env.docker.workdir,
            )?;
        }
    }

    // Every arm's files are written before the first unit, so a later
    // resume finds each of them on disk, rendered at this run's rdm SHA.
    let mut written = BTreeSet::new();
    for arm in &plan.arms {
        if written.insert(arm.name.as_str()) {
            write_json(&arm.agent_config_path, &arm.agent_config)?;
            if let (Some(path), Some(text)) = (&arm.docker_template_path, &arm.docker_template) {
                write_file(path, text.as_bytes())?;
            }
            if let (Some(path), Some(text)) = (&arm.prompt_path, &arm.prompt) {
                write_file(path, text.as_bytes())?;
            }
        }
    }
    let ctx = UnitCtx {
        problems: &manifest.problems.subset,
        rdm: manifest.rdm.as_ref(),
        out: out_dir,
        secret: secret.as_ref(),
    };
    for (i, arm) in plan.arms.iter().enumerate() {
        let unit = UnitWork {
            index: i,
            arm: arm.name.clone(),
            seed: arm.seed,
            run_dir: arm.run_dir.clone(),
            run_config_path: arm.run_config_path.clone(),
            run_config: arm.run_config.clone(),
            agent_env: agent_env(&arm.agent_config),
            plan_repos_dir: arm.plan_repos_dir.clone(),
            run: RunStep::Fresh(arm.run.clone()),
            eval: arm.eval.clone(),
            rescore: arm.rescore.clone(),
        };
        run_unit(&mut ex, &unit, &ctx, stderr)?;
    }
    Ok(plan)
}

/// The string entries of an agent config's `env` (the agent's environment,
/// which the lane reads each checkpoint's resolved rdm config under).
pub(super) fn agent_env(agent_config: &Value) -> BTreeMap<String, String> {
    agent_config["env"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
        .collect()
}

/// How a unit's `slop-code run` step goes ([`run_unit`]).
#[derive(Debug, Clone)]
pub(super) enum RunStep {
    /// Run it from the start (`slop-code run --config`), after writing the
    /// unit's run config.
    Fresh(CommandSpec),
    /// Continue its cut-off run (`slop-code run --resume`).
    Resume(CommandSpec),
    /// Its run finished; carry on from the lane.
    Done,
    /// The unit finished; run only its dependency-trap re-score.
    RescoreOnly,
}

/// One unit for [`run_unit`]: its place in the record and its steps.
#[derive(Debug, Clone)]
pub(super) struct UnitWork {
    /// The unit's index in [`RunRecord::arms`].
    pub(super) index: usize,
    /// The arm.
    pub(super) arm: String,
    /// The seed.
    pub(super) seed: u64,
    /// SCBench's output directory for the unit.
    pub(super) run_dir: PathBuf,
    /// `<out>/<arm>/seed-<n>/run.yaml`.
    pub(super) run_config_path: PathBuf,
    /// The run config written there for a [`RunStep::Fresh`] run.
    pub(super) run_config: Value,
    /// The agent's environment ([`agent_env`]).
    pub(super) agent_env: BTreeMap<String, String>,
    /// `<out>/<arm>/seed-<n>/plan-repos`, for an rdm arm.
    pub(super) plan_repos_dir: Option<PathBuf>,
    /// The run step.
    pub(super) run: RunStep,
    /// `slop-code eval` of the unit's output.
    pub(super) eval: CommandSpec,
    /// The dependency-trap re-score after the eval.
    pub(super) rescore: RescoreStep,
}

/// What every unit of one run shares.
pub(super) struct UnitCtx<'a> {
    /// The run's problems.
    pub(super) problems: &'a [String],
    /// The manifest's `[rdm]` table.
    pub(super) rdm: Option<&'a Rdm>,
    /// The run's `--out`.
    pub(super) out: &'a Path,
    /// The provider's credential, scrubbed from the unit's output.
    pub(super) secret: Option<&'a redact::Secret>,
}

/// Runs one unit: its run step ([`RunStep`]; on success it sets
/// [`ArmRecord::run_finished`]), then for an rdm arm the plan-repo copy and
/// lane classification (`lane::collect`, honouring the unit's
/// [`ArmRecord::plan_repo_restarts`]; a resumed or continued unit's earlier
/// copies are removed first), then its eval (setting
/// [`ArmRecord::finished`]), then its dependency-trap re-score. A
/// [`RunStep::RescoreOnly`] unit runs the re-score only.
///
/// # Errors
///
/// As [`execute`] describes for one unit: a failing step
/// (`arm <name> seed <n>: <run|eval> exited <code>`), an interruption, a
/// failed extraction or an unwritable file.
pub(super) fn run_unit(
    ex: &mut Executor<'_>,
    unit: &UnitWork,
    ctx: &UnitCtx<'_>,
    stderr: &mut dyn Write,
) -> Result<(), String> {
    let i = unit.index;
    let label = format!("{} seed {}", unit.arm, unit.seed);
    let seed_dir = unit.run_dir.parent().unwrap_or(&unit.run_dir);
    let stop = Stop {
        index: i,
        unit: &label,
        seed_dir,
        problems: ctx.problems,
        out: ctx.out,
    };
    let spec = match &unit.run {
        RunStep::RescoreOnly => {
            return rescore_unit(
                ex,
                &stop,
                &unit.run_dir,
                &unit.rescore,
                ctx.problems,
                ctx.secret,
                stderr,
            );
        }
        RunStep::Fresh(spec) => {
            write_json(&unit.run_config_path, &unit.run_config)?;
            Some(spec)
        }
        RunStep::Resume(spec) => Some(spec),
        RunStep::Done => None,
    };
    if let Some(spec) = spec {
        let ran = ex.slop_code_step(&stop, "run", spec, ctx.secret, stderr)?;
        if !ran.ok() {
            return Err(format!("arm {label}: run {}", ran.describe()));
        }
        ex.record.arms[i].run_finished = Some(now());
        ex.save()?;
    }
    if let (Some(dir), Some(rdm)) = (&unit.plan_repos_dir, ctx.rdm) {
        if !matches!(unit.run, RunStep::Fresh(_)) {
            match std::fs::remove_dir_all(dir) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(format!("cannot remove {}: {e}", dir.display())),
            }
        }
        let restarts = ex.record.arms[i].plan_repo_restarts.clone();
        let collected = lane::collect(
            &unit.arm,
            ctx.problems,
            &unit.run_dir,
            dir,
            &rdm.project,
            &unit.agent_env,
            &restarts,
            &mut |spec| ex.spawn(spec, Io::Quiet),
        );
        // A signal during the lane's git and tar steps makes them fail;
        // report the interruption, not that failure.
        if let Some(sig) = ex.interrupts.received() {
            redact::scrub_tree(seed_dir, ctx.secret, "scbench run", stderr);
            return Err(ex.interrupted(&stop, "lane", sig, None));
        }
        let record = collected?;
        let (landed, total) = record.landed();
        ex.record.arms[i].lane = Some(serde_json::to_value(&record).map_err(|e| e.to_string())?);
        ex.save()?;
        let _ = writeln!(
            stderr,
            "scbench run: {label}: {landed}/{total} checkpoints landed"
        );
    }
    let ran = ex.slop_code_step(&stop, "eval", &unit.eval, ctx.secret, stderr)?;
    if !ran.ok() {
        return Err(format!("arm {label}: eval {}", ran.describe()));
    }
    ex.record.arms[i].finished = Some(now());
    ex.save()?;
    rescore_unit(
        ex,
        &stop,
        &unit.run_dir,
        &unit.rescore,
        ctx.problems,
        ctx.secret,
        stderr,
    )
}

/// The dependency-trap re-score (`step`, [`super::rescore`]) of the finished
/// unit whose output is `run_dir`: when a checkpoint of its output hits the
/// trap, builds the re-scored copy,
/// runs the unit's eval there and marks it finished. The official output and
/// score are never touched, so anything but a signal going wrong is reported
/// on `stderr` and the run carries on: the unit's report then says its
/// re-score was not run, and `scbench rescore` can retry it.
///
/// # Errors
///
/// When a signal stops the eval or arrived before it, recorded as an
/// interruption during `rescore` ([`Executor::slop_code_step`]).
fn rescore_unit(
    ex: &mut Executor<'_>,
    stop: &Stop<'_>,
    run_dir: &Path,
    step: &RescoreStep,
    problems: &[String],
    secret: Option<&redact::Secret>,
    stderr: &mut dyn Write,
) -> Result<(), String> {
    let unit = stop.unit;
    let skip = |stderr: &mut dyn Write, why: &str| {
        let _ = writeln!(
            stderr,
            "scbench run: {unit}: dependency-trap re-score not run: {why}; the official score is \
             unaffected; rdm-measure scbench rescore --run {} retries it",
            stop.out.display()
        );
    };
    let trapped = match rescore::find_traps(run_dir, problems) {
        Ok(t) if t.is_empty() => return Ok(()),
        Ok(t) => t,
        Err(e) => {
            skip(stderr, &e);
            return Ok(());
        }
    };
    if let Err(e) = rescore::prepare(run_dir, &step.dir, &trapped) {
        skip(stderr, &e);
        return Ok(());
    }
    let ran = ex.slop_code_step(stop, "rescore", &step.eval, secret, stderr)?;
    if !ran.ok() {
        skip(stderr, &format!("its eval {}", ran.describe()));
        return Ok(());
    }
    if let Err(e) = rescore::write_marker(&step.dir, &trapped, &step.eval) {
        skip(stderr, &e);
        return Ok(());
    }
    let labels: Vec<String> = trapped.iter().map(rescore::Trapped::label).collect();
    let _ = writeln!(
        stderr,
        "scbench run: {unit}: {} checkpoint(s) hit the dependency trap ({}); re-scored into {}",
        trapped.len(),
        labels.join(", "),
        step.dir.display()
    );
    Ok(())
}
