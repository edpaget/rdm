use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use clap::CommandFactory;
use rdm_core::config::GlobalConfig;
use rdm_core::store::MemoryStore;
use rdm_ext_agent_config::{
    self as agent_config, AgentConfigOptions, CommandReference, ModelAgent, ModelAgentFile,
    Platform, SkillOptions,
};
use rdm_host::{CallContext, Ports};

use crate::command_reference::command_reference;
use crate::{Cli, extensions, paths};

/// Generates agent configuration for AI coding assistants.
///
/// `global` is the global config: in instruction mode the extension host
/// built from it ([`extensions::host`]) supplies the guide's command
/// reference, every operation registered with it beside the command that
/// runs it. `--skills` (Claude, `--out`) and `--agents` build the same host
/// to ask the models extension for the model-specific agent definitions to
/// emit; `--plugin` builds none.
///
/// `root` is the resolved plan repo root. Its `[models]` policy (loaded
/// strictly, with the global config's, as `rdm model` loads it) drives
/// those model-specific agent definitions; no other mode reads config.
///
/// # Errors
///
/// Returns an error if the platform is unknown, an unsupported flag
/// combination is given, the `[models]` config is invalid (`--skills` for
/// Claude with `--out`, and `--agents`), or any output file cannot be
/// written.
#[allow(clippy::too_many_arguments)]
pub fn run(
    platform: String,
    project: Option<String>,
    out: Option<PathBuf>,
    principles_file: Option<String>,
    skills: bool,
    user: bool,
    plugin: bool,
    agents: bool,
    root: &Path,
    global: &GlobalConfig,
) -> Result<()> {
    let platform: Platform = platform.parse().map_err(|e: String| anyhow!(e))?;
    if plugin && platform == Platform::Codex {
        bail!(
            "Codex plugin emission is not implemented; use agent-config codex --skills --out <dir> for the supported manual lane."
        );
    }

    // `--plugin` is Claude-only: on any other platform the emit is rejected
    // with the plugin-specific "only supported for claude" message.
    if plugin && platform != Platform::Claude {
        bail!("--plugin is only supported for the claude platform by rdm.");
    }

    if plugin && user {
        bail!(
            "--plugin cannot be combined with --user: a plugin reaches ~/.claude by \
             installation (`claude plugin marketplace add` / `claude plugin install`), not by \
             rdm writing into the user directory. Use --out <dir> and install the emitted tree \
             instead."
        );
    }

    if agents {
        if platform != Platform::Claude {
            bail!("--agents is only supported for the claude platform");
        }
        let dir = out
            .as_ref()
            .ok_or_else(|| anyhow!("--agents requires --out"))?;
        let model_agents = generate_model_agents(root, global)?;
        if model_agents.is_empty() {
            eprintln!(
                "note: the [models] policy resolves only to Claude aliases; no model-specific \
                 agent definitions are needed"
            );
        }
        write_model_agents(&dir.join(".claude/agents"), &model_agents)?;
    } else if plugin {
        write_plugin(
            project,
            principles_file,
            &out,
            agent_config::SUPERSEDED_WORKFLOWS,
        )?;
    } else if skills {
        // Generated before anything is written, so a `[models]` config error
        // aborts the whole emit.
        let model_agents = if platform == Platform::Claude && !user {
            generate_model_agents(root, global)?
        } else {
            Vec::new()
        };
        write_skills(
            platform,
            project,
            principles_file,
            user,
            &out,
            agent_config::SUPERSEDED_WORKFLOWS,
            &model_agents,
        )?;
    } else {
        let reference = CommandReference {
            entries: command_reference(&extensions::host(global), &Cli::command())
                .into_iter()
                .map(|entry| agent_config::ReferenceEntry {
                    operation: entry.operation,
                    command: entry.command,
                })
                .collect(),
        };
        write_instruction(platform, project, principles_file, reference, user, &out)?;
    }

    Ok(())
}

