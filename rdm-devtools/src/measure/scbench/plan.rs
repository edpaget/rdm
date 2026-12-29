//! Pure construction of a run plan from a [`Manifest`]: every command, path
//! and generated config, with no I/O.
//!
//! Every pinned value reaches SCBench through the generated run and agent
//! configs; no CLI flag repeats one, so no SCBench default and no second copy
//! can decide anything.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{Value, json};

use super::lane;
use super::manifest::{Agent, ArmGroup, ArmImage, Limits, Manifest, Overrides};
use super::models::RunModels;
use super::rdm_image;
use super::rescore;

/// The directories a plan is built against (all absolute).
#[derive(Debug, Clone)]
pub struct Paths {
    /// The manifest's directory (inside the rdm checkout under test).
    pub manifest_dir: PathBuf,
    /// Where the SCBench and problem checkouts live.
    pub cache_dir: PathBuf,
    /// The run's output directory.
    pub out_dir: PathBuf,
}

/// The external executables the plan invokes.
#[derive(Debug, Clone)]
pub struct Tools {
    /// The `uv` executable.
    pub uv: String,
    /// The `docker` executable.
    pub docker: String,
    /// The host `claude` executable.
    pub claude: String,
}

/// One command to spawn.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CommandSpec {
    /// The executable.
    pub program: String,
    /// The arguments after the program.
    pub args: Vec<String>,
    /// The working directory (`None` inherits the runner's).
    pub cwd: Option<PathBuf>,
    /// Extra environment variables.
    pub env: BTreeMap<String, String>,
}

impl CommandSpec {
    fn new(program: &str, args: &[&str]) -> Self {
        Self {
            program: program.to_owned(),
            args: args.iter().map(|&a| a.to_owned()).collect(),
            cwd: None,
            env: BTreeMap::new(),
        }
    }

    /// The program followed by its arguments.
    pub fn argv(&self) -> Vec<String> {
        std::iter::once(self.program.clone())
            .chain(self.args.iter().cloned())
            .collect()
    }
}

/// How one pinned checkout is provisioned.
#[derive(Debug, Clone, Serialize)]
pub struct Checkout {
    /// The checkout's directory.
    pub dir: PathBuf,
    /// The pinned SHA.
    pub sha: String,
    /// Run only when `dir` does not exist yet.
    pub clone: CommandSpec,
    /// Run only when `dir` already exists: points the cached checkout's
    /// `origin` at the manifest's `repo`, so a changed `repo` is fetched from.
    pub set_url: CommandSpec,
    /// Always run.
    pub fetch: CommandSpec,
    /// Always run; detaches at the pin.
    pub checkout: CommandSpec,
}

/// The three version probes, run before any provisioning or arm.
#[derive(Debug, Clone, Serialize)]
pub struct Probes {
    /// `uv --version`.
    pub uv: CommandSpec,
    /// `docker version --format {{.Server.Version}}`.
    pub docker: CommandSpec,
    /// `claude --version`.
    pub claude: CommandSpec,
}

/// The model-file copy into the SCBench checkout.
#[derive(Debug, Clone, Serialize)]
pub struct ModelCopy {
    /// The manifest's model file.
    pub source: PathBuf,
    /// Its destination under `<scbench>/configs/models/`.
    pub installed: PathBuf,
}

/// The copy of the manifest's environment file into the run's own directory,
/// which the run, its evals and any resume read.
#[derive(Debug, Clone, Serialize)]
pub struct EnvironmentCopy {
    /// The manifest's environment file.
    pub source: PathBuf,
    /// Its copy, `<out>/environment.yaml`: the path `slop-code` is given.
    pub installed: PathBuf,
}

