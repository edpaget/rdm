//! `rdm-measure scbench run`: drives SlopCodeBench (SCBench) reproducibly
//! from the pinned manifest in `bench/scbench/manifest.toml`; and
//! `rdm-measure scbench image build|check`: builds and smoke-checks the
//! rdm-equipped agent image an `image = "rdm"` arm runs in ([`image`]).
//!
//! COST WARNING: `scbench run` without `--dry-run` runs paid Claude Code
//! agents in Docker (arms x seeds x problems x checkpoints). `--dry-run`
//! prints the plan and its projected run count ([`plan::projection`]) and
//! spawns nothing.
//!
//! A run, in order:
//!
//! 1. loads and validates the manifest ([`manifest`]), expanding its
//!    ablation variants and sweeps into concrete arms, keeps the arms
//!    `--arms` selects ([`Manifest::select_arms`]) and the problems
//!    `--problems` selects ([`Manifest::select_problems`]), refusing an
//!    unknown name before anything is read or spawned;
//! 2. refuses an `--out` that exists and is non-empty (`--resume` takes an
//!    existing one instead; see below), and a manifest environment file or
//!    model file ([`models`]) that is missing or does not parse;
//! 3. with `--dry-run`, prints the plan ([`plan`]) as JSON and stops;
//! 4. resolves the rdm SHA (`git -C <manifest dir> rev-parse HEAD`);
//! 5. probes the `uv`, Docker server and host `claude` versions;
//! 6. provisions the SCBench and problem checkouts at their pins under
//!    `--cache-dir` and copies the manifest's model file into
//!    `<scbench>/configs/models/` (rdm's only addition to the checkout);
//!    copies the manifest's environment file, when it names one, to
//!    `<out>/environment.yaml`, which every unit and any resume reads;
//! 7. for rdm arms, reads the SCBench environment's graded directory
//!    ([`environment`]) and refuses a `[rdm] plan_root` inside it;
//! 8. writes every arm's agent config (for an rdm arm, its rendered agent
//!    template, [`rdm_image`]; for a `prompt_from = "manifest"` arm, its
//!    rendered `prompt.jinja`, [`lane::render_prompt`]) before the first
//!    unit; then for each seed, then each arm (seed-major, so the finished
//!    seeds of an interrupted run cover every arm): writes the unit's run
//!    config under `<out>/<arm>/seed-<n>/`, then runs
//!    `uv run slop-code --seed <n> run --no-evaluate`; for an rdm arm, copies
//!    each checkpoint's plan repo to `<out>/<arm>/seed-<n>/plan-repos/` and
//!    classifies the checkpoint ([`lane`]); then runs
//!    `uv run slop-code --seed <n> eval`; then, when a checkpoint hits the
//!    dependency trap, re-scores the unit on a copy of its output beside the
//!    official score ([`rescore`]; a re-score failure other than a signal is
//!    reported and the run carries on). After each `slop-code` run and
//!    eval, whatever its exit status, the unit's `seed-<n>` directory is
//!    scrubbed of the provider's credential ([`redact`]). Each `slop-code`
//!    command runs in its own process group with `TMPDIR` at a fresh scratch
//!    directory. On SIGINT, SIGTERM or SIGHUP the runner forwards the signal
//!    to that group, kills the group after `--stop-grace-secs`, removes the
//!    containers mounting the scratch directory ([`containers`]), scrubs the
//!    unit, records the interruption on it and exits 1 naming the unit.
//!
//! The run record `<out>/rdm-scbench-run.json` ([`exec::RunRecord`]) is
//! rewritten after every command, so a failed run still records the command
//! that failed.
//!
//! `scbench run --resume <out>` ([`resume`]) continues a stopped run in its
//! own directory from that record: the record supplies the pins, cache,
//! arms, problems, seeds and rdm SHA. Finished units are skipped, a unit
//! whose run was cut off continues through `slop-code run --resume`, a unit
//! that never started runs, and each resume appends an entry to the record.
//! Agents run in the image of the recorded rdm SHA, refused before any spend
//! when it is missing.
//!
//! `scbench ladder` ([`ladder`]) is the operator's one trigger: a preflight
//! that fails before any spend (credential, `uv`, the Docker daemon and, for
//! rdm arms, `scbench image check`), then `scbench run` over every manifest
//! arm with the given seeds, then `scbench report`. The operator's guide is
//! `docs/guides/scbench-benchmark.md`.
//!
//! `scbench report` ([`report`]) aggregates a run's SCBench outputs
//! ([`outputs`]) per arm with seed-bootstrap confidence intervals
//! ([`stats`]), sets every rdm arm against every control arm, and saves or
//! compares a baseline ([`baseline`]). It prices quality lift against a
//! baseline arm and splits each rdm arm's cost by lane stage from the
//! checkpoints' Claude traces ([`stages`]). It sets every arm against the
//! same baseline arm as paired, budget-matched per-checkpoint slopes
//! ([`slopes`]), with the Cognitive Complexity of each checkpoint's
//! snapshot ([`cognitive`]) as one of them. It makes no call at all.
//!
//! `scbench rescore` ([`rescore::run`]) re-scores an existing run's
//! dependency-trapped units without running any agent; the report sets the
//! re-scored figures beside the official ones as a sensitivity figure.
//!
//! `scbench power` ([`power`]) is the dry-run projection of the problems and
//! seeds a paired slope or token difference needs at 80% power; it reads no
//! run and makes no call.
//!
//! `scbench image build` (slow: a release build of rdm plus SCBench's base
//! image) builds the payload image from the rdm checkout under test, then has
//! SCBench build the agent image; `scbench image check` runs the smoke check
//! in it. Neither runs an agent or makes a paid call.

