//! Agent configuration generation for AI coding assistants.
//!
//! Generates platform-specific instruction files that teach AI agents
//! how to interact with `rdm` via its CLI.

use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;

/// Target platform for agent configuration output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    /// Claude Code (`CLAUDE.md`)
    Claude,
    /// Cross-agent standard (`AGENTS.md`)
    AgentsMd,
    /// OpenAI Codex (`AGENTS.md` and `.agents/skills`)
    Codex,
    /// Cursor IDE (`.cursor/rules/rdm.mdc`)
    Cursor,
    /// GitHub Copilot (`.github/copilot-instructions.md`)
    Copilot,
    /// Pi coding agent (`.pi/AGENTS.md`)
    Pi,
}

impl Platform {
    /// Returns the conventional file path for this platform's instruction file.
    pub fn conventional_path(&self) -> &'static str {
        match self {
            Platform::Claude => "CLAUDE.md",
            Platform::AgentsMd => "AGENTS.md",
            Platform::Codex => "AGENTS.md",
            Platform::Cursor => ".cursor/rules/rdm.mdc",
            Platform::Copilot => ".github/copilot-instructions.md",
            Platform::Pi => ".pi/AGENTS.md",
        }
    }

    /// Returns the user-level base directory for this platform.
    ///
    /// This is the directory that plays the same role as `--out` but for
    /// user-global configuration. The instruction file will be written at
    /// `user_level_dir() / conventional_path()`, just as `--out` writes to
    /// `out / conventional_path()`.
    ///
    /// | Platform   | Directory        |
    /// |------------|------------------|
    /// | Claude     | `~/.claude/`     |
    /// | AgentsMd   | `~/.claude/`     |
    /// | Codex      | `$CODEX_HOME` or `~/.codex/` |
    /// | Cursor     | `~/`             |
    /// | Copilot    | `~/`             |
    /// | Pi         | `~/.pi/agent`    |
    ///
    /// # Errors
    ///
    /// Returns an error if the home directory cannot be determined.
    pub fn user_level_dir(&self) -> Result<PathBuf, String> {
        if *self == Platform::Codex
            && let Some(dir) = std::env::var_os("CODEX_HOME").filter(|v| !v.is_empty())
        {
            return Ok(PathBuf::from(dir));
        }
        let home = home_dir()?;
        let dir = match self {
            // conventional_path is "CLAUDE.md" / "AGENTS.md" — flat file, so base is ~/.claude/
            Platform::Claude | Platform::AgentsMd => home.join(".claude"),
            Platform::Codex => home.join(".codex"),
            // conventional_path is ".cursor/rules/rdm.mdc" — includes subdirs
            Platform::Cursor => home,
            // conventional_path is ".github/copilot-instructions.md" — includes subdir
            Platform::Copilot => home,
            // Pi loads AGENTS.md from ~/.pi/agent/ (note: not symmetric with project path)
            Platform::Pi => home.join(".pi/agent"),
        };
        Ok(dir)
    }

    /// Returns the configured path to the user-level instruction file for this platform.
    ///
    /// Environment paths are preserved, not canonicalized. The result is absolute
    /// when `HOME` (or Codex's `CODEX_HOME` override) is absolute. Relative values
    /// remain relative and are resolved by filesystem callers against their working
    /// directory at use time; prefer absolute values when changing directories.
    ///
    /// For most platforms this is `user_level_dir().join(conventional_path())`,
    /// but Pi breaks the symmetry: its project-local path is `.pi/AGENTS.md`
    /// while its user-global path is `~/.pi/agent/AGENTS.md` (note the extra
    /// `agent/` segment). This method hides that asymmetry so callers don't
    /// need to special-case Pi.
    ///
    /// # Errors
    ///
    /// Returns an error if the home directory cannot be determined.
    pub fn user_level_instruction_path(&self) -> Result<PathBuf, String> {
        match self {
            Platform::Pi => Ok(home_dir()?.join(".pi/agent/AGENTS.md")),
            _ => Ok(self.user_level_dir()?.join(self.conventional_path())),
        }
    }

    /// Returns the relative skills directory inside a project root.
    ///
    /// | Platform   | Subdir          |
    /// |------------|-----------------|
    /// | Claude     | `.claude/skills`|
    /// | Codex      | `.agents/skills`|
    /// | Pi         | `.pi/skills`    |
    /// | others     | `None`          |
    ///
    /// Returns `None` for platforms that don't follow the Agent Skills standard.
    pub fn project_skills_subdir(&self) -> Option<&'static str> {
        match self {
            Platform::Claude => Some(".claude/skills"),
            Platform::Codex => Some(".agents/skills"),
            Platform::Pi => Some(".pi/skills"),
            _ => None,
        }
    }

    /// Returns the user-level skills directory for this platform.
    ///
    /// | Platform   | Directory                |
    /// |------------|--------------------------|
    /// | Claude     | `~/.claude/skills`       |
    /// | Codex      | `~/.agents/skills` (independent of `CODEX_HOME`) |
    /// | Pi         | `~/.pi/agent/skills`     |
    ///
    /// # Errors
    ///
    /// Returns an error if the platform doesn't support skills, or if the
    /// home directory cannot be determined.
    pub fn user_level_skills_dir(&self) -> Result<PathBuf, String> {
        let home = home_dir()?;
        match self {
            Platform::Claude => Ok(home.join(".claude").join("skills")),
            Platform::Codex => Ok(home.join(".agents/skills")),
            Platform::Pi => Ok(home.join(".pi").join("agent").join("skills")),
            other => Err(format!("--skills is not supported for platform '{other}'")),
        }
    }
}

impl fmt::Display for Platform {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Platform::Claude => write!(f, "claude"),
            Platform::AgentsMd => write!(f, "agents-md"),
            Platform::Codex => write!(f, "codex"),
            Platform::Cursor => write!(f, "cursor"),
            Platform::Copilot => write!(f, "copilot"),
            Platform::Pi => write!(f, "pi"),
        }
    }
}

impl FromStr for Platform {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_lowercase().as_str() {
            "claude" => Ok(Platform::Claude),
            "agents-md" => Ok(Platform::AgentsMd),
            "codex" => Ok(Platform::Codex),
            "cursor" => Ok(Platform::Cursor),
            "copilot" => Ok(Platform::Copilot),
            "pi" => Ok(Platform::Pi),
            other => Err(format!(
                "unknown platform '{other}'; expected one of: claude, agents-md, codex, cursor, copilot, pi"
            )),
        }
    }
}

fn home_dir() -> Result<PathBuf, String> {
    std::env::var("HOME")
        .map(PathBuf::from)
        .map_err(|_| "cannot determine home directory (HOME not set)".to_string())
}

/// Options for generating agent configuration.
pub struct AgentConfigOptions {
    /// Target platform.
    pub platform: Platform,
    /// Project name to embed in examples. If `None`, uses `<PROJECT>` placeholder.
    pub project: Option<String>,
    /// Optional path to a principles file to reference in generated output.
    pub principles_file: Option<String>,
}

/// Generates agent configuration content for the given options.
///
/// Returns a string containing platform-formatted instructions for
/// interacting with `rdm` via its CLI.
///
/// # Examples
///
/// ```
/// use rdm_core::agent_config::{AgentConfigOptions, Platform, generate_agent_config};
///
/// let content = generate_agent_config(&AgentConfigOptions {
///     platform: Platform::AgentsMd,
///     project: Some("myproj".to_string()),
///     principles_file: None,
/// });
/// assert!(content.contains("--project myproj"));
/// ```
pub fn generate_agent_config(opts: &AgentConfigOptions) -> String {
    let instructions = agent_instructions(opts.project.as_deref(), opts.principles_file.as_deref());

    match opts.platform {
        Platform::Codex => format!(
            "{instructions}\n\n## Codex manual lane\n\n{CODEX_SUPPORT_NOTE}\n\nImplementation stops at `needs-review`. Do not use the generic direct-to-done shortcut above: independent review must pass before `reviewed`, and landing requires explicit authorization.\n"
        ),
        Platform::Cursor => {
            format!(
                "---\ndescription: Instructions for using rdm to manage project roadmaps\nglobs:\n---\n\n{instructions}"
            )
        }
        _ => instructions,
    }
}

fn proj_flag_str(project: Option<&str>) -> String {
    match project {
        Some(name) => format!("--project {name}"),
        None => "--project <PROJECT>".to_string(),
    }
}

/// Generates the core instruction content shared across all platforms.
fn agent_instructions(project: Option<&str>, principles_file: Option<&str>) -> String {
    let proj_flag = proj_flag_str(project);
    let principles = principles_file
        .map(|p| format!("\n\n{}", section_principles(p)))
        .unwrap_or_default();
    include_str!("templates/instructions-cli.md")
        .replace("{proj_flag}", &proj_flag)
        .replace("\n{principles}", &principles)
}

/// A generated skill file with its relative path and content.
pub struct SkillFile {
    /// Relative path within the output directory (e.g., "rdm-roadmap/SKILL.md").
    pub relative_path: &'static str,
    /// The full content of the skill file.
    pub content: String,
}

/// A generated Workflow-tool script with its relative path and content.
///
/// Unlike [`SkillFile`], workflow content is emitted verbatim: there is no
/// project/principles substitution pass, because BOTH environment axes the
/// scripts depend on are RUNTIME arguments the caller supplies — the rdm
/// executable (`rdmBin`, required and fail-closed) and the plan project
/// (`project`, optional and applied only to project-scoped subcommands). The
/// emitted bytes are therefore correct, unmodified, in any consumer repo, and
/// byte-identity with this repo's own `.claude/workflows/` is a CONSEQUENCE of
/// that design rather than a limitation. The scripts are also the
/// already-stamped output of `scripts/gen-workflow-review.sh`. See
/// `docs/workflow-schemas.md` § "Environment args: `rdmBin` and `project`".
pub struct WorkflowFile {
    /// Relative path within `.claude/workflows/` (e.g., "rdm-wf-review-refute-fix.js").
    pub relative_path: &'static str,
    /// The full, unmodified content of the workflow script.
    pub content: &'static str,
}

/// A generated Claude Code custom-agent definition, with its relative path
/// and content.
///
/// Modeled on [`WorkflowFile`]: agent definitions are emitted verbatim, with
/// no project/principles substitution pass, since a `name`/`tools`
/// frontmatter definition has no per-project or per-executable content to
/// substitute.
pub struct AgentFile {
    /// Relative path within `.claude/agents/` (e.g., "rdm-mechanical.md").
    pub relative_path: &'static str,
    /// The full, unmodified content of the agent definition.
    pub content: &'static str,
}

/// Options for generating skill definition files.
pub struct SkillOptions {
    /// Project name to embed in skill CLI invocations.
    pub project: Option<String>,
    /// Optional path to a principles file to reference.
    pub principles_file: Option<String>,
}

/// Generates Claude Code skill definition files.
///
/// Returns a vector of [`SkillFile`]s, each containing the relative path
/// and content for a skill definition. Skills are reusable agent behaviors
/// triggered by slash commands in Claude Code.
///
/// The returned vector always holds the same 11 skills, identified by
/// `relative_path`; `generate_skills_returns_eleven_files` asserts the count
/// so a one-sided addition fails CI.
///
/// # Examples
///
/// ```
/// use rdm_core::agent_config::{SkillOptions, generate_skills};
///
/// let skills = generate_skills(&SkillOptions {
///     project: Some("myproj".to_string()),
///     principles_file: None,
/// });
/// assert_eq!(skills.len(), 11);
/// assert!(skills[0].content.contains("--project myproj"));
/// ```
pub fn generate_skills(opts: &SkillOptions) -> Vec<SkillFile> {
    let principles_note = opts.principles_file.as_deref().map(skill_principles_note);
    let proj_flag = proj_flag_str(opts.project.as_deref());
    vec![
        skill_roadmap(&proj_flag, principles_note.as_deref()),
        skill_do(&proj_flag, principles_note.as_deref()),
        skill_review(&proj_flag, principles_note.as_deref()),
        skill_document(&proj_flag, principles_note.as_deref()),
        skill_estimate(&proj_flag, principles_note.as_deref()),
        skill_dispatch_phase(&proj_flag, principles_note.as_deref()),
        skill_autopilot(&proj_flag, principles_note.as_deref()),
        skill_land(&proj_flag, principles_note.as_deref()),
        skill_revise(&proj_flag, principles_note.as_deref()),
        skill_plan_review(&proj_flag, principles_note.as_deref()),
        skill_backlog(&proj_flag, principles_note.as_deref()),
    ]
}

/// Capability notice shared by Codex instructions and skill emission.
pub const CODEX_SUPPORT_NOTE: &str = "Available: rdm-roadmap, rdm-do (manual implementation ending at needs-review), rdm-revise, rdm-land (explicit landing). Not emitted: rdm-review, rdm-plan-review, rdm-estimate, rdm-backlog, rdm-document, rdm-dispatch-phase, rdm-autopilot. These automated skill integrations remain unsupported. Codex --skills also installs the explicit Node runtime at .agents/rdm-runtime (under the user home for --user): invoke rdm-codex.mjs with an explicit run specification. Reviews are report-only; estimate application requires apply: true. Node and an authenticated Codex CLI are runtime prerequisites, not requirements for ordinary rdm CLI use. No Claude Workflow engine or plugin is installed. Hand plan/code review to an independent human or a working review host, and use rdm-do one item at a time instead of dispatch/autopilot. Select the project .agents/skills copy explicitly if user or plugin copies share a name; duplicates are not merged.";

/// Generates the supported Codex manual skills, without Claude workflow dependencies.
pub fn generate_codex_skills(opts: &SkillOptions) -> Vec<SkillFile> {
    let project = proj_flag_str(opts.project.as_deref());
    let principles = opts
        .principles_file
        .as_deref()
        .map(skill_principles_note)
        .unwrap_or_default();
    [
        (
            "rdm-roadmap/SKILL.md",
            include_str!("templates/codex/rdm-roadmap.md"),
        ),
        ("rdm-do/SKILL.md", include_str!("templates/codex/rdm-do.md")),
        (
            "rdm-revise/SKILL.md",
            include_str!("templates/codex/rdm-revise.md"),
        ),
        (
            "rdm-land/SKILL.md",
            include_str!("templates/codex/rdm-land.md"),
        ),
    ]
    .into_iter()
    .map(|(relative_path, template)| SkillFile {
        relative_path,
        content: template
            .replace("{proj_flag}", &project)
            .replace("{principles}", &principles),
    })
    .collect()
}

/// Returns the explicit Codex runtime and its portable production dependencies.
///
/// Paths are relative to `.agents/rdm-runtime` (or `~/.agents/rdm-runtime`
/// for user installation). These assets enable explicit Node invocation, not
/// autonomous skills. Refresh their generated bytes with
/// `node scripts/gen-codex-runtime.mjs`; canonical policy stays in the shared
/// source modules and the Rust distribution tests detect drift.
pub fn generate_codex_runtime() -> Vec<WorkflowFile> {
    [
        (
            "rdm-codex.mjs",
            include_str!("templates/codex-runtime/rdm-codex.mjs"),
        ),
        (
            "lib/codex-runtime.mjs",
            include_str!("templates/codex-runtime/lib/codex-runtime.mjs"),
        ),
        (
            "lib/codex-runtime-estimate.mjs",
            include_str!("templates/codex-runtime/lib/codex-runtime-estimate.mjs"),
        ),
        (
            "lib/codex-runtime-state.mjs",
            include_str!("templates/codex-runtime/lib/codex-runtime-state.mjs"),
        ),
        (
            "lib/codex-process.mjs",
            include_str!("templates/codex-runtime/lib/codex-process.mjs"),
        ),
        (
            "shared/review.mjs",
            include_str!("templates/codex-runtime/shared/review.mjs"),
        ),
        (
            "shared/plan-review.mjs",
            include_str!("templates/codex-runtime/shared/plan-review.mjs"),
        ),
        (
            "shared/estimate.mjs",
            include_str!("templates/codex-runtime/shared/estimate.mjs"),
        ),
    ]
    .into_iter()
    .map(|(relative_path, content)| WorkflowFile {
        relative_path,
        content,
    })
    .collect()
}

/// The single canonical list of shipped engine names.
///
/// One entry per engine, pairing the emitted `relative_path` with the
/// `include_str!` of the template it is emitted from. The two must live in the
/// same entry because `include_str!` takes a string literal and cannot be given
/// a `const`/variable path — so "named in exactly one place" means one table
/// entry per engine, not one literal.
///
/// All five engines rdm distributes appear here. The four that used to be
/// local-only (`rdm-wf-plan-review`, `rdm-wf-estimate`, `rdm-wf-backlog`,
/// `rdm-wf-document`) were registered by `agent-orchestrated-dispatch` phase
/// 26, once each of them took the rdm executable and the project name as
/// runtime arguments instead of naming this repo's own dogfood build path.
/// `rdm-wf-dispatch-phase` was a sixth shipped engine until
/// `agent-orchestrated-dispatch` phase 7 retired it in favour of the prose
/// `rdm-dispatch-phase` skill; see [`SUPERSEDED_WORKFLOWS`] for the cleanup
/// entry that removes an orphaned downstream copy.
///
/// The `include_str!` bodies are copies of `.claude/workflows/*.js`,
/// generated (not hand-maintained) by whichever of the four
/// `scripts/gen-workflow-*.sh` scripts owns that engine's `.claude/workflows/`
/// consumer — `gen-workflow-review.sh` (review-refute-fix and plan-review),
/// `gen-workflow-estimate.sh`, `gen-workflow-backlog.sh`, and
/// `gen-workflow-document.sh` — each of which whole-file-syncs its
/// consumer(s) into the matching path under `templates/workflows/` as part of
/// the same run that stamps the consumer's marked block, and fails its
/// `--check` mode if either copy drifts. `generate_workflows_are_byte_identical_to_source`
/// remains a live regression check on the resulting bytes.
///
/// The emitted-file-count test and the rustdoc example on
/// [`generate_workflows`] deliberately keep their OWN independent literals
/// rather than reading this table, so they stay a real check on what rdm ships
/// instead of asserting the table equals itself.
const SHIPPED_WORKFLOWS: [(&str, &str); 5] = [
    (
        "rdm-wf-review-refute-fix.js",
        include_str!("templates/workflows/rdm-wf-review-refute-fix.js"),
    ),
    (
        "rdm-wf-plan-review.js",
        include_str!("templates/workflows/rdm-wf-plan-review.js"),
    ),
    (
        "rdm-wf-estimate.js",
        include_str!("templates/workflows/rdm-wf-estimate.js"),
    ),
    (
        "rdm-wf-backlog.js",
        include_str!("templates/workflows/rdm-wf-backlog.js"),
    ),
    (
        "rdm-wf-document.js",
        include_str!("templates/workflows/rdm-wf-document.js"),
    ),
];

/// Returns the autonomous-lane Workflow-tool scripts that ship alongside the
/// Claude Code skills.
///
/// These are the already-stamped `.claude/workflows/*.js` consumers from this
/// repo's own dogfood setup, embedded verbatim via `include_str!` and returned
/// unmodified — there is no project/principles substitution, unlike
/// [`generate_skills`]'s `render_skill` pass. This is a separate emission
/// surface from `generate_skills`/`SkillFile`, not folded into it: the two
/// counts (skills vs. workflows) are independent and should not be summed
/// when asserting either one.
///
/// No script names a particular rdm executable or a particular rdm project:
/// both arrive as runtime arguments (`rdmBin`, defaulting to a plain `rdm` on
/// PATH; `project`, optional and applied only to project-scoped subcommands),
/// so the emitted bytes work unmodified in an arbitrary downstream target repo.
/// The `rdm-cli` test binary `distribution` (module `downstream`)
/// gates that claim by emitting into a hermetic non-rdm, non-Rust fixture and
/// executing the emitted engine's pipeline logic and built commands there.
/// `lib/*.mjs` (the canonical source modules the scripts are stamped from) is
/// deliberately not shipped here: there is no regeneration script that travels
/// downstream to consume it.
///
/// # Examples
///
/// ```
/// use rdm_core::agent_config::generate_workflows;
///
/// let workflows = generate_workflows();
/// assert_eq!(workflows.len(), 5);
/// assert_eq!(workflows[0].relative_path, "rdm-wf-review-refute-fix.js");
/// ```
pub fn generate_workflows() -> Vec<WorkflowFile> {
    SHIPPED_WORKFLOWS
        .iter()
        .map(|(relative_path, content)| WorkflowFile {
            relative_path,
            content,
        })
        .collect()
}

/// The single canonical list of shipped Claude Code custom-agent
/// definitions, mirroring [`SHIPPED_WORKFLOWS`]'s "named in exactly one
/// place" shape.
///
/// Two kinds of entry:
///
/// - `rdm-mechanical`, the mechanical-transcription agent definition. **No
///   shipped Workflow script references it** — the
///   `no-mechanical-agents-in-workflows` phase removed every `agentType` call
///   site from `.claude/workflows/`. It exists so a downstream tree has
///   somewhere for such a reference to resolve, should a consumer add one, and
///   is emitted on `--skills` only. See `docs/workflow-schemas.md` §
///   "agentType / effort options spike".
/// - The five `rdm-effort-<level>` definitions, one per Claude reasoning
///   effort. Each is a role-agnostic general-purpose agent whose only job is
///   to carry `effort:` frontmatter — the `Agent` tool has no effort
///   parameter — so the dispatch skill runs its planner and implementer as
///   `subagent_type: rdm-effort-<effort>` plus an explicit `model`. They are
///   emitted on `--skills` **and**, via [`generate_plugin_agents`], on
///   `--plugin`. See `docs/workflow-schemas.md` § "Planner/implementer effort
///   route spike".
///
/// These are the static definitions. The model-specific `rdm-m-*`
/// definitions a `[models]` policy with non-alias model ids needs are
/// config-driven, so they are not listed here: [`generate_model_agents`]
/// renders them, and the static plugin tree cannot ship them.
const SHIPPED_AGENTS: [(&str, &str); 6] = [
    (
        "rdm-mechanical.md",
        include_str!("templates/agents/rdm-mechanical.md"),
    ),
    (
        "rdm-effort-low.md",
        include_str!("templates/agents/rdm-effort-low.md"),
    ),
    (
        "rdm-effort-medium.md",
        include_str!("templates/agents/rdm-effort-medium.md"),
    ),
    (
        "rdm-effort-high.md",
        include_str!("templates/agents/rdm-effort-high.md"),
    ),
    (
        "rdm-effort-xhigh.md",
        include_str!("templates/agents/rdm-effort-xhigh.md"),
    ),
    (
        "rdm-effort-max.md",
        include_str!("templates/agents/rdm-effort-max.md"),
    ),
];

/// File-name (and agent-name) prefix of the per-effort agent definitions in
/// [`SHIPPED_AGENTS`] — the subset the plugin tree also ships.
const EFFORT_AGENT_PREFIX: &str = "rdm-effort-";

/// Returns the Claude Code custom-agent definitions that ship alongside the
/// skills and Workflow-tool scripts.
///
/// This is a separate emission surface from [`generate_skills`] and
/// [`generate_workflows`] — its own count should not be summed with either.
/// Agent definitions are embedded verbatim via `include_str!` and returned
/// unmodified, with no project/principles substitution, exactly like
/// [`generate_workflows`].
///
/// # Examples
///
/// ```
/// use rdm_core::agent_config::generate_agents;
///
/// let agents = generate_agents();
/// assert_eq!(agents.len(), 6);
/// assert_eq!(agents[0].relative_path, "rdm-mechanical.md");
/// assert_eq!(agents[1].relative_path, "rdm-effort-low.md");
/// ```
pub fn generate_agents() -> Vec<AgentFile> {
    SHIPPED_AGENTS
        .iter()
        .map(|(relative_path, content)| AgentFile {
            relative_path,
            content,
        })
        .collect()
}

/// The model values Claude Code's `Agent` tool accepts per call, sorted.
///
/// The gateway spike (roadmap `provider-routing-and-rework-escalation` §
/// "Gateway spike findings") measured that the `Agent` tool's `model`
/// parameter refuses anything but these four aliases, client-side — even a
/// full Anthropic id such as `claude-opus-5-5`. A dispatch on any other
/// model id must be carried by a custom agent definition's `model:`
/// frontmatter instead (see [`generate_model_agents`]).
pub const CLAUDE_AGENT_MODEL_ALIASES: [&str; 4] = ["fable", "haiku", "opus", "sonnet"];

/// Returns `true` when `model` is one of [`CLAUDE_AGENT_MODEL_ALIASES`]
/// (exact match), i.e. when the `Agent` tool can take it as a per-call
/// `model`.
///
/// # Examples
///
/// ```
/// use rdm_core::agent_config::is_claude_agent_alias;
///
/// assert!(is_claude_agent_alias("opus"));
/// assert!(!is_claude_agent_alias("claude-opus-5-5"));
/// assert!(!is_claude_agent_alias("openai/gpt-x"));
/// ```
#[must_use]
pub fn is_claude_agent_alias(model: &str) -> bool {
    CLAUDE_AGENT_MODEL_ALIASES.contains(&model)
}