/// One unit of a run: one arm at one seed, with its generated configs and
/// commands. The agent config, agent template and prompt are the arm's,
/// shared by its seeds; the run config, run directory and plan repos are the
/// seed's own.
#[derive(Debug, Clone, Serialize)]
pub struct ArmPlan {
    /// The arm name.
    pub name: String,
    /// The plain arm this one is a variant of; `None` for a plain arm.
    pub base: Option<String>,
    /// The arm's fully resolved overrides ([`super::manifest::Arm::overrides`]).
    pub overrides: Overrides,
    /// The SCBench seed (`slop-code --seed <n>`) this unit runs with.
    pub seed: u64,
    /// The agent image the arm runs in.
    pub image: ArmImage,
    /// The arm's treatment group ([`super::manifest::Arm::group`]).
    pub group: ArmGroup,
    /// Whether the arm is opt-in ([`super::manifest::Arm::opt_in`]): it runs
    /// only because `--arms` named it.
    pub opt_in: bool,
    /// The verify command the arm runs under
    /// ([`super::manifest::Arm::verify`]): the wrapper sets it for an arm in
    /// the rdm image, and a manifest prompt names it with
    /// [`lane::VERIFY_PLACEHOLDER`]. `None` for a stock arm whose prompt does
    /// not name it.
    pub verify: Option<String>,
    /// `<out>/<arm>/agent.yaml`.
    pub agent_config_path: PathBuf,
    /// The agent config written there.
    pub agent_config: Value,
    /// `<out>/<arm>/seed-<n>/run.yaml`.
    pub run_config_path: PathBuf,
    /// The run config written there.
    pub run_config: Value,
    /// `<out>/<arm>/docker.j2`, for an rdm arm.
    pub docker_template_path: Option<PathBuf>,
    /// The rendered agent template written there, for an rdm arm.
    pub docker_template: Option<String>,
    /// `<out>/<arm>/prompt.jinja`, for an arm whose prompt is rdm's own
    /// (`prompt_from = "manifest"`); the run config's `prompt`.
    pub prompt_path: Option<PathBuf>,
    /// The prompt written there, its `@RDM_...@` placeholders (the arm's
    /// dispatch flags included) filled
    /// ([`lane::render_prompt`]); SCBench's Jinja renders the rest.
    pub prompt: Option<String>,
    /// `<out>/<arm>/seed-<n>/plan-repos`, for an rdm arm: where the runner
    /// copies each checkpoint's plan repo (`lane::collect`).
    pub plan_repos_dir: Option<PathBuf>,
    /// SCBench's own output directory for the unit
    /// (`<out>/<arm>/seed-<n>/output`).
    pub run_dir: PathBuf,
    /// `uv run slop-code --seed <n> run ...`.
    pub run: CommandSpec,
    /// `uv run slop-code --seed <n> eval ...`.
    pub eval: CommandSpec,
    /// The dependency-trap re-score that follows the eval
    /// ([`super::rescore`]); it runs only when a checkpoint of the unit hits
    /// the trap.
    pub rescore: RescoreStep,
}

/// The conditional re-score after a unit's eval: the same `slop-code eval`
/// over a copy of the unit's output in which each trapped checkpoint's
/// `pyproject.toml` is removed ([`super::rescore`]). The original output is
/// never touched.
#[derive(Debug, Clone, Serialize)]
pub struct RescoreStep {
    /// When it runs.
    pub when: &'static str,
    /// The copy it evaluates (`<out>/<arm>/seed-<n>/rescored`).
    pub dir: PathBuf,
    /// `uv run slop-code --seed <n> eval <dir> ...`, the unit's own eval
    /// invocation pointed at the copy.
    pub eval: CommandSpec,
}

/// [`RescoreStep::when`].
pub const RESCORE_WHEN: &str =
    "only when a checkpoint hits the dependency trap; official scores are never changed";

/// Everything a run spawns and writes, in order.
#[derive(Debug, Clone, Serialize)]
pub struct RunPlan {
    /// `git -C <manifest dir> rev-parse HEAD`.
    pub rdm_sha: CommandSpec,
    /// The version probes.
    pub probes: Probes,
    /// The SCBench checkout.
    pub scbench: Checkout,
    /// The problem checkout.
    pub problems: Checkout,
    /// The model-file copy.
    pub model_file: ModelCopy,
    /// The environment-file copy; `None` when the manifest names an
    /// environment of the SCBench checkout.
    pub environment_file: Option<EnvironmentCopy>,
    /// The units in seed-major order: every arm (in manifest order) for the
    /// first seed, then every arm for the next.
    pub arms: Vec<ArmPlan>,
    /// The run record's path (`<out>/rdm-scbench-run.json`).
    pub record_path: PathBuf,
}

/// The run record's file name, beside the arm directories.
pub const RECORD_FILE: &str = "rdm-scbench-run.json";

