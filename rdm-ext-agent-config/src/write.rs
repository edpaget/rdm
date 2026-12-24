//! What `agent-config.emit` writes into a consumer's repo, or the user's
//! config directory: the skill files, the plugin tree, the instruction
//! guide and the model-specific agent definitions, followed by the
//! superseded-workflow cleanup, or the starter guidance documents.
//!
//! These are the operation's only filesystem writes (PRINCIPLE-1,
//! `docs/standards/layering.md`): the operation is local, so it runs in the
//! adapter's process and a relative destination is relative to the
//! adapter's working directory, as given.
//! Each function records what it wrote in an [`Emission`]; nothing here
//! prints.

use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{Value, json};

use crate::{
    AgentConfigOptions, CommandReference, ModelAgentFile, PI_WITHHELD_SKILLS, Platform,
    SkillOptions, SupersededOutcome, SupersededWorkflow, generate_agent_config, generate_agents,
    generate_codex_runtime, generate_codex_skills, generate_guidance_starters,
    generate_pi_extension, generate_pi_skills, generate_pi_workflows, generate_plugin_files,
    generate_skills, generate_workflows, resolve_superseded_workflows,
};

/// Why an emission stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum EmitError {
    /// The options name no destination, or one the platform has none of:
    /// the caller's mistake.
    Refused(String),
    /// A directory or file could not be written.
    Failed(String),
}

/// What an emission did: the files it wrote, in write order, those it left
/// as they were, the superseded-workflow cleanup's outcomes, and — when it
/// resolved no destination — the instruction guide itself.
#[derive(Debug, Default, Serialize)]
pub(crate) struct Emission {
    /// Every file written, in write order.
    pub(crate) written: Vec<String>,
    /// Every path it would have written that already existed, left as it
    /// was.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) kept: Vec<String>,
    /// The superseded-workflow cleanup's outcomes, in order.
    pub(crate) cleanup: Vec<Cleanup>,
    /// The instruction guide, when it was not written to a file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) content: Option<String>,
    /// The names of the skills the platform does not get because it cannot
    /// run them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) withheld: Vec<String>,
    /// The `SKILL.md` of each withheld skill that the target has all the
    /// same, from an older emission, left as it was.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) leftover: Vec<String>,
    /// Settings the user has to add to the platform's own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) settings: Option<Value>,
}

/// One superseded-workflow cleanup outcome ([`SupersededOutcome`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Cleanup {
    /// The file it concerns; for `invalid-name`, the table entry's name.
    pub(crate) path: String,
    /// `removed`, `skipped-modified`, `failed` or `invalid-name`.
    pub(crate) outcome: &'static str,
    /// Why a removal failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) error: Option<String>,
}

impl Emission {
    /// Creates `path`'s parent directories and writes `contents`, recording
    /// the path.
    fn write(&mut self, path: &Path, contents: &[u8]) -> Result<(), EmitError> {
        create_parent(path)?;
        std::fs::write(path, contents).map_err(|e| write_failed(path, &e))?;
        self.written.push(path.display().to_string());
        Ok(())
    }