pub mod baseline;
pub mod cognitive;
pub mod containers;
pub mod environment;
pub mod exec;
pub mod image;
pub mod ladder;
pub mod lane;
pub mod manifest;
pub mod models;
pub mod outputs;
pub mod plan;
pub mod power;
mod pyjson;
pub mod rdm_image;
pub mod redact;
pub mod report;
pub mod rescore;
pub mod resume;
pub mod slopes;
pub mod stages;
pub mod stats;

use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;

use serde_json::json;

use manifest::{ArmImage, Manifest};
use models::RunModels;
use plan::{Paths, Tools, build_plan};

/// Options for [`run`].
#[derive(Debug, Clone)]
pub struct RunOptions {
    /// The manifest file.
    pub manifest: PathBuf,
    /// Where the pinned checkouts are kept.
    pub cache_dir: PathBuf,
    /// The run's output directory (must be missing or empty).
    pub out: PathBuf,
    /// The executables to invoke.
    pub tools: Tools,
    /// The arms to run (`--arms`); `None` runs every manifest arm.
    pub arms: Option<Vec<String>>,
    /// The problems to run (`--problems`), a subset of the manifest's
    /// `[problems] subset`; `None` runs every subset problem.
    pub problems: Option<Vec<String>>,
    /// How many seeds each arm runs with (`1..=seeds`).
    pub seeds: u64,
    /// How many problems of one unit (arm x seed) SCBench runs at once
    /// (`--workers`, passed on as `slop-code run --num-workers` when at least
    /// 2). Units still run one after another.
    pub workers: u64,
    /// Print the plan; spawn nothing and create nothing.
    pub dry_run: bool,
    /// How long a stopped run waits for `slop-code` to exit after forwarding
    /// the signal, before killing its process group.
    pub stop_grace: Duration,
}

/// Refuses an `--out` that exists and is not empty.
///
/// # Errors
///
/// When `out` holds anything, naming it.
fn refuse_used_out(out: &std::path::Path) -> Result<(), String> {
    if out.exists() {
        let used = std::fs::read_dir(out).map_or(true, |mut entries| entries.next().is_some());
        if used {
            return Err(format!(
                "--out {} already exists and is not empty; choose a fresh directory",
                out.display()
            ));
        }
    }
    Ok(())
}

/// Reads every `prompt_from = "manifest"` arm's prompt template, keyed by arm
/// name, and fills the placeholders whose text comes from a file:
/// [`lane::DESIGN_RULES_PLACEHOLDER`] and
/// [`lane::DESIGN_RULES_FILE_PLACEHOLDER`], from [`lane::DESIGN_RULES`] beside
/// the manifest. [`lane::render_prompt`] fills all others later.
///
/// # Errors
///
/// When a prompt cannot be read; when a prompt has a design rules
/// placeholder and the document cannot be read (`arm <name>: cannot read
/// design rules <path>: <cause>`) or has no frontmatter (`arm <name>: design
/// rules <path>: <cause>`); or when an arm sets dispatch flags but its
/// prompt has no [`lane::DISPATCH_FLAGS_PLACEHOLDER`] to render them into
/// (`arm <name> sets dispatch flags but its prompt <path> has no
/// @RDM_DISPATCH_FLAGS@`).
pub(crate) fn read_prompts(manifest: &Manifest) -> Result<BTreeMap<String, String>, String> {
    let mut prompts = BTreeMap::new();
    for arm in &manifest.arms {
        if let Some(path) = manifest.manifest_prompt_source(arm) {
            let mut text = std::fs::read_to_string(&path).map_err(|e| {
                format!(
                    "arm {}: cannot read prompt {}: {e}",
                    arm.name,
                    path.display()
                )
            })?;
            if !arm.dispatch.is_empty() && !text.contains(lane::DISPATCH_FLAGS_PLACEHOLDER) {
                return Err(format!(
                    "arm {} sets dispatch flags but its prompt {} has no {}",
                    arm.name,
                    path.display(),
                    lane::DISPATCH_FLAGS_PLACEHOLDER
                ));
            }
            if text.contains(lane::DESIGN_RULES_PLACEHOLDER)
                || text.contains(lane::DESIGN_RULES_FILE_PLACEHOLDER)
            {
                let source = manifest.dir.join(lane::DESIGN_RULES);
                let document = std::fs::read_to_string(&source).map_err(|e| {
                    format!(
                        "arm {}: cannot read design rules {}: {e}",
                        arm.name,
                        source.display()
                    )
                })?;
                text = lane::fill_design_rules(&text, &document).map_err(|e| {
                    format!("arm {}: design rules {}: {e}", arm.name, source.display())
                })?;
            }
            prompts.insert(arm.name.clone(), text);
        }
    }
    Ok(prompts)
}