/// Renders the model-specific agent definitions the plan repo's
/// `[models]` policy at `root` needs ([`agent_config::render_model_agents`]),
/// asking the models extension which they are (its `model.agents`
/// operation).
///
/// The operation runs over a memory store holding only `root`'s `rdm.toml`,
/// so it needs no plan repo: agent-config runs before `rdm init` too. It
/// loads the `[models]` table strictly, with the loader `rdm model` uses
/// ([`rdm_ext_models::config::load_strict`]). When it fails, that loader
/// is run again through [`paths::load_model_config_strict`] to word the
/// failure, so a refused config is reported as `rdm model` reports it,
/// naming the file; the operation's own error names only a global one.
/// The operation's warnings (an unknown `[models]` key) are printed on
/// stderr here, before anything is written.
///
/// # Errors
///
/// Returns an error if the repo or global config is invalid, or the
/// operation fails or returns something other than a list of agents.
fn generate_model_agents(root: &Path, global: &GlobalConfig) -> Result<Vec<ModelAgentFile>> {
    let config_path = root.join("rdm.toml");
    let mut store = match std::fs::read_to_string(&config_path) {
        Ok(text) => MemoryStore::with_contents(vec![("rdm.toml", text.as_str())]),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => MemoryStore::new(),
        Err(e) => {
            return Err(e).with_context(|| format!("failed to read {}", config_path.display()));
        }
    };
    let context = CallContext::new(None);
    let outcome = match extensions::host(global).call(
        Ports::new(&mut store, &context),
        "model.agents",
        serde_json::json!({}),
    ) {
        Ok(outcome) => outcome,
        Err(err) => {
            paths::load_model_config_strict(root)?;
            return Err(anyhow!("{err}"));
        }
    };
    // Before any file is written or `Wrote …` line printed.
    super::op::print_warnings(&outcome.warnings);
    let agents: Vec<ModelAgent> = serde_json::from_value(outcome.output["agents"].clone())
        .context("model.agents returned no list of agents")?;
    Ok(agent_config::render_model_agents(&agents))
}

/// Writes each generated model-specific agent definition under `agents_dir`.
///
/// # Errors
///
/// Returns an error if a file write fails.
fn write_model_agents(agents_dir: &Path, model_agents: &[ModelAgentFile]) -> Result<()> {
    for agent in model_agents {
        write_output(
            &agents_dir.join(&agent.relative_path),
            agent.content.as_bytes(),
        )?;
    }
    Ok(())
}

/// Creates `path`'s parent directories, writes `contents`, and prints the
/// conventional `Wrote <path>` line.
///
/// # Errors
///
/// Returns an error if creating the parent directory or writing the file
/// fails.
fn write_output(path: &Path, contents: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("failed to create directory {}", parent.display()))?;
    }
    std::fs::write(path, contents)
        .with_context(|| format!("failed to write {}", path.display()))?;
    println!("Wrote {}", path.display());
    Ok(())
}