    /// As [`Emission::write`], but whatever is already at `path` — a file, a
    /// directory or a symlink, dangling or not — is left alone and recorded
    /// as kept. The file is created by the same call that finds the path
    /// free, so one that appears meanwhile is kept too.
    fn write_new(&mut self, path: &Path, contents: &[u8]) -> Result<(), EmitError> {
        create_parent(path)?;
        let created = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path);
        match created {
            Ok(mut file) => {
                file.write_all(contents)
                    .map_err(|e| write_failed(path, &e))?;
                self.written.push(path.display().to_string());
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                self.kept.push(path.display().to_string());
            }
            Err(e) => return Err(write_failed(path, &e)),
        }
        Ok(())
    }

    /// Runs superseded-workflow cleanup over `workflows_dir`, recording one
    /// outcome per file it concerns.
    ///
    /// Shared by every emission that writes workflows ([`write_skills`], for
    /// Claude and for Pi, and [`write_plugin`]), so all implement the same
    /// retirement over the same decision table: an engine retired from the
    /// table is pruned from a re-emitted raw-skills tree, pi extension and
    /// plugin tree alike. Recorded, never fatal: a removal failure does not
    /// abort an otherwise successful emission, per
    /// [`resolve_superseded_workflows`]'s contract.
    fn clean(&mut self, workflows_dir: &Path, superseded_table: &[SupersededWorkflow]) {
        for outcome in resolve_superseded_workflows(workflows_dir, superseded_table) {
            self.cleanup.push(match outcome {
                SupersededOutcome::Removed { path } => Cleanup {
                    path: path.display().to_string(),
                    outcome: "removed",
                    error: None,
                },
                SupersededOutcome::SkippedModified { path } => Cleanup {
                    path: path.display().to_string(),
                    outcome: "skipped-modified",
                    error: None,
                },
                SupersededOutcome::Failed { path, error } => Cleanup {
                    path: path.display().to_string(),
                    outcome: "failed",
                    error: Some(error),
                },
                SupersededOutcome::InvalidName { name } => Cleanup {
                    path: name.to_string(),
                    outcome: "invalid-name",
                    error: None,
                },
            });
        }
    }
}

/// Creates the directory `path` is in, and its parents.
fn create_parent(path: &Path) -> Result<(), EmitError> {
    let Some(parent) = path.parent() else {
        return Ok(());
    };
    std::fs::create_dir_all(parent).map_err(|e| {
        EmitError::Failed(format!(
            "failed to create directory {}: {e}",
            parent.display()
        ))
    })
}

fn write_failed(path: &Path, error: &std::io::Error) -> EmitError {
    EmitError::Failed(format!("failed to write {}: {error}", path.display()))
}

/// Writes each starter guidance document ([`generate_guidance_starters`])
/// under `dir`, leaving alone any whose path is taken.
///
/// # Errors
///
/// [`EmitError::Failed`] when a file cannot be written.
pub(crate) fn write_guidance_starters(
    emission: &mut Emission,
    dir: &Path,
) -> Result<(), EmitError> {
    for starter in generate_guidance_starters() {
        emission.write_new(&dir.join(starter.file_name), starter.content.as_bytes())?;
    }
    Ok(())
}

/// Writes each model-specific agent definition under `agents_dir`.
///
/// # Errors
///
/// [`EmitError::Failed`] when a file cannot be written.
pub(crate) fn write_model_agents(
    emission: &mut Emission,
    agents_dir: &Path,
    model_agents: &[ModelAgentFile],
) -> Result<(), EmitError> {
    for agent in model_agents {
        emission.write(
            &agents_dir.join(&agent.relative_path),
            agent.content.as_bytes(),
        )?;
    }
    Ok(())
}

/// The settings with which pi runs Claude over ACP, for `settings.json`.
///
/// Claude gives up on a call of an MCP tool after a minute, and on a silent
/// one after five. One of rdm's builds or `Workflow` calls takes longer, so
/// the limits are 7 days and none.
fn pi_acp_settings() -> Value {
    const SEVEN_DAYS_MS: &str = "604800000";
    json!({ "acp": { "agents": { "claude": {
        "command": "claude-agent-acp",
        "env": {
            "MCP_TOOL_TIMEOUT": SEVEN_DAYS_MS,
            "MCP_TIMEOUT": SEVEN_DAYS_MS,
            "CLAUDE_CODE_MCP_TOOL_IDLE_TIMEOUT": "0",
        },
    } } } })
}