/// How many SCBench runs a manifest's arms and a seed count make.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Projection {
    /// The arms run.
    pub arms: u64,
    /// The seeds each arm runs with.
    pub seeds: u64,
    /// How many problems of one unit run at once (`--workers`).
    pub workers: u64,
    /// Each problem's checkpoint count (`[problems] checkpoints`).
    pub problems: BTreeMap<String, u64>,
    /// The checkpoints over the subset (the sum of `problems`).
    pub checkpoints: u64,
    /// The `slop-code` problem sessions: arms x seeds x problems.
    pub sessions: u64,
    /// The agent checkpoint runs: arms x seeds x checkpoints.
    pub checkpoint_runs: u64,
}

/// The projected run count of `manifest`'s arms over `seeds` seeds, with
/// `workers` problems of a unit at once.
pub fn projection(manifest: &Manifest, seeds: u64, workers: u64) -> Projection {
    let arms = manifest.arms.len() as u64;
    let problems: BTreeMap<String, u64> = manifest
        .problems
        .subset
        .iter()
        .map(|p| {
            (
                p.clone(),
                manifest.problems.checkpoints.get(p).copied().unwrap_or(0),
            )
        })
        .collect();
    let checkpoints = problems.values().sum();
    Projection {
        arms,
        seeds,
        workers,
        sessions: arms * seeds * problems.len() as u64,
        checkpoint_runs: arms * seeds * checkpoints,
        checkpoints,
        problems,
    }
}

/// The version probes a run (and the ladder's preflight) spawns.
pub fn probes(tools: &Tools) -> Probes {
    Probes {
        uv: CommandSpec::new(&tools.uv, &["--version"]),
        docker: CommandSpec::new(
            &tools.docker,
            &["version", "--format", "{{.Server.Version}}"],
        ),
        claude: CommandSpec::new(&tools.claude, &["--version"]),
    }
}

fn s(p: &Path) -> String {
    p.display().to_string()
}

/// `git -C <manifest dir> rev-parse HEAD`: the rdm SHA under test.
pub fn rdm_sha_command(paths: &Paths) -> CommandSpec {
    CommandSpec::new("git", &["-C", &s(&paths.manifest_dir), "rev-parse", "HEAD"])
}

/// The environment every `slop-code` command runs with:
/// `SCBENCH_PROBLEMS_PATH` and `SCBENCH_HOME` under `cache_dir`.
fn slop_code_env(cache_dir: &Path) -> BTreeMap<String, String> {
    BTreeMap::from([
        (
            "SCBENCH_PROBLEMS_PATH".to_owned(),
            s(&cache_dir.join("scb-problems")),
        ),
        (
            "SCBENCH_HOME".to_owned(),
            s(&cache_dir.join("scbench-home")),
        ),
    ])
}

/// `uv run slop-code --seed <seed> eval <dir> --pass-policy <policy>
/// --no-live-progress`, run in the SCBench checkout under `cache_dir` with
/// its environment: the eval of one unit's output directory `dir`.
pub fn eval_command(
    uv: &str,
    cache_dir: &Path,
    seed: u64,
    dir: &Path,
    pass_policy: &str,
) -> CommandSpec {
    CommandSpec {
        cwd: Some(scbench_dir(cache_dir)),
        env: slop_code_env(cache_dir),
        ..CommandSpec::new(
            uv,
            &[
                "run",
                "slop-code",
                "--seed",
                &seed.to_string(),
                "eval",
                &s(dir),
                "--pass-policy",
                pass_policy,
                "--no-live-progress",
            ],
        )
    }
}

/// The SCBench checkout's directory under `cache_dir`.
pub fn scbench_dir(cache_dir: &Path) -> PathBuf {
    cache_dir.join("slop-code-bench")
}

/// How the SCBench checkout is provisioned under `cache_dir`.
pub fn scbench_checkout(manifest: &Manifest, cache_dir: &Path) -> Checkout {
    checkout(
        &manifest.scbench.repo,
        &manifest.scbench.sha,
        scbench_dir(cache_dir),
    )
}

/// The agent config's `timeout`: how long SCBench lets one agent session run,
/// in seconds (24 hours). Without one SCBench stops waiting after 2 hours,
/// leaves the agent running in its container and starts a second session
/// beside it, whose recorded usage starts again from zero.
pub const AGENT_TIMEOUT_SECS: u64 = 86_400;

/// The variable Claude Code reads its auto-compact window from. It outranks
/// every other way to set the window, and applies to subagents too.
const AUTO_COMPACT_WINDOW_VAR: &str = "CLAUDE_CODE_AUTO_COMPACT_WINDOW";

/// The SCBench thinking preset that makes it set no effort of its own.
const NO_THINKING_PRESET: &str = "none";