/// Writes the Claude Code / Pi skill files.
///
/// When the target is `Platform::Claude` and the output is a project
/// directory (`--out`, not `--user`), this also emits the autonomous-lane
/// Workflow-tool scripts under `<base_dir>/.claude/workflows/` and the
/// custom-agent definitions under `<base_dir>/.claude/agents/` — the static
/// ones ([`agent_config::generate_agents`]) followed by `model_agents`, the
/// model-specific definitions the plan repo's `[models]` policy needs
/// ([`agent_config::render_model_agents`], generated by [`run`] before
/// anything is written) — then runs superseded-workflow cleanup
/// over the workflows directory
/// (`agent_config::resolve_superseded_workflows` against the shipped
/// `agent_config::SUPERSEDED_WORKFLOWS` table) and reports one line per
/// removed or skipped-as-modified file. This is intentionally narrower than
/// the skills surface:
///
/// - **Claude-only**: Pi has no Workflow-tool runtime, so `--skills` against
///   `Platform::Pi` writes only `.pi/skills`, never a workflows or agents
///   directory, and never runs cleanup.
/// - **`--out`-only, not `--user`**: the shipped scripts are project-scoped —
///   they drive one checked-out repo and its worktrees, using the rdm
///   executable and plan project supplied to them at run time (`rdmBin` /
///   `project`). That only makes sense relative to a specific checkout, so
///   they are never written to a user-global location like
///   `~/.claude/workflows`, and cleanup never runs against `--user` either.
///   The same reasoning applies to `.claude/agents/`.
///
/// # Errors
///
/// Returns an error if neither `--out` nor `--user` resolves an output
/// directory, the platform does not support skills, or a file write fails.
/// A superseded-workflow removal failure is never surfaced as an error here
/// — it is reported on stdout and otherwise ignored, per
/// [`agent_config::resolve_superseded_workflows`]'s contract.
///
/// `superseded_table` is threaded through (rather than reading
/// [`agent_config::SUPERSEDED_WORKFLOWS`] directly) so tests can inject a
/// synthetic non-empty table and observe that a `Failed` cleanup outcome
/// never aborts the emit; `run` always passes the shipped production table.
fn write_skills(
    platform: Platform,
    project: Option<String>,
    principles_file: Option<String>,
    user: bool,
    out: &Option<PathBuf>,
    superseded_table: &[agent_config::SupersededWorkflow],
    model_agents: &[ModelAgentFile],
) -> Result<()> {
    // Resolve the skills root and the base dir the workflows/agents
    // directories hang off.
    // --user → ~/.claude/skills or ~/.pi/agent/skills (base dir is
    // platform.user_level_dir()). --out <dir> → <dir>/<project_skills_subdir>
    // (base dir is <dir>). Other platforms reject --skills.
    let (skills_root, base_dir): (PathBuf, PathBuf) = if user {
        let root_path = platform.user_level_skills_dir().map_err(|e| anyhow!(e))?;
        let base = platform.user_level_dir().map_err(|e| anyhow!(e))?;
        (root_path, base)
    } else {
        let dir = out.as_ref().ok_or_else(|| {
            anyhow!("--skills requires --out or --user to specify the output directory")
        })?;
        let sub = platform.project_skills_subdir().ok_or_else(|| {
            anyhow!("--skills is only supported for the claude, codex and pi platforms")
        })?;
        (dir.join(sub), dir.clone())
    };
    let opts = SkillOptions {
        project,
        principles_file,
    };
    let skill_files = if platform == Platform::Codex {
        eprintln!("{}", agent_config::CODEX_SUPPORT_NOTE);
        agent_config::generate_codex_skills(&opts)
    } else {
        agent_config::generate_skills(&opts)
    };
    for skill in &skill_files {
        let path = skills_root.join(skill.relative_path);
        write_output(&path, skill.content.as_bytes())?;
    }
    if platform == Platform::Codex {
        let runtime_dir = skills_root
            .parent()
            .expect("skills have a parent")
            .join("rdm-runtime");
        for asset in agent_config::generate_codex_runtime() {
            write_output(
                &runtime_dir.join(asset.relative_path),
                asset.content.as_bytes(),
            )?;
        }
    }
    // Workflow-tool scripts (and their custom-agent definitions) are
    // Claude-only (Pi has no Workflow-tool runtime) and --out-only (not
    // --user; see the doc comment above for why).
    if platform == Platform::Claude && !user {
        let workflows_dir = base_dir.join(".claude/workflows");
        for workflow in agent_config::generate_workflows() {
            let path = workflows_dir.join(workflow.relative_path);
            write_output(&path, workflow.content.as_bytes())?;
        }
        let agents_dir = base_dir.join(".claude/agents");
        for agent in agent_config::generate_agents() {
            let path = agents_dir.join(agent.relative_path);
            write_output(&path, agent.content.as_bytes())?;
        }
        write_model_agents(&agents_dir, model_agents)?;
        report_superseded_cleanup(&workflows_dir, superseded_table);
    }
    Ok(())
}

/// Runs superseded-workflow cleanup over `workflows_dir` and reports one line
/// per outcome on stdout.
///
/// Shared by both emission adapters ([`write_skills`] and [`write_plugin`]) so
/// the two implement the *same* retirement semantics over the same core
/// decision table — an engine retired from the table is pruned from a re-emitted
/// raw-skills tree and a re-emitted plugin tree alike.
///
/// Reported, never fatal: a removal failure must not abort an
/// otherwise-successful emit, per
/// [`agent_config::resolve_superseded_workflows`]'s contract. That is why this
/// returns `()` rather than a `Result`.
fn report_superseded_cleanup(
    workflows_dir: &Path,
    superseded_table: &[agent_config::SupersededWorkflow],
) {
    for outcome in agent_config::resolve_superseded_workflows(workflows_dir, superseded_table) {
        match outcome {
            agent_config::SupersededOutcome::Removed { path } => {
                println!("Removed {}", path.display());
            }
            agent_config::SupersededOutcome::SkippedModified { path } => {
                println!(
                    "Skipped {} (content modified since emission; left in place)",
                    path.display()
                );
            }
            agent_config::SupersededOutcome::Failed { path, error } => {
                println!("Failed to remove {}: {error}", path.display());
            }
            agent_config::SupersededOutcome::InvalidName { name } => {
                println!(
                    "Skipped {name} (invalid superseded-workflow table entry name; not a bare filename)"
                );
            }
        }
    }
}