/// Writes the Claude Code, Codex or Pi skill files.
///
/// When the target is [`Platform::Claude`] and the output is a project
/// directory (`out`, not `user`), this also writes the autonomous lane's
/// Workflow-tool scripts under `<out>/.claude/workflows/` and the custom
/// agent definitions under `<out>/.claude/agents/` — the static ones
/// ([`generate_agents`]) followed by `model_agents`, the model-specific
/// ones the plan repo's `[models]` policy needs — then runs the
/// superseded-workflow cleanup over the workflows directory. The scripts
/// drive one checked-out repo and its worktrees, so `--user` does not get
/// them. A Codex emission also writes the Node runtime beside its skills.
///
/// A Pi emission, for a project or a user, also writes the extension
/// `extensions/rdm/` beside its skills, with the scripts it runs in its
/// `workflows/`, and runs the same cleanup there: the extension offers every
/// script it finds. It records the skills pi does not get
/// ([`PI_WITHHELD_SKILLS`]), those among them that an older emission left in
/// the target, which may have been edited and so stay, and the settings that
/// connect Claude to pi.
///
/// `superseded_table` is a parameter, not [`crate::SUPERSEDED_WORKFLOWS`]
/// read directly, so a test can inject a table; the operation passes the
/// shipped one.
///
/// # Errors
///
/// [`EmitError::Refused`] when neither `out` nor `user` resolves a
/// directory or the platform has no skills; [`EmitError::Failed`] when a
/// file cannot be written. A cleanup failure is recorded, never an error.
pub(crate) fn write_skills(
    emission: &mut Emission,
    platform: Platform,
    opts: &SkillOptions,
    user: bool,
    out: Option<&Path>,
    superseded_table: &[SupersededWorkflow],
    model_agents: &[ModelAgentFile],
) -> Result<(), EmitError> {
    let (skills_root, base_dir): (PathBuf, PathBuf) = if user {
        let root = platform
            .user_level_skills_dir()
            .map_err(EmitError::Refused)?;
        let base = platform.user_level_dir().map_err(EmitError::Refused)?;
        (root, base)
    } else {
        let dir = out.ok_or_else(|| {
            EmitError::Refused(
                "--skills requires --out or --user to specify the output directory".to_string(),
            )
        })?;
        let sub = platform.project_skills_subdir().ok_or_else(|| {
            EmitError::Refused(
                "--skills is only supported for the claude, codex and pi platforms".to_string(),
            )
        })?;
        (dir.join(sub), dir.to_path_buf())
    };
    let skill_files = match platform {
        Platform::Codex => generate_codex_skills(opts),
        Platform::Pi => generate_pi_skills(opts),
        _ => generate_skills(opts),
    };
    for skill in &skill_files {
        emission.write(
            &skills_root.join(skill.relative_path),
            skill.content.as_bytes(),
        )?;
    }
    if platform == Platform::Codex {
        let runtime_dir = skills_root
            .parent()
            .expect("skills have a parent")
            .join("rdm-runtime");
        for asset in generate_codex_runtime() {
            emission.write(
                &runtime_dir.join(asset.relative_path),
                asset.content.as_bytes(),
            )?;
        }
    }
    if platform == Platform::Pi {
        let extension_dir = skills_root
            .parent()
            .expect("skills have a parent")
            .join("extensions/rdm");
        for file in generate_pi_extension() {
            emission.write(
                &extension_dir.join(file.relative_path),
                file.content.as_bytes(),
            )?;
        }
        let workflows_dir = extension_dir.join("workflows");
        for workflow in generate_pi_workflows() {
            emission.write(
                &workflows_dir.join(workflow.relative_path),
                workflow.content.as_bytes(),
            )?;
        }
        emission.clean(&workflows_dir, superseded_table);
        emission.withheld = PI_WITHHELD_SKILLS.map(String::from).to_vec();
        emission.leftover = PI_WITHHELD_SKILLS
            .iter()
            .map(|name| skills_root.join(name).join("SKILL.md"))
            .filter(|path| path.exists())
            .map(|path| path.display().to_string())
            .collect();
        emission.settings = Some(pi_acp_settings());
    }
    if platform == Platform::Claude && !user {
        let workflows_dir = base_dir.join(".claude/workflows");
        for workflow in generate_workflows() {
            emission.write(
                &workflows_dir.join(workflow.relative_path),
                workflow.content.as_bytes(),
            )?;
        }
        let agents_dir = base_dir.join(".claude/agents");
        for agent in generate_agents() {
            emission.write(
                &agents_dir.join(agent.relative_path),
                agent.content.as_bytes(),
            )?;
        }
        write_model_agents(emission, &agents_dir, model_agents)?;
        emission.clean(&workflows_dir, superseded_table);
    }
    Ok(())
}