/// The agent config a stock arm runs with, under `limits`. It has an `env`
/// only to set [`Agent::auto_compact_window`].
pub fn stock_agent_config(a: &Agent, limits: &Limits) -> Value {
    let mut config = json!({
        "type": "claude_code",
        "binary": "claude",
        "permission_mode": "bypassPermissions",
        "version": a.claude_code_version,
        "timeout": AGENT_TIMEOUT_SECS,
        "cost_limits": {
            "cost_limit": limits.cost_limit,
            "step_limit": limits.step_limit,
            "net_cost_limit": limits.net_cost_limit,
        },
    });
    if let Some(window) = a.auto_compact_window {
        config["env"] = json!({ AUTO_COMPACT_WINDOW_VAR: window.to_string() });
    }
    config
}

/// The run config's `thinking` for an arm in `image`.
///
/// SCBench turns any other preset into `CLAUDE_CODE_EFFORT_LEVEL`, which
/// overrides the effort each agent of the lane asks for. So an rdm arm with a
/// session effort gets none, and [`rdm_image::agent_config`] passes that
/// effort as a flag (`bench/scbench/README.md#the-pinned-models`).
fn thinking_preset(manifest: &Manifest, image: ArmImage) -> &str {
    let session_effort = manifest.rdm.as_ref().and_then(|r| r.session_effort);
    if image == ArmImage::Rdm && session_effort.is_some() {
        NO_THINKING_PRESET
    } else {
        &manifest.agent.thinking
    }
}

/// `--num-workers <workers>` when `workers` is at least 2; nothing for 1.
fn num_workers(workers: u64) -> Vec<String> {
    if workers >= 2 {
        vec!["--num-workers".to_owned(), workers.to_string()]
    } else {
        Vec::new()
    }
}

/// A `uv run slop-code --seed <seed> <rest...>` command, run in the SCBench
/// checkout under `cache_dir` with its environment.
fn slop_code(uv: &str, cache_dir: &Path, seed: u64, rest: &[String]) -> CommandSpec {
    let mut args = vec![
        "run".to_owned(),
        "slop-code".to_owned(),
        "--seed".to_owned(),
        seed.to_string(),
    ];
    args.extend_from_slice(rest);
    CommandSpec {
        program: uv.to_owned(),
        args,
        cwd: Some(scbench_dir(cache_dir)),
        env: slop_code_env(cache_dir),
    }
}

/// `uv run slop-code --seed <seed> run --config <run_config> --no-evaluate
/// --no-live-progress [--num-workers <workers>]`: one unit's run, from the
/// start.
pub fn run_command(
    uv: &str,
    cache_dir: &Path,
    seed: u64,
    run_config: &Path,
    workers: u64,
) -> CommandSpec {
    let mut rest = vec![
        "run".to_owned(),
        "--config".to_owned(),
        s(run_config),
        "--no-evaluate".to_owned(),
        "--no-live-progress".to_owned(),
    ];
    rest.extend(num_workers(workers));
    slop_code(uv, cache_dir, seed, &rest)
}

/// `uv run slop-code --seed <seed> run --resume <run_dir> --no-evaluate
/// --no-live-progress [--num-workers <workers>]`: SCBench continues the
/// unit's cut-off run in `run_dir` from its saved config, keeping every
/// finished checkpoint. `--seed` is a global option, so it is still passed.
pub fn resume_command(
    uv: &str,
    cache_dir: &Path,
    seed: u64,
    run_dir: &Path,
    workers: u64,
) -> CommandSpec {
    let mut rest = vec![
        "run".to_owned(),
        "--resume".to_owned(),
        s(run_dir),
        "--no-evaluate".to_owned(),
        "--no-live-progress".to_owned(),
    ];
    rest.extend(num_workers(workers));
    slop_code(uv, cache_dir, seed, &rest)
}

/// How the pinned checkout of `repo` at `sha` is provisioned at `dir`.
pub(super) fn checkout(repo: &str, sha: &str, dir: PathBuf) -> Checkout {
    let d = s(&dir);
    Checkout {
        clone: CommandSpec::new("git", &["clone", "--no-checkout", repo, &d]),
        set_url: CommandSpec::new("git", &["-C", &d, "remote", "set-url", "origin", repo]),
        fetch: CommandSpec::new("git", &["-C", &d, "fetch", "--quiet", "origin"]),
        checkout: CommandSpec::new("git", &["-C", &d, "checkout", "--quiet", "--detach", sha]),
        sha: sha.to_owned(),
        dir,
    }
}