/// Runs `scbench run`, returning the process exit code. Installs SIGINT,
/// SIGTERM and SIGHUP handling for the whole command, then runs
/// [`run_with`].
///
/// # Errors
///
/// When the signal handling cannot be installed
/// (`cannot install SIGINT/SIGTERM handling: ...`), or any failure
/// [`run_with`] returns; the binary prints it and exits 1.
pub fn run(
    opts: &RunOptions,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> Result<u8, String> {
    let interrupts = crate::process::Interrupts::install()
        .map_err(|e| format!("cannot install SIGINT/SIGTERM handling: {e}"))?;
    run_with(opts, &interrupts, stdout, stderr)
}

/// Runs `scbench run` under the caller's `interrupts`, so a caller that
/// installed them earlier (`scbench ladder`) hands on any signal it already
/// recorded.
///
/// # Errors
///
/// Any failure that stops the run, including an `--arms` or `--problems`
/// selection naming no manifest arm or no `[problems] subset` problem, or
/// selecting none ([`Manifest::select_arms`], [`Manifest::select_problems`];
/// `--problems: no problem "<n>" in the manifest's [problems] subset; ...`,
/// with nothing read or spawned and `--out` not created), a manifest
/// environment file that cannot be read or parsed, or a model file that
/// [`RunModels::read`] refuses (either naming its path, with nothing spawned
/// and `--out` not created), a signal recorded before the run starts
/// (`interrupted by <SIG> before the run started; ...`, with nothing spawned
/// and `--out` not created) or during it (see [`exec::execute`]); the binary
/// prints it and exits 1.
pub fn run_with(
    opts: &RunOptions,
    interrupts: &crate::process::Interrupts,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> Result<u8, String> {
    let manifest_path = std::path::absolute(&opts.manifest).unwrap_or(opts.manifest.clone());
    let manifest = Manifest::load(&manifest_path)?
        .select_arms(opts.arms.as_deref())
        .and_then(|m| m.select_problems(opts.problems.as_deref()))
        .map_err(|e| format!("{e} ({})", manifest_path.display()))?;
    let problems_filter = opts
        .problems
        .as_ref()
        .map(|_| manifest.problems.subset.clone());
    let seeds: Vec<u64> = (1..=opts.seeds).collect();
    let out = std::path::absolute(&opts.out).unwrap_or(opts.out.clone());
    refuse_used_out(&out)?;
    let paths = Paths {
        manifest_dir: manifest.dir.clone(),
        cache_dir: std::path::absolute(&opts.cache_dir).unwrap_or(opts.cache_dir.clone()),
        out_dir: out,
    };
    let template = if manifest.arms.iter().any(|a| a.image == ArmImage::Rdm) {
        let path = manifest.dir.join(rdm_image::TEMPLATE);
        Some(
            std::fs::read_to_string(&path)
                .map_err(|e| format!("cannot read agent template {}: {e}", path.display()))?,
        )
    } else {
        None
    };
    let prompts = read_prompts(&manifest)?;
    let models = RunModels::read(&manifest)?;
    if let Some(source) = manifest.environment_file_source() {
        environment::load(&source)?;
    }
    if opts.dry_run {
        let plan = build_plan(
            &manifest,
            &paths,
            &opts.tools,
            &seeds,
            opts.workers,
            None,
            template.as_deref(),
            &prompts,
            &models,
        );
        let selected: Vec<&str> = manifest.arms.iter().map(|a| a.name.as_str()).collect();
        let body = serde_json::to_string_pretty(&json!({
            "manifest": manifest,
            "manifest_path": manifest_path,
            "rdm": { "sha": null },
            "seeds": seeds,
            "selected_arms": selected,
            "problems_filter": problems_filter,
            "models": models,
            "projection": plan::projection(&manifest, opts.seeds, opts.workers),
            "plan": plan,
        }))
        .map_err(|e| e.to_string())?;
        let _ = writeln!(stdout, "{body}");
        return Ok(0);
    }
    if let Some(sig) = interrupts.received() {
        return Err(format!(
            "interrupted by {} before the run started; nothing was spawned and --out {} was not \
             created",
            exec::signal_name(sig),
            paths.out_dir.display()
        ));
    }
    let plan = exec::execute(
        &manifest,
        &manifest_path,
        &paths,
        &opts.tools,
        &seeds,
        opts.workers,
        problems_filter.as_deref(),
        template.as_deref(),
        &prompts,
        &models,
        interrupts,
        opts.stop_grace,
        stderr,
    )?;
    let _ = writeln!(
        stderr,
        "scbench run: {} arm run(s) finished; run record {}",
        plan.arms.len(),
        plan.record_path.display()
    );
    Ok(0)
}