/// File-name (and agent-name) prefix of the generated model-specific agent
/// definitions ([`generate_model_agents`]).
pub const MODEL_AGENT_PREFIX: &str = "rdm-m-";

/// The longest `<slug>` segment of a generated model-specific agent name.
const MODEL_SLUG_MAX: usize = 32;

/// Returns the name of the agent definition a Claude dispatch on `profile`
/// goes through.
///
/// - For an alias model ([`is_claude_agent_alias`]) this is the static
///   `rdm-effort-<effort>` definition; the caller still passes the alias as
///   the per-call `model`.
/// - For any other model id it is `rdm-m-<slug>-<hash8>-<effort>`, the
///   generated definition that carries the id in its `model:` frontmatter.
///   `<slug>` is the id lowercased, each run of characters outside
///   `[a-z0-9]` replaced by one `-`, trimmed of `-` at both ends and
///   truncated to 32 characters; `<hash8>` is the first 8 hex digits of the
///   SHA-256 of the exact id, so two ids that slug alike still get different
///   names.
///
/// The name depends only on the profile's model id and effort.
///
/// # Examples
///
/// ```
/// use rdm_core::agent_config::dispatch_agent_name;
/// use rdm_core::model::Effort;
/// use rdm_core::model_policy::Profile;
///
/// let alias = Profile { model: "opus".to_string(), effort: Effort::High };
/// assert_eq!(dispatch_agent_name(&alias), "rdm-effort-high");
///
/// let gateway = Profile { model: "openai/gpt-x".to_string(), effort: Effort::High };
/// let name = dispatch_agent_name(&gateway);
/// assert!(name.starts_with("rdm-m-openai-gpt-x-"));
/// assert!(name.ends_with("-high"));
/// ```
#[must_use]
pub fn dispatch_agent_name(profile: &crate::model_policy::Profile) -> String {
    let effort = profile.effort;
    if is_claude_agent_alias(&profile.model) {
        return format!("{EFFORT_AGENT_PREFIX}{effort}");
    }
    let mut slug = String::new();
    for c in profile.model.to_lowercase().chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            slug.push(c);
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let mut slug = slug.trim_matches('-').to_string();
    // ASCII only by construction, so a byte truncation is a char truncation.
    slug.truncate(MODEL_SLUG_MAX);
    let slug = slug.trim_end_matches('-');
    let hash = sha256_hex(profile.model.as_bytes());
    format!("{MODEL_AGENT_PREFIX}{slug}-{}-{effort}", &hash[..8])
}

/// A generated model-specific Claude Code agent definition (see
/// [`generate_model_agents`]), with its relative path and content.
///
/// Unlike [`AgentFile`], both fields are owned: the definition is rendered
/// from config at run time, not embedded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelAgentFile {
    /// Relative path within `.claude/agents/` (e.g.
    /// `rdm-m-openai-gpt-x-0a1b2c3d-high.md`).
    pub relative_path: String,
    /// The full content of the agent definition.
    pub content: String,
}

/// Returns the shared body of the `rdm-effort-*` definitions: everything
/// after the closing `---` line of the embedded `rdm-effort-low.md`.
fn dispatch_agent_body() -> &'static str {
    let template = include_str!("templates/agents/rdm-effort-low.md");
    let frontmatter = template
        .strip_prefix("---\n")
        .expect("the effort agent template opens with frontmatter");
    let end = frontmatter
        .find("\n---\n")
        .expect("the effort agent template closes its frontmatter");
    &frontmatter[end + "\n---\n".len()..]
}

/// Renders the generated definition `name` for `profile`.
///
/// The model id and description are JSON-quoted, which is valid YAML
/// double-quoted scalar syntax, so an id containing `:`, `#` or `[` survives.
fn render_model_agent(name: &str, profile: &crate::model_policy::Profile) -> String {
    let quote = |s: &str| serde_json::to_string(s).expect("a string always serializes");
    let description = format!(
        "General-purpose agent for rdm's dispatch lane, generated from the plan repo's \
         [models] policy, that runs model {} at {} reasoning effort; does exactly the task \
         in its prompt.",
        profile.model, profile.effort
    );
    format!(
        "---\nname: {name}\ndescription: {}\nmodel: {}\neffort: {}\n---\n{}",
        quote(&description),
        quote(&profile.model),
        profile.effort,
        dispatch_agent_body()
    )
}

/// Returns one model-specific agent definition per (non-alias model,
/// effort) pair the `[models]` policy in `config` can resolve to on the
/// Claude host, sorted by name.
///
/// The set covers the policy with no preset and with every preset in
/// [`available_presets`](crate::model_policy::available_presets) — every
/// preset a run can select — and, under each, every profile
/// [`ModelPolicy::reachable_profiles`](crate::model_policy::ModelPolicy::reachable_profiles)
/// reports: every step, tier hint, item tier and escalation rung up to the
/// cap. Profiles on an alias model ([`is_claude_agent_alias`]) go through the
/// static `rdm-effort-*` definitions and are skipped. Each definition is
/// named by [`dispatch_agent_name`], carries `model:` and `effort:`
/// frontmatter, and has the same body as the `rdm-effort-*` definitions.
///
/// Generation is driven by config, so it is an emission to re-run after
/// changing `[models]`; the static plugin tree cannot ship it.
///
/// # Errors
///
/// Returns [`crate::error::Error::UnknownModelPreset`] if a listed preset
/// cannot be built, which cannot happen for the names
/// [`available_presets`](crate::model_policy::available_presets) returns.
///
/// # Examples
///
/// ```
/// use rdm_core::agent_config::generate_model_agents;
/// use rdm_core::config::Config;
///
/// // The default policy resolves only to Claude aliases.
/// assert!(generate_model_agents(&Config::default()).unwrap().is_empty());
/// ```
pub fn generate_model_agents(
    config: &crate::config::Config,
) -> crate::error::Result<Vec<ModelAgentFile>> {
    use crate::model_policy::{Host, ModelPolicy, Profile, available_presets};
    let mut policies = vec![ModelPolicy::for_preset(config, None)?];
    for name in available_presets(config) {
        policies.push(ModelPolicy::for_preset(config, Some(&name))?);
    }
    let mut by_name: std::collections::BTreeMap<String, Profile> =
        std::collections::BTreeMap::new();
    for policy in &policies {
        for profile in policy.reachable_profiles(Host::Claude) {
            if !is_claude_agent_alias(&profile.model) {
                by_name.insert(dispatch_agent_name(&profile), profile);
            }
        }
    }
    Ok(by_name
        .into_iter()
        .map(|(name, profile)| ModelAgentFile {
            content: render_model_agent(&name, &profile),
            relative_path: format!("{name}.md"),
        })
        .collect())
}

/// A previously-emitted `.claude/workflows/` file that a newer emission may
/// supersede.
///
/// Two supersession shapes share this table, and [`resolve_superseded_workflows`]
/// handles both with the same matching/removal logic:
///
/// - **Renamed**: `successor: Some(new_name)` — the file at `name` was
///   replaced by a differently-named current template (the motivating case
///   for this mechanism).
/// - **Retired outright**: `successor: None` — the file at `name` has no
///   current template of any name (e.g. the historical `autopilot.js`,
///   retired by the `prose-autopilot-orchestration` roadmap before this
///   table existed).
///
/// `successor` is metadata for readers of the table; the removal decision
/// in [`resolve_superseded_workflows`] only ever consults `name` and
/// `fingerprints`, so it treats both shapes identically.
pub struct SupersededWorkflow {
    /// The relative filename (a bare filename — no path separators, no
    /// `..`, not absolute) this entry may remove, as it was previously
    /// emitted directly under `.claude/workflows/`.
    pub name: &'static str,
    /// Known SHA-256 hex digests of every previously-emitted body for
    /// `name`. A candidate file is only ever removed when its current
    /// on-disk content hashes to one of these — content the user has since
    /// edited, or content this table doesn't recognize, is left in place.
    pub fingerprints: &'static [&'static str],
    /// The current template's relative path this entry was renamed to, or
    /// `None` if the file was retired outright with no successor. See the
    /// type-level doc for how the two shapes differ.
    pub successor: Option<&'static str>,
}

/// The production superseded-workflow table consulted by `rdm agent-config`'s
/// cleanup step.
///
/// Populated by phase 7 of the `project-agnostic-lane` roadmap, which prefixed
/// every `.claude/workflows/` engine with `rdm-wf-` so a listing entry can no
/// longer be mistaken for its identically-named `rdm-*` skill front door. It
/// carries both supersession shapes:
///
/// - **Renamed** — `review-refute-fix.js`, the engine rdm actually ships,
///   pointing at its `rdm-wf-` successor.
/// - **Retired outright** — `autopilot.js`, `dispatch-phase.js` and
///   `rdm-wf-dispatch-phase.js`, none of which has a successor to point at and
///   none of which has any other cleanup path. `autopilot.js` was a shipped
///   template until `prose-autopilot-orchestration` phase 3 replaced the JS
///   drive loop with the prose `rdm-autopilot` skill. The two dispatch entries
///   are the pre-rename and post-rename names of the dispatch engine, which
///   `agent-orchestrated-dispatch` phase 7 retired in favour of the prose
///   `rdm-dispatch-phase` skill — so a repo that ran
///   `rdm agent-config claude --skills` before either change still carries an
///   orphan engine downstream. Nothing references them, so the emitted-skill
///   invocation-resolution check cannot see them — only this table can remove
///   them. `lib/autopilot.mjs` and `lib/dispatch-phase.mjs` are deliberately
///   absent: `lib/*.mjs` was never shipped.
///
/// Each entry's fingerprints are the SHA-256 digests of **every** body that
/// path ever held in this repo's history, so a downstream copy emitted by any
/// past release is recognized. A file whose content matches none of them is a
/// user edit and is left in place.
pub const SUPERSEDED_WORKFLOWS: &[SupersededWorkflow] = &[
    SupersededWorkflow {
        name: "dispatch-phase.js",
        fingerprints: &[
            "05c1b5d2500abd165b9f21a93510a08091766dcc73e7f2b1edd1cbcc02bbd1f1",
            "1c7ba2f947b6200fa202649f1ca8fa0ed0bc1ee651e284979366605293f71981",
            "21d2e635986074af50a2239fd821a93f579a1c8a0a90bc0d264feb1ca3a734b5",
            "25ff8ad00197e2253030398101e4f1f8947c60782757c14b44adfb377a854c88",
            "2c0fa8cc03984096aeb64dd0b37ae2275b40214e83519aea35bc74bae2ea4b95",
            "3840e75d0f153b8cf4627467339680c6ae502a112f2b1dba743173b26b569ad1",
            "3b6d05bf3523782c36bedb6e60ce6cbc0f1ee2f656c6ffc1f950d31da27ce908",
            "3db2eeec8abddff336a091e8985ffbdf11323fa60c612d322561ce1dbad5f200",
            "47289be1e85c63ad823326db1e6c4b34ff52f63c0c338de420faa0f141a5a8ca",
            "5ae366dfe172c6a892d68a528e7bc486624c89016843e077ee25712f3a7a6e79",
            "69789faa4cc19ecffc8b12db424a4c583e45b09764c8aeb716e15c75965a0c89",
            "802148dec6ceceb5252e7d94aec95997d4833d9f42c0f75abdf6880c04aa0c2b",
            "8095b4fa080a97a9b98a7a09e2e6b005eef5b8f853ccedb2bf69e410cdb3d16f",
            "8e9940c156803e57a2abfc4ff068674a6740d4115e98a735e187eb5d8911cd4e",
            "9b710124944dbf4dbb9d507fd22983ed957c39398280de542cefc2af628260e0",
            "acc8b40b21779025ede8c7618fdb0f742fa7081e8ba6e1ef8fb446990e8175fe",
            "cec6d000bbcb4c4817d5205fcfd08c97e6caf87dcda9b9010c56354c90e9ee50",
            "cf9cd60a9f0a24189b0ae0a35488bbb9ef4c22513d73603ab9d59053c662b89a",
            "e7644f1718c9f6690cd8136bbf668c26cc19fd7b6a2a93fd97add25a27604522",
            "ef95333938832a4623b14160875bced07420cc14319970c85c69de6a88377999",
        ],
        successor: None,
    },
    SupersededWorkflow {
        name: "rdm-wf-dispatch-phase.js",
        fingerprints: &[
            "1111bbb84b9bfd9c36abcdb5f94fd32cb81464bb3f200a545a419eb7eaacf400",
            "1447c0c4ee1c4439c9808e85b26b20d0bfa58d907b23b65f0d8c9ba4388291c5",
            "18388461dd7dde276f26bce06138bd08d7ccdc69a098c0eb9d6643c71487a67a",
            "1c2d0b105a543019c13156056d192ef36e82cd676aab48ded3c092cd43f82fbf",
            "1ef7feaf57e99bf1581f60ea1f4f1f7385957a3b3252024e48673491490c745e",
            "211f135c1531eaf232c7c89d72447b98e6afa164551212ae75706acaa41d6c23",
            "34a43962c7e9e2b84123c23ded7035c956aeb0653e467f273d05a5453a5f3632",
            "3980ea519abc2eaa656771453c004977313d93311c29488e99fc71750685167b",
            "410b2cbd1add8c46b3b1f38875a5322b150bc511fad3af240716131e32e43e42",
            "45aa9ddcc4b3777929a3bfb6d4e52a6df77698bc428c1d4caddaca7d6eaf0ed3",
            "48a1b62b7effb4ece6ed76b9942a4aaf5fd4905bb50ba755909665b721e5cc94",
            "501ec31092f600efbbff82cf6852cd4e3d0124654b10f3bf6355d5b6a8cb9add",
            "51b1f006dd58d0b02d35cc3b3280261f504d9f010c5f2fc456ee7cce0ea781c3",
            "55ebf85403c4dc337af5108f4d0d1b78a7641aaa1570d9b4e4dc6fcc9b19b341",
            "78f70da375ddf965bdc610b7c257d26586fccdaef7b703434d12ad2f1dc30ca2",
            "8ac12ee6b84cd20f6f4d0aca496ed8a380b41da30767489db27fcef9b1fd8bec",
            "9ecacd9b431cc1953a1bc567c2fe54c4b008ca0790cca20cb32ff0de2d5ae8f4",
            "c5386243519ec95ab7d7a96b523ec572e72b11d4c517ade6170aaf5c0f834f81",
            "cae1b8eef6d783ffd7e9c39df78f0edae556e59a718199df2f9a0579836d55cb",
            "ded35747404beafc78985bf816d28240e0c36e3e6ecfee84a0dca71e595deb50",
            "e492c9d3e6309e91e883ad7dd0b7ff737da61723e25c161b4a3468169a610236",
            "e6b506a97a54504aee6194aa7f381d8524d1a56100ccdc11359e4e71617dbd75",
            "f1281fea7ac4b2a91317fe1111903b54506f6dc0630d2528ae6370a4e8f8ab9e",
            "f27d69c3198bf130a8634a8cd11e01c2dc36f3da516b7904d06103132baeb43c",
            "f474a631e7554e1186ee4016c2f7619f792fdb102a483182e2c1578e698418e7",
        ],
        successor: None,
    },
    SupersededWorkflow {
        name: "review-refute-fix.js",
        fingerprints: &[
            "032ffd9ea22dee0eeef54ea8433b9bf25955174bf564094e65f33e80ba72229a",
            "156ba2037bfda1783b49b5f4e97b9246b7c9c6087f7df938348767a071301225",
            "1b6013abfddb26b0754ce9db2f5678112cb91c69582f5789769bb9c609c99d9f",
            "25ddd34570ae748009c1779cb2581c0bcd296ad80fbfca1b6d1003f1e8091a85",
            "45038c9836573df5a63cd70e92fa0063073e4520fe1d4083415d469b52cd660b",
            "4ac6868da30dd942e5cf007c7d674dd5389a7070e074d136ca02933aa32b7dad",
            "5a041fb01eeca74b8a0211570ab62f55253437a4e9b3a2c72483811a89fd9468",
            "6e74cbe6b5eb302f7266bd57b16e55053a6d712c4ac61e4087ebb5b2baf8ef84",
            "83e6702b13f60914d5c6c9c4de701949935cb0c9adc36565c508eb5a7bf2ed5c",
            "882cd12b9032cd6e8ee0dd75f4bfa2f692fdb5345517086a182ada73cea756e3",
            "a325c63adacc64ee9594ae26cfe6f1217e33a4f755efe75dfe210d063043bf26",
            "abafeb94cecb9cf89d8d810590ad2608b4df6956266c9c8022010c17636cf8c9",
            "c97bc7ded2498f6bfd839d72b3476fd898660f1c2b21f5d19eb64dcbf725ef3e",
            "d0bfdb5568c455c98f1a939952521c91bceef14ad625620a8f6652b3e8abcf56",
            "d4089dad134aecc4532089c8ae4b3bef740accb3aad300db2ac92d814ab05f69",
            "d74eb6dd0ab57609ae5780bfa8f7e14d1c5c9727dbd4a71688fbe3b852987df5",
            "dfb0d66c7be2228cc08e3899bc8b81fdeeb4330c94951be35491b2758ce30993",
            "e038557330dec51effb4908ba790e3e2904701201a45b5639477e9633d34ab55",
        ],
        successor: Some("rdm-wf-review-refute-fix.js"),
    },
    SupersededWorkflow {
        name: "autopilot.js",
        fingerprints: &[
            "21ec3a6f3c16dbeb658cfcdab953de769052ed6698cefc117bcb142422ace262",
            "5b4013a2d565a45a6bf18cf245168d55bacf96dd34362a8247a40de09e913282",
            "63845c0c766c3dece2008036929294c3c604caea637592eb40c85d277737d11d",
            "6cd5dff20806aa5eba84e3a2de27889fa4d027d819bf26fc681e175fad5abd6e",
            "817c8ecde65ba7d614620927cc86bc9743b10511b4a85e3249ede7d0324be7e4",
            "8c9a9d3449cd1fa4ed3ecf4af40c9b70ac8981b650b260ceeae2d9204342b2e4",
            "95138b284199fa36950054336c89ad346aa332463b99372bbc75f632ecaa3155",
            "de7bad05b6695be2d1375c2f67d0f111dba30a99dcf9c78afa8f3f6a2006c845",
        ],
        successor: None,
    },
];

/// The outcome of resolving one [`SupersededWorkflow`] table entry against
/// an output directory.
///
/// A table entry with no same-named file present in the directory produces
/// no outcome at all — it is simply absent from
/// [`resolve_superseded_workflows`]'s returned `Vec`, distinct from every
/// variant below.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SupersededOutcome {
    /// The candidate file's content matched a known fingerprint and was
    /// removed from disk.
    Removed {
        /// The removed file's path.
        path: PathBuf,
    },
    /// A same-named file exists but was left in place: its content matched
    /// no known fingerprint, or it was not a plain readable file (e.g. a
    /// directory or symlink).
    SkippedModified {
        /// The file left in place.
        path: PathBuf,
    },
    /// The candidate file's content matched a known fingerprint, but the
    /// removal itself failed (e.g. a permission error). Reported, never
    /// treated as fatal by the caller.
    Failed {
        /// The file that could not be removed.
        path: PathBuf,
        /// A human-readable description of why removal failed.
        error: String,
    },
    /// A table entry's `name` was rejected as an unsafe (non-bare) filename
    /// — it contained a path separator, a `..` component, was absolute, or
    /// was empty (see [`is_bare_filename`]) — so no filesystem path was ever
    /// constructed or touched for it. Reported like every other skip, per
    /// this mechanism's "report every removal and every skip" contract,
    /// carrying only the offending table-supplied name rather than a
    /// resolved path, since resolving one would defeat the point of
    /// rejecting it.
    InvalidName {
        /// The rejected table entry's `name`, verbatim.
        name: &'static str,
    },
}

/// Computes the lowercase hex-encoded SHA-256 digest of `bytes`.
///
/// Shared by [`SUPERSEDED_WORKFLOWS`]-style fingerprint tables (computed
/// once, offline, when a file is superseded) and by
/// [`resolve_superseded_workflows`] (computed at cleanup time against each
/// candidate file's current on-disk content).
fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Returns `true` when `name` is safe to join onto a directory: a single
/// non-empty, non-`..`, non-root path component. Rejects absolute paths,
/// `..` traversal, and any nested separator, so a caller can never resolve
/// outside the directory it started from.
fn is_bare_filename(name: &str) -> bool {
    if name.is_empty() {
        return false;
    }
    let mut components = Path::new(name).components();
    matches!(components.next(), Some(std::path::Component::Normal(_)))
        && components.next().is_none()
}

/// Resolves `table` against `workflows_dir`, returning a removed/skipped/
/// failed outcome for every table entry with a same-named file present.
///
/// This is the decision-and-removal logic behind `rdm agent-config`'s
/// superseded-workflow cleanup. For each entry in `table`, it looks for a
/// file directly inside `workflows_dir` whose name is exactly
/// `entry.name` — no directory listing, no globbing, so a file not named in
/// the table is structurally unreachable — and:
///
/// - removes it and reports [`SupersededOutcome::Removed`], if its content
///   hashes to one of `entry.fingerprints`;
/// - leaves it in place and reports [`SupersededOutcome::SkippedModified`],
///   if a same-named file exists but its content matches no known
///   fingerprint, or it isn't a plain file (a directory, a symlink, or
///   otherwise unreadable);
/// - leaves it in place and reports [`SupersededOutcome::Failed`], if the
///   fingerprint matched but the removal call itself failed (e.g. a
///   permission error);
/// - reports [`SupersededOutcome::InvalidName`] and never touches the
///   filesystem at all for that entry, if `entry.name` was rejected as
///   unsafe (see [`is_bare_filename`]) — this is a reported skip, not a
///   silent drop, even though (unlike every other variant) it carries the
///   table-supplied name rather than a resolved path;
/// - produces no outcome at all, if no file exists at that path (including
///   when `workflows_dir` itself doesn't exist).
///
/// If two entries in `table` share the same `name` (a malformed table —
/// the shipped [`SUPERSEDED_WORKFLOWS`] never does this), entries are
/// resolved in order: once the first matching entry removes the file, the
/// second entry's candidate is already absent and produces no outcome. This
/// is deterministic but not a promised feature of the API — a well-formed
/// table has unique names.
///
/// This function is infallible (`Vec`, not `Result`): a removal failure is
/// captured as [`SupersededOutcome::Failed`] rather than propagated, so a
/// caller can never have a superseded-cleanup failure abort an otherwise
/// successful emit.
pub fn resolve_superseded_workflows(
    workflows_dir: &Path,
    table: &[SupersededWorkflow],
) -> Vec<SupersededOutcome> {
    let mut outcomes = Vec::new();
    for entry in table {
        if !is_bare_filename(entry.name) {
            // Reported, never silently dropped: no path is ever resolved
            // for a rejected name, so this carries the raw table name
            // rather than a joined `PathBuf`.
            outcomes.push(SupersededOutcome::InvalidName { name: entry.name });
            continue;
        }
        let candidate = workflows_dir.join(entry.name);

        // `symlink_metadata` never follows the final symlink component, so a
        // symlink at this name is classified by its own type (not a plain
        // file) rather than by whatever it points at — this keeps removal
        // decisions scoped to `workflows_dir`'s own contents.
        let metadata = match std::fs::symlink_metadata(&candidate) {
            Ok(m) => m,
            Err(_) => continue, // absent — no outcome
        };
        if !metadata.is_file() {
            outcomes.push(SupersededOutcome::SkippedModified { path: candidate });
            continue;
        }

        let contents = match std::fs::read(&candidate) {
            Ok(c) => c,
            Err(_) => {
                outcomes.push(SupersededOutcome::SkippedModified { path: candidate });
                continue;
            }
        };
        let digest = sha256_hex(&contents);
        if entry.fingerprints.contains(&digest.as_str()) {
            match std::fs::remove_file(&candidate) {
                Ok(()) => outcomes.push(SupersededOutcome::Removed { path: candidate }),
                Err(e) => outcomes.push(SupersededOutcome::Failed {
                    path: candidate,
                    error: e.to_string(),
                }),
            }
        } else {
            outcomes.push(SupersededOutcome::SkippedModified { path: candidate });
        }
    }
    outcomes
}

// --- Plugin-layout emission -------------------------------------------------
//
// A second, parallel emission surface that packages the SAME skills and
// workflow engines as an installable Claude Code plugin tree:
//
//     <plugin-root>/
//       .claude-plugin/plugin.json
//       skills/<name>/SKILL.md          (11)
//       workflows/rdm-wf-*.js           (1)
//
// Everything below runs as a POST-processing pass over `generate_skills`'s and
// `generate_workflows`' already-rendered output. Nothing here is reachable
// from `generate_skills`/`render_skill` or from any `templates/` file, which
// is what makes raw `--skills` invariance structural rather than merely
// tested. The naming decisions implemented here are recorded in
// `docs/plugin-distribution.md`.