/// Builds the plan for `manifest` against `paths`, invoking `tools`, with one
/// unit per arm and seed in `seeds`, seed-major. With `workers` of 2 or more,
/// each unit's `slop-code run` gets `--num-workers <workers>`, so SCBench
/// runs that many of the unit's problems at once; 1 adds nothing.
///
/// `rdm_sha` is the rdm checkout's HEAD (`None` before it is resolved, as in
/// `--dry-run`, where rdm arms show [`rdm_image::SHA_PLACEHOLDER`]).
/// `template` is the unrendered [`rdm_image::TEMPLATE`]; the caller reads it
/// when an arm selects the rdm image. `prompts` maps each
/// `prompt_from = "manifest"` arm's name to its template, which the caller
/// reads, with the text of [`lane::fill_design_rules`] already in it. `models` is the manifest's model files as read
/// ([`RunModels::read`]): every rdm arm's agent config pins its lane aliases.
#[allow(
    clippy::too_many_arguments,
    reason = "each is an independent input that a caller reads or parses itself"
)]
pub fn build_plan(
    manifest: &Manifest,
    paths: &Paths,
    tools: &Tools,
    seeds: &[u64],
    workers: u64,
    rdm_sha: Option<&str>,
    template: Option<&str>,
    prompts: &BTreeMap<String, String>,
    models: &RunModels,
) -> RunPlan {
    let scbench_dir = scbench_dir(&paths.cache_dir);
    let problems_dir = paths.cache_dir.join("scb-problems");
    let source = manifest.model_file_source();
    let file_name = source
        .file_name()
        .map_or_else(|| "model.yaml".into(), std::ffi::OsStr::to_os_string);
    let installed = scbench_dir.join("configs/models").join(file_name);

    let environment_file = manifest
        .environment_file_source()
        .map(|source| EnvironmentCopy {
            source,
            installed: paths.out_dir.join("environment.yaml"),
        });

    let a = &manifest.agent;
    let environment = environment_file
        .as_ref()
        .map_or_else(|| a.environment.clone(), |e| s(&e.installed));
    let units = seeds
        .iter()
        .flat_map(|&seed| manifest.arms.iter().map(move |arm| (seed, arm)));
    let arms = units
        .map(|(seed, arm)| {
            let dir = paths.out_dir.join(&arm.name);
            let seed_dir = dir.join(format!("seed-{seed}"));
            let agent_config_path = dir.join("agent.yaml");
            let run_config_path = seed_dir.join("run.yaml");
            let run_dir = seed_dir.join("output");
            let limits = arm.limits(a);
            let names_verify = prompts
                .get(&arm.name)
                .is_some_and(|raw| raw.contains(lane::VERIFY_PLACEHOLDER));
            let verify = manifest
                .rdm
                .as_ref()
                .filter(|_| arm.image == ArmImage::Rdm || names_verify)
                .map(|rdm| arm.verify(rdm).to_owned());
            let (prompt_path, prompt) = match (prompts.get(&arm.name), &manifest.rdm) {
                (Some(raw), Some(rdm)) if manifest.manifest_prompt_source(arm).is_some() => (
                    Some(dir.join("prompt.jinja")),
                    Some(lane::render_prompt(raw, rdm, arm)),
                ),
                _ => (None, None),
            };
            let (agent_config, docker_template_path, docker_template) =
                match (arm.image, &manifest.rdm) {
                    (ArmImage::Rdm, Some(rdm)) => {
                        let sha = rdm_sha.unwrap_or(rdm_image::SHA_PLACEHOLDER);
                        let path = dir.join("docker.j2");
                        let rendered = rdm_image::render_template(
                            template.unwrap_or_default(),
                            &a.claude_code_version,
                            sha,
                            &rdm.plan_root,
                        );
                        (
                            rdm_image::agent_config(
                                manifest,
                                rdm,
                                sha,
                                &path,
                                &limits,
                                Some(arm),
                                &models.lane,
                            ),
                            Some(path),
                            Some(rendered),
                        )
                    }
                    _ => (stock_agent_config(a, &limits), None, None),
                };
            let prompt_config = prompt_path
                .as_deref()
                .map_or_else(|| s(&scbench_dir.join(&arm.prompt)), s);
            let run_config = json!({
                "agent": s(&agent_config_path),
                "environment": environment,
                "prompt": prompt_config,
                "model": { "provider": a.provider, "name": a.model },
                "thinking": thinking_preset(manifest, arm.image),
                "pass_policy": a.pass_policy,
                "problems": manifest.problems.subset,
                "save_dir": s(&seed_dir),
                "save_template": "output",
            });
            ArmPlan {
                name: arm.name.clone(),
                base: arm.base.clone(),
                overrides: arm.overrides(),
                seed,
                image: arm.image,
                group: arm.group(),
                opt_in: arm.opt_in,
                verify,
                docker_template_path,
                docker_template,
                prompt_path,
                prompt,
                plan_repos_dir: (arm.image == ArmImage::Rdm).then(|| seed_dir.join("plan-repos")),
                run: run_command(&tools.uv, &paths.cache_dir, seed, &run_config_path, workers),
                eval: eval_command(&tools.uv, &paths.cache_dir, seed, &run_dir, &a.pass_policy),
                rescore: RescoreStep {
                    when: RESCORE_WHEN,
                    eval: eval_command(
                        &tools.uv,
                        &paths.cache_dir,
                        seed,
                        &rescore::rescored_dir(&run_dir),
                        &a.pass_policy,
                    ),
                    dir: rescore::rescored_dir(&run_dir),
                },
                agent_config_path,
                agent_config,
                run_config_path,
                run_config,
                run_dir,
            }
        })
        .collect();
    RunPlan {
        rdm_sha: rdm_sha_command(paths),
        probes: probes(tools),
        scbench: scbench_checkout(manifest, &paths.cache_dir),
        problems: checkout(
            &manifest.problems.repo,
            &manifest.problems.sha,
            problems_dir,
        ),
        model_file: ModelCopy { source, installed },
        environment_file,
        arms,
        record_path: paths.out_dir.join(RECORD_FILE),
    }
}