/// Writes the Claude Code plugin tree (manifest, `skills/`, `workflows/`
/// and `agents/`) under `out`, then runs the same superseded-workflow
/// cleanup over its `workflows/` directory that [`write_skills`] runs over
/// `.claude/workflows/`.
///
/// `superseded_table` is a parameter for the reason it is in
/// [`write_skills`].
///
/// # Errors
///
/// [`EmitError::Refused`] without `out`; [`EmitError::Failed`] when a file
/// cannot be written. A cleanup failure is recorded, never an error.
pub(crate) fn write_plugin(
    emission: &mut Emission,
    opts: &SkillOptions,
    out: Option<&Path>,
    superseded_table: &[SupersededWorkflow],
) -> Result<(), EmitError> {
    let dir = out.ok_or_else(|| {
        EmitError::Refused("--plugin requires --out to specify the output directory".to_string())
    })?;
    for file in &generate_plugin_files(opts) {
        emission.write(&dir.join(&file.relative_path), file.content.as_bytes())?;
    }
    emission.clean(&dir.join("workflows"), superseded_table);
    Ok(())
}

/// Writes the instruction guide, ending with `reference`, to the
/// platform's user-level path (`user`) or its conventional path under
/// `out`, or — with neither — keeps it as the emission's content.
///
/// # Errors
///
/// [`EmitError::Refused`] when the user-level path cannot be resolved;
/// [`EmitError::Failed`] when the file cannot be written.
pub(crate) fn write_instruction(
    emission: &mut Emission,
    platform: Platform,
    project: Option<String>,
    reference: CommandReference,
    user: bool,
    out: Option<&Path>,
) -> Result<(), EmitError> {
    let resolved: Option<PathBuf> = if user {
        Some(
            platform
                .user_level_instruction_path()
                .map_err(EmitError::Refused)?,
        )
    } else {
        out.map(|dir| dir.join(platform.conventional_path()))
    };
    let content = generate_agent_config(&AgentConfigOptions {
        platform,
        project,
        reference,
    });
    match resolved {
        Some(path) => emission.write(&path, content.as_bytes())?,
        None => emission.content = Some(content),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SUPERSEDED_WORKFLOWS;

    fn options() -> SkillOptions {
        SkillOptions {
            project: Some("distro-check".to_string()),
        }
    }

    #[test]
    fn write_creates_parent_dirs_and_records_the_path() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested/deep/file.txt");
        let mut emission = Emission::default();
        emission.write(&path, b"hello world").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"hello world");
        assert_eq!(emission.written, [path.display().to_string()]);
    }

    #[test]
    fn write_overwrites_an_existing_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("file.txt");
        let mut emission = Emission::default();
        emission.write(&path, b"first").unwrap();
        emission.write(&path, b"second").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "second");
    }

    #[cfg(unix)]
    #[test]
    fn write_new_leaves_a_symlink_and_a_directory_alone() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("elsewhere.md");
        let link = dir.path().join("link.md");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let taken = dir.path().join("directory.md");
        std::fs::create_dir(&taken).unwrap();

        let mut emission = Emission::default();
        emission.write_new(&link, b"starter").unwrap();
        emission.write_new(&taken, b"starter").unwrap();

        assert!(!target.exists(), "nothing is written through the link");
        assert_eq!(std::fs::read_link(&link).unwrap(), target);
        assert!(taken.is_dir());
        assert!(emission.written.is_empty());
        assert_eq!(
            emission.kept,
            [link.display().to_string(), taken.display().to_string()]
        );
    }

    /// A `Failed` superseded-workflow cleanup outcome (e.g. a permission
    /// error on the unlink) never aborts the emission: `write_skills` still
    /// succeeds, and the emitted workflow files still land with their
    /// generated content.
    #[test]
    #[cfg(unix)]
    fn write_skills_failed_cleanup_does_not_abort_emit() {
        use std::os::unix::fs::PermissionsExt;

        let out_dir = tempfile::tempdir().unwrap();
        let out = out_dir.path().to_path_buf();
        let workflows_dir = out.join(".claude/workflows");
        std::fs::create_dir_all(&workflows_dir).unwrap();

        // A stale file whose content matches a known fingerprint in the
        // synthetic table below (SHA-256 of the exact bytes written here).
        let stale_content = b"stale-old-content-for-cli-failed-cleanup-test\n";
        let stale_path = workflows_dir.join("stale-old.js");
        std::fs::write(&stale_path, stale_content).unwrap();
        const STALE_DIGEST: &str =
            "817fb92cc9636eafeca8496fbceee4c9523cda22174939637ee7067b01370298";

        // The conventionally named workflow files exist already, so the
        // overwrite below needs write permission on each file only, not on
        // the directory, as a real re-emission does.
        for workflow in generate_workflows() {
            std::fs::write(workflows_dir.join(workflow.relative_path), b"placeholder").unwrap();
        }

        // Removing a file needs write and execute on its directory: a
        // read-only, traversable directory makes the cleanup's unlink fail.
        std::fs::set_permissions(&workflows_dir, std::fs::Permissions::from_mode(0o555)).unwrap();

        let table = [SupersededWorkflow {
            name: "stale-old.js",
            fingerprints: &[STALE_DIGEST],
            successor: None,
        }];

        let mut emission = Emission::default();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            write_skills(
                &mut emission,
                Platform::Claude,
                &options(),
                false,
                Some(&out),
                &table,
                &[],
            )
        }));

        // Restored unconditionally, so the temp directory is removed
        // whatever the assertions below find.
        std::fs::set_permissions(&workflows_dir, std::fs::Permissions::from_mode(0o755)).unwrap();

        let write_result = result.expect("write_skills must not panic");
        assert!(
            write_result.is_ok(),
            "a Failed cleanup outcome must not abort the emit: {write_result:?}"
        );
        assert!(stale_path.exists(), "the unlink failed, so the file stays");
        assert_eq!(emission.cleanup.len(), 1, "{:?}", emission.cleanup);
        assert_eq!(emission.cleanup[0].outcome, "failed");
        assert!(emission.cleanup[0].error.is_some());
        for workflow in generate_workflows() {
            let written =
                std::fs::read(workflows_dir.join(workflow.relative_path)).unwrap_or_else(|e| {
                    panic!("expected {} to be written: {e}", workflow.relative_path)
                });
            assert_eq!(
                written,
                workflow.content.as_bytes(),
                "{} is rewritten despite the Failed cleanup outcome",
                workflow.relative_path
            );
        }
    }

    /// `write_skills` emits every shipped agent definition — the mechanical
    /// agent and the `rdm-effort-<level>` ones — under `.claude/agents/`,
    /// each byte-identical to `generate_agents()`.
    #[test]
    fn write_skills_emits_agent_definitions() {
        let agents = generate_agents();
        assert!(
            agents
                .iter()
                .any(|a| a.relative_path == "rdm-mechanical.md")
                && agents
                    .iter()
                    .any(|a| a.relative_path == "rdm-effort-high.md"),
            "the mechanical and effort agents must both be shipped"
        );

        let out_dir = tempfile::tempdir().unwrap();
        let out = out_dir.path().to_path_buf();
        let mut emission = Emission::default();
        write_skills(
            &mut emission,
            Platform::Claude,
            &options(),
            false,
            Some(&out),
            &[],
            &[],
        )
        .unwrap();

        for agent in agents {
            let agent_path = out.join(".claude/agents").join(agent.relative_path);
            let written = std::fs::read_to_string(&agent_path)
                .unwrap_or_else(|e| panic!("expected {} to be written: {e}", agent_path.display()));
            assert_eq!(written, agent.content, "{}", agent.relative_path);
            assert!(emission.written.contains(&agent_path.display().to_string()));
        }
    }

    #[test]
    fn write_skills_and_write_plugin_refuse_without_a_destination() {
        let mut emission = Emission::default();
        let skills = write_skills(
            &mut emission,
            Platform::Claude,
            &options(),
            false,
            None,
            SUPERSEDED_WORKFLOWS,
            &[],
        );
        assert!(
            matches!(&skills, Err(EmitError::Refused(m)) if m.contains("--skills requires --out or --user")),
            "{skills:?}"
        );
        let plugin = write_plugin(&mut emission, &options(), None, &[]);
        assert!(
            matches!(&plugin, Err(EmitError::Refused(m)) if m.contains("--plugin requires --out")),
            "{plugin:?}"
        );
        assert!(emission.written.is_empty());
    }

    #[test]
    fn write_plugin_writes_manifest_skills_and_workflows() {
        let dir = tempfile::tempdir().unwrap();
        let mut emission = Emission::default();
        write_plugin(&mut emission, &options(), Some(dir.path()), &[]).unwrap();

        let manifest_path = dir.path().join(".claude-plugin/plugin.json");
        let manifest: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&manifest_path).unwrap()).unwrap();
        assert_eq!(manifest["name"], "rdm");
        assert!(dir.path().join("skills/roadmap/SKILL.md").exists());
        assert!(!dir.path().join("skills/rdm-roadmap").exists());
        assert!(
            dir.path()
                .join("workflows/rdm-wf-review-refute-fix.js")
                .exists()
        );
        // The retired dispatch engine is emitted by nothing.
        assert!(
            !dir.path()
                .join("workflows/rdm-wf-dispatch-phase.js")
                .exists()
        );
        assert_eq!(
            emission.written.len(),
            generate_plugin_files(&options()).len()
        );
    }

    /// `--plugin` re-emission prunes a superseded engine from the plugin
    /// tree's `workflows/` directory, exactly as `--skills` does from
    /// `.claude/workflows/`; a file the consumer wrote, or one the table
    /// names whose content they changed, survives.
    #[test]
    fn write_plugin_prunes_superseded_workflows_and_spares_unrelated_files() {
        let dir = tempfile::tempdir().unwrap();
        let workflows_dir = dir.path().join("workflows");
        std::fs::create_dir_all(&workflows_dir).unwrap();

        let stale_content = b"stale-old-content-for-cli-failed-cleanup-test\n";
        let stale_path = workflows_dir.join("stale-old.js");
        std::fs::write(&stale_path, stale_content).unwrap();
        const STALE_DIGEST: &str =
            "817fb92cc9636eafeca8496fbceee4c9523cda22174939637ee7067b01370298";

        let modified_path = workflows_dir.join("stale-modified.js");
        std::fs::write(&modified_path, b"consumer edited this\n").unwrap();
        let unrelated_path = workflows_dir.join("custom-local.js");
        std::fs::write(&unrelated_path, b"// a consumer's own engine\n").unwrap();

        let table = [
            SupersededWorkflow {
                name: "stale-old.js",
                fingerprints: &[STALE_DIGEST],
                successor: None,
            },
            SupersededWorkflow {
                name: "stale-modified.js",
                fingerprints: &[STALE_DIGEST],
                successor: None,
            },
        ];

        let mut emission = Emission::default();
        write_plugin(&mut emission, &options(), Some(dir.path()), &table).unwrap();

        assert!(
            !stale_path.exists(),
            "a matching superseded engine is pruned"
        );
        assert!(modified_path.exists(), "a modified table-named file stays");
        assert!(
            unrelated_path.exists(),
            "a file the table never names stays"
        );
        let outcomes: Vec<&str> = emission.cleanup.iter().map(|c| c.outcome).collect();
        assert!(outcomes.contains(&"removed"), "{outcomes:?}");
        assert!(outcomes.contains(&"skipped-modified"), "{outcomes:?}");
        assert!(
            dir.path()
                .join("workflows/rdm-wf-review-refute-fix.js")
                .exists()
        );
    }

    #[test]
    fn write_instruction_keeps_the_guide_without_a_destination() {
        let mut emission = Emission::default();
        write_instruction(
            &mut emission,
            Platform::Claude,
            Some("demo".to_string()),
            CommandReference::default(),
            false,
            None,
        )
        .unwrap();
        assert!(emission.written.is_empty());
        assert_eq!(
            emission.content.as_deref(),
            Some(
                generate_agent_config(&AgentConfigOptions {
                    platform: Platform::Claude,
                    project: Some("demo".to_string()),
                    reference: CommandReference::default(),
                })
                .as_str()
            )
        );
    }
}