/// Writes the Claude Code plugin tree (manifest + `skills/` + `workflows/`) to `--out <dir>`.
///
/// `--user` is rejected earlier in [`run`], so the only destination this
/// function resolves is `out`. Modeled on [`write_skills`], but simpler: the
/// plugin bytes are already fully computed by
/// [`agent_config::generate_plugin_files`], so the write itself is a single
/// loop with no platform branching and no workflow-directory special-casing.
///
/// It does, however, run the **same** superseded-workflow cleanup pass over the
/// emitted tree's `workflows/` directory that [`write_skills`] runs over
/// `.claude/workflows/`, through the shared [`report_superseded_cleanup`]
/// helper. Both adapters sit over one core decision table
/// ([`agent_config::SUPERSEDED_WORKFLOWS`]), so an engine retired from that
/// table is pruned from a re-emitted plugin tree exactly as it is from a
/// re-emitted raw-skills tree — re-emitting is enough, and a stale
/// `workflows/<retired>.js` never has to be deleted by hand. Cleanup is
/// reported and never fatal, per
/// [`agent_config::resolve_superseded_workflows`]'s contract.
///
/// # Errors
///
/// Returns an error if `--out` was not supplied, or a file write fails.
/// A superseded-workflow removal failure is never surfaced as an error here —
/// it is reported on stdout and otherwise ignored.
///
/// `superseded_table` is threaded through (rather than reading
/// [`agent_config::SUPERSEDED_WORKFLOWS`] directly) for the same reason it is
/// in [`write_skills`]: so tests can inject a synthetic table. `run` always
/// passes the shipped production table.
fn write_plugin(
    project: Option<String>,
    principles_file: Option<String>,
    out: &Option<PathBuf>,
    superseded_table: &[agent_config::SupersededWorkflow],
) -> Result<()> {
    let dir = out
        .as_ref()
        .ok_or_else(|| anyhow!("--plugin requires --out to specify the output directory"))?;
    let files = agent_config::generate_plugin_files(&SkillOptions {
        project,
        principles_file,
    });
    for file in &files {
        let path = dir.join(&file.relative_path);
        write_output(&path, file.content.as_bytes())?;
    }
    // Same retirement semantics as write_skills, over the plugin tree's own
    // workflows directory (a plugin-root sibling of skills/, not under
    // .claude/).
    report_superseded_cleanup(&dir.join("workflows"), superseded_table);
    Ok(())
}

/// Writes the instruction file, or prints the instruction content to stdout
/// when no output directory is resolved, its guide ending with `reference`.
///
/// # Errors
///
/// Returns an error if a user-level path cannot be resolved or a file write
/// fails.
fn write_instruction(
    platform: Platform,
    project: Option<String>,
    principles_file: Option<String>,
    reference: CommandReference,
    user: bool,
    out: &Option<PathBuf>,
) -> Result<()> {
    // Resolve the instruction file path. --user uses the platform-aware
    // user-level path (which handles Pi's asymmetric layout); --out joins the
    // conventional path under the supplied directory.
    let resolved: Option<PathBuf> = if user {
        Some(
            platform
                .user_level_instruction_path()
                .map_err(|e| anyhow!(e))?,
        )
    } else {
        out.as_ref()
            .map(|dir| dir.join(platform.conventional_path()))
    };

    let content = agent_config::generate_agent_config(&AgentConfigOptions {
        platform,
        project,
        principles_file,
        reference,
    });
    if let Some(path) = resolved {
        write_output(&path, content.as_bytes())?;
    } else {
        print!("{content}");
    }
    Ok(())
}