#[cfg(test)]
mod tests {
    use rdm_core::model::Effort;

    use super::super::manifest::{Arm, PromptFrom, Rdm};
    use super::*;

    fn manifest() -> Manifest {
        let text = r#"
[scbench]
repo = "R1"
sha = "1111111111111111111111111111111111111111"
[problems]
repo = "R2"
sha = "2222222222222222222222222222222222222222"
subset = ["p1", "p2"]
checkpoints = { p1 = 3, p2 = 2 }
[agent]
provider = "prov"
model = "mod"
model_file = "models/m.yaml"
thinking = "low"
claude_code_version = "9.9.9"
pass_policy = "core-cases"
environment = "env"
step_limit = 7
cost_limit = 0
net_cost_limit = 0
[[arm]]
name = "a1"
prompt = "configs/prompts/a1.jinja"
[[arm]]
name = "a2"
prompt = "configs/prompts/a2.jinja"
"#;
        Manifest::parse(text, Path::new("/rdm/bench")).expect("valid")
    }

    fn plan() -> RunPlan {
        plan_with_seeds(&[1])
    }

    fn plan_with_seeds(seeds: &[u64]) -> RunPlan {
        plan_of(&manifest(), seeds)
    }

    fn plan_of(manifest: &Manifest, seeds: &[u64]) -> RunPlan {
        plan_with_prompts(manifest, seeds, &BTreeMap::new())
    }

    fn plan_with_prompts(
        manifest: &Manifest,
        seeds: &[u64],
        prompts: &BTreeMap<String, String>,
    ) -> RunPlan {
        build_plan(
            manifest,
            &Paths {
                manifest_dir: "/rdm/bench".into(),
                cache_dir: "/c".into(),
                out_dir: "/o".into(),
            },
            &Tools {
                uv: "UV".into(),
                docker: "DOCKER".into(),
                claude: "CLAUDE".into(),
            },
            seeds,
            1,
            None,
            None,
            prompts,
            &RunModels::default(),
        )
    }