/// The Claude Code plugin name, and therefore the namespace the runtime
/// prefixes onto every skill and workflow the plugin ships (`rdm:<name>`).
///
/// This is the vendor name and is deliberately not configurable.
pub const PLUGIN_NAME: &str = "rdm";

/// The `description` field of the emitted plugin manifest.
///
/// Deliberately a dedicated literal rather than `env!("CARGO_PKG_DESCRIPTION")`:
/// that one describes the `rdm-core` library ("Core library for rdm: …"),
/// which is the wrong thing to show a user browsing installable plugins.
const PLUGIN_DESCRIPTION: &str = "rdm's planning lane for Claude Code: skills for creating roadmaps, implementing and \
     reviewing phases and tasks, and landing finished work, plus the Workflow engines they \
     dispatch.";

/// Maps each raw emitted skill directory name onto its plugin-mode name, in
/// [`generate_skills`] emission order.
///
/// Plugin mode drops the hand-rolled `rdm-` prefix because the plugin
/// namespace already supplies that disambiguation — `rdm:roadmap` rather than
/// `rdm:rdm-roadmap` (`docs/plugin-distribution.md`, Decision 1).
///
/// The table is the ONLY thing that decides whether an `rdm-`-prefixed token
/// is renamed. That is what keeps the rename exact as well as total: engine
/// names (`rdm-wf-review-refute-fix`, `rdm-wf-estimate`), the `rdm-mechanical`
/// agent type, and prose tokens like `rdm-next`/`rdm-side` all share the
/// prefix but are absent from the table, so [`rewrite_skill_names`] copies
/// them through untouched.
const PLUGIN_SKILL_NAMES: [(&str, &str); 11] = [
    ("rdm-roadmap", "roadmap"),
    ("rdm-do", "do"),
    ("rdm-review", "review"),
    ("rdm-document", "document"),
    ("rdm-estimate", "estimate"),
    ("rdm-dispatch-phase", "dispatch-phase"),
    ("rdm-autopilot", "autopilot"),
    ("rdm-land", "land"),
    ("rdm-revise", "revise"),
    ("rdm-plan-review", "plan-review"),
    ("rdm-backlog", "backlog"),
];

/// The plugin-mode note appended to every emitted skill body that needs an
/// `rdmBin` argument.
///
/// A plugin-installed shim has no repo-local `./target/debug/rdm` to assume,
/// so it must resolve the binary at runtime
/// (`docs/plugin-distribution.md`, Decision 4).
const PLUGIN_RDM_BIN_NOTE: &str = "\n## Resolving `rdmBin` (plugin install)\n\nThis skill was installed from the `rdm` plugin, so there is no repo-local build path to assume. Resolve the `rdmBin` argument in this order and use the first that exists:\n\n1. an explicitly supplied `--rdm-bin <path>`;\n2. the `RDM_BIN` environment variable;\n3. a plain `rdm` on `PATH`.\n\nIf none resolves, stop and report: `rdm binary not found. Install rdm, then set RDM_BIN=/path/to/rdm, put rdm on your PATH, or pass --rdm-bin /path/to/rdm.` Never guess a path, and never invoke a workflow without one.\n";

/// A generated plugin-tree file with its plugin-root-relative path and content.
///
/// Distinct from [`SkillFile`]/[`WorkflowFile`] because plugin paths are
/// *computed* (`skills/<plugin-name>/SKILL.md`, `workflows/<file>`) rather
/// than fixed literals, so `relative_path` must be an owned `String` rather
/// than the `&'static str` those two types use. Widening `SkillFile` instead
/// would change a public type on the raw emission surface, which plugin mode
/// deliberately does not touch.
pub struct PluginFile {
    /// Path relative to the plugin root (e.g. `"skills/roadmap/SKILL.md"`).
    pub relative_path: String,
    /// The full content of the file.
    pub content: String,
}

/// Returns `true` when `b` may appear *inside* a kebab-case `rdm-` token.
fn is_token_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-'
}

/// Returns `true` when `b` immediately preceding an `rdm-` occurrence means
/// that occurrence is NOT the start of a token (e.g. the `-` in `--rdm-bin`,
/// or the `r` in a hypothetical `librdm-do`).
fn is_token_boundary_blocker(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-' || b == b'_'
}

/// Rewrites the eleven emitted skill names in `body` to their plugin-mode
/// form, leaving every other `rdm-`-prefixed identifier byte-for-byte alone.
///
/// The scan is token-exact rather than substring-based: an occurrence of
/// `rdm-` only starts a token when the preceding byte is not
/// `[A-Za-z0-9_-]`; the token is then the maximal following run of
/// `[A-Za-z0-9-]` with any trailing `-` trimmed; and it is substituted only
/// when the WHOLE token is a key in [`PLUGIN_SKILL_NAMES`].
///
/// That construction is what makes the rename simultaneously **total** (the
/// frontmatter `name:` line and every cross-reference in prose are part of
/// the same string, so one pass covers them all) and **exact**:
///
/// - `rdm-document` renames to `document`, not to a `rdm-do`-prefixed hybrid,
///   because the token is matched whole;
/// - `rdm-wf-review-refute-fix`, `rdm-wf-estimate`, `rdm-mechanical`,
///   `rdm-next`, `rdm-side` and `rdm-review-on-finalize` are all left verbatim
///   because none is a table key;
/// - `--rdm-bin` is not even considered a token, because `-` precedes it.
fn rewrite_skill_names(body: &str) -> String {
    const NEEDLE: &[u8] = b"rdm-";
    let bytes = body.as_bytes();
    let mut out = String::with_capacity(body.len());
    let mut copied = 0usize;
    let mut i = 0usize;
    while i + NEEDLE.len() <= bytes.len() {
        if &bytes[i..i + NEEDLE.len()] != NEEDLE
            || (i > 0 && is_token_boundary_blocker(bytes[i - 1]))
        {
            i += 1;
            continue;
        }
        let mut end = i + NEEDLE.len();
        while end < bytes.len() && is_token_byte(bytes[end]) {
            end += 1;
        }
        let mut token_end = end;
        while token_end > i && bytes[token_end - 1] == b'-' {
            token_end -= 1;
        }
        // `i` and `token_end` bound a run of ASCII bytes, so both are UTF-8
        // char boundaries and slicing here can never panic.
        match PLUGIN_SKILL_NAMES
            .iter()
            .find(|(raw, _)| *raw == &body[i..token_end])
        {
            Some((_, plugin_name)) => {
                out.push_str(&body[copied..i]);
                out.push_str(plugin_name);
                copied = token_end;
                i = token_end;
            }
            // Not a skill name: skip past the whole token so no shorter
            // lookalike inside it can be matched.
            None => i = end,
        }
    }
    out.push_str(&body[copied..]);
    out
}

/// Rewrites every **bare** mention of `stem` (or of `<stem>.js`) in `body` to
/// the namespaced plugin form `rdm:<stem>`, leaving already-namespaced and
/// path-embedded occurrences alone.
///
/// The scan is token-exact, mirroring [`rewrite_skill_names`]: an occurrence
/// only counts when the preceding byte neither continues an identifier
/// (`[A-Za-z0-9_-]`) nor is a `:` (already namespaced) or `/` (still inside a
/// path literal), and when the byte following the match — after optionally
/// absorbing a `.js` file-name suffix — does not continue an identifier.
/// Absorbing `.js` is what turns a file-name mention such as
/// `` `rdm-wf-review-refute-fix.js` `` into the invocation form
/// `` `rdm:rdm-wf-review-refute-fix` `` rather than a nonsensical
/// `` `rdm:rdm-wf-review-refute-fix.js` ``.
fn namespace_engine_refs(body: &str, stem: &str) -> String {
    let bytes = body.as_bytes();
    let needle = stem.as_bytes();
    let mut out = String::with_capacity(body.len());
    let mut copied = 0usize;
    let mut i = 0usize;
    while i + needle.len() <= bytes.len() {
        if &bytes[i..i + needle.len()] != needle {
            i += 1;
            continue;
        }
        if i > 0 {
            let prev = bytes[i - 1];
            if is_token_boundary_blocker(prev) || prev == b':' || prev == b'/' {
                i += needle.len();
                continue;
            }
        }
        let mut end = i + needle.len();
        let after_js = end + ".js".len();
        if bytes[end..].starts_with(b".js")
            && (after_js >= bytes.len() || !is_token_byte(bytes[after_js]))
        {
            end = after_js;
        }
        // Reject anything that continues the identifier, and anything carrying
        // a file extension other than the `.js` absorbed above (`.json`,
        // `.js.map`, …) — a sentence-ending `.` followed by whitespace is not
        // an extension and does not block the match.
        if end < bytes.len()
            && (is_token_byte(bytes[end])
                || (bytes[end] == b'.'
                    && bytes.get(end + 1).is_some_and(u8::is_ascii_alphanumeric)))
        {
            i += needle.len();
            continue;
        }
        // `i` and `end` bound a run of ASCII bytes, so both are UTF-8 char
        // boundaries and slicing here can never panic.
        out.push_str(&body[copied..i]);
        out.push_str(PLUGIN_NAME);
        out.push(':');
        out.push_str(stem);
        copied = end;
        i = end;
    }
    out.push_str(&body[copied..]);
    out
}

/// Rewrites every reference a skill body makes to a shipped workflow engine
/// into the plugin-mode invocation form, and drops the raw-surface
/// provisioning clause that plugin installs make false.
///
/// Plugin shims invoke engines by namespaced NAME —
/// `` `rdm:rdm-wf-review-refute-fix` `` — rather than by a
/// `${CLAUDE_PLUGIN_ROOT}/workflows/<name>.js` `scriptPath`
/// (`docs/plugin-distribution.md`, Decision 3). Engine names keep their
/// `rdm-wf-` prefix (Decision 2), which is exactly what keeps the emitted
/// skill names and the emitted engine names disjoint.
///
/// The rewrite is **total over every mention**, not just over the source-tree
/// path literals: a plugin-installed shim reaches its engine only through the
/// namespace, so a bare `` `rdm-wf-review-refute-fix` `` left in an operative
/// "invoke the Workflow with …" instruction would not resolve. Both passes run
/// here:
///
/// 1. `.claude/workflows/<file>.js` path literals collapse to `rdm:<stem>`;
/// 2. every remaining bare `<stem>` / `<stem>.js` token is namespaced by
///    [`namespace_engine_refs`], which skips the ones pass 1 already produced.
///
/// Only [`SHIPPED_WORKFLOWS`] stems are namespaced. A stem this distribution
/// does **not** ship — `rdm-wf-dispatch-phase`, retired in favour of the prose
/// `rdm-dispatch-phase` skill — stays bare, because namespacing it would name a
/// plugin entry that does not exist.
///
/// Applied BEFORE [`rewrite_skill_names`]. The two are in fact
/// order-independent — the `rdm:<engine>` this produces has the kebab token
/// `rdm-wf-…`, which is not a [`PLUGIN_SKILL_NAMES`] key, and
/// `rewrite_skill_names` never produces a `.claude/workflows/` literal or an
/// engine stem — but the order is pinned here (and asserted by a test) so it
/// cannot drift into mattering unnoticed.
fn rewrite_workflow_refs(body: &str) -> String {
    let mut out = body.to_string();
    for (file_name, _) in SHIPPED_WORKFLOWS {
        let stem = file_name.strip_suffix(".js").unwrap_or(file_name);
        out = out.replace(
            &format!(".claude/workflows/{file_name}"),
            &format!("{PLUGIN_NAME}:{stem}"),
        );
        out = namespace_engine_refs(&out, stem);
    }
    out.replace(
        ", provisioned automatically by `rdm agent-config claude --skills`",
        ", installed by the `rdm` plugin",
    )
}

/// Namespaces every `rdm-effort-<level>` agent reference as
/// `rdm:rdm-effort-<level>`.
///
/// Claude Code scopes a plugin's agents with the plugin name — an
/// `agents/rdm-effort-high.md` whose frontmatter `name` is `rdm-effort-high`
/// loads as `rdm:rdm-effort-high` (Claude Code plugins reference, "Agents") —
/// so a plugin-installed skill must dispatch that scoped name. A reference
/// already carrying the `rdm:` prefix is left alone, so the rewrite is
/// idempotent.
fn rewrite_effort_agent_refs(body: &str) -> String {
    let namespaced = format!("{PLUGIN_NAME}:");
    let mut out = String::with_capacity(body.len());
    let mut rest = body;
    while let Some(i) = rest.find(EFFORT_AGENT_PREFIX) {
        out.push_str(&rest[..i]);
        if !out.ends_with(&namespaced) {
            out.push_str(&namespaced);
        }
        out.push_str(EFFORT_AGENT_PREFIX);
        rest = &rest[i + EFFORT_AGENT_PREFIX.len()..];
    }
    out.push_str(rest);
    out
}

/// Appends [`PLUGIN_RDM_BIN_NOTE`] to `body` when it needs one.
///
/// Applied last, after both renames, so its own `--rdm-bin` spelling is
/// carried through verbatim.
fn append_plugin_rdm_bin_note(body: String) -> String {
    if !body.contains("rdmBin") {
        return body;
    }
    let mut out = body;
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(PLUGIN_RDM_BIN_NOTE);
    out
}

/// Generates the `.claude-plugin/plugin.json` manifest for the `rdm` plugin.
///
/// The `version` is the rdm crate version. There is deliberately **no**
/// `workflows` key: the `workflows/` directory is convention-discovered by
/// the Claude Code runtime, and the manifest key *replaces* the default
/// location rather than adding to it.
///
/// # Examples
///
/// ```
/// use rdm_core::agent_config::generate_plugin_manifest;
///
/// let manifest = generate_plugin_manifest();
/// let parsed: serde_json::Value = serde_json::from_str(&manifest).unwrap();
/// assert_eq!(parsed["name"], "rdm");
/// assert!(parsed["workflows"].is_null());
/// ```
pub fn generate_plugin_manifest() -> String {
    let manifest = serde_json::json!({
        "name": PLUGIN_NAME,
        "version": env!("CARGO_PKG_VERSION"),
        "description": PLUGIN_DESCRIPTION,
        "author": {
            "name": "Edward Paget",
            "url": env!("CARGO_PKG_REPOSITORY"),
        },
    });
    let mut out = serde_json::to_string_pretty(&manifest)
        .expect("a manifest built from string literals always serializes");
    out.push('\n');
    out
}

/// Generates the plugin-layout skill files: the same eleven skills
/// [`generate_skills`] emits, re-rooted at `skills/<plugin-name>/SKILL.md`
/// and passed through the plugin-mode content transforms.
///
/// The raw surface is called unchanged and every transform runs afterwards on
/// its output, so this function cannot alter what `--skills` emits.
///
/// # Panics
///
/// Panics if [`generate_skills`] emits a skill whose directory name is absent
/// from [`PLUGIN_SKILL_NAMES`]. That is a programmer error meaning the two
/// have drifted — a twelfth skill was added without a plugin-mode name —
/// and panicking is preferable to silently shipping a plugin directory that
/// still carries the `rdm-` prefix.
///
/// # Examples
///
/// ```
/// use rdm_core::agent_config::{SkillOptions, generate_plugin_skills};
///
/// let skills = generate_plugin_skills(&SkillOptions {
///     project: Some("myproj".to_string()),
///     principles_file: None,
/// });
/// assert_eq!(skills.len(), 11);
/// assert_eq!(skills[0].relative_path, "skills/roadmap/SKILL.md");
/// ```
pub fn generate_plugin_skills(opts: &SkillOptions) -> Vec<PluginFile> {
    generate_skills(opts)
        .into_iter()
        .map(|skill| {
            let raw_name = skill
                .relative_path
                .split('/')
                .next()
                .unwrap_or(skill.relative_path);
            let plugin_name = PLUGIN_SKILL_NAMES
                .iter()
                .find(|(raw, _)| *raw == raw_name)
                .map(|(_, plugin_name)| *plugin_name)
                .unwrap_or_else(|| {
                    panic!(
                        "no PLUGIN_SKILL_NAMES entry for emitted skill {raw_name:?}: \
                         generate_skills and the plugin-name table have drifted"
                    )
                });
            let content = append_plugin_rdm_bin_note(rewrite_skill_names(
                &rewrite_effort_agent_refs(&rewrite_workflow_refs(&skill.content)),
            ));
            PluginFile {
                relative_path: format!("skills/{plugin_name}/SKILL.md"),
                content,
            }
        })
        .collect()
}

/// Generates the plugin-layout workflow scripts: exactly the set
/// [`generate_workflows`] returns, re-rooted under `workflows/` at the plugin
/// root (a sibling of `skills/`, never inside `.claude-plugin/`).
///
/// Content passes through **verbatim** — there is deliberately no `meta.name`
/// transform. Engine names keep their `rdm-wf-` prefix in plugin mode
/// (`docs/plugin-distribution.md`, Decision 2), so the runtime renders them as
/// `/rdm:rdm-wf-review-refute-fix` and the emitted plugin bytes equal the raw
/// emitted bytes, which in turn equal this repo's own `.claude/workflows/*.js`.
/// That prefix is also the disambiguator that keeps the emitted skill-name set
/// and the emitted engine-name set disjoint: dropping it as well as `rdm-`
/// would collapse the `review` shim and its engine onto one listing entry.
///
/// # Examples
///
/// ```
/// use rdm_core::agent_config::generate_plugin_workflows;
///
/// let workflows = generate_plugin_workflows();
/// assert_eq!(workflows.len(), 5);
/// assert_eq!(
///     workflows[0].relative_path,
///     "workflows/rdm-wf-review-refute-fix.js"
/// );
/// ```
pub fn generate_plugin_workflows() -> Vec<PluginFile> {
    generate_workflows()
        .into_iter()
        .map(|workflow| PluginFile {
            relative_path: format!("workflows/{}", workflow.relative_path),
            content: workflow.content.to_string(),
        })
        .collect()
}

/// Generates the plugin-layout agent definitions: the five
/// `rdm-effort-<level>` definitions from [`generate_agents`], byte for byte,
/// re-rooted under `agents/` at the plugin root (a sibling of `skills/` and
/// `workflows/`, convention-discovered by Claude Code). `rdm-mechanical` is
/// deliberately not included — it stays a `--skills`-only definition.
///
/// Claude Code loads these under the plugin-scoped names `rdm:rdm-effort-<level>`,
/// which is what [`generate_plugin_skills`] rewrites skill references to.
///
/// # Examples
///
/// ```
/// use rdm_core::agent_config::generate_plugin_agents;
///
/// let agents = generate_plugin_agents();
/// assert_eq!(agents.len(), 5);
/// assert_eq!(agents[0].relative_path, "agents/rdm-effort-low.md");
/// ```
pub fn generate_plugin_agents() -> Vec<PluginFile> {
    generate_agents()
        .into_iter()
        .filter(|agent| agent.relative_path.starts_with(EFFORT_AGENT_PREFIX))
        .map(|agent| PluginFile {
            relative_path: format!("agents/{}", agent.relative_path),
            content: agent.content.to_string(),
        })
        .collect()
}

/// Generates the complete `rdm` plugin tree: the manifest, then the eleven
/// plugin-layout skills, then the five workflow engines, then the five
/// effort agent definitions — 22 files, all paths relative to the plugin root.
///
/// # Panics
///
/// Panics under the same skill-table drift condition as
/// [`generate_plugin_skills`].
///
/// # Examples
///
/// ```
/// use rdm_core::agent_config::{SkillOptions, generate_plugin_files};
///
/// let files = generate_plugin_files(&SkillOptions {
///     project: None,
///     principles_file: None,
/// });
/// assert_eq!(files.len(), 22);
/// assert_eq!(files[0].relative_path, ".claude-plugin/plugin.json");
/// ```
pub fn generate_plugin_files(opts: &SkillOptions) -> Vec<PluginFile> {
    let mut files = vec![PluginFile {
        relative_path: ".claude-plugin/plugin.json".to_string(),
        content: generate_plugin_manifest(),
    }];
    files.extend(generate_plugin_skills(opts));
    files.extend(generate_plugin_workflows());
    files.extend(generate_plugin_agents());
    files
}

fn skill_principles_note(path: &str) -> String {
    format!(
        "\n## Principles\n\nRead `{path}` before starting. It contains project conventions that should guide your work."
    )
}

fn render_skill(
    template: &str,
    proj_placeholder: &str,
    proj_value: &str,
    principles_note: Option<&str>,
) -> String {
    let principles = principles_note.unwrap_or("");
    template
        .replace(proj_placeholder, proj_value)
        .replace("{principles}", principles)
}

fn skill_roadmap(proj_flag: &str, principles_note: Option<&str>) -> SkillFile {
    SkillFile {
        relative_path: "rdm-roadmap/SKILL.md",
        content: render_skill(
            include_str!("templates/skill-roadmap-cli.md"),
            "{proj_flag}",
            proj_flag,
            principles_note,
        ),
    }
}

fn skill_do(proj_flag: &str, principles_note: Option<&str>) -> SkillFile {
    SkillFile {
        relative_path: "rdm-do/SKILL.md",
        content: render_skill(
            include_str!("templates/skill-do-cli.md"),
            "{proj_flag}",
            proj_flag,
            principles_note,
        ),
    }
}

fn skill_document(proj_flag: &str, principles_note: Option<&str>) -> SkillFile {
    SkillFile {
        relative_path: "rdm-document/SKILL.md",
        content: render_skill(
            include_str!("templates/skill-document-cli.md"),
            "{proj_flag}",
            proj_flag,
            principles_note,
        ),
    }
}

fn skill_review(proj_flag: &str, principles_note: Option<&str>) -> SkillFile {
    SkillFile {
        relative_path: "rdm-review/SKILL.md",
        content: render_skill(
            include_str!("templates/skill-review-cli.md"),
            "{proj_flag}",
            proj_flag,
            principles_note,
        ),
    }
}

fn skill_estimate(proj_flag: &str, principles_note: Option<&str>) -> SkillFile {
    SkillFile {
        relative_path: "rdm-estimate/SKILL.md",
        content: render_skill(
            include_str!("templates/skill-estimate-cli.md"),
            "{proj_flag}",
            proj_flag,
            principles_note,
        ),
    }
}

fn skill_dispatch_phase(proj_flag: &str, principles_note: Option<&str>) -> SkillFile {
    SkillFile {
        relative_path: "rdm-dispatch-phase/SKILL.md",
        content: render_skill(
            include_str!("templates/skill-dispatch-phase-cli.md"),
            "{proj_flag}",
            proj_flag,
            principles_note,
        ),
    }
}

fn skill_autopilot(proj_flag: &str, principles_note: Option<&str>) -> SkillFile {
    SkillFile {
        relative_path: "rdm-autopilot/SKILL.md",
        content: render_skill(
            include_str!("templates/skill-autopilot-cli.md"),
            "{proj_flag}",
            proj_flag,
            principles_note,
        ),
    }
}

fn skill_land(proj_flag: &str, principles_note: Option<&str>) -> SkillFile {
    SkillFile {
        relative_path: "rdm-land/SKILL.md",
        content: render_skill(
            include_str!("templates/skill-land-cli.md"),
            "{proj_flag}",
            proj_flag,
            principles_note,
        ),
    }
}

fn skill_revise(proj_flag: &str, principles_note: Option<&str>) -> SkillFile {
    SkillFile {
        relative_path: "rdm-revise/SKILL.md",
        content: render_skill(
            include_str!("templates/skill-revise-cli.md"),
            "{proj_flag}",
            proj_flag,
            principles_note,
        ),
    }
}

fn skill_backlog(proj_flag: &str, principles_note: Option<&str>) -> SkillFile {
    SkillFile {
        relative_path: "rdm-backlog/SKILL.md",
        content: render_skill(
            include_str!("templates/skill-backlog-cli.md"),
            "{proj_flag}",
            proj_flag,
            principles_note,
        ),
    }
}

fn skill_plan_review(proj_flag: &str, principles_note: Option<&str>) -> SkillFile {
    SkillFile {
        relative_path: "rdm-plan-review/SKILL.md",
        content: render_skill(
            include_str!("templates/skill-plan-review-cli.md"),
            "{proj_flag}",
            proj_flag,
            principles_note,
        ),
    }
}