    #[test]
    fn an_arm_has_a_verify_command_only_when_its_image_or_its_prompt_uses_one() {
        let mut m = manifest();
        m.rdm = Some(Rdm {
            plan_root: "/rdm-plan".to_owned(),
            project: "bench".to_owned(),
            verify: "pytest -q".to_owned(),
            session_effort: None,
        });
        let arm = |name: &str, image: ArmImage, prompt_from: PromptFrom| Arm {
            name: name.to_owned(),
            image,
            prompt_from,
            ..m.arms[0].clone()
        };
        m.arms = vec![
            arm("upstream", ArmImage::Stock, PromptFrom::Scbench),
            arm("rdm", ArmImage::Rdm, PromptFrom::Scbench),
            arm("names-it", ArmImage::Stock, PromptFrom::Manifest),
            arm("does-not", ArmImage::Stock, PromptFrom::Manifest),
        ];
        let prompts = BTreeMap::from([
            ("names-it".to_owned(), "run `@RDM_VERIFY@`".to_owned()),
            ("does-not".to_owned(), "solve it".to_owned()),
        ]);
        let p = plan_with_prompts(&m, &[1], &prompts);
        let verify: Vec<_> = p
            .arms
            .iter()
            .map(|a| (a.name.as_str(), a.verify.as_deref()))
            .collect();
        assert_eq!(
            verify,
            [
                ("upstream", None),
                ("rdm", Some("pytest -q")),
                ("names-it", Some("pytest -q")),
                ("does-not", None),
            ]
        );
        assert_eq!(p.arms[2].prompt.as_deref(), Some("run `pytest -q`"));
    }

    #[test]
    fn provisioning_pins_both_checkouts() {
        let p = plan();
        assert_eq!(
            p.scbench.checkout.argv(),
            [
                "git",
                "-C",
                "/c/slop-code-bench",
                "checkout",
                "--quiet",
                "--detach",
                "1111111111111111111111111111111111111111"
            ]
        );
        assert_eq!(
            p.problems.clone.argv(),
            ["git", "clone", "--no-checkout", "R2", "/c/scb-problems"]
        );
        assert_eq!(
            p.problems.set_url.argv(),
            [
                "git",
                "-C",
                "/c/scb-problems",
                "remote",
                "set-url",
                "origin",
                "R2"
            ]
        );
        assert_eq!(
            p.rdm_sha.argv(),
            ["git", "-C", "/rdm/bench", "rev-parse", "HEAD"]
        );
        assert_eq!(
            p.probes.docker.argv(),
            ["DOCKER", "version", "--format", "{{.Server.Version}}"]
        );
    }

    #[test]
    fn model_file_lands_in_checkout_configs() {
        let p = plan();
        assert_eq!(
            p.model_file.source,
            PathBuf::from("/rdm/bench/models/m.yaml")
        );
        assert_eq!(
            p.model_file.installed,
            PathBuf::from("/c/slop-code-bench/configs/models/m.yaml")
        );
    }

    #[test]
    fn arms_carry_manifest_values() {
        let p = plan();
        assert_eq!(p.arms.len(), 2);
        let a = &p.arms[0];
        assert_eq!(
            a.run_config["model"],
            json!({"provider": "prov", "name": "mod"})
        );
        assert_eq!(a.run_config["thinking"], "low");
        assert_eq!(a.run_config["problems"], json!(["p1", "p2"]));
        assert_eq!(
            a.run_config["prompt"],
            "/c/slop-code-bench/configs/prompts/a1.jinja"
        );
        assert_eq!(a.run_config["agent"], "/o/a1/agent.yaml");
        assert_eq!(a.run_config["save_dir"], "/o/a1/seed-1");
        assert_eq!(a.run_dir, PathBuf::from("/o/a1/seed-1/output"));
        assert_eq!(a.agent_config["version"], "9.9.9");
        assert_eq!(a.agent_config["cost_limits"]["step_limit"], 7);
        assert_eq!(
            a.run.argv(),
            [
                "UV",
                "run",
                "slop-code",
                "--seed",
                "1",
                "run",
                "--config",
                "/o/a1/seed-1/run.yaml",
                "--no-evaluate",
                "--no-live-progress"
            ]
        );
        assert_eq!(
            a.eval.argv(),
            [
                "UV",
                "run",
                "slop-code",
                "--seed",
                "1",
                "eval",
                "/o/a1/seed-1/output",
                "--pass-policy",
                "core-cases",
                "--no-live-progress"
            ]
        );
        assert_eq!(a.rescore.dir, PathBuf::from("/o/a1/seed-1/rescored"));
        assert_eq!(
            a.rescore.eval.argv(),
            [
                "UV",
                "run",
                "slop-code",
                "--seed",
                "1",
                "eval",
                "/o/a1/seed-1/rescored",
                "--pass-policy",
                "core-cases",
                "--no-live-progress"
            ]
        );
        assert_eq!(a.rescore.eval.cwd, a.eval.cwd);
        assert_eq!(a.rescore.eval.env, a.eval.env);
        assert_eq!(a.run.cwd.as_deref(), Some(Path::new("/c/slop-code-bench")));
        assert_eq!(a.run.env["SCBENCH_PROBLEMS_PATH"], "/c/scb-problems");
        assert_eq!(a.eval.env["SCBENCH_HOME"], "/c/scbench-home");
        assert_eq!(p.record_path, PathBuf::from("/o/rdm-scbench-run.json"));
    }