fn section_principles(path: &str) -> String {
    format!(
        r#"## Principles

Read `{path}` before starting implementation work. It contains project conventions and design principles that should guide your decisions."#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_runtime_assets_match_canonical_production_sources() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        for asset in generate_codex_runtime() {
            let source = if let Some(name) = asset.relative_path.strip_prefix("shared/") {
                repo.join(".claude/workflows/lib").join(name)
            } else {
                repo.join("scripts").join(asset.relative_path)
            };
            let expected = std::fs::read_to_string(&source)
                .unwrap()
                .replace("../../.claude/workflows/lib/", "../shared/");
            assert_eq!(
                asset.content,
                expected,
                "{} drifted; run node scripts/gen-codex-runtime.mjs",
                source.display()
            );
        }
    }

    #[test]
    fn codex_local_skills_match_downstream_generation() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        for skill in generate_codex_skills(&SkillOptions {
            project: Some("rdm".into()),
            principles_file: Some("docs/principles.md".into()),
        }) {
            let local = repo.join(".agents/skills").join(skill.relative_path);
            assert_eq!(
                std::fs::read_to_string(&local).unwrap(),
                skill.content,
                "{} drifted; run sh scripts/gen-codex-skills.sh",
                local.display()
            );
        }
    }

    #[test]
    fn codex_platform_and_skills_are_self_contained() {
        assert_eq!("CoDeX".parse::<Platform>().unwrap(), Platform::Codex);
        assert_eq!(Platform::Codex.to_string(), "codex");
        assert_eq!(Platform::Codex.conventional_path(), "AGENTS.md");
        assert_eq!(
            Platform::Codex.project_skills_subdir(),
            Some(".agents/skills")
        );
        for project in [None, Some("acme".to_string())] {
            let skills = generate_codex_skills(&SkillOptions {
                project,
                principles_file: Some("docs/principles.md".to_string()),
            });
            assert_eq!(skills.len(), 4);
            for skill in skills {
                let yaml = skill.content.split("---").nth(1).unwrap();
                let meta: serde_json::Value = crate::frontmatter::from_str(yaml).unwrap();
                assert_eq!(
                    format!("{}/SKILL.md", meta["name"].as_str().unwrap()),
                    skill.relative_path
                );
                assert!(!meta["description"].as_str().unwrap().is_empty());
                assert!(skill.content.contains("docs/principles.md"));
                for unresolved in [
                    "{proj_flag}",
                    "{principles}",
                    "Workflow(",
                    ".claude/",
                    "$ARGUMENTS",
                ] {
                    assert!(
                        !skill.content.contains(unresolved),
                        "{}: {unresolved}",
                        skill.relative_path
                    );
                }
            }
        }
    }

    #[test]
    fn platform_from_str_valid() {
        assert_eq!("claude".parse::<Platform>().unwrap(), Platform::Claude);
        assert_eq!("agents-md".parse::<Platform>().unwrap(), Platform::AgentsMd);
        assert_eq!("cursor".parse::<Platform>().unwrap(), Platform::Cursor);
        assert_eq!("copilot".parse::<Platform>().unwrap(), Platform::Copilot);
        assert_eq!("pi".parse::<Platform>().unwrap(), Platform::Pi);
    }

    #[test]
    fn platform_from_str_case_insensitive() {
        assert_eq!("Claude".parse::<Platform>().unwrap(), Platform::Claude);
        assert_eq!("CURSOR".parse::<Platform>().unwrap(), Platform::Cursor);
    }

    #[test]
    fn platform_from_str_invalid() {
        let err = "vim".parse::<Platform>().unwrap_err();
        assert!(err.contains("unknown platform"));
        assert!(err.contains("vim"));
    }

    #[test]
    fn platform_display() {
        assert_eq!(Platform::Claude.to_string(), "claude");
        assert_eq!(Platform::AgentsMd.to_string(), "agents-md");
        assert_eq!(Platform::Cursor.to_string(), "cursor");
        assert_eq!(Platform::Copilot.to_string(), "copilot");
        assert_eq!(Platform::Pi.to_string(), "pi");
    }

    #[test]
    fn conventional_path() {
        assert_eq!(Platform::Claude.conventional_path(), "CLAUDE.md");
        assert_eq!(Platform::AgentsMd.conventional_path(), "AGENTS.md");
        assert_eq!(
            Platform::Cursor.conventional_path(),
            ".cursor/rules/rdm.mdc"
        );
        assert_eq!(
            Platform::Copilot.conventional_path(),
            ".github/copilot-instructions.md"
        );
        assert_eq!(Platform::Pi.conventional_path(), ".pi/AGENTS.md");
    }

    #[test]
    fn pi_user_level_instruction_path() {
        let path = Platform::Pi.user_level_instruction_path().unwrap();
        assert!(
            path.ends_with(".pi/agent/AGENTS.md"),
            "unexpected path: {}",
            path.display()
        );
    }

    #[test]
    fn project_skills_subdir_for_claude_and_pi() {
        assert_eq!(
            Platform::Claude.project_skills_subdir(),
            Some(".claude/skills")
        );
        assert_eq!(Platform::Pi.project_skills_subdir(), Some(".pi/skills"));
        assert_eq!(Platform::AgentsMd.project_skills_subdir(), None);
        assert_eq!(Platform::Cursor.project_skills_subdir(), None);
        assert_eq!(Platform::Copilot.project_skills_subdir(), None);
    }

    #[test]
    fn user_level_skills_dir_for_claude() {
        let path = Platform::Claude.user_level_skills_dir().unwrap();
        assert!(
            path.ends_with(".claude/skills"),
            "unexpected path: {}",
            path.display()
        );
    }

    #[test]
    fn user_level_skills_dir_for_pi() {
        let path = Platform::Pi.user_level_skills_dir().unwrap();
        assert!(
            path.ends_with(".pi/agent/skills"),
            "unexpected path: {}",
            path.display()
        );
    }

    #[test]
    fn user_level_skills_dir_rejects_unsupported() {
        assert!(Platform::Cursor.user_level_skills_dir().is_err());
        assert!(Platform::AgentsMd.user_level_skills_dir().is_err());
        assert!(Platform::Copilot.user_level_skills_dir().is_err());
    }

    #[test]
    fn claude_user_level_instruction_path_default() {
        let path = Platform::Claude.user_level_instruction_path().unwrap();
        assert!(
            path.ends_with(".claude/CLAUDE.md"),
            "unexpected path: {}",
            path.display()
        );
    }

    #[test]
    fn generate_with_project_name() {
        let content = generate_agent_config(&AgentConfigOptions {
            platform: Platform::AgentsMd,
            project: Some("myproj".to_string()),
            principles_file: None,
        });
        assert!(content.contains("--project myproj"));
        assert!(!content.contains("<PROJECT>"));
    }

    #[test]
    fn cli_instructions_teach_document_reviews() {
        let content = generate_agent_config(&AgentConfigOptions {
            platform: Platform::AgentsMd,
            project: Some("myproj".to_string()),
            principles_file: None,
        });
        assert!(content.contains("## Document reviews"));
        assert!(content.contains("rdm review start --on task/<slug>"));
        assert!(content.contains("rdm review submit <review-id> --verdict request-changes"));
        assert!(content.contains("--occurrence <n>"));
        assert!(content.contains("--type review"));
        // Drifted-range semantics are spelled out for agents (JSON ranges
        // index the created_commit body).
        assert!(content.contains("drifted"));
        assert!(content.contains("created_commit"));
        // The project flag is substituted into the review commands too.
        assert!(content.contains("rdm review requests --project myproj"));
        // The agent loop is automated by the rdm-revise skill.
        assert!(content.contains("rdm-revise"));
    }

    /// The emitted CLI instructions must teach the *scoped* commit model.
    ///
    /// `rdm status`/`commit`/`discard` have not operated on the whole plan
    /// repo since commit scoping shipped, and an agent that believes they do
    /// will either refuse to commit (fearing it sweeps a teammate's work) or
    /// misread another changeset's paths as its own. The retired claim is
    /// asserted absent so a future edit cannot quietly reintroduce it.
    #[test]
    fn cli_instructions_teach_linking_across_platforms() {
        for platform in [
            Platform::Claude,
            Platform::AgentsMd,
            Platform::Cursor,
            Platform::Copilot,
            Platform::Pi,
        ] {
            let content = generate_agent_config(&AgentConfigOptions {
                platform,
                project: Some("myproj".to_string()),
                principles_file: None,
            });
            assert!(
                content.contains("## Linking"),
                "{platform:?} missing Linking section"
            );
            assert!(
                content.contains("rdm:roadmap/<slug>"),
                "{platform:?} missing roadmap link form"
            );
            assert!(
                content.contains("rdm:phase/<roadmap-slug>/<stem-or-number>"),
                "{platform:?} missing phase link form"
            );
            assert!(
                content.contains("rdm:task/<slug>"),
                "{platform:?} missing task link form"
            );
            assert!(
                content.contains("rdm:src/<path>[@<rev>][#Lstart[-Lend]]"),
                "{platform:?} missing code link form"
            );
            assert!(
                content.contains("rdm link check --on <ref> --project myproj"),
                "{platform:?} did not substitute --project myproj into the Linking section"
            );
        }
    }

    #[test]
    fn cli_instructions_linking_section_substitutes_placeholder_project() {
        let content = generate_agent_config(&AgentConfigOptions {
            platform: Platform::AgentsMd,
            project: None,
            principles_file: None,
        });
        assert!(content.contains("## Linking"));
        assert!(content.contains("rdm link check --on <ref> --project <PROJECT>"));
        // No accidental hardcoded project name leaking into the section.
        let linking = content
            .split("## Linking")
            .nth(1)
            .expect("missing Linking section")
            .split("## Planning workflow")
            .next()
            .expect("missing following section");
        assert!(!linking.contains("{proj_flag}"));
    }

    #[test]
    fn cli_instructions_teach_session_scoped_commit() {
        let content = generate_agent_config(&AgentConfigOptions {
            platform: Platform::AgentsMd,
            project: Some("myproj".to_string()),
            principles_file: None,
        });
        // The retired whole-tree claim.
        assert!(
            !content.contains("operate on the whole plan repo's git state"),
            "emitted CLI instructions still claim whole-tree commit semantics"
        );
        assert!(!content.contains("land every staged change as one commit"));
        // The concept and its vocabulary.
        assert!(content.contains("changeset"));
        assert!(content.contains("RDM_SESSION"));
        // The observation and recovery surface, exactly as the binary spells it.
        assert!(content.contains("rdm session id"));
        assert!(content.contains("rdm session list"));
        assert!(content.contains("rdm session journal"));
        assert!(content.contains("rdm commit --changeset <id>"));
        assert!(content.contains("rdm commit --all"));
        assert!(content.contains("rdm status --all"));
        // Batching survives — the guidance was corrected, not deleted.
        assert!(content.contains("batching"));
        // Self-containment: an emitted tree has none of this repo's docs.
        assert!(!content.contains("session-identity.md"));
        assert!(!content.contains("scoping-model-decision.md"));
    }

    #[test]
    fn generate_without_project_name() {
        let content = generate_agent_config(&AgentConfigOptions {
            platform: Platform::AgentsMd,
            project: None,
            principles_file: None,
        });
        assert!(content.contains("--project <PROJECT>"));
    }

    #[test]
    fn generate_contains_key_sections() {
        let content = generate_agent_config(&AgentConfigOptions {
            platform: Platform::AgentsMd,
            project: None,
            principles_file: None,
        });
        assert!(content.contains("# rdm"));
        assert!(content.contains("## Setup"));
        assert!(content.contains("## Discovering work"));
        assert!(content.contains("## Reading details"));
        assert!(content.contains("## Updating status"));
        assert!(content.contains("## Creating items"));
        assert!(content.contains("## Body content"));
        assert!(content.contains("## Planning workflow"));
        assert!(content.contains("## Status transitions"));
    }

    #[test]
    fn generate_contains_key_commands() {
        let content = generate_agent_config(&AgentConfigOptions {
            platform: Platform::AgentsMd,
            project: None,
            principles_file: None,
        });
        assert!(content.contains("rdm roadmap list"));
        assert!(content.contains("rdm task list"));
        assert!(content.contains("rdm roadmap show"));
        assert!(content.contains("rdm phase show"));
        assert!(content.contains("rdm task show"));
        assert!(content.contains("rdm phase update"));
        assert!(content.contains("rdm task update"));
        assert!(content.contains("rdm roadmap create"));
        assert!(content.contains("rdm phase create"));
        assert!(content.contains("rdm task create"));
        assert!(content.contains("--no-edit"));
        assert!(content.contains("--no-body"));
    }

    #[test]
    fn cursor_has_mdc_frontmatter() {
        let content = generate_agent_config(&AgentConfigOptions {
            platform: Platform::Cursor,
            project: None,
            principles_file: None,
        });
        assert!(content.starts_with("---\n"));
        assert!(content.contains("description:"));
        assert!(content.contains("globs:"));
        // Should still have the instructions after frontmatter
        assert!(content.contains("# rdm"));
    }

    #[test]
    fn claude_no_mdc_frontmatter() {
        let content = generate_agent_config(&AgentConfigOptions {
            platform: Platform::Claude,
            project: None,
            principles_file: None,
        });
        assert!(!content.starts_with("---"));
    }

    #[test]
    fn copilot_no_mdc_frontmatter() {
        let content = generate_agent_config(&AgentConfigOptions {
            platform: Platform::Copilot,
            project: None,
            principles_file: None,
        });
        assert!(!content.starts_with("---"));
    }

    #[test]
    fn planning_workflow_section_contains_key_steps() {
        let content = generate_agent_config(&AgentConfigOptions {
            platform: Platform::AgentsMd,
            project: Some("myproj".to_string()),
            principles_file: None,
        });
        assert!(content.contains("### Before starting work"));
        assert!(content.contains("### Implementing a roadmap phase"));
        assert!(content.contains("### Discovering bugs or side-work"));
        assert!(content.contains("### When a task grows too complex"));
        assert!(content.contains("rdm promote"));
    }

    #[test]
    fn planning_workflow_uses_project_flag() {
        let content = generate_agent_config(&AgentConfigOptions {
            platform: Platform::AgentsMd,
            project: Some("myproj".to_string()),
            principles_file: None,
        });
        // Workflow section should embed the project flag
        assert!(content.contains("rdm roadmap list --project myproj"));
        assert!(content.contains("rdm task list --project myproj"));
    }

    #[test]
    fn status_transitions_documents_phase_statuses() {
        let content = generate_agent_config(&AgentConfigOptions {
            platform: Platform::AgentsMd,
            project: None,
            principles_file: None,
        });
        assert!(content.contains("### Phase statuses"));
        assert!(content.contains("`not-started` → `in-progress`"));
        assert!(content.contains("`in-progress` → `done`"));
        assert!(content.contains("`in-progress` → `blocked`"));
        assert!(content.contains("`blocked` → `in-progress`"));
        assert!(content.contains("`in-progress` → `needs-review`"));
        assert!(content.contains("`needs-review` → `reviewed`"));
        assert!(content.contains("`reviewed` → `done`"));
    }

    #[test]
    fn status_transitions_documents_task_statuses() {
        let content = generate_agent_config(&AgentConfigOptions {
            platform: Platform::AgentsMd,
            project: None,
            principles_file: None,
        });
        assert!(content.contains("### Task statuses"));
        assert!(content.contains("`open` → `in-progress`"));
        assert!(content.contains("`in-progress` → `done`"));
        assert!(content.contains("`in-progress` → `wont-fix`"));
        assert!(content.contains("`open` → `wont-fix`"));
        assert!(content.contains("`in-progress` → `needs-review`"));
        assert!(content.contains("`needs-review` → `reviewed`"));
        assert!(content.contains("`reviewed` → `done`"));
    }

    #[test]
    fn principles_section_included_when_file_specified() {
        let content = generate_agent_config(&AgentConfigOptions {
            platform: Platform::AgentsMd,
            project: None,
            principles_file: Some("docs/principles.md".to_string()),
        });
        assert!(content.contains("## Principles"));
        assert!(content.contains("docs/principles.md"));
    }

    #[test]
    fn principles_section_excluded_when_no_file() {
        let content = generate_agent_config(&AgentConfigOptions {
            platform: Platform::AgentsMd,
            project: None,
            principles_file: None,
        });
        assert!(!content.contains("## Principles"));
    }

    // --- Skill generation tests ---

    #[test]
    fn generate_skills_returns_eleven_files() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        // Workflows are a separate emission surface (see `generate_workflows`)
        // and are not counted here — this assertion should not grow when the
        // workflow lane gains or loses files.
        assert_eq!(skills.len(), 11);
    }

    #[test]
    fn generate_skills_correct_paths() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        assert_eq!(skills[0].relative_path, "rdm-roadmap/SKILL.md");
        assert_eq!(skills[1].relative_path, "rdm-do/SKILL.md");
        assert_eq!(skills[2].relative_path, "rdm-review/SKILL.md");
        assert_eq!(skills[3].relative_path, "rdm-document/SKILL.md");
        assert_eq!(skills[4].relative_path, "rdm-estimate/SKILL.md");
        assert_eq!(skills[5].relative_path, "rdm-dispatch-phase/SKILL.md");
        assert_eq!(skills[6].relative_path, "rdm-autopilot/SKILL.md");
        assert_eq!(skills[7].relative_path, "rdm-land/SKILL.md");
        assert_eq!(skills[8].relative_path, "rdm-revise/SKILL.md");
        assert_eq!(skills[9].relative_path, "rdm-plan-review/SKILL.md");
        assert_eq!(skills[10].relative_path, "rdm-backlog/SKILL.md");
    }

    // --- Workflow generation tests ---

    #[test]
    fn generate_workflows_returns_all_five_engines() {
        let workflows = generate_workflows();
        let paths: Vec<&str> = workflows.iter().map(|w| w.relative_path).collect();
        assert_eq!(
            paths,
            vec![
                "rdm-wf-review-refute-fix.js",
                "rdm-wf-plan-review.js",
                "rdm-wf-estimate.js",
                "rdm-wf-backlog.js",
                "rdm-wf-document.js",
            ]
        );
        assert_eq!(workflows.len(), 5);
    }

    #[test]
    fn generate_workflows_are_byte_identical_to_source() {
        // Intentionally a live comparison against the checked-in
        // `.claude/workflows/*.js` files (not a hardcoded fixture), so a
        // future hand-edit to either the templates or the dogfood copies
        // that isn't mirrored to the other fails CI immediately.
        let repo_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("rdm-core manifest dir has a parent");
        for workflow in generate_workflows() {
            let source_path = repo_root
                .join(".claude/workflows")
                .join(workflow.relative_path);
            let source = std::fs::read_to_string(&source_path)
                .unwrap_or_else(|e| panic!("failed to read {}: {e}", source_path.display()));
            assert_eq!(
                workflow.content, source,
                "{} drifted from the embedded template",
                workflow.relative_path
            );
        }
    }

    // --- Agent-definition generation tests ---

    #[test]
    fn generate_agents_returns_six_files() {
        let agents = generate_agents();
        let paths: Vec<&str> = agents.iter().map(|a| a.relative_path).collect();
        assert_eq!(
            paths,
            vec![
                "rdm-mechanical.md",
                "rdm-effort-low.md",
                "rdm-effort-medium.md",
                "rdm-effort-high.md",
                "rdm-effort-xhigh.md",
                "rdm-effort-max.md",
            ]
        );
    }

    /// The value of a top-level `key:` line in a definition's YAML frontmatter.
    fn frontmatter_value<'a>(content: &'a str, key: &str) -> Option<&'a str> {
        let body = content.strip_prefix("---\n")?;
        let end = body.find("\n---\n")?;
        body[..end].lines().find_map(|line| {
            line.strip_prefix(key)
                .and_then(|rest| rest.strip_prefix(':'))
                .map(str::trim)
        })
    }

    #[test]
    fn effort_agents_cover_every_claude_effort_and_name_their_file() {
        use crate::model::Effort;
        use crate::model_policy::Host;
        let agents = generate_agents();
        let effort_agents: Vec<&AgentFile> = agents
            .iter()
            .filter(|a| a.relative_path.starts_with(EFFORT_AGENT_PREFIX))
            .collect();
        let mut covered = Vec::new();
        for agent in &effort_agents {
            let stem = agent.relative_path.strip_suffix(".md").unwrap();
            assert_eq!(
                frontmatter_value(agent.content, "name"),
                Some(stem),
                "{stem}: frontmatter `name` must equal the file stem, or the type is not found"
            );
            let level = stem.strip_prefix(EFFORT_AGENT_PREFIX).unwrap();
            let effort: Effort = frontmatter_value(agent.content, "effort")
                .unwrap_or_else(|| panic!("{stem} declares no effort"))
                .parse()
                .unwrap_or_else(|e| panic!("{stem}: effort does not parse: {e}"));
            assert_eq!(effort.to_string(), level, "{stem}: effort matches the stem");
            assert_eq!(
                frontmatter_value(agent.content, "model"),
                None,
                "{stem}: no model key"
            );
            assert_eq!(
                frontmatter_value(agent.content, "tools"),
                None,
                "{stem}: no tools key"
            );
            covered.push(effort);
        }
        assert_eq!(covered, Host::Claude.valid_efforts().to_vec());
    }

    #[test]
    fn dispatch_agent_name_aliases_use_effort_agents() {
        use crate::model_policy::{Host, Profile};
        for model in CLAUDE_AGENT_MODEL_ALIASES {
            for &effort in Host::Claude.valid_efforts() {
                let profile = Profile {
                    model: model.to_string(),
                    effort,
                };
                assert_eq!(
                    dispatch_agent_name(&profile),
                    format!("rdm-effort-{effort}"),
                    "{model}@{effort}"
                );
            }
        }
    }

    #[test]
    fn dispatch_agent_name_is_injective_on_slug_collisions() {
        use crate::model::Effort;
        use crate::model_policy::Profile;
        let name = |model: &str| {
            dispatch_agent_name(&Profile {
                model: model.to_string(),
                effort: Effort::High,
            })
        };
        let dotted = name("openai/gpt-5.1");
        let dashed = name("openai/gpt-5-1");
        assert_ne!(dotted, dashed);
        assert_eq!(dotted, name("openai/gpt-5.1"));
        for n in [
            dotted,
            dashed,
            name("Weird::Model#[id]"),
            name("a-very-long-provider-name/with-an-even-longer-model-identifier-v2"),
        ] {
            assert!(n.starts_with(MODEL_AGENT_PREFIX), "{n}");
            assert!(
                n.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'),
                "{n}"
            );
        }
    }

    #[test]
    fn generate_model_agents_default_config_is_empty() {
        assert!(
            generate_model_agents(&crate::config::Config::default())
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn generated_model_agent_frontmatter_names_its_file_and_profile() {
        use crate::model::Effort;
        let config = crate::config::Config::from_toml(
            "[models.profiles.claude.medium]\nmodel = \"openai/gpt:x#1\"\n",
        )
        .unwrap();
        let agents = generate_model_agents(&config).unwrap();
        assert!(!agents.is_empty());
        let effort_body = generate_agents()
            .into_iter()
            .find(|a| a.relative_path == "rdm-effort-high.md")
            .map(|a| a.content.split_once("\n---\n").unwrap().1.to_string())
            .unwrap();
        let mut efforts = Vec::new();
        for agent in &agents {
            let stem = agent.relative_path.strip_suffix(".md").unwrap();
            assert!(stem.starts_with(MODEL_AGENT_PREFIX), "{stem}");
            assert_eq!(frontmatter_value(&agent.content, "name"), Some(stem));
            let model: String =
                serde_json::from_str(frontmatter_value(&agent.content, "model").unwrap()).unwrap();
            assert_eq!(model, "openai/gpt:x#1");
            let effort: Effort = frontmatter_value(&agent.content, "effort")
                .unwrap()
                .parse()
                .unwrap();
            assert_eq!(
                stem,
                dispatch_agent_name(&crate::model_policy::Profile { model, effort })
            );
            assert_eq!(
                agent.content.split_once("\n---\n").unwrap().1,
                effort_body,
                "{stem}: body is the effort agents' body"
            );
            efforts.push(effort);
        }
        // Implement at medium climbs medium -> high -> xhigh under rework.
        assert_eq!(efforts, vec![Effort::High, Effort::Medium, Effort::Xhigh]);
    }

    #[test]
    fn plugin_agents_are_the_effort_agents_byte_for_byte() {
        let raw: Vec<(String, &str)> = generate_agents()
            .into_iter()
            .filter(|a| a.relative_path.starts_with(EFFORT_AGENT_PREFIX))
            .map(|a| (format!("agents/{}", a.relative_path), a.content))
            .collect();
        let plugin: Vec<(String, String)> = generate_plugin_agents()
            .into_iter()
            .map(|f| (f.relative_path, f.content))
            .collect();
        assert_eq!(plugin.len(), 5);
        assert_eq!(
            plugin,
            raw.into_iter()
                .map(|(p, c)| (p, c.to_string()))
                .collect::<Vec<_>>()
        );
        assert!(
            plugin.iter().all(|(p, _)| !p.contains("rdm-mechanical")),
            "rdm-mechanical stays --skills-only"
        );
    }

    #[test]
    fn rewrite_effort_agent_refs_namespaces_agent_names_once() {
        assert_eq!(
            rewrite_effort_agent_refs("dispatch with `subagent_type: rdm-effort-high` and a model"),
            "dispatch with `subagent_type: rdm:rdm-effort-high` and a model"
        );
        assert_eq!(
            rewrite_effort_agent_refs("`rdm-effort-<profiles.plan.effort>`"),
            "`rdm:rdm-effort-<profiles.plan.effort>`"
        );
        // Idempotent: an already-namespaced reference is left alone.
        assert_eq!(
            rewrite_effort_agent_refs("rdm:rdm-effort-low"),
            "rdm:rdm-effort-low"
        );
        // Unrelated text is untouched.
        let unrelated = "the `rdm-wf-review-refute-fix` engine and `rdm-mechanical` agent";
        assert_eq!(rewrite_effort_agent_refs(unrelated), unrelated);
    }

    #[test]
    fn plugin_dispatch_skill_names_effort_agents_the_plugin_emits() {
        // Every effort-agent reference in a plugin skill body resolves to an
        // agent the plugin tree emits, under its namespaced name.
        let opts = plugin_test_opts();
        let emitted: Vec<String> = generate_plugin_agents()
            .iter()
            .map(|f| {
                let stem = f
                    .relative_path
                    .strip_prefix("agents/")
                    .and_then(|p| p.strip_suffix(".md"))
                    .unwrap();
                format!("{PLUGIN_NAME}:{stem}")
            })
            .collect();
        let dispatch = generate_plugin_skills(&opts)
            .into_iter()
            .find(|f| f.relative_path == "skills/dispatch-phase/SKILL.md")
            .unwrap();
        let refs = dispatch.content.matches("rdm-effort-").count();
        assert!(refs > 0, "the dispatch skill names no effort agent");
        assert_eq!(
            dispatch.content.matches("rdm:rdm-effort-").count(),
            refs,
            "every effort-agent reference is namespaced"
        );
        for name in &emitted {
            let stem = name.strip_prefix("rdm:").unwrap();
            if dispatch.content.contains(stem) {
                assert!(dispatch.content.contains(name.as_str()));
            }
        }
    }

    #[test]
    fn generate_agents_byte_identical_to_source() {
        // Same rationale as `generate_workflows_are_byte_identical_to_source`:
        // a live comparison against the checked-in `.claude/agents/*.md`
        // files, not a hardcoded fixture, so a future hand-edit to either the
        // template or the dogfood copy that isn't mirrored to the other
        // fails CI immediately.
        let repo_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("rdm-core manifest dir has a parent");
        for agent in generate_agents() {
            let source_path = repo_root.join(".claude/agents").join(agent.relative_path);
            let source = std::fs::read_to_string(&source_path)
                .unwrap_or_else(|e| panic!("failed to read {}: {e}", source_path.display()));
            assert_eq!(
                agent.content, source,
                "{} drifted from the embedded template",
                agent.relative_path
            );
        }
    }

    // --- Superseded-workflow cleanup tests ---

    /// Leaks a runtime-computed `String` to a `&'static str`, for building
    /// synthetic [`SupersededWorkflow`] tables in tests (the field requires
    /// `'static`, but fingerprints are naturally computed at test time via
    /// [`sha256_hex`]). Test-only; the leak is bounded by the test process.
    fn leak_str(s: String) -> &'static str {
        Box::leak(s.into_boxed_str())
    }

    /// Leaks a runtime-built `Vec<T>` to a `&'static [T]`, for the same
    /// reason as [`leak_str`]: [`SupersededWorkflow::fingerprints`] requires
    /// `'static`, but test tables are naturally built at test time.
    fn leak_slice<T>(v: Vec<T>) -> &'static [T] {
        Box::leak(v.into_boxed_slice())
    }

    // The production table is no longer empty: the `rdm-wf-` engine rename
    // populated it. These assertions pin the entries deliberately rather than
    // reading them back off the table, so a silent edit fails here.
    #[test]
    fn superseded_workflows_table_names_the_renamed_and_retired_engines() {
        let names: Vec<&str> = SUPERSEDED_WORKFLOWS.iter().map(|e| e.name).collect();
        assert_eq!(
            names,
            vec![
                "dispatch-phase.js",
                "rdm-wf-dispatch-phase.js",
                "review-refute-fix.js",
                "autopilot.js",
            ],
            "the production table must carry the one renamed engine plus the \
             three retired orphans (autopilot, and both names the dispatch \
             engine was ever emitted under)"
        );

        let successors: Vec<Option<&str>> =
            SUPERSEDED_WORKFLOWS.iter().map(|e| e.successor).collect();
        assert_eq!(
            successors,
            vec![None, None, Some("rdm-wf-review-refute-fix.js"), None],
            "autopilot.js and both dispatch-engine names are retired outright \
             and must carry no successor"
        );

        // Every entry must actually be able to match something: an empty
        // fingerprint list is a structural no-op that would silently never
        // clean up.
        for entry in SUPERSEDED_WORKFLOWS {
            assert!(
                !entry.fingerprints.is_empty(),
                "{} must carry at least one fingerprint",
                entry.name
            );
        }
    }

    #[test]
    fn superseded_workflow_names_never_collide_with_shipped_names() {
        for entry in SUPERSEDED_WORKFLOWS {
            assert!(
                !SHIPPED_WORKFLOWS
                    .iter()
                    .any(|(path, _)| *path == entry.name),
                "{} is both shipped and superseded — cleanup would delete a \
                 file the same emission just wrote",
                entry.name
            );
        }
    }

    #[test]
    fn superseded_fingerprints_are_well_formed_and_never_match_a_shipped_body() {
        // A shipped body must never fingerprint into the superseded table:
        // that would make an emission delete a file the same emission just
        // wrote. (The names already can't collide — see the test above — but
        // this catches a copy-pasted digest, which the name check cannot.)
        let shipped: Vec<String> = generate_workflows()
            .iter()
            .map(|w| sha256_hex(w.content.as_bytes()))
            .collect();
        for entry in SUPERSEDED_WORKFLOWS {
            for fp in entry.fingerprints {
                assert_eq!(
                    fp.len(),
                    64,
                    "{}: {fp} is not a SHA-256 hex digest",
                    entry.name
                );
                assert!(
                    fp.chars()
                        .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c)),
                    "{}: {fp} must be lowercase hex",
                    entry.name
                );
                assert!(
                    !shipped.contains(&fp.to_string()),
                    "{}: fingerprint {fp} matches a CURRENTLY-shipped workflow body — \
                     cleanup would delete a file this same emission wrote",
                    entry.name
                );
            }
        }
    }

    #[test]
    fn resolve_superseded_workflows_empty_table_touches_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.txt");
        let b = dir.path().join("b.js");
        std::fs::write(&a, b"alpha").unwrap();
        std::fs::write(&b, b"bravo").unwrap();

        let outcomes = resolve_superseded_workflows(dir.path(), &[]);

        assert!(outcomes.is_empty());
        assert_eq!(std::fs::read(&a).unwrap(), b"alpha");
        assert_eq!(std::fs::read(&b).unwrap(), b"bravo");
    }

    #[test]
    fn resolve_superseded_workflows_shipped_table_ignores_unnamed_files() {
        // The shipped table is no longer empty, so this replaces the old
        // "empty table is a structural no-op" guarantee: a directory holding
        // no file the table names must still come back untouched.
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("custom-local.js");
        std::fs::write(&a, b"alpha").unwrap();

        let outcomes = resolve_superseded_workflows(dir.path(), SUPERSEDED_WORKFLOWS);

        assert!(outcomes.is_empty());
        assert_eq!(std::fs::read(&a).unwrap(), b"alpha");
    }

    #[test]
    fn resolve_superseded_workflows_removes_fingerprint_match() {
        let dir = tempfile::tempdir().unwrap();
        let content = b"old-workflow-body-for-fingerprint-match-test\n";
        let path = dir.path().join("old-name.js");
        std::fs::write(&path, content).unwrap();
        let digest = leak_str(sha256_hex(content));
        let fingerprints = leak_slice(vec![digest]);

        let table = [SupersededWorkflow {
            name: "old-name.js",
            fingerprints,
            successor: Some("new-name.js"),
        }];
        let outcomes = resolve_superseded_workflows(dir.path(), &table);

        assert_eq!(outcomes.len(), 1);
        match &outcomes[0] {
            SupersededOutcome::Removed { path: p } => assert_eq!(p, &path),
            other => panic!("expected Removed, got {other:?}"),
        }
        // Self-test / removal-branch proof: this is a disk-state assertion,
        // not merely a check on the returned enum. Commenting out the
        // `std::fs::remove_file` call inside `resolve_superseded_workflows`'s
        // fingerprint-match branch would leave this file on disk and turn
        // this assertion red even if a stub still returned `Removed`.
        assert!(!path.exists(), "file should have been removed from disk");
    }

    #[test]
    fn resolve_superseded_workflows_skips_modified_content() {
        let dir = tempfile::tempdir().unwrap();
        let original = b"old-workflow-body-that-user-has-since-modified\n";
        let path = dir.path().join("old-name.js");
        std::fs::write(&path, original).unwrap();
        // The table's only known fingerprint is for different content, so
        // the on-disk file (as modified by the user) matches nothing.
        let unrelated_digest = leak_str(sha256_hex(b"a completely different original body\n"));
        let fingerprints = leak_slice(vec![unrelated_digest]);

        let table = [SupersededWorkflow {
            name: "old-name.js",
            fingerprints,
            successor: Some("new-name.js"),
        }];
        let outcomes = resolve_superseded_workflows(dir.path(), &table);

        assert_eq!(outcomes.len(), 1);
        match &outcomes[0] {
            SupersededOutcome::SkippedModified { path: p } => assert_eq!(p, &path),
            other => panic!("expected SkippedModified, got {other:?}"),
        }
        // Disk-state proof: if the skip branch were replaced by an
        // unconditional match, this file would be missing instead.
        assert_eq!(
            std::fs::read(&path).unwrap(),
            original,
            "modified file must be left byte-for-byte untouched"
        );
    }

    #[test]
    fn resolve_superseded_workflows_skips_empty_fingerprint_list() {
        let dir = tempfile::tempdir().unwrap();
        let content = b"some content";
        let path = dir.path().join("old-name.js");
        std::fs::write(&path, content).unwrap();

        let table = [SupersededWorkflow {
            name: "old-name.js",
            fingerprints: &[],
            successor: None,
        }];
        let outcomes = resolve_superseded_workflows(dir.path(), &table);

        assert_eq!(outcomes.len(), 1);
        assert!(matches!(
            outcomes[0],
            SupersededOutcome::SkippedModified { .. }
        ));
        assert_eq!(std::fs::read(&path).unwrap(), content);
    }

    #[test]
    fn resolve_superseded_workflows_skips_directory_candidate() {
        let dir = tempfile::tempdir().unwrap();
        let subdir = dir.path().join("old-name.js");
        std::fs::create_dir(&subdir).unwrap();

        let table = [SupersededWorkflow {
            name: "old-name.js",
            fingerprints: &["deadbeef"],
            successor: None,
        }];
        let outcomes = resolve_superseded_workflows(dir.path(), &table);

        assert_eq!(outcomes.len(), 1);
        match &outcomes[0] {
            SupersededOutcome::SkippedModified { path: p } => assert_eq!(p, &subdir),
            other => panic!("expected SkippedModified, got {other:?}"),
        }
        assert!(subdir.is_dir(), "directory must survive untouched");
    }

    #[test]
    fn resolve_superseded_workflows_ignores_unrelated_files() {
        let dir = tempfile::tempdir().unwrap();
        let unrelated = dir.path().join("notes.txt");
        std::fs::write(&unrelated, b"my own notes, not an rdm file").unwrap();

        // A synthetic table that names a completely different file — the
        // unrelated file's name never appears in it.
        let table = [SupersededWorkflow {
            name: "old-name.js",
            fingerprints: &["deadbeef"],
            successor: Some("new-name.js"),
        }];
        let outcomes = resolve_superseded_workflows(dir.path(), &table);

        assert!(
            outcomes.iter().all(|o| match o {
                SupersededOutcome::Removed { path }
                | SupersededOutcome::SkippedModified { path }
                | SupersededOutcome::Failed { path, .. } => path != &unrelated,
                SupersededOutcome::InvalidName { .. } => true,
            }),
            "no outcome may reference a file the table never named"
        );
        assert_eq!(
            std::fs::read(&unrelated).unwrap(),
            b"my own notes, not an rdm file"
        );
    }

    #[test]
    fn resolve_superseded_workflows_rejects_path_traversal_names() {
        let root = tempfile::tempdir().unwrap();
        let workflows_dir = root.path().join("workflows");
        std::fs::create_dir(&workflows_dir).unwrap();

        // A file living outside workflows_dir that a `..`-escaping name
        // would resolve to, if traversal were permitted.
        let escape_target = root.path().join("escape.js");
        std::fs::write(&escape_target, b"do not touch me").unwrap();
        let digest = leak_str(sha256_hex(b"do not touch me"));
        let fingerprints = leak_slice(vec![digest]);

        let table = [
            SupersededWorkflow {
                name: "../escape.js",
                fingerprints,
                successor: None,
            },
            SupersededWorkflow {
                name: "sub/escape.js",
                fingerprints,
                successor: None,
            },
        ];
        let outcomes = resolve_superseded_workflows(&workflows_dir, &table);

        // Both entries are reported — as `InvalidName`, not silently
        // dropped — but neither ever resolves a filesystem path, so
        // `escape_target` is untouched regardless.
        assert_eq!(
            outcomes,
            vec![
                SupersededOutcome::InvalidName {
                    name: "../escape.js"
                },
                SupersededOutcome::InvalidName {
                    name: "sub/escape.js"
                },
            ],
            "traversal-shaped names must be rejected before any filesystem match, and reported as InvalidName, got {outcomes:?}"
        );
        assert!(
            escape_target.exists(),
            "file outside workflows_dir must survive"
        );
        assert_eq!(std::fs::read(&escape_target).unwrap(), b"do not touch me");
    }

    #[test]
    #[cfg(unix)]
    fn resolve_superseded_workflows_reports_failed_removal_without_erroring() {
        use std::os::unix::fs::PermissionsExt;

        let root = tempfile::tempdir().unwrap();
        let workflows_dir = root.path().join("workflows");
        std::fs::create_dir(&workflows_dir).unwrap();

        let content = b"file-inside-readonly-dir-for-failed-removal-test\n";
        let path = workflows_dir.join("old-name.js");
        std::fs::write(&path, content).unwrap();
        let digest = leak_str(sha256_hex(content));

        // Removing a file requires write+execute permission on its parent
        // directory, not on the file itself — so make workflows_dir
        // read-only-and-traversable to force the unlink to fail with
        // EACCES/EPERM regardless of the file's own permissions.
        std::fs::set_permissions(&workflows_dir, std::fs::Permissions::from_mode(0o555)).unwrap();

        let fingerprints = leak_slice(vec![digest]);
        let table = [SupersededWorkflow {
            name: "old-name.js",
            fingerprints,
            successor: Some("new-name.js"),
        }];
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            resolve_superseded_workflows(&workflows_dir, &table)
        }));

        // Restore permissions unconditionally so the tempdir can be cleaned
        // up regardless of whether the assertions below pass or fail.
        std::fs::set_permissions(&workflows_dir, std::fs::Permissions::from_mode(0o755)).unwrap();

        let outcomes = result.expect("resolve_superseded_workflows must not panic");
        assert_eq!(outcomes.len(), 1);
        match &outcomes[0] {
            SupersededOutcome::Failed { path: p, error } => {
                assert_eq!(p, &path);
                assert!(
                    !error.is_empty(),
                    "Failed outcome must carry a non-empty error"
                );
            }
            other => panic!("expected Failed, got {other:?}"),
        }
        assert!(
            path.exists(),
            "file must still exist after a failed removal"
        );
    }

    #[test]
    fn skill_revise_reply_cites_pinned_code_links() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        let content = &skills[8].content;
        assert!(content.contains("rdm:src/"));
        assert!(content.contains("pinned"));
    }

    #[test]
    fn skill_revise_documents_the_revision_loop() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        let content = &skills[8].content;
        assert!(content.contains("name: rdm-revise"));
        assert!(content.contains("$ARGUMENTS"));
        // Distinct from rdm-review: acts on *document* reviews.
        assert!(content.contains("rdm-review"));
        assert!(content.contains("document"));
        // The queue → read → dispatch → apply → record → close loop.
        assert!(content.contains("rdm review requests --format json"));
        assert!(content.contains("rdm review show <review-id> --format json"));
        // Summary-first: comments are instances of the reviewer's intent.
        assert!(content.contains("summary"));
        assert!(content.contains("overall intent"));
        // Anchor dispatch: resolved / drifted / whole-document (incl. Unknown).
        assert!(content.contains("anchor_type"));
        assert!(content.contains("drifted"));
        assert!(content.contains("whole-document"));
        assert!(content.contains("unrecognized `anchor_type`"));
        assert!(content.contains("created_commit"));
        // Edits go through rdm update commands, never direct file edits.
        assert!(content.contains("rdm phase update"));
        assert!(content.contains("rdm task update"));
        assert!(content.contains("rdm roadmap update"));
        // SHA capture immediately after the edit, threaded explicitly.
        assert!(content.contains("rev-parse HEAD"));
        assert!(content.contains("--applied-commit <sha>"));
        assert!(content.contains("before any review update"));
        // Clarification leaves the comment open; wont-fix carries reasoning.
        assert!(content.contains("leave the comment **open** (no `--status`)"));
        assert!(content.contains("--status wont-fix"));
        // Close only when nothing is open; otherwise stay submitted.
        assert!(content.contains("--state addressed"));
        assert!(content.contains("leave the review submitted"));
    }

    // --- rdm-plan-review skill tests ---

    #[test]
    fn skill_plan_review_has_correct_name() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        assert!(skills[9].content.contains("name: rdm-plan-review"));
    }

    #[test]
    fn skill_plan_review_has_agent_tool() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        assert!(skills[9].content.contains("Agent"));
    }

    #[test]
    fn skill_plan_review_contains_arguments_variable() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        assert!(skills[9].content.contains("$ARGUMENTS"));
    }

    #[test]
    fn skill_plan_review_architecture_reviewer_falls_back_to_claude_md() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        let content = &skills[9].content;
        assert!(content.contains("CLAUDE.md"));
        assert!(content.contains("AGENTS.md"));
    }

    #[test]
    fn skill_plan_review_dispatches_read_only_reviewers() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        let content = &skills[9].content;
        assert!(content.contains("read-only"));
        assert!(content.contains("parallel"));
    }

    #[test]
    fn skill_plan_review_consolidates_single_verdict() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        let content = &skills[9].content;
        assert!(content.contains("**reviewed**"));
        assert!(content.contains("**rework**"));
        assert!(content.contains("**escalated**"));
        assert!(content.contains("the first matching rule wins"));
        // The retired vocabulary survives only as the explicit mapping note.
        assert!(!content.contains("**PASS WITH CONCERNS**"));
        assert!(!content.contains("**REWORK**"));
    }

    #[test]
    fn skill_plan_review_categorizes_findings() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        let content = &skills[9].content;
        assert!(content.contains("Small"));
        assert!(content.contains("Large"));
        // Large findings are filed as tasks; small findings are applied via
        // the plan document's own update command.
        assert!(content.contains("rdm task create"));
        assert!(content.contains("rdm phase update"));
        assert!(content.contains("--body"));
    }

    /// Suggested default tags paired with the leading fragment of each gloss.
    /// Bare tag names would match vacuously (`bug` already occurs ~10x per
    /// template), so assertions anchor to tag+gloss pairs.
    const DEFAULT_TAG_GLOSSES: &[&str] = &[
        "`bug` (defect",
        "`enhancement` (new capability",
        "`cli` (rdm-cli",
        "`core` (rdm-core",
        "`server` (HTTP",
        "`web-ui` (browser",
        "`docs` (documentation",
    ];

    #[test]
    fn cli_instructions_instruct_tagging_on_create() {
        let content = agent_instructions(None, None);
        assert!(content.contains("**Always pass `--tags` when you create**"));
        assert!(content.contains("untagged items are invisible to tag-filtered queries"));
        assert!(content.contains("replaces the existing list"));
    }

    #[test]
    fn instructions_suggest_default_tag_vocabulary() {
        let cli = agent_instructions(None, None);
        for pair in DEFAULT_TAG_GLOSSES {
            assert!(cli.contains(pair), "CLI instructions missing gloss {pair}");
        }
        assert!(cli.contains("not a closed set"));
        assert!(cli.contains("--tags bug,cli"));
    }

    #[test]
    fn cli_instructions_teach_tag_list_discovery() {
        let content = agent_instructions(None, None);
        assert!(content.contains("rdm tag list --project <PROJECT>"));
        assert!(
            content.contains("Tags are compared verbatim — `CLI` and `cli` are different tags.")
        );
        // Superseded discovery phrasing is gone.
        assert!(!content.contains("rdm search \"\" --tag <candidate>"));

        let scoped = agent_instructions(Some("myproj"), None);
        assert!(scoped.contains("rdm tag list --project myproj"));
    }

    #[test]
    fn instructions_leave_no_unsubstituted_placeholders() {
        for content in [
            agent_instructions(None, None),
            agent_instructions(Some("myproj"), None),
        ] {
            assert!(!content.contains("{proj_flag}"));
            assert!(!content.contains("{proj_param}"));
        }
    }

    #[test]
    fn skill_plan_review_spec_confined_to_generated_block() {
        const BEGIN: &str = "<!-- rdm:review-spec:begin";
        const END: &str = "<!-- rdm:review-spec:end -->";
        // Definitional phrases lifted verbatim from the generated plan block.
        // Bare words like "rework" recur legitimately in the hand-authored
        // CLI mechanics, so only full definitions are listed.
        const DEFINITIONAL_PHRASES: &[&str] = &[
            "the work must not advance as-is",
            "recorded but non-gating",
            "minor optional improvement",
            "Scale the fleet to what the change actually touches",
            "Determine the outcome in this strict order",
            "needs a *human decision*",
            "**Plan-stage severity calibration.**",
            "*trigger: the target is a phase.*",
        ];

        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        let content = &skills[9].content;
        let begin = content
            .find(BEGIN)
            .unwrap_or_else(|| panic!("missing begin marker"));
        let end = content
            .find(END)
            .unwrap_or_else(|| panic!("missing end marker"));
        assert!(begin < end, "begin marker must precede end marker");

        let before = &content[..begin];
        let after = &content[end + END.len()..];

        for phrase in DEFINITIONAL_PHRASES {
            assert!(
                !before.contains(phrase),
                "spec-definition phrase found before the generated block: {phrase:?}"
            );
            assert!(
                !after.contains(phrase),
                "spec-definition phrase found after the generated block: {phrase:?}"
            );
        }
    }

    /// A roadmap or task that predates the `## Intent` artifact should gain
    /// intent capture through interactive `rdm-plan-review`, hand-authored
    /// strictly OUTSIDE the generated `rdm:review-spec` marker region (that
    /// region is stamped by `gen-skill-review.sh` and hand-editing it fails
    /// that generator's `--check` mode).
    #[test]
    fn skill_plan_review_captures_intent_outside_review_spec() {
        const BEGIN: &str = "<!-- rdm:review-spec:begin";
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        let content = &skills[9].content;
        let capture_pos = content
            .find("Capture intent, if the target predates it")
            .unwrap_or_else(|| panic!("missing intent-capture step marker"));
        let begin_pos = content
            .find(BEGIN)
            .unwrap_or_else(|| panic!("missing review-spec begin marker"));
        assert!(
            capture_pos < begin_pos,
            "intent-capture step must land outside (before) the generated review-spec block"
        );
    }

    /// The intent-capture step's "Write the result back" sub-item must
    /// actually persist the captured `## Intent` section — scope the check
    /// to the step's own block (bounded before the next top-level `##`
    /// heading) so that deleting just the write-back sub-item, while the
    /// step heading and every other `rdm roadmap update`/`rdm task
    /// update`/`rdm commit` mention elsewhere in the file (the act/gate
    /// steps) survives untouched, fails this test.
    #[test]
    fn skill_plan_review_persists_intent_write_back() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        let content = &skills[9].content;
        let capture_pos = content
            .find("Capture intent, if the target predates it")
            .unwrap_or_else(|| panic!("missing intent-capture step marker"));
        let step_end = content[capture_pos..]
            .find("\n## ")
            .map(|p| capture_pos + p)
            .unwrap_or(content.len());
        let step_block = &content[capture_pos..step_end];
        assert!(
            step_block.contains("## Intent"),
            "intent-capture step must reference the '## Intent' section"
        );
        let (roadmap_update, task_update, commit) =
            ("rdm roadmap update", "rdm task update", "rdm commit");
        assert!(
            step_block.contains(roadmap_update),
            "intent-capture step missing write-back roadmap update call"
        );
        assert!(
            step_block.contains(task_update),
            "intent-capture step missing write-back task update call"
        );
        assert!(
            step_block.contains(commit),
            "intent-capture step missing write-back commit call"
        );
    }

    /// The `## Intent` section is not just prose guidance — both the
    /// authoring interview (`rdm-roadmap`) and the predates-the-artifact
    /// capture (`rdm-plan-review`) must ship the canonical grammar as a
    /// literal, copyable template: the `**Goal.**`, `**Non-goals.**`, and
    /// `**Done looks like.**` labels, plus the sentence stating which of
    /// them make a section count as captured. Scope each check to the
    /// capture step's own block (reusing the same capture_pos/step_end
    /// bounding technique as the persistence tests above) so that deleting
    /// just the grammar block — while every other mention of `## Intent`
    /// elsewhere in the file survives — fails this test.
    #[test]
    fn skill_intent_sections_carry_canonical_grammar() {
        const CAPTURED_VS_OPTIONAL: &str = "Goal` and `Done looks like` are what make a section count as captured rather than present-but-empty";
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });

        // rdm-roadmap: step 2 ("Interview the operator"), bounded before
        // step 3 ("Design phases").
        let roadmap_content = &skills[0].content;
        let interview_pos = roadmap_content
            .find("Interview the operator")
            .unwrap_or_else(|| panic!("missing interview step marker"));
        let design_pos = roadmap_content[interview_pos..]
            .find("\n3. **")
            .map(|p| interview_pos + p)
            .unwrap_or(roadmap_content.len());
        let interview_block = &roadmap_content[interview_pos..design_pos];
        for label in ["**Goal.**", "**Non-goals.**", "**Done looks like.**"] {
            assert!(
                interview_block.contains(label),
                "rdm-roadmap interview step missing canonical grammar label {label:?}"
            );
        }
        assert!(
            interview_block.contains(CAPTURED_VS_OPTIONAL),
            "rdm-roadmap interview step missing the captured-vs-optional sentence"
        );

        // rdm-plan-review: step 6 ("Capture intent, if the target
        // predates it"), bounded before the next top-level `##` heading.
        let plan_review_content = &skills[9].content;
        let capture_pos = plan_review_content
            .find("Capture intent, if the target predates it")
            .unwrap_or_else(|| panic!("missing intent-capture step marker"));
        let step_end = plan_review_content[capture_pos..]
            .find("\n## ")
            .map(|p| capture_pos + p)
            .unwrap_or(plan_review_content.len());
        let capture_block = &plan_review_content[capture_pos..step_end];
        for label in ["**Goal.**", "**Non-goals.**", "**Done looks like.**"] {
            assert!(
                capture_block.contains(label),
                "rdm-plan-review capture step missing canonical grammar label {label:?}"
            );
        }
        assert!(
            capture_block.contains(CAPTURED_VS_OPTIONAL),
            "rdm-plan-review capture step missing the captured-vs-optional sentence"
        );
    }

    #[test]
    fn skill_land_documents_landing_and_safety() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        let content = &skills[7].content;
        assert!(content.contains("name: rdm-land"));
        // Item ref comes from $ARGUMENTS.
        assert!(content.contains("$ARGUMENTS"));
        assert!(content.contains("item ref"));
        // Linear history via rebase + fast-forward merge, no merge commit.
        assert!(content.contains("merge --ff-only"));
        assert!(content.contains("linear history"));
        assert!(content.contains("rebase"));
        assert!(content.contains("no merge commit"));
        // Preconditions: reviewed, a clean worktree, the CI-equivalent checks.
        assert!(content.contains("reviewed"));
        assert!(!content.contains("Done:"));
        // CI-equivalent checks are discovered from the consuming repo, not hardcoded to rdm's
        // own Rust toolchain (rdm's cargo triad appears only as an illustrative parenthetical).
        assert!(content.contains("CI config"));
        assert!(content.contains("docs/principles.md"));
        assert!(content.contains("CLAUDE.md"));
        assert!(content.contains("AGENTS.md"));
        assert!(content.contains("abort and escalate"));
        assert!(content.contains("no CI-equivalent checks determinable"));
        // Abort-and-escalate on conflict/failure per the shared protocol; never force.
        assert!(content.contains("git rebase --abort"));
        assert!(content.contains("docs/escalation-protocol.md"));
        assert!(content.contains("never force"));
        // Landing marks the item(s) done directly — no trailer, no hook dependency.
        assert!(content.contains("target set"));
        assert!(content.contains("landed tip"));
        assert!(content.contains("--status done --commit"));
        assert!(content.contains("not a fallback for a missing hook"));
        // Cleanup: single remove + batch prune.
        assert!(content.contains("rdm worktree remove <item> --delete-branch"));
        assert!(content.contains("rdm worktree prune"));
        // Safety posture: explicit/opt-in only, never auto-lands.
        assert!(content.contains("never auto-lands"));
        assert!(content.contains("--land"));
    }

    #[test]
    fn skill_land_marks_items_done_directly_after_landing() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        let content = &skills[7].content;
        // No trailer is synthesized, amended, or read from a hook any more
        // (phase `agent-orchestrated-dispatch/phase-45-remove-done-lines-from-git`).
        assert!(!content.contains("rdm hook done-line"));
        assert!(!content.contains("git commit --amend"));
        assert!(!content.contains("Done:"));
        // Landing marks every item in the target set done directly, with the
        // landed tip's commit, after the fast-forward.
        assert!(
            content.contains("Mark every item in the target set `done`, directly"),
            "skill-land must mark every item in the target set done directly"
        );
        assert!(
            content.contains("git -C <primary> rev-parse main"),
            "skill-land must read the landed tip"
        );
        // A `<roadmap>/<phase>` land is treated as roadmap-scoped, not
        // single-item: the roadmap branch is shared, so its fast-forward can
        // carry other reviewed phases' commits past the one named (re-review
        // 2026-09-23-1523-5ab5).
        assert!(
            content.contains(
                "For a bare `<roadmap>` land **or** a `<roadmap>/<phase>` land, also determine \
                 the **target set**"
            ),
            "skill-land must scope the target set to roadmap-scoped lands, not just bare-roadmap"
        );
        assert!(
            content.contains("the named phase included"),
            "skill-land must include the named phase in a <roadmap>/<phase> land's target set"
        );
        assert!(
            content.contains("For a `task/<slug>` land, the target set is just that one task"),
            "skill-land must keep a task land's target set to just that task"
        );
        assert!(
            content.contains("For a `task/<slug>` land, that tip *is* the task's own last commit"),
            "skill-land must keep the own-last-commit wording only for a task land"
        );
        // For a roadmap-scoped land, every reviewed phase gets the landed
        // tip rather than a per-phase distinct commit — with the general
        // reasoning for why that attribution is not sound.
        assert!(
            content.contains(
                "record the landed tip, not each phase's own last commit, for every phase in \
                 the target set"
            ),
            "skill-land must record the landed tip for every phase in a roadmap-scoped land"
        );
        assert!(
            content.contains("a phase's approving change-review head can be wrong"),
            "skill-land must explain why a change-review head is not a sound attribution source"
        );
        assert!(
            content.contains("a phase-start record is not reliably populated"),
            "skill-land must explain why a phase-start record is not a sound attribution source"
        );
        // The write always happens; it is not a fallback for a missing hook.
        assert!(
            content.contains("This write always happens — it is not a fallback for a missing hook")
        );
        // The per-item phase/task update calls only stage their changes —
        // step 6 must land the batch with an explicit session-scoped commit,
        // or the completion record never reaches other clones (code review
        // 2026-09-23-1518-0acc).
        assert!(
            content.contains("Land this batch"),
            "skill-land must land the done-marking batch explicitly"
        );
        assert!(
            content.contains(r#"rdm commit -m "chore(plan): mark <item(s)> done after landing""#),
            "skill-land must commit the batch with a session-scoped rdm commit"
        );
    }

    #[test]
    fn skill_autopilot_documents_loop_and_budgets() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        let content = &skills[6].content;
        assert!(content.contains("name: rdm-autopilot"));
        // Drives one named roadmap; the slug is required and the loop never roams.
        assert!(content.contains("required roadmap slug"));
        assert!(content.contains("never roams to another roadmap"));
        assert!(content.contains("Workflow"));
        assert!(content.contains("next --roadmap <slug><proj-flag> --format json"));
        // Composes the per-phase dispatch workflow rather than re-implementing it.
        assert!(content.contains("dispatch-phase"));
        // Bounded run: global step budget + budgets section + always-on summary.
        assert!(content.contains("global step budget"));
        assert!(content.contains("DEFAULT_GLOBAL_BUDGET"));
        assert!(content.contains("Run modes"));
        // Full prose-parity content: the known-good stop-reason allowlist and
        // the advance/park read-back confirmation loop, mirroring the local
        // dogfood skill's depth (the earlier placeholder sentence is gone).
        assert!(!content.contains("full prose-parity documentation lands in a follow-up phase"));
        assert!(
            content
                .contains("nothing`, `blocked-on-dependencies`, `budget`, `plan-only-exhausted`")
        );
        assert!(!content.contains("mechanical-model-unresolved"));
        assert!(content.contains("read it back"));
        assert!(content.contains("confirm `status` matches"));
        assert!(content.contains("up to **2** times total"));
        // Escalation rule is owned by the shared protocol, not redefined here;
        // the batch queue is surfaced via `rdm review blocked`.
        assert!(content.contains("docs/escalation-protocol.md"));
        assert!(content.contains("rdm review blocked"));
        // No --land flag on autopilot; landing stays rdm-land's exclusive job.
        assert!(!content.contains("- `--land`"));
        assert!(content.contains("There is no `--land` flag here"));
        assert!(content.contains("never touched"));
        // Dry-run / bounded modes, including the two dispatch-phase budget overrides.
        assert!(content.contains("--plan-only"));
        assert!(content.contains("--max-phases"));
        assert!(content.contains("--max-plan-revise"));
        assert!(content.contains("--max-code-rework"));
        // Active driver: every dispatched phase actively runs review.
        assert!(content.contains("active driver"));
        // Never writes a Done: line by hand.
        assert!(!content.contains("Done: <roadmap-slug>/<phase-stem>"));
        // Unattended-permission guidance.
        assert!(content.contains("--permission-mode auto"));
        // The now-superseded Mandatory-dispatch / inline-collapse checklist is gone.
        assert!(!content.contains("Mandatory dispatch"));
        assert!(!content.contains("inline-collapse"));
        // No Workflow literally named "autopilot" is emitted; the drive loop
        // is prose, so the template must never instruct invoking one.
        assert!(!content.contains("Invoke the `autopilot`"));
        assert!(!content.contains("the `autopilot` workflow"));
        assert!(!content.contains(".claude/workflows/autopilot.js"));
    }

    #[test]
    fn skill_dispatch_phase_documents_contract_and_plan_gate() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        let content = &skills[5].content;
        assert!(content.contains("name: rdm-dispatch-phase"));
        // It is the main-session prose orchestrator, not a shim over the retired
        // per-phase engine: it must be entered with Skill (an Agent subagent has
        // no Workflow tool) and must never name the engine it replaced.
        assert!(content.contains("Skill"));
        assert!(!content.contains("thin shim"));
        assert!(!content.contains("rdm-wf-dispatch-phase"));
        // It makes the code-review Workflow call itself, in the session that
        // loaded it, and names the engine file so the reference resolves.
        assert!(content.contains(".claude/workflows/rdm-wf-review-refute-fix.js"));
        // Only the planner and the implementer are delegated.
        assert!(content.contains("Agent"));
        assert!(content.contains("Planner"));
        assert!(content.contains("Implementer"));
        // Task mode alongside phase mode.
        assert!(content.contains("--task"));
        // Structured OUTCOME with the three documented values plus the
        // status/writesCompletion/reason fields, and the two new identifiers.
        assert!(content.contains("reviewed | rework | escalated"));
        assert!(content.contains("\"status\""));
        assert!(content.contains("\"writesCompletion\""));
        assert!(content.contains("\"reason\""));
        assert!(content.contains("\"planId\""));
        assert!(content.contains("\"reviewIds\""));
        // The plan gate: a persisted plan document, released by an approve
        // review, read origin-blind.
        assert!(content.contains("plan create"));
        assert!(content.contains("review start --on plan/"));
        assert!(content.contains("--verdict approve"));
        assert!(content.contains("plan show"));
        // Triage resolves every comment with provenance, and the terminal write
        // is source-bound through the gate.
        assert!(content.contains("--applied-commit"));
        assert!(content.contains("wont-fix"));
        assert!(content.contains("--status reviewed"));
        assert!(content.contains("--expected-head"));
        // Verification, with the plan-recorded fallback.
        assert!(content.contains("verify run"));
        assert!(content.contains("## Verification command"));
        // rdm-land still owns the completion trailer; the orchestrator never
        // writes a Done: line.
        assert!(content.contains("rdm-land"));
        assert!(!content.contains("Done: <roadmap-slug>/<phase-stem>"));
        // Escalation records a stage-tagged reason.
        assert!(content.contains("[plan]"));
        assert!(content.contains("[code]"));
        // The --permission-mode auto safety guardrail survives the rewrite.
        assert!(content.contains("--permission-mode auto"));
        assert!(content.contains("git stash -u"));
        assert!(content.contains("git reset --hard"));
        assert!(content.contains("git clean -fdx"));
    }

    #[test]
    fn skill_estimate_names_itself_and_uses_phase_update() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        let content = &skills[4].content;
        assert!(content.contains("name: rdm-estimate"));
        assert!(content.contains("rdm phase update"));
        assert!(content.contains("--difficulty"));
    }

    #[test]
    fn skills_have_yaml_frontmatter() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        for skill in &skills {
            assert!(
                skill.content.starts_with("---\n"),
                "skill {} missing frontmatter",
                skill.relative_path
            );
            assert!(
                skill.content.contains("name:"),
                "skill {} missing name",
                skill.relative_path
            );
            assert!(
                skill.content.contains("allowed-tools:"),
                "skill {} missing allowed-tools",
                skill.relative_path
            );
        }
    }

    #[test]
    fn skills_have_correct_names() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        assert!(skills[0].content.contains("name: rdm-roadmap"));
        assert!(skills[1].content.contains("name: rdm-do"));
        assert!(skills[2].content.contains("name: rdm-review"));
        assert!(skills[3].content.contains("name: rdm-document"));
    }

    #[test]
    fn skills_use_project_flag() {
        let skills = generate_skills(&SkillOptions {
            project: Some("myproj".to_string()),
            principles_file: None,
        });
        for skill in &skills {
            assert!(
                skill.content.contains("--project myproj"),
                "skill {} missing project flag",
                skill.relative_path
            );
            assert!(
                !skill.content.contains("<PROJECT>"),
                "skill {} has placeholder",
                skill.relative_path
            );
        }
    }

    #[test]
    fn skills_use_placeholder_without_project() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        for skill in &skills {
            assert!(
                skill.content.contains("--project <PROJECT>"),
                "skill {} missing placeholder",
                skill.relative_path
            );
        }
    }

    #[test]
    fn skills_contain_arguments_variable() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        for skill in &skills {
            assert!(
                skill.content.contains("$ARGUMENTS"),
                "skill {} missing $ARGUMENTS",
                skill.relative_path
            );
        }
    }

    #[test]
    fn skill_roadmap_contains_rdm_commands() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        let content = &skills[0].content;
        assert!(content.contains("rdm roadmap create"));
        assert!(content.contains("rdm phase create"));
        assert!(content.contains("rdm roadmap show"));
    }

    /// The roadmap-authoring interview must be present, and run BEFORE phase
    /// design — the interview's answers should shape the phase decomposition,
    /// not be reconciled against it afterwards.
    #[test]
    fn skill_roadmap_interviews_before_phase_design() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        let content = &skills[0].content;
        let interview_pos = content
            .find("Interview the operator")
            .unwrap_or_else(|| panic!("missing interview step marker"));
        let design_pos = content
            .find("Design phases")
            .unwrap_or_else(|| panic!("missing 'Design phases' step"));
        assert!(
            interview_pos < design_pos,
            "interview step must precede phase design"
        );
    }

    /// The captured `## Intent` section is not just asked for — it must
    /// actually be written to disk. Scope the check to the "roadmap already
    /// exists" fallback in step 4 (bounded before step 5, "Create each
    /// phase") so that deleting the write-back sentence alone — while
    /// leaving the interview step and every other `rdm roadmap update`
    /// mention elsewhere in the file intact — fails this test, mirroring the
    /// per-command assertion convention used elsewhere in this file (e.g.
    /// `skill_roadmap_contains_rdm_commands`).
    #[test]
    fn skill_roadmap_persists_intent_via_update_fallback() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        let content = &skills[0].content;
        let fallback_pos = content
            .find("roadmap already exists")
            .unwrap_or_else(|| panic!("missing roadmap-already-exists fallback"));
        let next_step_pos = content[fallback_pos..]
            .find("\n5. **")
            .map(|p| fallback_pos + p)
            .unwrap_or(content.len());
        let fallback_block = &content[fallback_pos..next_step_pos];
        assert!(
            fallback_block.contains("## Intent"),
            "fallback block must reference the '## Intent' section"
        );
        let update_call = "rdm roadmap update";
        assert!(
            fallback_block.contains(update_call),
            "roadmap-already-exists fallback missing write-back call ({update_call})"
        );
    }

    /// `AskUserQuestion` is the vehicle for the roadmap-authoring interview in
    /// Claude Code — it must be granted in both variants' `allowed-tools`.
    #[test]
    fn skill_roadmap_grants_ask_user_question() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        let frontmatter = skills[0]
            .content
            .split("---")
            .nth(1)
            .expect("missing frontmatter");
        assert!(
            frontmatter.contains("AskUserQuestion"),
            "rdm-roadmap allowed-tools missing AskUserQuestion"
        );
    }

    #[test]
    fn skill_do_contains_rdm_commands() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        let content = &skills[1].content;
        // Target discovery, which the shim still owns before it hands off.
        assert!(content.contains("rdm phase list"));
        assert!(content.contains("rdm phase show"));
        assert!(content.contains("rdm task list"));
        assert!(content.contains("rdm task show"));
        // Side-work filing.
        assert!(content.contains("rdm task create"));
    }

    #[test]
    fn skills_include_principles_when_specified() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: Some("docs/principles.md".to_string()),
        });
        for skill in &skills {
            assert!(
                skill.content.contains("## Principles"),
                "skill {} missing principles",
                skill.relative_path
            );
            assert!(
                skill.content.contains("docs/principles.md"),
                "skill {} missing principles path",
                skill.relative_path
            );
        }
    }

    #[test]
    fn skills_exclude_principles_when_not_specified() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        for skill in &skills {
            assert!(
                !skill.content.contains("## Principles"),
                "skill {} has unexpected principles",
                skill.relative_path
            );
        }
    }

    #[test]
    fn skill_do_delegates_editing_to_the_orchestrator() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        let frontmatter = skills[1]
            .content
            .split("---")
            .nth(1)
            .expect("missing frontmatter");
        // The shim no longer edits anything itself: the orchestrator it enters
        // owns the worktree, and the implementer subagent owns the diff. Write
        // and Edit would be unused authority on this surface.
        assert!(!frontmatter.contains("Write"));
        assert!(!frontmatter.contains("Edit"));
        assert!(frontmatter.contains("Skill"));
    }

    #[test]
    fn skill_do_has_plan_mode_tools() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        let content = &skills[1].content;
        assert!(content.contains("EnterPlanMode"));
        assert!(content.contains("ExitPlanMode"));
    }

    #[test]
    fn skill_do_enters_the_orchestrator_with_skill() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        let content = &skills[1].content;
        assert!(content.contains("Skill({ skill: 'rdm-dispatch-phase'"));
        // And says why it must be Skill rather than Agent: an Agent subagent has
        // no Workflow tool, so the orchestrator's review call would be
        // unreachable there.
        assert!(content.contains("Workflow` tool"));
        assert!(content.contains("never with `Agent`"));
    }

    #[test]
    fn skill_do_routes_plan_approval_through_a_plan_review() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        let content = &skills[1].content;
        // The plan under review is a persisted plan document released by an
        // approve review — not the ephemeral --implementation-plan target the
        // old inline flow reviewed.
        assert!(content.contains("review start --on plan/"));
        assert!(content.contains("--verdict approve"));
        assert!(!content.contains("--implementation-plan"));
    }

    #[test]
    fn skill_do_shows_the_target_before_handing_off() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        let content = &skills[1].content;
        let show_pos = content
            .find("rdm phase show")
            .expect("missing the target-show step");
        let handoff_pos = content
            .find("Skill({ skill: 'rdm-dispatch-phase'")
            .expect("missing the orchestrator hand-off");
        assert!(
            show_pos < handoff_pos,
            "the user must see the target before the run starts"
        );
    }

    #[test]
    fn skill_do_distinguishes_auto_from_interactive() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        let content = &skills[1].content;
        assert!(content.contains("--auto"));
        // The one behavioral switch it forwards, and both of its effects.
        assert!(content.contains("--interactive"));
        assert!(content.contains("confirmation"));
        assert!(content.contains("without pausing"));
    }

    #[test]
    fn skill_do_does_not_claim_the_agent_tool() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        let frontmatter = skills[1]
            .content
            .split("---")
            .nth(1)
            .expect("missing frontmatter");
        // Dispatching subagents is the orchestrator's job, and this shim must
        // not be able to dispatch the orchestrator itself with Agent.
        assert!(!frontmatter.contains("Agent"));
    }

    #[test]
    fn skill_roadmap_no_write_edit_tools() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        // Roadmap skill should only have Read, Bash, Glob, Grep
        let frontmatter = skills[0]
            .content
            .split("---")
            .nth(1)
            .expect("missing frontmatter");
        assert!(!frontmatter.contains("Write"));
        assert!(!frontmatter.contains("Edit"));
    }

    #[test]
    fn skill_review_act_cites_pinned_code_links() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        let content = &skills[2].content;
        assert!(content.contains("rdm:src/"));
        assert!(content.contains("pinned"));
    }

    #[test]
    fn skill_review_contains_rdm_commands() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        let content = &skills[2].content;
        assert!(content.contains("rdm phase show"));
        assert!(content.contains("rdm task show"));
    }

    #[test]
    fn skill_review_has_correct_name() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        assert!(skills[2].content.contains("name: rdm-review"));
    }

    #[test]
    fn skill_review_has_agent_tool() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        let content = &skills[2].content;
        assert!(content.contains("Agent"));
    }

    #[test]
    fn skill_review_contains_arguments_variable() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        assert!(skills[2].content.contains("$ARGUMENTS"));
    }

    #[test]
    fn skill_review_categorizes_findings() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        let content = &skills[2].content;
        // Small findings are fixed inline and amended; large findings are filed as tasks.
        assert!(!content.contains("git commit --amend"));
        assert!(content.contains("separately authorized landing"));
        assert!(content.contains("rdm task create"));
        assert!(content.contains("Small"));
        assert!(content.contains("Large"));
    }

    #[test]
    fn skill_review_transitions_to_reviewed() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        let content = &skills[2].content;
        // The three canonical outcomes and the statuses they map to.
        assert!(content.contains("reviewed"));
        assert!(content.contains("rework"));
        assert!(content.contains("escalated"));
        assert!(content.contains("`in-progress`"));
        assert!(content.contains("`blocked`"));
        // The gate never hand-types or writes a completion trailer; `rdm-land`
        // marks the item `done` directly at landing.
        assert!(!content.contains("rdm hook done-line"));
        assert!(!content.contains("git commit --amend"));
        assert!(content.contains("changing the head requires fresh independent evidence"));
    }

    #[test]
    fn skill_review_has_refute_pass() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        let content = &skills[2].content;
        assert!(content.contains("Refute"));
        // The refuter returns a refuted boolean plus a corrected confidence.
        assert!(content.contains("`refuted` (boolean)"));
        // The finder is never the refuter.
        assert!(content.contains("never the agent that confirms it"));
        // Post-refutation confidence floor.
        assert!(content.contains("below **70**"));
    }

    #[test]
    fn skill_review_acts_by_finding_provenance() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        let content = &skills[2].content;
        // Findings reach the act step with two provenances: refuter-verified,
        // and non-gating ones the pipeline passed through un-refuted. The
        // shipped skill must state both, and must NOT keep the retired
        // absolute that forbids acting on anything un-refuted.
        assert!(content.contains("un-refuted ones by disposition"));
        assert!(content.contains("graded and failed to refute"));
        assert!(content.contains("`unrefuted: true`"));
        assert!(content.contains("reported, not verified"));
        assert!(!content.contains("Never fix or file an unverified"));
    }

    #[test]
    fn skill_review_has_blocked_verdict() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        let content = &skills[2].content;
        // Severity scale drives the verdict.
        assert!(content.contains("Severity scale"));
        // The retired quartet is gone; the canonical trio has a strict order.
        assert!(!content.contains("PASS WITH CONCERNS"));
        assert!(!content.contains("**BLOCKED**"));
        assert!(content.contains("**escalated**"));
        assert!(content.contains("**rework**"));
        assert!(content.contains("**reviewed**"));
        assert!(content.contains("the first matching rule wins"));
        // Escalation maps to `blocked` for BOTH item kinds, with a [code] reason.
        assert!(content.contains("| **escalated** |"));
        assert!(!content.contains("tasks have no `blocked` status"));
        assert!(content.contains("`blocked` is a valid task status"));
        assert!(content.contains("[code]"));
    }

    #[test]
    fn skill_review_sizes_the_fleet_via_model_policy() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        let content = &skills[2].content;
        assert!(content.contains("rdm model resolve review-find"));
        assert!(content.contains("rdm model resolve review-verify"));
        assert!(content.contains("tier hint"));
        assert!(content.contains("small"));
        assert!(content.contains("large"));
        assert!(content.contains("never the inherited session model"));
    }

    #[test]
    fn skill_document_no_plan_mode_tools() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        let frontmatter = skills[3]
            .content
            .split("---")
            .nth(1)
            .expect("missing frontmatter");
        assert!(!frontmatter.contains("EnterPlanMode"));
        assert!(!frontmatter.contains("ExitPlanMode"));
    }

    #[test]
    fn skill_do_defers_review_and_the_terminal_write_to_the_orchestrator() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        let content = &skills[1].content;
        // The shim no longer stamps needs-review, composes a Key code list, or
        // invokes the review skill itself: the orchestrator reviews the change,
        // triages every comment, and performs the gated terminal write.
        assert!(!content.contains("--status needs-review"));
        assert!(!content.contains("## Key code"));
        assert!(content.contains("gated `--status reviewed`"));
        // It returns the orchestrator's OUTCOME rather than re-deriving a status.
        assert!(content.contains("OUTCOME verbatim"));
        assert!(content.contains("planId"));
        assert!(content.contains("reviewIds"));
        // `rdm-land` marks a landed item `done` directly now (phase
        // `agent-orchestrated-dispatch/phase-45-remove-done-lines-from-git`)
        // — no trailer is written or hand-typed anywhere in this flow.
        assert!(content.contains("No completion trailer is written in this flow"));
        assert!(!content.contains("<roadmap-slug>/<phase-stem>"));
    }

    #[test]
    fn skill_do_delegates_the_worktree_to_the_orchestrator() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        let do_skill = &skills[1].content;
        let dispatch = &skills[5].content;
        // The shim never enters a worktree: the orchestrator resolves the
        // checkout and hands its path to the subagents that work in it, so the
        // whole EnterWorktree/ExitWorktree session dance is gone from this
        // surface rather than merely unused.
        assert!(!do_skill.contains("EnterWorktree"));
        assert!(!do_skill.contains("ExitWorktree"));
        assert!(do_skill.contains("The orchestrator owns everything from that point"));
        // ...and the orchestrator is where the worktree contract now lives: one
        // per roadmap, roadmap-scoped (not per-phase), with tasks keeping their
        // own.
        assert!(dispatch.contains("worktree add <slug>"));
        assert!(dispatch.contains("worktree add task/<slug>"));
        assert!(dispatch.contains("One worktree per roadmap"));
        // The shim still documents both run modes and the unattended guidance.
        assert!(do_skill.contains("--auto"));
        assert!(do_skill.contains("--permission-mode auto"));
    }

    /// The shipped review skill carries the generated review specification:
    /// the canonical outcome vocabulary, the seven-dimension fleet including
    /// the `security` dimension, and no completion trailer of any kind — the
    /// gate never writes one; `rdm-land` marks a reviewed item `done` itself
    /// directly at landing.
    #[test]
    fn skill_review_carries_the_generated_spec() {
        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        let content = &skills[2].content;
        for needle in [
            "**security**",
            "**reviewed**",
            "**rework**",
            "**escalated**",
            "`blocked` is a valid task status",
        ] {
            assert!(content.contains(needle), "missing {needle}");
        }
        for retired in [
            "PASS WITH CONCERNS",
            "**BLOCKED**",
            "**FAIL**",
            "rdm hook done-line",
            "merge-to-main hook",
        ] {
            assert!(
                !content.contains(retired),
                "retired verdict word or completion-trailer literal still present: {retired}"
            );
        }
    }

    /// Every review skill variant carries the dimension/severity/verdict
    /// *definitions* solely inside `scripts/gen-skill-review.sh`'s generated
    /// `<!-- rdm:review-spec:begin -->` / `<!-- rdm:review-spec:end -->` span.
    /// Definitional sentences drawn from the generated block must not also be
    /// hand-duplicated in the surrounding Setup/Report/Act/Gate narrative —
    /// that narrative may still *reference* a term (e.g. a `--status
    /// reviewed` command literal, or "per the verdict below"), which is why
    /// this checks full defining phrases rather than the bare dimension /
    /// severity / verdict words, which legitimately recur outside the block.
    #[test]
    fn skill_review_spec_confined_to_generated_block() {
        const BEGIN: &str = "<!-- rdm:review-spec:begin";
        const END: &str = "<!-- rdm:review-spec:end -->";
        // Full definitional phrases lifted verbatim from the generated block:
        // the severity scale's three definitions, the dimensions intro, and
        // the verdict decision rule. A bare word like "blocking" or
        // "escalated" is *not* included here — those legitimately recur as
        // command literals / status values in the Gate section outside the
        // block.
        const DEFINITIONAL_PHRASES: &[&str] = &[
            // Severity scale definitions.
            "the work must not advance as-is",
            "recorded but non-gating",
            "minor optional improvement",
            // Dimensions intro (defines what "always-on"/"triggered" mean).
            "Scale the fleet to what the change actually touches",
            // Verdict decision rule.
            "Determine the outcome in this strict order",
            "needs a *human decision*",
        ];

        let skills = generate_skills(&SkillOptions {
            project: None,
            principles_file: None,
        });
        let content = &skills[2].content;
        let begin = content
            .find(BEGIN)
            .unwrap_or_else(|| panic!("missing begin marker"));
        let end = content
            .find(END)
            .unwrap_or_else(|| panic!("missing end marker"));
        assert!(begin < end, "begin marker must precede end marker");

        let before = &content[..begin];
        let after = &content[end + END.len()..];

        for phrase in DEFINITIONAL_PHRASES {
            assert!(
                !before.contains(phrase),
                "spec-definition phrase found before the generated block: {phrase:?}"
            );
            assert!(
                !after.contains(phrase),
                "spec-definition phrase found after the generated block: {phrase:?}"
            );
        }
    }

    // --- Raw `--skills` emission baseline ---
    //
    // A per-file sha256 fingerprint of everything the RAW emission surface
    // produces, captured from the pre-change tree and committed as a fixture
    // BEFORE plugin-mode emission existed. Its whole purpose is to be a
    // baseline that the plugin-mode emitter provably did not author: it makes
    // "raw `--skills` output is unchanged" a checkable claim rather than an
    // assertion of intent.

    /// The two canonical [`SkillOptions`] combinations the raw-emission
    /// baseline covers, each paired with the key prefix it contributes to the
    /// fixture map: the CLI surface with and without a project name and a
    /// principles file (the only two axes `generate_skills` substitutes on).
    fn raw_baseline_combos() -> Vec<(&'static str, SkillOptions)> {
        vec![
            (
                "cli-bare",
                SkillOptions {
                    project: None,
                    principles_file: None,
                },
            ),
            (
                "cli-full",
                SkillOptions {
                    project: Some("demo".to_string()),
                    principles_file: Some("PRINCIPLES.md".to_string()),
                },
            ),
        ]
    }

    /// Recomputes the `"<combo-key>/<relative_path>" -> "<sha256-hex>"` map
    /// over the raw emission surface: [`generate_skills`] across both
    /// [`raw_baseline_combos`], [`generate_agent_config`] (`Platform::Claude`)
    /// across the same combos, plus [`generate_workflows`].
    ///
    /// `generate_agent_config` is covered here rather than in a parallel
    /// fixture because it is not part of [`generate_skills`],
    /// [`generate_plugin_skills`], or [`generate_plugin_files`] — its one
    /// caller is `agent-config`'s non-`--skills`/non-`--plugin` render path
    /// (plus `--user`, which writes the same content to a different path, so
    /// one covered render is sufficient).
    fn raw_emission_checksums() -> std::collections::BTreeMap<String, String> {
        let mut map = std::collections::BTreeMap::new();
        for (key, opts) in raw_baseline_combos() {
            for skill in generate_skills(&opts) {
                map.insert(
                    format!("{key}/{}", skill.relative_path),
                    sha256_hex(skill.content.as_bytes()),
                );
            }
            let agent_config = generate_agent_config(&AgentConfigOptions {
                platform: Platform::Claude,
                project: opts.project.clone(),
                principles_file: opts.principles_file.clone(),
            });
            map.insert(
                format!("{key}/CLAUDE.md"),
                sha256_hex(agent_config.as_bytes()),
            );
        }
        for workflow in generate_workflows() {
            map.insert(
                format!("workflows/{}", workflow.relative_path),
                sha256_hex(workflow.content.as_bytes()),
            );
        }
        map
    }

    fn raw_baseline_fixture_path() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/raw-skills-baseline.json")
    }

    /// Regenerates the committed raw-emission baseline fixture.
    ///
    /// Deliberately `#[ignore]`d: running it rewrites the very artifact
    /// [`raw_skills_emission_matches_committed_baseline`] checks against, so
    /// an accidental run would launder a real regression into a "new
    /// baseline". Regeneration must therefore always be DELIBERATE — never a
    /// reflex to clear a red test.
    ///
    /// It belongs in the SAME commit as the change that moved the bytes.
    /// `CLAUDE.md`'s derived-copy rule is explicit about this: a `lib/*.mjs` or
    /// template edit that reaches an emitted artifact must land with every
    /// derived copy regenerated alongside it, or the mismatch surfaces at land
    /// time. (An earlier version of this comment asked for a separate,
    /// standalone commit; that contradicted the propagation rule and is
    /// corrected here.) What must never happen is regenerating WITHOUT a
    /// corresponding template change — that is the laundering this
    /// `#[ignore]` guards against, and it is visible in review as a baseline
    /// diff with no source diff beside it.
    ///
    /// Run with:
    /// `cargo test -p rdm-core regenerate_raw_skills_baseline -- --ignored`
    #[test]
    #[ignore = "generator: rewrites the committed baseline fixture; run deliberately only"]
    fn regenerate_raw_skills_baseline() {
        let map = raw_emission_checksums();
        let path = raw_baseline_fixture_path();
        std::fs::create_dir_all(path.parent().expect("fixture path has a parent"))
            .expect("create fixture dir");
        let json = serde_json::to_string_pretty(&map).expect("serialize baseline");
        std::fs::write(&path, format!("{json}\n")).expect("write baseline fixture");
    }

    #[test]
    fn raw_skills_emission_matches_committed_baseline() {
        let path = raw_baseline_fixture_path();
        let raw = std::fs::read_to_string(&path).unwrap_or_else(|e| {
            panic!(
                "failed to read {}: {e}\n\
                 regenerate with: cargo test -p rdm-core regenerate_raw_skills_baseline -- --ignored",
                path.display()
            )
        });
        let expected: std::collections::BTreeMap<String, String> =
            serde_json::from_str(&raw).expect("baseline fixture is valid JSON");
        let actual = raw_emission_checksums();

        assert!(
            !expected.is_empty(),
            "baseline fixture is empty — it would pass vacuously"
        );

        let mut differing: Vec<String> = Vec::new();
        for (key, want) in &expected {
            match actual.get(key) {
                Some(got) if got == want => {}
                Some(got) => differing.push(format!("{key}: baseline {want} != emitted {got}")),
                None => differing.push(format!("{key}: present in baseline, absent from emission")),
            }
        }
        for key in actual.keys() {
            if !expected.contains_key(key) {
                differing.push(format!("{key}: emitted but absent from baseline"));
            }
        }
        assert!(
            differing.is_empty(),
            "raw `--skills` emission drifted from the committed pre-change baseline:\n  {}",
            differing.join("\n  ")
        );
    }

    // --- Plugin-layout emission tests ---

    /// The single `SkillOptions` surface used by the plugin tests.
    fn plugin_test_opts() -> SkillOptions {
        SkillOptions {
            project: Some("demo".to_string()),
            principles_file: None,
        }
    }

    /// Returns the multiset of maximal `rdm-`-prefixed kebab tokens in `body`,
    /// using exactly the token rule [`rewrite_skill_names`] applies (preceding
    /// byte not in `[A-Za-z0-9_-]`; maximal `[A-Za-z0-9-]` run; trailing `-`
    /// trimmed). Counting tokens rather than substrings is what lets the
    /// preservation assertions be exact: `rdm-do` can never be counted inside
    /// `rdm-document`.
    fn rdm_tokens(body: &str) -> std::collections::BTreeMap<&str, usize> {
        const NEEDLE: &[u8] = b"rdm-";
        let bytes = body.as_bytes();
        let mut counts = std::collections::BTreeMap::new();
        let mut i = 0usize;
        while i + NEEDLE.len() <= bytes.len() {
            if &bytes[i..i + NEEDLE.len()] != NEEDLE
                || (i > 0 && is_token_boundary_blocker(bytes[i - 1]))
            {
                i += 1;
                continue;
            }
            let mut end = i + NEEDLE.len();
            while end < bytes.len() && is_token_byte(bytes[end]) {
                end += 1;
            }
            let mut token_end = end;
            while token_end > i && bytes[token_end - 1] == b'-' {
                token_end -= 1;
            }
            *counts.entry(&body[i..token_end]).or_insert(0usize) += 1;
            i = end;
        }
        counts
    }

    /// Returns the multiset of ALL maximal kebab tokens in `body` (not just
    /// `rdm-`-prefixed ones), used for the rename token-delta check.
    fn kebab_tokens(body: &str) -> std::collections::BTreeMap<&str, usize> {
        let bytes = body.as_bytes();
        let mut counts = std::collections::BTreeMap::new();
        let mut i = 0usize;
        while i < bytes.len() {
            if !is_token_byte(bytes[i]) {
                i += 1;
                continue;
            }
            let start = i;
            while i < bytes.len() && is_token_byte(bytes[i]) {
                i += 1;
            }
            let token = body[start..i].trim_matches('-');
            if !token.is_empty() {
                *counts.entry(token).or_insert(0usize) += 1;
            }
        }
        counts
    }

    fn count_of(counts: &std::collections::BTreeMap<&str, usize>, token: &str) -> usize {
        counts.get(token).copied().unwrap_or(0)
    }

    /// Parses the `meta.name` a Workflow script declares.
    fn parse_meta_name(script: &str) -> String {
        let start = script
            .find("export const meta = {")
            .expect("workflow script declares `export const meta = {`");
        let line = script[start..]
            .lines()
            .find(|line| line.trim_start().starts_with("name:"))
            .expect("meta block declares a `name:`");
        line.trim()
            .trim_start_matches("name:")
            .trim()
            .trim_matches(|c| c == ',' || c == '\'')
            .to_string()
    }

    #[test]
    fn plugin_files_have_expected_layout() {
        let opts = plugin_test_opts();
        let files = generate_plugin_files(&opts);
        let paths: Vec<&str> = files.iter().map(|f| f.relative_path.as_str()).collect();
        assert_eq!(
            paths,
            vec![
                ".claude-plugin/plugin.json",
                "skills/roadmap/SKILL.md",
                "skills/do/SKILL.md",
                "skills/review/SKILL.md",
                "skills/document/SKILL.md",
                "skills/estimate/SKILL.md",
                "skills/dispatch-phase/SKILL.md",
                "skills/autopilot/SKILL.md",
                "skills/land/SKILL.md",
                "skills/revise/SKILL.md",
                "skills/plan-review/SKILL.md",
                "skills/backlog/SKILL.md",
                "workflows/rdm-wf-review-refute-fix.js",
                "workflows/rdm-wf-plan-review.js",
                "workflows/rdm-wf-estimate.js",
                "workflows/rdm-wf-backlog.js",
                "workflows/rdm-wf-document.js",
                "agents/rdm-effort-low.md",
                "agents/rdm-effort-medium.md",
                "agents/rdm-effort-high.md",
                "agents/rdm-effort-xhigh.md",
                "agents/rdm-effort-max.md",
            ]
        );
        assert_eq!(files.len(), 22);

        for path in &paths {
            let p = std::path::Path::new(path);
            assert!(p.is_relative(), "{path} is not relative");
            assert!(
                !p.components()
                    .any(|c| matches!(c, std::path::Component::ParentDir)),
                "{path} contains a `..` component"
            );
            assert!(
                !path.starts_with(".claude-plugin/workflows")
                    && !path.starts_with(".claude-plugin/skills"),
                "{path} nests a plugin component inside `.claude-plugin/`"
            );
            assert!(!path.is_empty(), "emitted an empty path");
        }

        // Skill-count parity with the raw surface.
        assert_eq!(
            generate_plugin_skills(&opts).len(),
            generate_skills(&opts).len(),
            "plugin/raw skill count parity"
        );
        assert_eq!(generate_plugin_skills(&opts).len(), 11);
    }

    #[test]
    fn plugin_skill_table_covers_exactly_the_raw_skill_set() {
        let mut raw: Vec<&str> = generate_skills(&plugin_test_opts())
            .iter()
            .map(|s| s.relative_path.split('/').next().unwrap())
            .collect();
        let mut table: Vec<&str> = PLUGIN_SKILL_NAMES.iter().map(|(raw, _)| *raw).collect();
        assert_eq!(
            raw, table,
            "PLUGIN_SKILL_NAMES must list the raw skill directories in emission order"
        );
        raw.sort_unstable();
        raw.dedup();
        table.sort_unstable();
        table.dedup();
        assert_eq!(raw.len(), 11);
        assert_eq!(table.len(), 11);
    }

    #[test]
    fn plugin_skill_bodies_use_namespaced_workflow_refs() {
        let engine_stems: Vec<String> = generate_plugin_workflows()
            .iter()
            .map(|w| {
                w.relative_path
                    .trim_start_matches("workflows/")
                    .trim_end_matches(".js")
                    .to_string()
            })
            .collect();

        for principles in [None, Some("PRINCIPLES.md".to_string())] {
            let opts = SkillOptions {
                project: Some("demo".to_string()),
                principles_file: principles.clone(),
            };
            let skills = generate_plugin_skills(&opts);
            let joined: String = skills
                .iter()
                .map(|s| s.content.as_str())
                .collect::<Vec<_>>()
                .join("\n");

            assert_eq!(
                joined.matches(".claude/workflows/").count(),
                0,
                "a plugin skill body still carries a `.claude/workflows/` path"
            );
            assert_eq!(
                joined.matches("${CLAUDE_PLUGIN_ROOT}").count(),
                0,
                "the scriptPath branch was not the Phase-1 decision"
            );
            assert_eq!(joined.matches("scriptPath").count(), 0);
            assert_eq!(
                joined.matches("provisioned automatically by").count(),
                0,
                "plugin shims are not provisioned by `agent-config --skills`"
            );

            // EVERY mention of a shipped engine is namespaced, not just
            // the ones that happened to sit inside a `.claude/workflows/`
            // path literal. A plugin-installed shim reaches its engine
            // only through the `rdm:` namespace, so a bare stem left in an
            // operative "invoke the Workflow with …" instruction would not
            // resolve at runtime.
            let plugin_tokens = rdm_tokens(&joined);
            for stem in &engine_stems {
                let total = count_of(&plugin_tokens, stem.as_str());
                let namespaced = joined.matches(&format!("{PLUGIN_NAME}:{stem}")).count();
                assert_eq!(
                    total - namespaced,
                    0,
                    "{total} mentions of {stem} but only {namespaced} namespaced — \
                     a bare engine reference survives in a plugin skill body"
                );
            }

            // Non-vacuity: the shim engine really is referenced, and by
            // every mention the raw surface makes of it.
            let raw_joined: String = generate_skills(&opts)
                .iter()
                .map(|s| s.content.clone())
                .collect::<Vec<_>>()
                .join("\n");
            // Anchored on the CODE-REVIEW engine, not the dispatch one: since the
            // prose orchestrator replaced the per-phase engine, no emitted skill
            // mentions `rdm-wf-dispatch-phase` at all, which would make a
            // non-vacuity check on it vacuous in the opposite direction.
            let raw_review = count_of(&rdm_tokens(&raw_joined), "rdm-wf-review-refute-fix");
            assert!(raw_review > 0, "the check would be vacuous");
            assert_eq!(
                joined.matches("rdm:rdm-wf-review-refute-fix").count(),
                raw_review,
                "expected all {raw_review} raw engine mentions to be namespaced"
            );

            // Every namespaced reference the rewrite emits names a real
            // emitted engine — no `rdm:` prefix is ever attached to a
            // stem the plugin does not ship. Scoped to the invocation form
            // the rewrite produces; the templates also carry unrelated
            // pre-existing `<!-- rdm:review-spec:… -->` generator markers,
            // which are HTML comments rather than engine references, and
            // the document-linking roadmap's `rdm:` URI scheme
            // (`rdm:roadmap/…`, `rdm:phase/…`, `rdm:task/…`, `rdm:src/…`)
            // taught in the Linking-aware skill templates — a distinct
            // namespace that happens to share the `rdm:` prefix syntax
            // with engine invocation but is never rewritten (it names
            // plan-repo items and source files, not shipped engines).
            // Plugin-scoped AGENT names (`rdm:rdm-effort-<level>`) are the
            // third legitimate `rdm:` form: they must name an agent the plugin
            // emits, or be the `rdm:rdm-effort-<…>` placeholder a skill fills
            // in with a resolved effort.
            const LINK_SCHEME_KINDS: [&str; 4] = ["roadmap", "phase", "task", "src"];
            let agent_stems: Vec<String> = generate_plugin_agents()
                .iter()
                .map(|f| {
                    f.relative_path
                        .trim_start_matches("agents/")
                        .trim_end_matches(".md")
                        .to_string()
                })
                .collect();
            for (idx, _) in joined.match_indices("`rdm:") {
                let rest = &joined[idx + "`rdm:".len()..];
                let end = rest
                    .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
                    .unwrap_or(rest.len());
                let named = &rest[..end];
                let effort_placeholder =
                    named == EFFORT_AGENT_PREFIX && rest[end..].starts_with('<');
                assert!(
                    engine_stems.iter().any(|s| s == named)
                        || agent_stems.iter().any(|s| s == named)
                        || effort_placeholder
                        || LINK_SCHEME_KINDS.contains(&named),
                    "`rdm:{named}` names no emitted engine, no emitted agent and no known link-scheme kind"
                );
            }
        }
    }

    #[test]
    fn plugin_engine_refs_are_namespaced_by_token_delta() {
        // The engine-name counterpart of `plugin_skill_rename_is_total_by_token
        // _delta`: every raw mention of a SHIPPED engine stem must REAPPEAR
        // namespaced, and none may survive bare. Counting the delta against the
        // raw body is what makes this total rather than a spot check.
        let engine_stems: Vec<String> = generate_plugin_workflows()
            .iter()
            .map(|w| {
                w.relative_path
                    .trim_start_matches("workflows/")
                    .trim_end_matches(".js")
                    .to_string()
            })
            .collect();

        let opts = plugin_test_opts();
        let raw_joined: String = generate_skills(&opts)
            .iter()
            .map(|s| s.content.clone())
            .collect::<Vec<_>>()
            .join("\n");
        let plugin_joined: String = generate_plugin_skills(&opts)
            .iter()
            .map(|s| s.content.clone())
            .collect::<Vec<_>>()
            .join("\n");

        for stem in &engine_stems {
            let raw_total = count_of(&rdm_tokens(&raw_joined), stem.as_str());
            let plugin_total = count_of(&rdm_tokens(&plugin_joined), stem.as_str());
            let plugin_namespaced = plugin_joined
                .matches(&format!("{PLUGIN_NAME}:{stem}"))
                .count();
            assert_eq!(
                plugin_total, raw_total,
                "plugin emission changed how often {stem} occurs"
            );
            assert_eq!(
                plugin_namespaced, raw_total,
                "{plugin_namespaced} of {raw_total} {stem} mentions were namespaced"
            );
            assert_eq!(
                raw_joined.matches(&format!("{PLUGIN_NAME}:{stem}")).count(),
                0,
                "the RAW surface must stay un-namespaced"
            );
        }

        // The per-skill view: the three shim skills that actually dispatch
        // must each carry only namespaced references. `autopilot` is the
        // regression this pins — it never contained a `.claude/workflows/`
        // path literal, so a path-literal-only rewrite left all of its
        // mentions bare.
        for file in generate_plugin_skills(&opts) {
            for stem in &engine_stems {
                let total = count_of(&rdm_tokens(&file.content), stem.as_str());
                let namespaced = file
                    .content
                    .matches(&format!("{PLUGIN_NAME}:{stem}"))
                    .count();
                assert_eq!(
                    total,
                    namespaced,
                    "{} has {} bare mentions of {stem}",
                    file.relative_path,
                    total - namespaced
                );
            }
        }
        let autopilot = generate_plugin_skills(&opts)
            .into_iter()
            .find(|f| f.relative_path == "skills/autopilot/SKILL.md")
            .expect("the autopilot shim is emitted");
        // The autopilot loop no longer dispatches the per-phase engine — it enters
        // the prose orchestrator with `Skill` — but it still names the review
        // engine that orchestrator invokes, and that mention must be namespaced.
        // This is the regression the per-skill loop above exists for: autopilot
        // carries no `.claude/workflows/` path literal, so a path-only rewrite
        // would leave the mention bare.
        assert!(
            autopilot
                .content
                .matches("rdm:rdm-wf-review-refute-fix")
                .count()
                > 0,
            "autopilot must namespace the engine its per-phase unit invokes"
        );

        // A stem this distribution does NOT ship stays bare — namespacing it
        // would name a plugin entry that does not exist. `rdm-wf-estimate`
        // used to be the example here; it ships since
        // `agent-orchestrated-dispatch` phase 26 and is now covered
        // POSITIVELY by the `engine_stems` loop above, so the retired
        // dispatch engine is what remains unshipped.
        assert_eq!(
            plugin_joined.matches("rdm:rdm-wf-dispatch-phase").count(),
            0,
            "rdm-wf-dispatch-phase is retired, not shipped, and must not be namespaced"
        );
    }

    #[test]
    fn rewrite_workflow_refs_is_total_over_both_raw_phrasings() {
        let with_clause = "Invoke the `rdm-wf-review-refute-fix` Workflow (`.claude/workflows/rdm-wf-review-refute-fix.js`, provisioned automatically by `rdm agent-config claude --skills`) via the tool.";
        let bare = "Invoke the `rdm-wf-review-refute-fix` Workflow (`.claude/workflows/rdm-wf-review-refute-fix.js`) via the tool.";
        for input in [with_clause, bare] {
            let out = rewrite_workflow_refs(input);
            assert_eq!(
                out.matches(".claude/workflows/").count(),
                0,
                "rewrite left a source-tree path behind: {out}"
            );
            // BOTH mentions — the prose one and the path one — are namespaced.
            assert_eq!(
                out.matches("rdm:rdm-wf-review-refute-fix").count(),
                2,
                "both engine mentions must be namespaced: {out}"
            );
            assert_eq!(
                count_of(&rdm_tokens(&out), "rdm-wf-review-refute-fix"),
                2,
                "the stem must survive inside the namespaced form: {out}"
            );
        }
        assert!(
            rewrite_workflow_refs(with_clause).contains(", installed by the `rdm` plugin"),
            "the false provisioning clause was not replaced"
        );
        // A path-only mention goes through the same table-driven loop.
        assert_eq!(
            rewrite_workflow_refs("see `.claude/workflows/rdm-wf-review-refute-fix.js`"),
            "see `rdm:rdm-wf-review-refute-fix`"
        );
        // A bare mention with no path literal anywhere — the shape a shim uses
        // at an operative invocation step.
        assert_eq!(
            rewrite_workflow_refs(
                "invoke the **`rdm-wf-review-refute-fix` Workflow** via the tool"
            ),
            "invoke the **`rdm:rdm-wf-review-refute-fix` Workflow** via the tool"
        );
        // A RETIRED engine name is left completely alone: `rdm-wf-dispatch-phase`
        // is no longer in SHIPPED_WORKFLOWS, so namespacing it would point at a
        // plugin entry that does not exist.
        assert_eq!(
            rewrite_workflow_refs("the retired `rdm-wf-dispatch-phase` engine"),
            "the retired `rdm-wf-dispatch-phase` engine"
        );
    }

    #[test]
    fn namespace_engine_refs_is_token_exact() {
        let stem = "rdm-wf-dispatch-phase";

        // Bare mentions, possessives, and file-name mentions all collapse to
        // the namespaced invocation form.
        assert_eq!(
            namespace_engine_refs("`rdm-wf-dispatch-phase`", stem),
            "`rdm:rdm-wf-dispatch-phase`"
        );
        assert_eq!(
            namespace_engine_refs("`rdm-wf-dispatch-phase`'s budgets", stem),
            "`rdm:rdm-wf-dispatch-phase`'s budgets"
        );
        assert_eq!(
            namespace_engine_refs("the pipeline `rdm-wf-dispatch-phase.js` embeds", stem),
            "the pipeline `rdm:rdm-wf-dispatch-phase` embeds"
        );

        // Idempotent: an already-namespaced reference is never double-prefixed.
        let once = namespace_engine_refs("`rdm-wf-dispatch-phase`", stem);
        assert_eq!(namespace_engine_refs(&once, stem), once);

        // Path-embedded and identifier-embedded occurrences are left alone.
        assert_eq!(
            namespace_engine_refs(".claude/workflows/rdm-wf-dispatch-phase.js", stem),
            ".claude/workflows/rdm-wf-dispatch-phase.js"
        );
        assert_eq!(
            namespace_engine_refs("x-rdm-wf-dispatch-phase", stem),
            "x-rdm-wf-dispatch-phase"
        );
        assert_eq!(
            namespace_engine_refs("rdm-wf-dispatch-phase-v2", stem),
            "rdm-wf-dispatch-phase-v2"
        );
        assert_eq!(
            namespace_engine_refs("rdm-wf-dispatch-phase.json", stem),
            "rdm-wf-dispatch-phase.json"
        );

        // A stem that is not this one is untouched.
        assert_eq!(
            namespace_engine_refs("`rdm-wf-estimate`", stem),
            "`rdm-wf-estimate`"
        );

        // Multi-byte content around a match survives.
        assert_eq!(
            namespace_engine_refs("— `rdm-wf-dispatch-phase` —", stem),
            "— `rdm:rdm-wf-dispatch-phase` —"
        );
    }

    #[test]
    fn append_plugin_rdm_bin_note_separates_the_note_in_both_newline_cases() {
        // No-op when the body never mentions `rdmBin`.
        assert_eq!(
            append_plugin_rdm_bin_note("no binary argument here\n".to_string()),
            "no binary argument here\n"
        );

        // Both branches of the trailing-newline guard must yield exactly one
        // blank line between the body's last line and the appended heading.
        for body in ["…pass `rdmBin`.\n", "…pass `rdmBin`."] {
            let out = append_plugin_rdm_bin_note(body.to_string());
            assert!(
                out.starts_with(body.trim_end_matches('\n')),
                "the original body was altered: {out}"
            );
            assert!(
                out.contains("…pass `rdmBin`.\n\n## Resolving `rdmBin` (plugin install)\n"),
                "expected exactly one blank line before the note: {out:?}"
            );
            assert_eq!(
                out.matches("## Resolving `rdmBin` (plugin install)")
                    .count(),
                1,
                "the note must be appended exactly once: {out:?}"
            );
        }
    }

    #[test]
    fn rewrite_skill_names_is_token_exact() {
        // `rdm-do` is a strict prefix of `rdm-document`: the maximal-token
        // scan must rename the whole token, never the prefix.
        assert_eq!(rewrite_skill_names("`rdm-document`"), "`document`");
        assert_eq!(rewrite_skill_names("`rdm-do`"), "`do`");
        assert_eq!(rewrite_skill_names("rdm-do/SKILL.md"), "do/SKILL.md");
        assert_eq!(
            rewrite_skill_names("name: rdm-plan-review"),
            "name: plan-review"
        );

        // Non-skill `rdm-*` identifiers survive verbatim.
        for preserved in [
            "rdm-wf-dispatch-phase",
            "rdm-wf-estimate",
            "rdm-mechanical",
            "rdm-next",
            "rdm-side",
            "rdm-review-on-finalize",
            "rdm-plan-review-on-create",
        ] {
            assert_eq!(
                rewrite_skill_names(preserved),
                preserved,
                "{preserved} must not be rewritten"
            );
        }

        // The preceding-byte guard.
        assert_eq!(rewrite_skill_names("--rdm-bin"), "--rdm-bin");
        assert_eq!(rewrite_skill_names("librdm-do"), "librdm-do");
        assert_eq!(rewrite_skill_names("x_rdm-land"), "x_rdm-land");

        // Trailing `-` is trimmed off the token, not swallowed.
        assert_eq!(rewrite_skill_names("rdm-land- "), "land- ");

        // Multi-byte content around a match survives.
        assert_eq!(
            rewrite_skill_names("— `rdm-land` — `rdm-autopilot` —"),
            "— `land` — `autopilot` —"
        );
    }

    #[test]
    fn plugin_rewrites_are_order_independent() {
        for skill in generate_skills(&plugin_test_opts()) {
            let a = rewrite_skill_names(&rewrite_workflow_refs(&skill.content));
            let b = rewrite_workflow_refs(&rewrite_skill_names(&skill.content));
            assert_eq!(a, b, "{} is order-sensitive", skill.relative_path);
        }
    }

    #[test]
    fn plugin_skill_bodies_preserve_non_skill_rdm_identifiers() {
        // CLI surface counts.
        let expected: [(&str, usize); 5] = [
            // 22 -> 0: the prose orchestrator replaced the per-phase engine, so
            // no emitted skill names it any more, and since
            // `agent-orchestrated-dispatch` phase 7 the engine is not shipped at
            // all. Kept in the table at 0 so a reference creeping back
            // downstream — where it would now name a file no emission produces —
            // is a deliberate decision rather than an unnoticed one.
            ("rdm-wf-dispatch-phase", 0),
            // 3 -> 1: the dispatch-phase orchestrator used to cite the estimate
            // pre-pass as the precedent for omitting the plan-review engine
            // downstream; both of those reasons were false and both were
            // rewritten by `agent-orchestrated-dispatch` phase 26, leaving only
            // the autopilot shim's single mention. That engine IS shipped now,
            // so the mention IS namespaced in plugin bodies — which is exactly
            // why it is the TOKEN count that is pinned here, not the spelling.
            // 1 -> 12: `sync-dogfood-and-shipped-skills` shipped autopilot's
            // estimate pre-pass and turned `rdm-estimate` into a shim over it.
            ("rdm-wf-estimate", 12),
            // 1 -> 0: the autopilot shim's only mention was inside a stale
            // rationale claiming `rdm-wf-estimate` resolves
            // `agentType: 'rdm-mechanical'` and that a downstream tree receives
            // no agent registry. Neither was true — no workflow has referenced
            // an agentType since `no-mechanical-agents-in-workflows`, and
            // `SHIPPED_AGENTS` emits the definition on `--skills` — so
            // `agent-orchestrated-dispatch` phase 26 removed it. Kept in the
            // table at 0 so a reference creeping back is deliberate.
            ("rdm-mechanical", 0),
            ("rdm-next", 1),
            ("rdm-side", 1),
        ];

        let opts = plugin_test_opts();
        let raw_joined: String = generate_skills(&opts)
            .iter()
            .map(|s| s.content.clone())
            .collect::<Vec<_>>()
            .join("\n");
        let plugin_joined: String = generate_plugin_skills(&opts)
            .iter()
            .map(|s| s.content.clone())
            .collect::<Vec<_>>()
            .join("\n");
        let raw_counts = rdm_tokens(&raw_joined);
        let plugin_counts = rdm_tokens(&plugin_joined);

        for (token, want) in expected {
            assert_eq!(
                count_of(&raw_counts, token),
                want,
                "raw occurrence count for {token} moved — update the literal deliberately"
            );
            assert_eq!(
                count_of(&plugin_counts, token),
                want,
                "plugin emission changed the occurrence count of the non-skill identifier {token}"
            );
        }

        // And the rename is total in the other direction: not one of the
        // eleven raw skill names survives anywhere in a plugin body.
        for (raw_name, _) in PLUGIN_SKILL_NAMES {
            assert_eq!(
                count_of(&plugin_counts, raw_name),
                0,
                "{raw_name} survived the plugin rename"
            );
            assert!(
                count_of(&raw_counts, raw_name) > 0,
                "{raw_name} is absent from raw emission — the check would be vacuous"
            );
        }
    }

    #[test]
    fn plugin_skill_rename_is_total_by_token_delta() {
        // Every occurrence of a raw skill name must REAPPEAR as its plugin
        // name, not merely vanish. Counting the delta against the raw body
        // cancels prose words like "land" and "do" that legitimately occur in
        // both.
        let opts = plugin_test_opts();
        let raw_joined: String = generate_skills(&opts)
            .iter()
            .map(|s| s.content.clone())
            .collect::<Vec<_>>()
            .join("\n");
        let plugin_joined: String = generate_plugin_skills(&opts)
            .iter()
            .map(|s| s.content.clone())
            .collect::<Vec<_>>()
            .join("\n");
        let raw_counts = kebab_tokens(&raw_joined);
        let plugin_counts = kebab_tokens(&plugin_joined);

        let mut renamed_total = 0usize;
        for (raw_name, plugin_name) in PLUGIN_SKILL_NAMES {
            let raw_old = count_of(&raw_counts, raw_name);
            assert!(raw_old > 0, "{raw_name} absent from raw emission");
            let delta = count_of(&plugin_counts, plugin_name) as i64
                - count_of(&raw_counts, plugin_name) as i64;
            assert_eq!(
                delta, raw_old as i64,
                "{raw_name} -> {plugin_name} gained {delta} occurrences but had {raw_old}"
            );
            renamed_total += raw_old;
        }
        // 48 -> 50: the prose orchestrator made `rdm-dispatch-phase` a name the
        // rdm-do shim and the autopilot loop each state explicitly (as the
        // `Skill({ skill: ... })` entry they invoke), where they previously named
        // the engine file instead.
        // 50 -> 51: `agent-orchestrated-dispatch` phase 26 rewrote the
        // autopilot shim's estimate rationale, which now names the
        // `rdm-estimate` shim as the way a downstream consumer rates tiers
        // before starting the loop.
        // 51 -> 52: `agent-orchestrated-dispatch` phase 40 added a prose note
        // to the autopilot shim's Park step naming `rdm-land` as the lander
        // of a parked phase's commits (still on the shared branch under
        // later phases') once the roadmap reaches `reviewed`.
        // 52 -> 50: `agent-orchestrated-dispatch` phase 45 deleted
        // `skill-land-cli.md`'s "the branch carries the `Done:` line"
        // precondition wholesale — `rdm-land` no longer synthesizes or amends
        // a trailer, so the sentence explaining that the autonomous lane
        // deliberately never writes one (naming `rdm-dispatch-phase` and
        // `rdm-autopilot` each once) went with it.
        // 50 -> 52: `agent-orchestrated-dispatch` phase 48 rewrote
        // `skill-review-cli.md`'s stale "owned by the merge-to-main hook" /
        // `rdm hook done-line` landing prose (both the generated Gate table
        // paragraph and the hand-authored gate sentence) to instead name
        // `rdm-land` as the step that marks a reviewed item `done` directly
        // at landing — one new `rdm-land` mention in each of the two spots.
        // 52 -> 54: `skill-override-gate-explicit-authorization` reworded
        // `skill-dispatch-phase-cli.md`'s stale-review override paragraph to
        // state the orchestrator's authorization positively, naming
        // `rdm-dispatch-phase` twice more than before (once identifying the
        // authorized orchestrator, once in the reason-string's required
        // citation of the authorizing section).
        // 54 -> 55: `sync-dogfood-and-shipped-skills` has autopilot forward
        // its resolved project to `rdm-dispatch-phase` by name.
        // 55 -> 58: `consolidate-review-findings` phase 6 added the autopilot
        // `--max-refutations` flag, naming `rdm-dispatch-phase` three times as
        // the skill it is forwarded to and that resolves it from config.
        // 58 -> 61: `model-presets` phase 3 added the `--models <preset>`
        // argument, which autopilot (argument list and Run modes) and do
        // each name `rdm-dispatch-phase` as the skill it is forwarded to.
        // 61 -> 59: `review-submission-smoothing` phase 4 deleted
        // `skill-dispatch-phase-cli.md`'s stale-review override waiver, which
        // named `rdm-dispatch-phase` twice (the authorized orchestrator and
        // the reason-string citation). The dispatch never passes the
        // override; a follow-up review clears a stale approval instead.
        // 59 -> 60: `review-submission-smoothing` phase 5 added a sentence to
        // `skill-dispatch-phase-cli.md`'s triage step saying an approving
        // plan review's open comments are not routed through `rdm-revise`
        // there.
        // 60 -> 58: `review-submission-smoothing` phase 9 retired the
        // `needs-plan-review` tag. `skill-roadmap-cli.md`'s bullet about
        // leaving the tag for `rdm-plan-review` to clear and
        // `skill-dispatch-phase-cli.md`'s paragraph saying the plan-review
        // call does not clear it each named `rdm-plan-review` once.
        // 58 -> 61: `provider-routing-and-rework-escalation` phase 7 moved
        // plan revision into a dispatched plan-reviser agent, naming
        // `rdm-revise` three more times (its delegation-table row, and step
        // 7's plan-reviser brief and in-session prohibition).
        let expected = 61;
        assert_eq!(
            renamed_total, expected,
            "expected {expected} skill-name occurrences per surface"
        );

        // The directory name and the frontmatter `name:` line are covered
        // by the same pass.
        for file in generate_plugin_skills(&opts) {
            let dir = file
                .relative_path
                .trim_start_matches("skills/")
                .trim_end_matches("/SKILL.md");
            assert!(
                file.content.contains(&format!("\nname: {dir}\n")),
                "frontmatter name of {} does not match its directory",
                file.relative_path
            );
        }
    }

    #[test]
    fn plugin_skill_bodies_carry_the_rdm_bin_resolution_note() {
        let opts = plugin_test_opts();
        let raw = generate_skills(&opts);
        let plugin = generate_plugin_skills(&opts);
        let mut noted = 0usize;
        for (raw_skill, plugin_skill) in raw.iter().zip(plugin.iter()) {
            let needs_note = raw_skill.content.contains("rdmBin");
            let has_note = plugin_skill
                .content
                .contains("## Resolving `rdmBin` (plugin install)");
            assert_eq!(
                needs_note, has_note,
                "{} note presence does not match its rdmBin usage",
                plugin_skill.relative_path
            );
            if has_note {
                noted += 1;
                assert!(
                    plugin_skill
                        .content
                        .contains("`RDM_BIN` environment variable")
                );
                assert!(plugin_skill.content.contains("--rdm-bin"));
                assert!(plugin_skill.content.contains("rdm binary not found."));
            }
        }
        assert_eq!(
            noted, 8,
            "expected the 8 rdmBin-carrying shims (autopilot, backlog, dispatch-phase, do, \
             document, estimate, plan-review, review)"
        );
    }

    #[test]
    fn plugin_workflow_bytes_are_byte_identical_to_source() {
        let repo_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("rdm-core manifest dir has a parent");
        let raw = generate_workflows();
        let plugin = generate_plugin_workflows();
        assert_eq!(plugin.len(), 5);
        assert_eq!(raw.len(), plugin.len());

        let expected_provenance_literals = [2usize, 7, 4, 4, 3];
        let expected_meta_names = [
            "rdm-wf-review-refute-fix",
            "rdm-wf-plan-review",
            "rdm-wf-estimate",
            "rdm-wf-backlog",
            "rdm-wf-document",
        ];

        for (idx, (raw_wf, plugin_wf)) in raw.iter().zip(plugin.iter()).enumerate() {
            assert_eq!(
                plugin_wf.relative_path,
                format!("workflows/{}", raw_wf.relative_path)
            );
            assert_eq!(
                plugin_wf.content, raw_wf.content,
                "{} is not byte-identical to the raw emission",
                plugin_wf.relative_path
            );
            let source_path = repo_root
                .join(".claude/workflows")
                .join(raw_wf.relative_path);
            let source = std::fs::read_to_string(&source_path)
                .unwrap_or_else(|e| panic!("failed to read {}: {e}", source_path.display()));
            assert_eq!(
                plugin_wf.content, source,
                "{} drifted from the dogfood copy",
                plugin_wf.relative_path
            );
            // The generator-provenance comments are byte-frozen; AC2's
            // ".claude/workflows/-free" rule is scoped to SKILL.md bodies.
            assert_eq!(
                plugin_wf.content.matches(".claude/workflows/").count(),
                expected_provenance_literals[idx],
                "{} lost or gained a provenance literal",
                plugin_wf.relative_path
            );
            // Transform 2 (the `meta.name` rewrite) was NOT selected.
            assert_eq!(
                parse_meta_name(&plugin_wf.content),
                expected_meta_names[idx],
                "{} had its meta.name rewritten",
                plugin_wf.relative_path
            );
        }
    }

    #[test]
    fn plugin_skill_and_engine_names_are_disjoint() {
        let skill_names: std::collections::BTreeSet<String> =
            generate_plugin_skills(&plugin_test_opts())
                .iter()
                .map(|f| {
                    f.relative_path
                        .trim_start_matches("skills/")
                        .trim_end_matches("/SKILL.md")
                        .to_string()
                })
                .collect();
        assert_eq!(skill_names.len(), 11);

        let engine_names: std::collections::BTreeSet<String> = generate_plugin_workflows()
            .iter()
            .map(|w| parse_meta_name(&w.content))
            .collect();
        // Non-vacuity: pin the engine names, which is what proves the
        // `rdm-wf-` disambiguator survived plugin emission.
        assert_eq!(
            engine_names,
            [
                "rdm-wf-review-refute-fix",
                "rdm-wf-plan-review",
                "rdm-wf-estimate",
                "rdm-wf-backlog",
                "rdm-wf-document",
            ]
            .into_iter()
            .map(String::from)
            .collect::<std::collections::BTreeSet<_>>()
        );

        assert!(
            skill_names.is_disjoint(&engine_names),
            "plugin skill names and engine meta.names collide: {:?}",
            skill_names.intersection(&engine_names).collect::<Vec<_>>()
        );

        // Planted collision: the check must bite.
        let mut colliding = engine_names.clone();
        colliding.insert("review".to_string());
        assert!(
            !skill_names.is_disjoint(&colliding),
            "the disjointness check does not detect a planted collision"
        );
    }

    #[test]
    fn plugin_manifest_round_trips_with_independent_version() {
        let manifest = generate_plugin_manifest();
        let parsed: serde_json::Value =
            serde_json::from_str(&manifest).expect("manifest is valid JSON");

        assert_eq!(parsed["name"], "rdm");
        assert!(
            parsed["description"]
                .as_str()
                .is_some_and(|d| !d.is_empty()),
            "manifest description must be a non-empty string"
        );
        assert!(
            parsed["author"]["name"]
                .as_str()
                .is_some_and(|n| !n.is_empty()),
            "manifest author.name must be a non-empty string"
        );
        assert!(
            parsed["author"]["url"]
                .as_str()
                .is_some_and(|u| !u.is_empty()),
            "manifest author.url must be a non-empty string"
        );
        assert!(
            parsed["workflows"].is_null(),
            "the `workflows` key must be absent — the directory is convention-discovered"
        );

        let version = parsed["version"]
            .as_str()
            .expect("manifest version is a JSON string");
        assert!(!version.is_empty(), "manifest version must be non-empty");
        let components: Vec<&str> = version.split('.').collect();
        assert_eq!(
            components.len(),
            3,
            "manifest version {version} is not a 3-component semver"
        );
        for component in &components {
            component
                .parse::<u64>()
                .unwrap_or_else(|e| panic!("semver component {component:?} of {version}: {e}"));
        }

        // Compared against a value read independently from the workspace
        // manifest, never against `env!("CARGO_PKG_VERSION")` — that would be
        // the tautology this test exists to avoid.
        let workspace_manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("rdm-core manifest dir has a parent")
            .join("Cargo.toml");
        let text = std::fs::read_to_string(&workspace_manifest)
            .unwrap_or_else(|e| panic!("read {}: {e}", workspace_manifest.display()));
        let workspace: toml::Value =
            toml::from_str(&text).expect("workspace Cargo.toml parses as TOML");
        let workspace_version = workspace["workspace"]["package"]["version"]
            .as_str()
            .expect("workspace.package.version is a string");
        assert_eq!(version, workspace_version);
    }

    /// Extracts the brace-balanced body of the function whose signature
    /// starts with `anchor`, panicking loudly (rather than passing
    /// vacuously) if the anchor cannot be located.
    fn fn_body(source: &str, anchor: &str) -> String {
        let start = source.find(anchor).unwrap_or_else(|| {
            panic!(
                "anchor {anchor:?} not found in agent_config.rs — this guard would pass vacuously"
            )
        });
        let open = start
            + source[start..]
                .find('{')
                .unwrap_or_else(|| panic!("no body brace after {anchor:?}"));
        let mut depth = 0usize;
        for (offset, ch) in source[open..].char_indices() {
            match ch {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        return source[open..open + offset + 1].to_string();
                    }
                }
                _ => {}
            }
        }
        panic!("unbalanced braces after {anchor:?}");
    }

    #[test]
    fn plugin_mode_adds_no_call_site_in_raw_emitters() {
        let source = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/agent_config.rs"),
        )
        .expect("read agent_config.rs");
        for anchor in ["fn generate_skills(", "fn render_skill("] {
            let body = fn_body(&source, anchor);
            assert!(
                !body.to_lowercase().contains("plugin"),
                "{anchor} body mentions plugin — plugin mode must stay a post-processing pass over the raw surface"
            );
            assert!(
                body.len() > 20,
                "{anchor} body extraction looks degenerate: {body:?}"
            );
        }
    }
}