    #[test]
    fn the_session_effort_replaces_thinking_in_rdm_arms_only() {
        let mut m = manifest();
        m.arms[1].image = ArmImage::Rdm;
        m.agent.auto_compact_window = Some(400_000);
        m.rdm = Some(Rdm {
            plan_root: "/rdm-plan".to_owned(),
            project: "bench".to_owned(),
            verify: "v".to_owned(),
            session_effort: Some(Effort::High),
        });
        let p = plan_of(&m, &[1]);
        let [stock, rdm] = &p.arms[..] else {
            panic!("two units")
        };
        assert_eq!(stock.run_config["thinking"], "low");
        assert_eq!(rdm.run_config["thinking"], "none");
        for unit in [stock, rdm] {
            assert_eq!(
                unit.agent_config["env"]["CLAUDE_CODE_AUTO_COMPACT_WINDOW"], "400000",
                "{}",
                unit.name
            );
        }

        m.rdm.as_mut().expect("[rdm]").session_effort = None;
        assert_eq!(plan_of(&m, &[1]).arms[1].run_config["thinking"], "low");
    }

    #[test]
    fn units_are_seed_major_with_per_seed_paths() {
        let p = plan_with_seeds(&[1, 2, 3]);
        let units: Vec<(u64, &str)> = p.arms.iter().map(|a| (a.seed, a.name.as_str())).collect();
        assert_eq!(
            units,
            [
                (1, "a1"),
                (1, "a2"),
                (2, "a1"),
                (2, "a2"),
                (3, "a1"),
                (3, "a2")
            ]
        );
        let a = &p.arms[3];
        assert_eq!(a.agent_config_path, PathBuf::from("/o/a2/agent.yaml"));
        assert_eq!(a.run_config_path, PathBuf::from("/o/a2/seed-2/run.yaml"));
        assert_eq!(a.run_config["save_dir"], "/o/a2/seed-2");
        assert_eq!(a.run_dir, PathBuf::from("/o/a2/seed-2/output"));
        assert_eq!(&a.eval.args[..4], ["run", "slop-code", "--seed", "2"]);
    }

    #[test]
    fn resume_command_continues_the_run_directory_with_and_without_workers() {
        let one = resume_command(
            "UV",
            Path::new("/c"),
            2,
            Path::new("/o/a1/seed-2/output"),
            1,
        );
        assert_eq!(
            one.argv(),
            [
                "UV",
                "run",
                "slop-code",
                "--seed",
                "2",
                "run",
                "--resume",
                "/o/a1/seed-2/output",
                "--no-evaluate",
                "--no-live-progress"
            ]
        );
        assert_eq!(one.cwd.as_deref(), Some(Path::new("/c/slop-code-bench")));
        assert_eq!(one.env["SCBENCH_HOME"], "/c/scbench-home");
        let four = resume_command(
            "UV",
            Path::new("/c"),
            2,
            Path::new("/o/a1/seed-2/output"),
            4,
        );
        assert_eq!(&four.args[9..], ["--num-workers", "4"]);
        let run = run_command("UV", Path::new("/c"), 2, Path::new("/o/r.yaml"), 4);
        assert_eq!(
            &run.args[4..],
            [
                "run",
                "--config",
                "/o/r.yaml",
                "--no-evaluate",
                "--no-live-progress",
                "--num-workers",
                "4"
            ]
        );
    }

    #[test]
    fn projection_multiplies_arms_seeds_and_checkpoints() {
        let got = projection(&manifest(), 3, 1);
        assert_eq!(
            got,
            Projection {
                arms: 2,
                seeds: 3,
                workers: 1,
                problems: BTreeMap::from([("p1".to_owned(), 3), ("p2".to_owned(), 2)]),
                checkpoints: 5,
                sessions: 12,
                checkpoint_runs: 30,
            }
        );
    }
}
