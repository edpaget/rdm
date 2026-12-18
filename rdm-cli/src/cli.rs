//! The clap command-line type tree for `rdm`.
//!
//! Holds the top-level [`Cli`] parser, the [`Command`] enum, every subcommand
//! enum, and the small value-enum helpers ([`ItemKindArg`], [`OutputFormat`]).
//! `main.rs` re-exports these (`pub(crate) use cli::*`) so command modules keep
//! referring to `crate::RoadmapCommand`, `crate::OutputFormat`, etc.

use std::path::PathBuf;

use clap::{Parser, Subcommand, ValueEnum};
#[cfg(feature = "ext-search")]
use rdm_core::item_ref::ItemKind;
#[cfg(all(feature = "git", feature = "ext-reviews"))]
use rdm_core::model::AnchorState;
#[cfg(any(feature = "ext-roadmaps", feature = "ext-tasks"))]
use rdm_core::model::Priority;
#[cfg(feature = "ext-roadmaps")]
use rdm_core::model::{Difficulty, ModelTier};
#[cfg(feature = "ext-plans")]
use rdm_ext_plans::model::PlanStatus;
#[cfg(all(feature = "git", feature = "ext-reviews"))]
use rdm_ext_reviews::model::{ReviewCommentStatus, ReviewState, Verdict};
#[cfg(all(feature = "git", feature = "ext-reviews"))]
use rdm_ext_reviews::ops::OnAnchorFailure;
#[cfg(feature = "ext-roadmaps")]
use rdm_ext_roadmaps::model::PhaseStatus;
#[cfg(feature = "ext-roadmaps")]
use rdm_ext_roadmaps::ops::roadmap::RoadmapSort;
#[cfg(feature = "ext-runs")]
use rdm_ext_runs::model::RunDriver;
#[cfg(feature = "ext-tasks")]
use rdm_ext_tasks::model::TaskStatus;
#[cfg(feature = "ext-tasks")]
use rdm_ext_tasks::ops::TaskStatusFilter;

#[derive(Parser)]
#[command(
    name = "rdm",
    version,
    about = "Manage project roadmaps, phases, and tasks"
)]
pub(crate) struct Cli {
    /// Path to the plan repo root.
    #[arg(long, env = "RDM_ROOT")]
    pub root: Option<PathBuf>,

    /// Deprecated: no longer has any effect — INDEX.md is no longer
    /// regenerated or generated at all.
    #[arg(long, global = true)]
    pub no_index: bool,

    /// Output format (human, json, table, or markdown).
    #[arg(long, global = true)]
    pub format: Option<OutputFormat>,

    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand)]
pub(crate) enum Command {
    /// Initialize a new plan repo.
    Init {
        /// Set the default project in repo config and create its directory.
        #[arg(long)]
        default_project: Option<String>,
        /// Set the default output format in global config.
        #[arg(long)]
        default_format: Option<String>,
        /// Clone a remote plan repo instead of creating an empty one.
        #[cfg(feature = "git")]
        #[arg(long, conflicts_with = "default_project")]
        remote: Option<String>,
    },
    /// Clone or fast-forward a plan repo into a target directory.
    ///
    /// Designed for session-start hooks and sandbox bootstrap scripts: safe to
    /// re-run on every invocation. Clones on first run, fast-forwards on
    /// subsequent runs.
    #[cfg(feature = "git")]
    Bootstrap {
        /// Git URL of the plan repo to clone. Required unless a subcommand is
        /// given (e.g. `rdm bootstrap doctor`).
        #[arg(long)]
        plan_repo: Option<String>,
        /// Target directory for the clone.
        ///
        /// Defaults to `$XDG_DATA_HOME/rdm/plan-repo` (or `~/.local/share/rdm/plan-repo`).
        #[arg(long)]
        path: Option<PathBuf>,
        /// Branch to check out at clone time.
        #[arg(long)]
        branch: Option<String>,
        /// If the cloned repo has no `rdm.toml`, run `rdm init` on it.
        #[arg(long)]
        init: bool,
        /// Access token injected into an HTTPS clone URL. Read from
        /// `RDM_PLAN_REPO_TOKEN` if not passed explicitly.
        #[arg(long, env = "RDM_PLAN_REPO_TOKEN", hide_env_values = true)]
        token: Option<String>,
        /// Print only the resolved plan-repo path to stdout; all other output
        /// (the human banner, fetch/clone narration) moves to stderr. Designed
        /// for `$(...)` capture in shell hooks. Takes precedence over `--format`
        /// when both are given — even for `--format table`/`--format markdown`.
        /// The printed path mirrors `--path` as given (a relative `--path`
        /// prints relative); the default location is always absolute.
        #[arg(long)]
        print_root: bool,
        #[command(subcommand)]
        command: Option<BootstrapSubcommand>,
    },
    /// View or modify configuration.
    Config {
        #[command(subcommand)]
        command: ConfigCommand,
    },
    /// Manage projects.
    Project {
        #[command(subcommand)]
        command: ProjectCommand,
    },
    /// Manage roadmaps.
    #[cfg(feature = "ext-roadmaps")]
    Roadmap {
        #[command(subcommand)]
        command: RoadmapCommand,
    },
    /// Manage phases.
    #[cfg(feature = "ext-roadmaps")]
    Phase {
        #[command(subcommand)]
        command: PhaseCommand,
    },
    /// Manage tasks.
    #[cfg(feature = "ext-tasks")]
    Task {
        #[command(subcommand)]
        command: TaskCommand,
    },
    /// List and call the operations registered by rdm's extensions
    /// (experimental; the operation surface is not yet stable).
    #[command(hide = true)]
    Op {
        #[command(subcommand)]
        command: OpCommand,
    },
    /// Manage executable extensions: trust by path, list, check.
    Ext {
        #[command(subcommand)]
        command: ExtCommand,
    },
    /// Manage implementation plans.
    #[cfg(feature = "ext-plans")]
    Plan {
        #[command(subcommand)]
        command: PlanCommand,
    },
    /// Record what an autonomous-lane run drove, in which session, and each
    /// dispatched unit's time window and outcome.
    #[cfg(feature = "ext-runs")]
    Run {
        #[command(subcommand)]
        command: RunCommand,
    },
    /// Promote a task to a new roadmap, or consolidate it into an existing one.
    #[cfg(feature = "ext-roadmaps")]
    Promote {
        /// Task slug to promote.
        task_slug: String,
        /// Roadmap slug for a brand-new roadmap (1:1 promotion). Mutually
        /// exclusive with `--into`.
        #[arg(long, conflicts_with = "into")]
        roadmap_slug: Option<String>,
        /// Slug of an existing roadmap to fold the task into as a new
        /// trailing phase. Mutually exclusive with `--roadmap-slug`.
        #[arg(long, conflicts_with = "roadmap_slug")]
        into: Option<String>,
        /// Phase body content when consolidating via `--into`. Accepts any
        /// text verbatim and always takes precedence over stdin.
        #[arg(long)]
        body: Option<String>,
        /// Suppress interactive editor for phase body content (applies to `--into`).
        #[arg(long)]
        no_edit: bool,
        /// Project the task belongs to.
        #[arg(long)]
        project: Option<String>,
    },
    /// Generate agent configuration for AI coding assistants.
    #[cfg(feature = "ext-agent-config")]
    AgentConfig {
        /// Target platform (claude, agents-md, codex, cursor, copilot, pi).
        #[arg(default_value = "agents-md")]
        platform: String,
        /// Project name to embed in generated examples.
        #[arg(long)]
        project: Option<String>,
        /// Write to platform-conventional path within this directory.
        #[arg(long)]
        out: Option<PathBuf>,
        /// Path to a principles/conventions file to reference in generated instructions.
        #[arg(long)]
        principles_file: Option<String>,
        /// Generate skill files instead of instructions (Claude, Codex manual lane, or Pi).
        #[arg(long, conflicts_with = "plugin")]
        skills: bool,
        /// Write to the user-level config directory (e.g. ~/.claude/) instead of a project directory.
        /// Mutually exclusive with --out.
        #[arg(long, conflicts_with = "out")]
        user: bool,
        /// Generate a Claude Code plugin tree (manifest + skills/ + workflows/) instead of an
        /// instruction file or raw skills. Claude-only, and mutually exclusive with --skills.
        /// Requires --out (not --user — a plugin is installed into ~/.claude, not written there).
        #[arg(long, conflicts_with = "skills")]
        plugin: bool,
        /// Write only the model-specific agent definitions the plan repo's `[models]` policy
        /// needs, into `<out>/.claude/agents/` (Claude only; requires --out). For a
        /// plugin-channel install, which never runs --skills; re-run after changing `[models]`.
        #[arg(long, conflicts_with_all = ["skills", "plugin", "user"])]
        agents: bool,
    },
    /// Describe the rdm data model (entities and their fields).
    Describe {
        /// Entity name to describe (project, roadmap, phase, task). Omit to list all.
        entity: Option<String>,
    },
    /// Show a hierarchical tree of a project's roadmaps, phases, and tasks.
    #[cfg(feature = "ext-roadmaps")]
    Tree {
        /// Project to show the tree for.
        #[arg(long)]
        project: Option<String>,
        /// Show only active work: in-progress, needs-review, and reviewed
        /// phases and tasks (roadmaps with no active phase are left out).
        #[arg(long)]
        active: bool,
    },
    /// Search across roadmaps, phases, and tasks.
    #[cfg(feature = "ext-search")]
    Search {
        /// The search query (fuzzy matched against titles and body content).
        query: String,
        /// Filter by item type. Repeat, or give a comma-separated list
        /// (e.g. `--type roadmap,phase,task`), to search several types.
        #[arg(long = "type", value_delimiter = ',')]
        kinds: Vec<ItemKindArg>,
        /// Filter by status (e.g., done, in-progress, open).
        #[arg(long)]
        status: Option<String>,
        /// Filter by project.
        #[arg(long)]
        project: Option<String>,
        /// Filter by tag. Repeat to require multiple tags (AND).
        #[arg(long = "tag")]
        tags: Vec<String>,
        /// Maximum number of results to return.
        #[arg(long, default_value = "20")]
        limit: usize,
        /// Minimum score ratio (0.0–1.0). Results below this fraction of the top
        /// score are dropped. Default: 0.25. Use 0 to disable.
        #[arg(long, default_value = "0.25")]
        min_score_ratio: f64,
    },
    /// Show this session's uncommitted changes and sync status in the plan repo.
    #[cfg(feature = "git")]
    Status {
        /// Fetch from the default remote before checking sync status.
        #[arg(long)]
        fetch: bool,
        /// Show every uncommitted change in the plan repo, including other
        /// sessions' — not just this session's changeset.
        #[arg(long)]
        all: bool,
    },
    /// Commit this session's changeset to git.
    ///
    /// By default the commit contains only the paths this session wrote.
    /// Another session's uncommitted work is never swept in.
    #[cfg(feature = "git")]
    Commit {
        /// Commit message (auto-generated if omitted).
        #[arg(short, long)]
        message: Option<String>,
        /// Commit the whole working tree, including other sessions' changes.
        #[arg(long)]
        all: bool,
        /// Commit a specific changeset instead of this session's — the
        /// recovery path for an orphaned changeset (`rdm session list`).
        #[arg(long, value_name = "ID", conflicts_with = "all")]
        changeset: Option<String>,
    },
    /// Discard this session's uncommitted changes, restoring them to HEAD.
    ///
    /// Other sessions' uncommitted work — and their rows in the shared
    /// indexes — survive.
    #[cfg(feature = "git")]
    Discard {
        /// Confirm the destructive operation.
        #[arg(long)]
        force: bool,
        /// Discard the whole working tree, destroying every session's
        /// uncommitted work. Requires --force as well.
        #[arg(long)]
        all: bool,
    },
    /// List unresolved merge conflicts with rdm item context.
    #[cfg(feature = "git")]
    Conflicts,
    /// Mark a conflicted file as resolved and auto-complete the merge when all are resolved.
    #[cfg(feature = "git")]
    Resolve {
        /// Path of the file to mark as resolved.
        file: String,
    },
    /// Manage git remotes.
    #[cfg(feature = "git")]
    Remote {
        #[command(subcommand)]
        command: RemoteCommand,
    },
    /// Remove the post-merge/post-commit git hook shims an older rdm release installed.
    #[cfg(feature = "git")]
    Hook {
        #[command(subcommand)]
        command: HookCommand,
    },
    /// Manage git worktrees keyed to plan items in the project (code) repo.
    #[cfg(feature = "ext-worktrees")]
    Worktree {
        #[command(subcommand)]
        command: WorktreeCommand,
    },
    /// Resolve and run the project's configured verification command.
    #[cfg(feature = "git")]
    Verify {
        #[command(subcommand)]
        command: VerifyCommand,
    },
    /// Inspect this session's changeset identity and journal.
    Session {
        #[command(subcommand)]
        command: SessionCommand,
    },
    /// Author document reviews and inspect items awaiting implementation review.
    #[cfg(all(feature = "git", feature = "ext-reviews"))]
    #[command(
        after_help = "Command families:\n  Author document reviews:\n      start, comment, submit, list, show, update, delete, requests\n  Inspect items awaiting implementation review (the needs-review queue):\n      pending, restamp, blocked"
    )]
    Review {
        #[command(subcommand)]
        command: ReviewCommand,
    },
    /// Start the rdm REST API server.
    #[cfg(feature = "server")]
    Serve {
        /// Port to listen on.
        #[arg(long, default_value = "3000")]
        port: u16,
        /// Address to bind to.
        #[arg(long, default_value = "127.0.0.1")]
        bind: String,
        /// Quick-filter chip to render on list pages.
        ///
        /// Format: `Label:tag` (e.g. `Bugs:bug`). Repeat to add more.
        /// Overrides any `[server.quick_filters]` from `rdm.toml` and the
        /// `RDM_SERVER_QUICK_FILTERS` env var.
        #[arg(long = "quick-filter")]
        quick_filter: Vec<String>,
    },
    /// List roadmaps and their progress.
    #[cfg(feature = "ext-roadmaps")]
    List {
        /// Project to list roadmaps for.
        #[arg(long)]
        project: Option<String>,
        /// List all projects and roadmaps.
        #[arg(long)]
        all: bool,
        /// Filter by tag. Repeat to require multiple tags (AND).
        #[arg(long = "tag")]
        tags: Vec<String>,
    },
    /// Show the next actionable phase in a roadmap.
    #[cfg(feature = "ext-roadmaps")]
    Next {
        /// Roadmap to resolve the next actionable phase for.
        #[arg(long)]
        roadmap: String,
        /// Project the roadmap belongs to.
        #[arg(long)]
        project: Option<String>,
    },
    /// Show what rdm resolved for the current environment: plan repo root,
    /// project, default branch, default output format, and the running
    /// binary's version and path — the single call an editor or plugin
    /// integration needs to map its working directory to
    /// `{root, project, default_branch, default_format, version, binary}`.
    Info {
        /// Project to resolve (same precedence as every other command).
        #[arg(long)]
        project: Option<String>,
    },
    /// Resolve or inspect the model-tier sizing policy for dispatch steps.
    #[cfg(feature = "ext-models")]
    Model {
        #[command(subcommand)]
        command: ModelCommand,
    },
    /// Backlog grooming signals (stale tasks, duplicates, tag clusters, archivable roadmaps).
    #[cfg(feature = "ext-search")]
    Backlog {
        #[command(subcommand)]
        command: BacklogCommand,
    },
    /// Inspect tags in use across a project.
    Tag {
        #[command(subcommand)]
        command: TagCommand,
    },
    /// Migrate a whole plan repo's documents to the current file format.
    Migrate {
        #[command(subcommand)]
        command: MigrateCommand,
    },
    /// Validate `rdm:` links and inspect how one resolves.
    ///
    /// The editor-integration contract lives here: an editor extracts the
    /// `rdm:` URI under the cursor and calls `link resolve --format json` to
    /// get a jump target, while `link check` is the validation story agents
    /// run before finalizing (nonzero exit when anything is broken).
    Link {
        #[command(subcommand)]
        command: LinkCommand,
    },
    /// List documents and review comments that reference a plan item, a
    /// review, a run, a source-repo commit, or a source path.
    ///
    /// Source-side targets (a commit or a path) read the project's source
    /// checkout, so run them from inside it (or configure a local
    /// `source.repo`).
    Backlinks {
        /// The referenced item: `roadmap/<slug>`,
        /// `phase/<roadmap-slug>/<stem-or-number>`, `task/<slug>`,
        /// `plan/<slug>`, `review/<id>`, or `run/<id>` — or a source-repo
        /// commit as `rdm:src@<sha>`, abbreviated or full, or a source path as
        /// `rdm:src/<path>[@<rev>][#L<a>[-L<b>]]` (the `rdm:` prefix is
        /// optional). A path without `@<rev>` matches annotations at any
        /// revision.
        reference: String,
        /// Project the referenced item belongs to.
        #[arg(long)]
        project: Option<String>,
    },
    /// Report the tokens a Claude Code session, or one Workflow run in it,
    /// spent, per model and per token class, with a per-source breakdown.
    ///
    /// Reads the session transcripts under `$CLAUDE_CONFIG_DIR/projects`
    /// (default `~/.claude/projects`). Local and read-only: it needs no plan
    /// repo and never touches the network. Tokens only, no dollars. With no
    /// selector it reports the session named by `CLAUDE_CODE_SESSION_ID`.
    /// `--format json` prints the full report on stdout (warnings inside it);
    /// `table` and `markdown` print the human rendering.
    ///
    /// `rdm cost report --roadmap <slug>` instead joins the roadmap's run
    /// records to their sessions' spend by time window: tokens per roadmap
    /// and per phase. Unlike bare `rdm cost`, it reads the plan repo.
    #[cfg(feature = "ext-runs")]
    #[command(args_conflicts_with_subcommands = true)]
    Cost {
        #[command(subcommand)]
        command: Option<CostCommand>,
        /// The session uuid to report.
        #[arg(long, value_name = "UUID", conflicts_with = "workflow_run")]
        session: Option<String>,
        /// A Workflow run id (`wf_…`, the prefix optional): report only that
        /// run's agents.
        #[arg(long, value_name = "WF_ID")]
        workflow_run: Option<String>,
    },
}

#[cfg(feature = "ext-runs")]
#[derive(Subcommand)]
pub(crate) enum CostCommand {
    /// What a roadmap's recorded runs spent: roadmap totals, a per-phase
    /// breakdown (tokens by class, attempts, wall clock), run overhead,
    /// itemised unattributed spend and an excluded count.
    ///
    /// Joins every run record targeting the roadmap to its Claude Code
    /// session by time window. A source launched inside a unit's window
    /// counts toward that phase; main-session turns count by their own
    /// timestamps. A run whose session is gone is reported as missing, and
    /// the rest of the report still prints. Tokens only. `--format json`
    /// prints the full report on stdout (warnings inside it).
    Report {
        /// The roadmap to report.
        #[arg(long)]
        roadmap: String,
        /// Project the roadmap belongs to.
        #[arg(long)]
        project: Option<String>,
    },
}

#[derive(Subcommand)]
pub(crate) enum LinkCommand {
    /// Validate every `rdm:` link in a project (or one document).
    ///
    /// Reports dangling item links (a target that doesn't exist) and parse
    /// diagnostics (a malformed `rdm:` destination). Inside a source-repo
    /// checkout, also verifies each code link's path exists at its pinned
    /// revision, reported as a distinct "missing at rev" finding; outside a
    /// checkout, path verification is skipped and the report says so.
    /// Exits nonzero when anything is broken — CI-friendly.
    Check {
        /// Scope the check to one document: `roadmap/<slug>`,
        /// `phase/<roadmap-slug>/<stem-or-number>`, `task/<slug>`, or
        /// `plan/<slug>`. A
        /// roadmap scope checks only the roadmap's own body, not its
        /// phases. Omit to check the whole project.
        #[arg(long)]
        on: Option<String>,
        /// Project to check.
        #[arg(long)]
        project: Option<String>,
    },
    /// List one document's outgoing links, resolved.
    List {
        /// The document to list outgoing links for: `roadmap/<slug>`,
        /// `phase/<roadmap-slug>/<stem-or-number>`, `task/<slug>`, or
        /// `plan/<slug>`.
        #[arg(long)]
        on: String,
        /// Project the document belongs to.
        #[arg(long)]
        project: Option<String>,
    },
    /// Resolve a single `rdm:` URI given on the command line.
    ///
    /// A URI resolved this way has no containing document, so a code
    /// link's revision resolves only as far as an explicit `@rev` on the
    /// URI itself — it cannot fall back to a phase or task's stamped
    /// commit the way a link found inside a real document body can (see
    /// `link list`). A non-existent item reference resolves successfully
    /// with `exists: false`, never as an error; only a malformed URI is a
    /// CLI error.
    Resolve {
        /// The `rdm:` URI to resolve.
        uri: String,
        /// Project to resolve item references against.
        #[arg(long)]
        project: Option<String>,
    },
}

#[derive(Subcommand)]
pub(crate) enum MigrateCommand {
    /// Respell every bare reference in the plan repo as an `rdm:` link.
    ///
    /// Rewrites roadmap `phases` and `dependencies` (archived roadmaps
    /// included), plan `implements` and `supersedes`, and review
    /// `implements`, across every project, in one changeset. Only those
    /// entries change: key order, quoting, comments, unknown keys and
    /// bodies are kept byte for byte. Entries no link can spell, and entries
    /// already written as links, are left as they are, so a second run
    /// stages nothing. A bare entry that is anchored (or in an anchored
    /// list) or is an alias is left as written and listed, to respell by
    /// hand, since respelling it would change its aliases too. Respelling a
    /// roadmap raises `min_rdm_version` in `rdm.toml` like any roadmap
    /// write.
    Links {
        /// Report the documents that would change, staging nothing.
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Subcommand)]
pub(crate) enum TagCommand {
    /// List every tag in use with a count of items carrying it.
    ///
    /// Counts roadmaps and tasks (all statuses, including terminal ones);
    /// phases and archived roadmaps are not scanned. Tags are compared
    /// verbatim — `CLI` and `cli` are distinct tags. Performs zero writes.
    List {
        /// Project to list tags for.
        #[arg(long)]
        project: Option<String>,
    },
}

#[cfg(feature = "ext-search")]
#[derive(Subcommand)]
pub(crate) enum BacklogCommand {
    /// Print a read-only backlog grooming report.
    ///
    /// Surfaces stale tasks, likely-duplicate task clusters (via the existing
    /// fuzzy search matcher), thematic tag clusters, and archivable roadmaps.
    /// Performs zero writes.
    Report {
        /// Staleness threshold in days: a task is flagged once its `created`
        /// date is at least this many days in the past. Default: 60.
        #[arg(long, default_value_t = rdm_ext_search::backlog::DEFAULT_STALE_THRESHOLD_DAYS as u32)]
        older_than: u32,
        /// Restrict every section to items carrying this tag.
        #[arg(long)]
        tag: Option<String>,
        /// Project to report on.
        #[arg(long)]
        project: Option<String>,
    },
}

#[cfg(feature = "ext-models")]
#[derive(Subcommand)]
pub(crate) enum ModelCommand {
    /// Resolve a dispatch step (plus optional tier hint) to a concrete model id
    /// (text) or a `{step, host, preset, tier, model, effort, provider, agent}` profile
    /// (`--format json`; the escalating steps add `escalations`; `agent`, the agent
    /// definition to dispatch through, is claude-host only). An unset review-find-cross
    /// prints nothing (text) or null model/effort/provider and no agent (JSON).
    Resolve {
        /// Dispatch step: plan, implement, review-find, review-verify, review-consolidate, mechanical,
        /// the escalating plan-revise / implement-rework, or review-find-cross (the
        /// cross-provider finder; unset unless `[models.cross_find]` or a preset names a model).
        step: String,
        /// Caller tier hint (small, medium, large, frontier) overriding the step's configured/default tier.
        #[arg(long)]
        tier: Option<String>,
        /// The item's tier; review-verify only: raises the refuter to at least the
        /// implementer's tier for that item.
        #[arg(long)]
        item_tier: Option<String>,
        /// Host whose profile table to resolve against: claude (default) or codex.
        #[arg(long)]
        host: Option<String>,
        /// Model preset to resolve with; overrides RDM_MODEL_PRESET and the `[models] preset` key.
        #[arg(long)]
        preset: Option<String>,
        /// Resolve with no preset, ignoring RDM_MODEL_PRESET and the `[models] preset` key.
        #[arg(long, conflicts_with = "preset")]
        no_preset: bool,
        /// Escalating rounds before this one (plan-revise / implement-rework only).
        #[arg(long, default_value_t = 0)]
        prior_escalations: u32,
        /// This round follows a surviving blocking review finding (escalates one rung).
        #[arg(long)]
        blocking_finding: bool,
        /// This round follows a failed verification gate (escalates one rung; with
        /// --blocking-finding the round still counts once).
        #[arg(long)]
        verify_failed: bool,
    },
    /// Show the resolved model policy for a host: active preset, selectable presets, tier profiles, review and plan floors, escalation cap, and each step's no-hint profile.
    Show {
        /// Host whose profile table to show: claude (default) or codex.
        #[arg(long)]
        host: Option<String>,
        /// Model preset to show; overrides RDM_MODEL_PRESET and the `[models] preset` key.
        #[arg(long)]
        preset: Option<String>,
        /// Show the policy with no preset, ignoring RDM_MODEL_PRESET and the `[models] preset` key.
        #[arg(long, conflicts_with = "preset")]
        no_preset: bool,
    },
}

#[derive(Subcommand)]
pub(crate) enum ProjectCommand {
    /// Create a new project.
    Create {
        /// Project slug (used in directory names).
        name: String,
        /// Human-readable title.
        #[arg(long)]
        title: Option<String>,
    },
    /// Show project details.
    Show {
        /// Project slug.
        name: String,
    },
    /// Configure a project's source code repository.
    ///
    /// This is the only supported way to set `Project::source` — the
    /// repository `rdm:src/` links and `change/<ref>` reviews resolve
    /// against. Editing the plan repo by hand is not a substitute.
    Update {
        /// Project slug.
        name: String,
        /// Repository locator (a clone URL or a filesystem path).
        #[arg(long, conflicts_with = "clear_source")]
        source_repo: Option<String>,
        /// Branch `rdm:src/` links resolve against when no `@<rev>` is given.
        /// Requires a configured or simultaneously supplied `--source-repo`.
        #[arg(long, conflicts_with = "clear_source")]
        source_branch: Option<String>,
        /// Remove the configured source repository entirely.
        #[arg(long, conflicts_with_all = ["source_repo", "source_branch"])]
        clear_source: bool,
    },
    /// List all projects.
    List,
}

impl Command {
    /// Whether this is a `roadmap`/`phase`/`task`/`plan show --numbered`,
    /// whose output is always the numbered body and never JSON or a table.
    pub(crate) fn is_numbered_show(&self) -> bool {
        match self {
            #[cfg(feature = "ext-roadmaps")]
            Command::Roadmap {
                command: RoadmapCommand::Show { numbered, .. },
            }
            | Command::Phase {
                command: PhaseCommand::Show { numbered, .. },
            } => *numbered,
            #[cfg(feature = "ext-tasks")]
            Command::Task {
                command: TaskCommand::Show { numbered, .. },
            } => *numbered,
            #[cfg(feature = "ext-plans")]
            Command::Plan {
                command: PlanCommand::Show { numbered, .. },
            } => *numbered,
            _ => false,
        }
    }
}

#[cfg(feature = "ext-roadmaps")]
#[derive(Subcommand)]
pub(crate) enum RoadmapCommand {
    /// Create a new roadmap.
    Create {
        /// Roadmap slug.
        slug: String,
        /// Human-readable title.
        #[arg(long)]
        title: Option<String>,
        /// Project to create the roadmap in.
        #[arg(long)]
        project: Option<String>,
        /// Priority level.
        #[arg(long)]
        priority: Option<Priority>,
        /// Comma-separated tags.
        #[arg(long, value_delimiter = ',')]
        tags: Option<Vec<String>>,
        /// Body content for the roadmap. Accepts any text verbatim
        /// (backticks, em-dashes, other Unicode/punctuation included) and
        /// always takes precedence over stdin — stdin is never read once
        /// this is set.
        #[arg(long)]
        body: Option<String>,
        /// Suppress interactive editor for body content.
        #[arg(long)]
        no_edit: bool,
    },
    /// Show a roadmap and its phases.
    Show {
        /// Roadmap slug.
        slug: String,
        /// Project the roadmap belongs to.
        #[arg(long)]
        project: Option<String>,
        /// Suppress body content in output.
        #[arg(long)]
        no_body: bool,
        /// Read the body as it was at a specific git revision.
        #[arg(long)]
        at: Option<String>,
        /// Print only the body, each line prefixed with its 1-based number
        /// (`cat -n` style: the number right-aligned in 6 columns, a tab,
        /// then the line) — the numbering `review comment --line` anchors
        /// to. Composes with `--at`; refused with `--format json`/`table`.
        #[arg(long, conflicts_with = "no_body")]
        numbered: bool,
    },
    /// Update a roadmap's title, priority, tags, and/or body.
    Update {
        /// Roadmap slug.
        slug: String,
        /// Project the roadmap belongs to.
        #[arg(long)]
        project: Option<String>,
        /// New title (renames the roadmap in place; the slug is unchanged).
        #[arg(long)]
        title: Option<String>,
        /// New priority level.
        #[arg(long, conflicts_with = "clear_priority")]
        priority: Option<Priority>,
        /// Remove the priority from this roadmap.
        #[arg(long, conflicts_with = "priority")]
        clear_priority: bool,
        /// New comma-separated tags (replaces existing).
        #[arg(long, value_delimiter = ',')]
        tags: Option<Vec<String>>,
        /// Add tag(s) to the current list; others are kept. Repeatable and
        /// comma-separated.
        #[arg(long = "add-tag", value_delimiter = ',', conflicts_with = "tags")]
        add_tag: Vec<String>,
        /// Remove tag(s) from the current list; others are kept, and removing
        /// the last tag leaves none. Repeatable and comma-separated.
        #[arg(long = "remove-tag", value_delimiter = ',', conflicts_with = "tags")]
        remove_tag: Vec<String>,
        /// Body content for the roadmap. Accepts any text verbatim
        /// (backticks, em-dashes, other Unicode/punctuation included) and
        /// always takes precedence over stdin — stdin is never read once
        /// this is set.
        #[arg(long, conflicts_with = "clear_body")]
        body: Option<String>,
        /// Clear an existing body (replace it with an empty string).
        #[arg(long, conflicts_with = "body")]
        clear_body: bool,
        /// Suppress interactive editor for body content.
        #[arg(long)]
        no_edit: bool,
    },
    /// List all roadmaps in a project.
    List {
        /// Project to list roadmaps for.
        #[arg(long)]
        project: Option<String>,
        /// Show archived roadmaps instead of active ones.
        #[arg(long)]
        archived: bool,
        /// Sort order (alphabetical or priority).
        #[arg(long)]
        sort: Option<RoadmapSort>,
        /// Filter by priority level.
        #[arg(long)]
        priority: Option<Priority>,
        /// Filter by tag. Repeat to require multiple tags (AND).
        #[arg(long = "tag")]
        tags: Vec<String>,
    },
    /// Add a dependency on another roadmap.
    Depend {
        /// Roadmap slug that will depend on another.
        slug: String,
        /// The roadmap to depend on.
        #[arg(long)]
        on: String,
        /// Project the roadmaps belong to.
        #[arg(long)]
        project: Option<String>,
    },
    /// Remove a dependency on another roadmap.
    Undepend {
        /// Roadmap slug to remove a dependency from.
        slug: String,
        /// The dependency to remove.
        #[arg(long)]
        on: String,
        /// Project the roadmaps belong to.
        #[arg(long)]
        project: Option<String>,
    },
    /// Show the dependency graph for all roadmaps.
    Deps {
        /// Project to show dependencies for.
        #[arg(long)]
        project: Option<String>,
    },
    /// Delete a roadmap and all its phases.
    Delete {
        /// Roadmap slug to delete.
        slug: String,
        /// Project the roadmap belongs to.
        #[arg(long)]
        project: Option<String>,
        /// Confirm deletion (required).
        #[arg(long)]
        force: bool,
    },
    /// Split a roadmap by extracting phases into a new roadmap.
    ///
    /// Phases keep their file names; references to the phases that stay
    /// behind are unaffected, and an extracted phase is then named under the
    /// new roadmap.
    Split {
        /// Source roadmap slug.
        slug: String,
        /// Phase stems or numbers to extract.
        #[arg(long, required = true, num_args = 1..)]
        phases: Vec<String>,
        /// Slug for the new roadmap.
        #[arg(long)]
        into: String,
        /// Title for the new roadmap.
        #[arg(long)]
        title: String,
        /// Project the roadmap belongs to.
        #[arg(long)]
        project: Option<String>,
        /// Add a dependency from the new roadmap on the source.
        #[arg(long)]
        depends_on: bool,
    },
    /// Archive a completed roadmap.
    Archive {
        /// Roadmap slug to archive.
        slug: String,
        /// Project the roadmap belongs to.
        #[arg(long)]
        project: Option<String>,
        /// Archive even if some phases are not done.
        #[arg(long)]
        force: bool,
    },
    /// Restore an archived roadmap to active status.
    Unarchive {
        /// Roadmap slug to restore.
        slug: String,
        /// Project the roadmap belongs to.
        #[arg(long)]
        project: Option<String>,
    },
}

#[cfg(feature = "ext-roadmaps")]
#[derive(Subcommand)]
pub(crate) enum PhaseCommand {
    /// Create a new phase in a roadmap.
    Create {
        /// Phase slug; the phase's file is `<slug>.md` (`roadmap` and `phase-<n>-…` slugs are refused).
        slug: String,
        /// Human-readable title.
        #[arg(long)]
        title: Option<String>,
        /// Roadmap to add the phase to.
        #[arg(long)]
        roadmap: String,
        /// Project the roadmap belongs to.
        #[arg(long)]
        project: Option<String>,
        /// Explicit phase number (auto-assigned if omitted). A number a
        /// phase already holds inserts the new phase there, moving that
        /// phase and every later one up by one.
        #[arg(long)]
        number: Option<u32>,
        /// Comma-separated tags.
        #[arg(long, value_delimiter = ',')]
        tags: Option<Vec<String>>,
        /// Estimated difficulty (trivial, easy, moderate, hard).
        #[arg(long)]
        difficulty: Option<Difficulty>,
        /// Model tier that should run the phase (small, medium, large, frontier).
        #[arg(long)]
        model: Option<ModelTier>,
        /// Body content for the phase. Accepts any text verbatim
        /// (backticks, em-dashes, other Unicode/punctuation included) and
        /// always takes precedence over stdin — stdin is never read once
        /// this is set.
        #[arg(long)]
        body: Option<String>,
        /// Suppress interactive editor for body content.
        #[arg(long)]
        no_edit: bool,
    },
    /// List phases in a roadmap.
    List {
        /// Roadmap to list phases for.
        #[arg(long)]
        roadmap: String,
        /// Project the roadmap belongs to.
        #[arg(long)]
        project: Option<String>,
        /// Show only active work: in-progress, needs-review, and reviewed
        /// phases.
        #[arg(long)]
        active: bool,
    },
    /// Show a phase.
    Show {
        /// Phase stem or number (e.g. phase-1-core or 1).
        stem: String,
        /// Roadmap the phase belongs to.
        #[arg(long)]
        roadmap: String,
        /// Project the roadmap belongs to.
        #[arg(long)]
        project: Option<String>,
        /// Suppress body content in output.
        #[arg(long)]
        no_body: bool,
        /// Read the body as it was at a specific git revision.
        #[arg(long)]
        at: Option<String>,
        /// Print only the body, each line prefixed with its 1-based number
        /// (`cat -n` style: the number right-aligned in 6 columns, a tab,
        /// then the line) — the numbering `review comment --line` anchors
        /// to. Composes with `--at`; refused with `--format json`/`table`.
        #[arg(long, conflicts_with = "no_body")]
        numbered: bool,
    },
    /// List every committed revision of a phase, oldest first, with its
    /// status and difficulty at that revision (`--format json`: the full
    /// frontmatter and body of each).
    History {
        /// Phase stem or number (e.g. phase-1-core or 1).
        stem: String,
        /// Roadmap the phase belongs to.
        #[arg(long)]
        roadmap: String,
        /// Project the roadmap belongs to.
        #[arg(long)]
        project: Option<String>,
    },
    /// Update a phase's status, title, and/or body.
    Update {
        /// Phase stem or number (e.g. phase-1-core or 1).
        stem: String,
        /// Apply difficulty/body only if this full phase snapshot still matches
        /// and both difficulty and model remain unset. From phase show JSON.
        #[arg(long, requires = "difficulty", conflicts_with_all = ["status", "title", "tags", "add_tag", "remove_tag", "clear_difficulty", "model", "clear_model", "clear_body", "reason", "clear_reason", "commit", "start_commit"])]
        expected_estimate_snapshot: Option<String>,
        /// New status (omit to preserve existing).
        #[arg(long)]
        status: Option<PhaseStatus>,
        /// New title (renames the phase in place; the stem/number is unchanged).
        #[arg(long)]
        title: Option<String>,
        /// Roadmap the phase belongs to.
        #[arg(long)]
        roadmap: String,
        /// Project the roadmap belongs to.
        #[arg(long)]
        project: Option<String>,
        /// New comma-separated tags (replaces existing).
        #[arg(long, value_delimiter = ',')]
        tags: Option<Vec<String>>,
        /// Add tag(s) to the current list; others are kept. Repeatable and
        /// comma-separated.
        #[arg(long = "add-tag", value_delimiter = ',', conflicts_with = "tags")]
        add_tag: Vec<String>,
        /// Remove tag(s) from the current list; others are kept, and removing
        /// the last tag leaves none. Repeatable and comma-separated.
        #[arg(long = "remove-tag", value_delimiter = ',', conflicts_with = "tags")]
        remove_tag: Vec<String>,
        /// New estimated difficulty (trivial, easy, moderate, hard).
        #[arg(long, conflicts_with = "clear_difficulty")]
        difficulty: Option<Difficulty>,
        /// Remove the difficulty from this phase.
        #[arg(long, conflicts_with = "difficulty")]
        clear_difficulty: bool,
        /// New model tier (small, medium, large, frontier).
        #[arg(long, conflicts_with = "clear_model")]
        model: Option<ModelTier>,
        /// Remove the model tier from this phase.
        #[arg(long, conflicts_with = "model")]
        clear_model: bool,
        /// Body content for the phase. Accepts any text verbatim
        /// (backticks, em-dashes, other Unicode/punctuation included) and
        /// always takes precedence over stdin — stdin is never read once
        /// this is set.
        #[arg(long, conflicts_with = "clear_body")]
        body: Option<String>,
        /// Clear an existing body (replace it with an empty string).
        #[arg(long, conflicts_with = "body")]
        clear_body: bool,
        /// Escalation reason to record when parking the phase as blocked.
        #[arg(long, conflicts_with = "clear_reason")]
        reason: Option<String>,
        /// Remove the recorded blocked reason from this phase.
        #[arg(long, conflicts_with = "reason")]
        clear_reason: bool,
        /// Git commit SHA to associate with phase completion.
        #[arg(long)]
        commit: Option<String>,
        /// Operator bypass of the `reviewed` gate's record checks, with the
        /// reason recorded on the phase.
        ///
        /// Waives the approved-plan and approving-change-review preconditions
        /// only — a dirty worktree still refuses. Requires
        /// `--status reviewed`. Operator-only: it is for a human who has
        /// decided to waive the record checks, and no automated lane passes
        /// it.
        #[arg(long, value_name = "REASON")]
        override_gate: Option<String>,
        /// Records this phase's write-once `started_head` — the full commit
        /// SHA the roadmap worktree was at when this phase's own work began
        /// — so `rdm review source`'s default base reviews exactly this
        /// phase's commits rather than every earlier phase's too.
        ///
        /// Independent of `--status`: pass alone, or combined with any
        /// status transition. Refuses to overwrite an already-recorded
        /// value. The dispatch skill records this from its pinned head
        /// immediately before the phase's first implementer dispatch.
        #[arg(long, value_name = "SHA")]
        start_commit: Option<String>,
        #[command(flatten)]
        source: Box<ReviewSourceArgs>,
        /// Suppress interactive editor for body content.
        #[arg(long)]
        no_edit: bool,
    },
    /// Remove a phase from a roadmap.
    Remove {
        /// Phase stem or number (e.g. phase-1-core or 1).
        stem: String,
        /// Roadmap the phase belongs to.
        #[arg(long)]
        roadmap: String,
        /// Project the roadmap belongs to.
        #[arg(long)]
        project: Option<String>,
    },
    /// Reorder a roadmap's phases, numbering them 1..=N: move one phase
    /// with `<stem> --to <n>`, or set the whole order with `--order`.
    ///
    /// Only each phase's `phase:` field and the roadmap's `phases` list
    /// change; no file is renamed, so every link and review target keeps
    /// naming the same phase.
    Renumber {
        /// Phase stem or number to move (with --to).
        #[arg(
            required_unless_present = "order",
            conflicts_with = "order",
            requires = "to"
        )]
        stem: Option<String>,
        /// New 1-based position for the phase.
        #[arg(long, requires = "stem")]
        to: Option<u32>,
        /// The whole order: every phase of the roadmap exactly once (stems
        /// or numbers, space- or comma-separated).
        #[arg(long, num_args = 1.., value_delimiter = ',')]
        order: Option<Vec<String>>,
        /// Roadmap whose phases to reorder.
        #[arg(long)]
        roadmap: String,
        /// Project the roadmap belongs to.
        #[arg(long)]
        project: Option<String>,
    },
    /// Split a phase: add a new phase right after it (or before it, with
    /// `--before`) from the bodies you give, and number the roadmap's
    /// phases 1..=N.
    ///
    /// rdm never decides where to cut the prose: `--body` is the new
    /// phase's body and `--source-body`, if given, replaces the source's.
    /// No file is renamed; reviews and links of the source stay on it. A
    /// `done` or `wont-fix` phase cannot be split.
    Split {
        /// Stem or number of the phase to split.
        stem: String,
        /// The new phase's slug; its file is `<slug>.md` (refused as
        /// `phase create` refuses it).
        #[arg(long)]
        slug: String,
        /// The new phase's title.
        #[arg(long)]
        title: String,
        /// The new phase's body. Accepts any text verbatim (backticks,
        /// em-dashes, other Unicode/punctuation included) and always takes
        /// precedence over stdin — stdin is never read once this is set.
        #[arg(long)]
        body: Option<String>,
        /// A new body for the source phase (kept as it is when omitted).
        #[arg(long)]
        source_body: Option<String>,
        /// Insert the new phase ahead of the source instead of after it.
        #[arg(long)]
        before: bool,
        /// Roadmap the phase belongs to.
        #[arg(long)]
        roadmap: String,
        /// Project the roadmap belongs to.
        #[arg(long)]
        project: Option<String>,
        /// Suppress interactive editor for body content.
        #[arg(long)]
        no_edit: bool,
    },
}

#[cfg(feature = "ext-plans")]
#[derive(Subcommand)]
pub(crate) enum PlanCommand {
    /// Create a new implementation plan.
    Create {
        /// Plan slug.
        slug: String,
        /// Human-readable title.
        #[arg(long)]
        title: Option<String>,
        /// The phase or task this plan implements:
        /// `phase/<roadmap>/<stem-or-number>` or `task/<slug>`.
        #[arg(long)]
        implements: String,
        /// An earlier plan this one replaces (`plan/<slug>`). Creating this
        /// plan marks the named one `superseded`.
        #[arg(long)]
        supersedes: Option<String>,
        /// Project to create the plan in.
        #[arg(long)]
        project: Option<String>,
        /// Body content for the plan. Accepts any text verbatim (backticks,
        /// em-dashes, other Unicode/punctuation included) and always takes
        /// precedence over stdin — stdin is never read once this is set.
        #[arg(long)]
        body: Option<String>,
        /// Suppress interactive editor for body content.
        #[arg(long)]
        no_edit: bool,
    },
    /// Show a plan, with the reviews targeting it.
    Show {
        /// Plan slug.
        slug: String,
        /// Project the plan belongs to.
        #[arg(long)]
        project: Option<String>,
        /// Suppress body content in output.
        #[arg(long)]
        no_body: bool,
        /// Read the body as it was at a specific git revision.
        #[arg(long)]
        at: Option<String>,
        /// Print only the body, each line prefixed with its 1-based number
        /// (`cat -n` style: the number right-aligned in 6 columns, a tab,
        /// then the line) — the numbering `review comment --line` anchors
        /// to. Composes with `--at`; refused with `--format json`/`table`.
        #[arg(long, conflicts_with = "no_body")]
        numbered: bool,
    },
    /// List plans.
    List {
        /// Project to list plans for.
        #[arg(long)]
        project: Option<String>,
        /// Only plans implementing this phase or task
        /// (`phase/<roadmap>/<stem-or-number>` or `task/<slug>`).
        #[arg(long)]
        implements: Option<String>,
        /// Filter by status (draft, approved, changes-requested, superseded).
        #[arg(long)]
        status: Option<PlanStatus>,
    },
    /// Update a plan's title and/or body.
    ///
    /// A plan's status is derived from reviews (`rdm review submit --verdict`)
    /// and from a later plan's `--supersedes`, so there is no `--status` flag.
    Update {
        /// Plan slug.
        slug: String,
        /// Project the plan belongs to.
        #[arg(long)]
        project: Option<String>,
        /// New title (renames the plan in place; the slug is unchanged).
        #[arg(long)]
        title: Option<String>,
        /// Body content for the plan. Accepts any text verbatim and always
        /// takes precedence over stdin — `update` never reads stdin at all.
        #[arg(long, conflicts_with = "clear_body")]
        body: Option<String>,
        /// Clear an existing body (replace it with an empty string).
        #[arg(long, conflicts_with = "body")]
        clear_body: bool,
        /// Suppress interactive editor for body content.
        #[arg(long)]
        no_edit: bool,
    },
    /// Delete a plan.
    Delete {
        /// Plan slug to delete.
        slug: String,
        /// Project the plan belongs to.
        #[arg(long)]
        project: Option<String>,
        /// Confirm deletion (required).
        #[arg(long)]
        force: bool,
    },
}

#[cfg(feature = "ext-runs")]
#[derive(Subcommand)]
pub(crate) enum RunCommand {
    /// Record a new open run and print its id.
    ///
    /// The human output is the bare id on its own line, so
    /// `id=$(rdm run record ...)` captures it. The session uuid is
    /// `--session-uuid` if given, else the raw `CLAUDE_CODE_SESSION_ID`,
    /// else none (the run then cannot be joined to spend).
    #[command(group(
        clap::ArgGroup::new("target")
            .required(true)
            .args(["roadmap", "task"])
    ))]
    Record {
        /// Which lane driver is opening the run: `autopilot` or
        /// `dispatch-phase`.
        #[arg(long)]
        driver: RunDriver,
        /// The roadmap the run drives.
        #[arg(long)]
        roadmap: Option<String>,
        /// The task the run drives.
        #[arg(long)]
        task: Option<String>,
        /// The Claude Code session uuid to record (overrides
        /// `CLAUDE_CODE_SESSION_ID`).
        #[arg(long, value_name = "UUID")]
        session_uuid: Option<String>,
        /// Free-form invocation arguments of the driver.
        #[arg(long, value_name = "TEXT", allow_hyphen_values = true)]
        args: Option<String>,
        /// Project the run belongs to.
        #[arg(long)]
        project: Option<String>,
    },
    /// Start a unit entry on an open run.
    ///
    /// Refused while another unit of the run is still open. A second start
    /// of the same unit records the next attempt.
    UnitStart {
        /// Run id.
        id: String,
        /// Phase stem or number on a roadmap run; the task slug on a task
        /// run.
        #[arg(long)]
        unit: String,
        /// Project the run belongs to.
        #[arg(long)]
        project: Option<String>,
    },
    /// End the run's open unit entry with an outcome.
    UnitEnd {
        /// Run id.
        id: String,
        /// The unit's outcome (free-form, e.g. reviewed, rework, escalated).
        #[arg(long)]
        outcome: String,
        /// Project the run belongs to.
        #[arg(long)]
        project: Option<String>,
    },
    /// Record the profile a round of the run's open unit ran on.
    ///
    /// Round 0 is the unit's initial resolution of a step; higher rounds are
    /// its revise/rework rounds. The entry is plain data — rdm does not
    /// compare rounds.
    Round {
        /// Run id.
        id: String,
        /// The dispatch step the round resolved, as `rdm model resolve`
        /// accepts it (e.g. implement, implement-rework).
        #[arg(long)]
        step: String,
        /// The model id rdm requested for the round (as `rdm model resolve`
        /// reported it — never the transcript's model).
        #[arg(long)]
        model: String,
        /// The reasoning effort the round requested (low, medium, high,
        /// xhigh, max).
        #[arg(long)]
        effort: String,
        /// The round number: 0 for the initial resolution, higher for
        /// revise/rework rounds.
        #[arg(long)]
        round: u32,
        /// The provider the round was routed to, when known.
        #[arg(long)]
        provider: Option<String>,
        /// Project the run belongs to.
        #[arg(long)]
        project: Option<String>,
    },
    /// Close an open run with a stop reason.
    Close {
        /// Run id.
        id: String,
        /// Why the run stopped.
        #[arg(long, allow_hyphen_values = true)]
        stop_reason: String,
        /// Terminal status: `closed` (default) or `abandoned` for an
        /// interrupted run.
        #[arg(long, default_value = "closed")]
        status: RunEndArg,
        /// Project the run belongs to.
        #[arg(long)]
        project: Option<String>,
    },
    /// List runs, oldest first.
    List {
        /// Only runs driving this roadmap.
        #[arg(long)]
        roadmap: Option<String>,
        /// Only runs driving this task.
        #[arg(long)]
        task: Option<String>,
        /// Project to list runs for.
        #[arg(long)]
        project: Option<String>,
    },
    /// Show a run and its unit entries.
    Show {
        /// Run id.
        id: String,
        /// Project the run belongs to.
        #[arg(long)]
        project: Option<String>,
    },
}

/// Terminal statuses accepted by `rdm run close --status`; `open` is
/// deliberately unrepresentable.
#[cfg(feature = "ext-runs")]
#[derive(Debug, Clone, Copy, ValueEnum)]
pub(crate) enum RunEndArg {
    /// The driver finished.
    Closed,
    /// The driver was interrupted.
    Abandoned,
}

#[cfg(feature = "ext-runs")]
impl From<RunEndArg> for rdm_ext_runs::ops::RunEnd {
    fn from(arg: RunEndArg) -> Self {
        match arg {
            RunEndArg::Closed => Self::Closed,
            RunEndArg::Abandoned => Self::Abandoned,
        }
    }
}

#[cfg(feature = "ext-tasks")]
#[derive(Subcommand)]
pub(crate) enum TaskCommand {
    /// Create a new task.
    Create {
        /// Task slug.
        slug: String,
        /// Human-readable title.
        #[arg(long)]
        title: Option<String>,
        /// Project to create the task in.
        #[arg(long)]
        project: Option<String>,
        /// Priority level.
        #[arg(long, default_value = "medium")]
        priority: Priority,
        /// Comma-separated tags.
        #[arg(long, value_delimiter = ',')]
        tags: Option<Vec<String>>,
        /// Body content for the task. Accepts any text verbatim (backticks,
        /// em-dashes, other Unicode/punctuation included) and always takes
        /// precedence over stdin — stdin is never read once this is set.
        #[arg(long)]
        body: Option<String>,
        /// Suppress interactive editor for body content.
        #[arg(long)]
        no_edit: bool,
        /// Deprecated: no longer has any effect — creation never stamps a
        /// tag, so there is nothing to skip.
        #[arg(long)]
        no_plan_review: bool,
    },
    /// Show a task.
    Show {
        /// Task slug.
        slug: String,
        /// Project the task belongs to.
        #[arg(long)]
        project: Option<String>,
        /// Suppress body content in output.
        #[arg(long)]
        no_body: bool,
        /// Read the body as it was at a specific git revision.
        #[arg(long)]
        at: Option<String>,
        /// Print only the body, each line prefixed with its 1-based number
        /// (`cat -n` style: the number right-aligned in 6 columns, a tab,
        /// then the line) — the numbering `review comment --line` anchors
        /// to. Composes with `--at`; refused with `--format json`/`table`.
        #[arg(long, conflicts_with = "no_body")]
        numbered: bool,
    },
    /// List every committed revision of a task, oldest first, with its
    /// status at that revision (`--format json`: the full frontmatter and
    /// body of each).
    History {
        /// Task slug.
        slug: String,
        /// Project the task belongs to.
        #[arg(long)]
        project: Option<String>,
    },
    /// Update a task.
    Update {
        /// Task slug.
        slug: String,
        /// Project the task belongs to.
        #[arg(long)]
        project: Option<String>,
        /// New title (renames the task in place; the slug is unchanged).
        #[arg(long)]
        title: Option<String>,
        /// New status.
        #[arg(long)]
        status: Option<TaskStatus>,
        /// New priority.
        #[arg(long)]
        priority: Option<Priority>,
        /// New comma-separated tags (replaces existing).
        #[arg(long, value_delimiter = ',')]
        tags: Option<Vec<String>>,
        /// Add tag(s) to the current list; others are kept. Repeatable and
        /// comma-separated.
        #[arg(long = "add-tag", value_delimiter = ',', conflicts_with = "tags")]
        add_tag: Vec<String>,
        /// Remove tag(s) from the current list; others are kept, and removing
        /// the last tag leaves none. Repeatable and comma-separated.
        #[arg(long = "remove-tag", value_delimiter = ',', conflicts_with = "tags")]
        remove_tag: Vec<String>,
        /// Body content for the task. Accepts any text verbatim (backticks,
        /// em-dashes, other Unicode/punctuation included) and always takes
        /// precedence over stdin — stdin is never read once this is set.
        #[arg(long, conflicts_with = "clear_body")]
        body: Option<String>,
        /// Clear an existing body (replace it with an empty string).
        #[arg(long, conflicts_with = "body")]
        clear_body: bool,
        /// Git commit SHA to associate with this task.
        #[arg(long)]
        commit: Option<String>,
        /// Reason to record when parking this task blocked or closing/retiring it
        /// (e.g. why it is blocked, or why it was marked wont-fix). Preserved
        /// across later status changes.
        #[arg(long, conflicts_with = "clear_reason")]
        reason: Option<String>,
        /// Remove the recorded close reason from this task.
        #[arg(long, conflicts_with = "reason")]
        clear_reason: bool,
        /// Operator bypass of the `reviewed` gate's record checks, with the
        /// reason recorded on the task.
        ///
        /// Waives the approved-plan and approving-change-review preconditions
        /// only — a dirty worktree still refuses. Requires
        /// `--status reviewed`. Operator-only: it is for a human who has
        /// decided to waive the record checks, and no automated lane passes
        /// it.
        #[arg(long, value_name = "REASON")]
        override_gate: Option<String>,
        /// Records this task's write-once `started_head` — the full commit
        /// SHA the task's worktree was at when the task's own work began —
        /// so `rdm review source`'s default base reviews exactly this
        /// task's commits.
        ///
        /// Independent of `--status`: pass alone, or combined with any
        /// status transition. Refuses to overwrite an already-recorded
        /// value. The dispatch skill records this from its pinned head
        /// immediately before the task's first implementer dispatch.
        #[arg(long, value_name = "SHA")]
        start_commit: Option<String>,
        #[command(flatten)]
        source: Box<ReviewSourceArgs>,
        /// Suppress interactive editor for body content.
        #[arg(long)]
        no_edit: bool,
    },
    /// Merge one or more duplicate tasks into a survivor.
    ///
    /// Unions the sources' tags into the survivor, appends each source body to
    /// the survivor under a `## Merged from task <slug>` heading, and closes
    /// every source `wont-fix` with a `superseded by task/<survivor>` pointer.
    /// Idempotent: re-running the same merge is a no-op.
    Merge {
        /// Survivor task slug (the task that absorbs the sources).
        survivor: String,
        /// Source task slug(s) to fold into the survivor (repeatable,
        /// comma-separated).
        #[arg(long = "from", value_delimiter = ',', required = true, num_args = 1..)]
        from: Vec<String>,
        /// Project the tasks belong to.
        #[arg(long)]
        project: Option<String>,
        /// Suppress interactive editor for body content.
        #[arg(long)]
        no_edit: bool,
    },
    /// List tasks.
    List {
        /// Project to list tasks for.
        #[arg(long)]
        project: Option<String>,
        /// Filter by status (open, in-progress, needs-review, reviewed, done, blocked, wont-fix, or all).
        #[arg(long)]
        status: Option<TaskStatusFilter>,
        /// Show only active work: in-progress, needs-review, and reviewed
        /// tasks.
        #[arg(long, conflicts_with = "status")]
        active: bool,
        /// Filter by priority.
        #[arg(long)]
        priority: Option<Priority>,
        /// Filter by tag. Repeat to require multiple tags (AND).
        #[arg(long = "tag")]
        tags: Vec<String>,
    },
}

#[derive(Subcommand)]
pub(crate) enum OpCommand {
    /// List the registered operations, and any extension refused at
    /// registration (on stderr; under `--format json`, as `refused`).
    List,
    /// Call one operation and print its JSON output.
    Call {
        /// Operation name, `<group>.<verb>` (e.g. `task.list`).
        name: String,
        /// The operation's input, a JSON object.
        #[arg(long, default_value = "{}")]
        input: String,
        /// A call-context entry, `<namespace>.<name>=VALUE`; repeatable.
        /// VALUE is JSON when it parses as JSON, a string otherwise.
        #[arg(long = "context", value_name = "KEY=VALUE")]
        context: Vec<String>,
    },
}

#[derive(Subcommand)]
pub(crate) enum ExtCommand {
    /// List the trusted executable extensions and the plan repo's required
    /// ones. Starts nothing.
    List,
    /// Trust the executable at --path as extension NAME, recording its
    /// absolute path, as given, in the global config. It then runs with your
    /// authority: as you, with your environment, files and credentials.
    Trust {
        /// The extension's name, as its manifest gives it.
        name: String,
        /// The executable. A relative path is made absolute against the
        /// working directory, never looked up on PATH; symlinks are not
        /// resolved, so whatever is at the path when rdm runs is trusted.
        #[arg(long)]
        path: PathBuf,
    },
    /// Stop trusting extension NAME.
    Untrust {
        /// The extension's name.
        name: String,
    },
    /// Start every trusted extension and report its manifest or why it
    /// failed, then the state of each extension the plan repo requires.
    /// Exits nonzero when anything failed.
    Doctor,
}

#[cfg(feature = "git")]
#[derive(Subcommand)]
pub(crate) enum RemoteCommand {
    /// Add a new remote.
    Add {
        /// Remote name (e.g., "origin").
        name: String,
        /// Remote URL.
        url: String,
    },
    /// Remove a remote.
    Remove {
        /// Remote name to remove.
        name: String,
    },
    /// List all remotes.
    List,
    /// Fetch from a remote.
    Fetch {
        /// Remote name (defaults to the configured default remote).
        name: Option<String>,
    },
    /// Push local commits to a remote.
    Push {
        /// Remote name (defaults to the configured default remote).
        name: Option<String>,
        /// Force push (overwrite remote history).
        #[arg(long)]
        force: bool,
    },
    /// Pull (fetch + fast-forward merge) from a remote.
    Pull {
        /// Remote name (defaults to the configured default remote).
        name: Option<String>,
    },
}

#[cfg(feature = "git")]
#[derive(Subcommand)]
pub(crate) enum BootstrapSubcommand {
    /// Diagnose a sandbox's readiness to bootstrap a plan repo.
    ///
    /// Checks whether the `rdm` binary is on `PATH`, whether a plan-repo
    /// root is configured, whether a plan-repo URL and access token are
    /// available, and — for GitHub HTTPS URLs — whether the token has the
    /// required scopes. Does not clone.
    Doctor {
        /// Plan-repo URL (falls back to `RDM_PLAN_REPO`).
        #[arg(long, env = "RDM_PLAN_REPO", hide_env_values = true)]
        plan_repo: Option<String>,
        /// Access token (falls back to `RDM_PLAN_REPO_TOKEN`).
        #[arg(long, env = "RDM_PLAN_REPO_TOKEN", hide_env_values = true)]
        token: Option<String>,
    },
}

#[cfg(feature = "git")]
#[derive(Subcommand)]
pub(crate) enum HookCommand {
    /// Remove the post-merge and post-commit hook shims an older rdm wrote;
    /// hooks rdm did not write are left untouched.
    Uninstall,
}

#[derive(clap::Args, Debug, Clone, Default)]
pub(crate) struct ReviewSourceArgs {
    /// Existing registered source checkout (task bindings also require --base).
    #[arg(long)]
    pub source: Option<String>,
    /// Explicit committed review base.
    #[arg(long)]
    pub base: Option<String>,
    /// Full expected source HEAD; refuse a moved checkout.
    ///
    /// The one exception is `rdm review source --no-code`, which reports a
    /// moved head as `headMovedFrom` and exits 0. Every other use refuses,
    /// including a `phase update` / `task update` passed `--no-code`.
    #[arg(long)]
    pub expected_head: Option<String>,
    /// Expected source branch.
    #[arg(long)]
    pub expected_branch: Option<String>,
    /// Declare an intentional review with no committed code diff.
    ///
    /// On `rdm review source` it also turns a HEAD that differs from
    /// `--expected-head` into a `headMovedFrom` field on the report instead
    /// of a refusal; a status write still refuses a moved head.
    #[arg(long)]
    pub no_code: bool,
}

#[cfg(all(feature = "git", feature = "ext-reviews"))]
#[derive(Subcommand)]
pub(crate) enum ReviewCommand {
    /// Resolve a committed source range without creating or changing worktrees.
    #[cfg(feature = "ext-worktrees")]
    Source {
        /// Intended phase/<roadmap>/<stem> or task/<slug>.
        #[arg(long)]
        on: String,
        #[command(flatten)]
        source: ReviewSourceArgs,
        #[arg(long)]
        project: Option<String>,
    },
    /// List items in `needs-review` that are in scope for the current
    /// source-repo checkout.
    ///
    /// Scope is decided by *branch identity* first: an item is in scope when its
    /// stamped `review_branch` equals the current checkout's branch (keeping
    /// roadmaps exactly isolated). When the item carries no branch stamp
    /// (legacy / pre-stamp) or the current checkout has no resolvable branch
    /// (detached HEAD, a non-repo cwd, or git unavailable), it falls back to SHA
    /// reachability — keeping items whose stamped `review_sha` is reachable from
    /// HEAD, and failing open on any git error so work is never silently hidden.
    /// This is the shared source of truth for the review Stop hook and the
    /// `rdm-review` skill.
    Pending {
        /// Project to inspect.
        #[arg(long)]
        project: Option<String>,
    },
    /// Refresh `review_sha`/`review_branch` on every in-scope `needs-review`
    /// item to the current source-repo HEAD and branch.
    ///
    /// Run this after amending or rebasing a commit while an item is still
    /// `needs-review`: the original stamp would otherwise point at a now-dangling
    /// commit and the item could silently drop out of [`Pending`](Self::Pending)
    /// scope (via the SHA-reachability fallback). Scope matches `review pending`
    /// exactly, so it only ever touches items this checkout already owns. It is
    /// idempotent — items already stamped at the current HEAD/branch are left
    /// untouched (no plan-repo write). The review Stop hook calls this
    /// automatically before checking scope, so it normally runs transparently.
    Restamp {
        /// Project to inspect.
        #[arg(long)]
        project: Option<String>,
    },
    /// List phases parked as `blocked` — the escalation queue awaiting a
    /// human decision — with their recorded reasons.
    ///
    /// A blocked phase is one a dispatched run could not resolve on its own: an
    /// ambiguous acceptance criterion, an architectural decision with no clear
    /// default, an exhausted retry budget, or a hard external dependency. This
    /// surfaces them all in one place so they can be answered in a batch.
    Blocked {
        /// Project to inspect.
        #[arg(long)]
        project: Option<String>,
    },
    /// Start a new draft review of a roadmap, phase, task, plan, or code
    /// change.
    ///
    /// Stamps the plan-repo HEAD as the review's `created_commit`, so quote
    /// anchors added later are derived against the version of the target the
    /// reviewer is looking at.
    ///
    /// With `--on change/<sha>` (or `--on change/HEAD` from inside a source
    /// checkout) the review targets the *code* instead: the revision is
    /// rev-parsed to a full SHA and pinned, and its base is recorded
    /// (`--base`, else the merge-base with the project's default branch).
    /// With `--follows <review-id>` the change review is a follow-up of an
    /// earlier one and covers only the commits since that review's head.
    Start {
        /// The item under review: `roadmap/<slug>`,
        /// `phase/<roadmap-slug>/<stem-or-number>`, `task/<slug>`,
        /// `plan/<slug>`, or `change/<sha-or-rev>` (including
        /// `change/HEAD`).
        #[arg(long)]
        on: String,
        /// For a `change/` review: the revision the change is diffed
        /// against. Defaults to the merge-base of the head with the
        /// project's default branch.
        #[arg(long)]
        base: Option<String>,
        /// For a `change/` review: the implementation plan this change
        /// implements (`rdm:plan/<slug>` or `plan/<slug>`). When omitted
        /// inside a recognized worktree, inferred from the item's single
        /// `approved` plan.
        #[arg(long)]
        implements: Option<String>,
        /// For a `change/` review: the id of the earlier change review this
        /// one follows. The new review covers the commits from that
        /// review's head to `<head>`, so its base is that head (`--base`
        /// cannot be combined with it) and it implements the same plan.
        /// Refused when that head is not an ancestor of `<head>`.
        #[arg(long, value_name = "REVIEW_ID", conflicts_with = "base")]
        follows: Option<String>,
        /// Review author (defaults to $RDM_REVIEW_AUTHOR, then $USER).
        #[arg(long)]
        author: Option<String>,
        /// Project the target belongs to.
        #[arg(long)]
        project: Option<String>,
        /// Initial summary body for the review.
        #[arg(long, allow_hyphen_values = true)]
        body: Option<String>,
        /// Suppress interactive editor for body content.
        #[arg(long)]
        no_edit: bool,
    },
    /// Append a comment to a draft review.
    ///
    /// With `--quote`, the quoted text is located in the comment's document
    /// as of the review's `created_commit` and a text-quote anchor
    /// (quote + ~32 chars of surrounding context) is derived automatically.
    /// Without `--quote`, the comment applies to the whole document.
    /// A quote that occurs more than once needs `--occurrence <n>` or
    /// `--near-line <line>` (the occurrence starting nearest that line).
    ///
    /// On a `change/` review, `--quote` additionally requires `--path`: the
    /// quote is located in that file's content at the reviewed head and
    /// must fall inside a hunk the change touches.
    ///
    /// With `--line <start>[-<end>]` (instead of `--quote`), the comment is
    /// anchored to those 1-based body lines of the comment's document as of
    /// the review's `created_commit`, and rdm captures their text as the
    /// anchor's snippet. Copy line numbers from `show --numbered --at
    /// <created_commit>`. Not valid on a `change/` review.
    ///
    /// A comment without `--quote` or `--line` records why it has no anchor: pass
    /// `--anchor-state` (and, on a change review, `--intended-path`) to record
    /// a reason, or omit both for a deliberate whole-document comment. With
    /// `--on-anchor-failure whole-document`, a refused anchor is stored
    /// whole-document with core's reason instead of failing, and stdout is
    /// one JSON line describing what was stored.
    ///
    /// On a `change/` review, `--document <ref>` records that the comment is
    /// about a plan-repo document — the reviewed item or its implementation
    /// plan — rather than a source file. It is a whole-document comment on
    /// that document, not a lost anchor.
    #[command(group(
        clap::ArgGroup::new("anchor_request")
            .multiple(false)
            .args(["quote", "line"])
    ))]
    Comment {
        /// Id of the draft review to comment on.
        review_id: String,
        /// Exact text in the target's body the comment is anchored to.
        #[arg(long, allow_hyphen_values = true)]
        quote: Option<String>,
        /// On a `change/` review: the source-repo-relative path of the file
        /// the quote lives in. A path containing `@` or `#` is refused —
        /// the `rdm:src/<path>@<rev>#L<n>` permalink grammar reserves both,
        /// so the derived link would not resolve back to the file.
        #[arg(long, requires = "quote")]
        path: Option<String>,
        /// Which occurrence of `--quote` to anchor to (1-based), when the
        /// quoted text appears more than once. Occurrences are counted
        /// without overlap (the quote "aa" occurs twice in "aaaa", not
        /// three times).
        #[arg(long, requires = "quote")]
        occurrence: Option<usize>,
        /// When `--quote` occurs more than once, anchor to the occurrence
        /// whose first line is nearest this 1-based line (the earlier one on
        /// a tie): a line of the document as numbered by `show --numbered`
        /// at the review's `created_commit`, or on a `change/` review a line
        /// of `--path` at the reviewed head. A quote that occurs once anchors
        /// as without it. Mutually exclusive with `--occurrence`.
        #[arg(
            long,
            value_name = "LINE",
            requires = "quote",
            conflicts_with = "occurrence"
        )]
        near_line: Option<u32>,
        /// Anchor to a range of 1-based body lines, `N` or `N-M`, as
        /// numbered by `show --numbered` at the review's `created_commit`
        /// (not valid on a `change/` review). Mutually exclusive with
        /// `--quote`.
        #[arg(
            long,
            value_name = "START[-END]",
            conflicts_with_all = ["quote", "anchor_state", "intended_path"]
        )]
        line: Option<rdm_ext_reviews::anchor::LineRange>,
        /// Scope the comment to one of the roadmap's phases
        /// (`phase/<stem-or-number>`). Only valid on roadmap reviews.
        #[arg(long)]
        doc: Option<String>,
        /// Why this anchorless comment has no anchor (e.g. `outside-hunk`,
        /// `path-missing`). Omitted, a comment without `--quote` is recorded
        /// as `whole-document`. An unknown value is rejected with the list
        /// of accepted ones.
        #[arg(long, value_name = "STATE", conflicts_with = "quote")]
        anchor_state: Option<AnchorState>,
        /// On a `change/` review: the source-repo-relative file an
        /// anchorless comment is about. For a comment without `--quote`;
        /// `--on-anchor-failure whole-document` records the requested
        /// `--path` itself.
        #[arg(long, value_name = "PATH", conflicts_with = "quote")]
        intended_path: Option<String>,
        /// On a `change/` review: the plan-repo document this comment is
        /// about (`phase/<roadmap>/<stem-or-number>`, `task/<slug>`,
        /// `plan/<slug>` or `roadmap/<slug>`), for a finding about a plan-repo
        /// document rather than a source file.
        #[arg(
            long,
            value_name = "REF",
            conflicts_with_all = ["quote", "path", "line", "intended_path", "on_anchor_failure"]
        )]
        document: Option<String>,
        /// What to do when the requested anchor is refused: `refuse` (the
        /// default) fails the command; `whole-document` stores the comment
        /// without an anchor, recording core's reason (and the requested
        /// `--path` as its intended path), exits 0, prints one JSON line on
        /// stdout, and reports the refusal on stderr.
        #[arg(
            long,
            value_name = "MODE",
            requires = "anchor_request",
            conflicts_with = "anchor_state"
        )]
        on_anchor_failure: Option<OnAnchorFailure>,
        /// Comment text.
        #[arg(long, allow_hyphen_values = true)]
        body: Option<String>,
        /// Suppress interactive editor for body content.
        #[arg(long)]
        no_edit: bool,
        /// Project the review belongs to.
        #[arg(long)]
        project: Option<String>,
    },
    /// Submit a draft review with a verdict.
    ///
    /// After submission the comment structure is locked; only comment
    /// resolutions (status, applied commit, reply) may change.
    Submit {
        /// Id of the draft review to submit.
        review_id: String,
        /// Overall verdict (approve, request-changes, or comment).
        #[arg(long)]
        verdict: Verdict,
        /// Replace the review's summary body before submitting.
        #[arg(long, allow_hyphen_values = true)]
        body: Option<String>,
        /// Suppress interactive editor for body content.
        #[arg(long)]
        no_edit: bool,
        /// Project the review belongs to.
        #[arg(long)]
        project: Option<String>,
    },
    /// List document reviews, optionally filtered, newest first (by
    /// `created`, ties broken by id).
    List {
        /// Keep only reviews of this target: `roadmap/<slug>`,
        /// `phase/<roadmap-slug>/<stem-or-number>`, `task/<slug>`,
        /// `plan/<slug>`, or `change/<sha>` (matched on the head SHA; the
        /// recorded base is provenance and is not compared).
        #[arg(long)]
        on: Option<String>,
        /// Keep only reviews in this state (draft, submitted, addressed,
        /// dismissed).
        #[arg(long)]
        state: Option<ReviewState>,
        /// Keep only reviews with this verdict (approve, request-changes,
        /// comment).
        #[arg(long)]
        verdict: Option<Verdict>,
        /// Keep only reviews by this author (see also --mine).
        #[arg(long)]
        author: Option<String>,
        /// Keep only reviews by the resolved review author — the same
        /// resolution `review start` uses (`RDM_REVIEW_AUTHOR`, then
        /// `$USER`/`$USERNAME`).
        #[arg(long, conflicts_with = "author")]
        mine: bool,
        /// Keep only reviews holding at least one open comment (a comment
        /// that is neither addressed nor wont-fix). Combines with every
        /// other filter.
        #[arg(long)]
        open_comments: bool,
        /// Project to list reviews for.
        #[arg(long)]
        project: Option<String>,
    },
    /// Show a review: summary plus each comment with its anchor quote and
    /// resolution state (resolved / drifted / unresolved).
    Show {
        /// Id of the review to show.
        review_id: String,
        /// Suppress the summary and comment bodies (metadata only).
        #[arg(long)]
        no_body: bool,
        /// Project the review belongs to.
        #[arg(long)]
        project: Option<String>,
    },
    /// Update a review's state, or a single comment's resolution.
    ///
    /// Transitions are validated by the review lifecycle: `dismissed` closes
    /// a draft or submitted review without acting on it; `addressed`
    /// requires a submitted review whose comments are all resolved.
    Update {
        /// Id of the review to update.
        review_id: String,
        /// Transition the review to a terminal state.
        #[arg(long)]
        state: Option<ReviewTransitionArg>,
        /// Comment id to update (see `rdm review show` for ids).
        #[arg(long)]
        comment: Option<u32>,
        /// New resolution status for the comment (addressed or wont-fix).
        #[arg(long, requires = "comment")]
        status: Option<ReviewCommentStatus>,
        /// Commit SHA that addressed the comment.
        #[arg(long, requires = "comment")]
        applied_commit: Option<String>,
        /// Reply note recorded on the comment.
        #[arg(long, requires = "comment", allow_hyphen_values = true)]
        reply: Option<String>,
        /// Accepted for uniformity with the other mutators; `review update`
        /// never opens an editor, so this is a no-op.
        #[arg(long)]
        no_edit: bool,
        /// Project the review belongs to.
        #[arg(long)]
        project: Option<String>,
    },
    /// Delete a review (drafts only, unless forced).
    Delete {
        /// Id of the review to delete.
        review_id: String,
        /// Delete even a submitted or terminal review.
        #[arg(long)]
        force: bool,
        /// Project the review belongs to.
        #[arg(long)]
        project: Option<String>,
    },
    /// The agent work queue: submitted reviews requesting changes
    /// (shorthand for `list --state submitted --verdict request-changes`).
    Requests {
        /// Project to list requests for.
        #[arg(long)]
        project: Option<String>,
    },
}

/// Terminal state transitions accepted by `rdm review update --state`.
///
/// `draft` and `submitted` are deliberately unrepresentable: submission goes
/// through `rdm review submit` (verdict-gated) and nothing returns to draft.
#[cfg(all(feature = "git", feature = "ext-reviews"))]
#[derive(Debug, Clone, Copy, ValueEnum)]
pub(crate) enum ReviewTransitionArg {
    /// Close the review as addressed (every comment must be resolved).
    Addressed,
    /// Dismiss the review without acting on it.
    Dismissed,
}

#[cfg(all(feature = "git", feature = "ext-reviews"))]
impl From<ReviewTransitionArg> for rdm_ext_reviews::ops::ReviewTransition {
    fn from(arg: ReviewTransitionArg) -> Self {
        match arg {
            ReviewTransitionArg::Addressed => Self::Addressed,
            ReviewTransitionArg::Dismissed => Self::Dismissed,
        }
    }
}

/// Observation and orphan-recovery surface over session identity.
///
/// Every subcommand is read-only except `adopt`, `discard`, and `gc`, and none
/// of them touch plan data — session state lives outside the committable tree.
/// Subcommands of `rdm verify`, the CLI surface over the `dispatch.verify`
/// key (see `docs/verify-gate.md`). The command is resolved for the project:
/// `RDM_DISPATCH_VERIFY` first, then the project's own override, then the
/// plan-repo-wide value.
#[derive(Subcommand)]
pub(crate) enum VerifyCommand {
    /// Report the configured verification command, or `unresolved`.
    ///
    /// Always exits 0 — this is a query. Callers key off the `resolved` field
    /// of `--format json`, never off the process exit code.
    Resolve {
        /// Project whose command to resolve: `RDM_DISPATCH_VERIFY` first,
        /// then that project's override, then the plan-repo-wide value.
        #[arg(long)]
        project: Option<String>,
    },
    /// Run the configured verification command and report its result.
    ///
    /// Exit codes: 2 when no command is configured; the command's own exit
    /// code once it runs (so `rdm verify run && …` composes); 1 when the
    /// command was killed by a signal — fail-closed, because an unrunnable
    /// verification is never a pass. A command that legitimately exits 2 is
    /// indistinguishable from `unresolved` by exit code alone, which is why
    /// the JSON payload's `resolved` field is the contract.
    #[cfg(feature = "ext-worktrees")]
    Run {
        /// Plan item whose worktree to run in. Accepts the `rdm worktree add`
        /// grammar (`<roadmap>/<phase>`, `task/<slug>`, or a bare
        /// `<roadmap>`) as well as the kind-prefixed `phase/<roadmap>/<stem>`,
        /// `roadmap/<slug>`, or `task/<slug>` grammar `--on`/`--implements`
        /// use — a phase always resolves to its roadmap's shared worktree.
        /// `plan/<slug>` and `change/<sha>` name no worktree and are
        /// refused. Omit to run in the current directory.
        #[arg(long)]
        item: Option<String>,
        /// Project the item belongs to; the command is resolved for it
        /// (`RDM_DISPATCH_VERIFY` first, then that project's override, then
        /// the plan-repo-wide value).
        #[arg(long)]
        project: Option<String>,
    },
}

#[derive(Subcommand)]
pub(crate) enum SessionCommand {
    /// Print this session's changeset id (add `--format json` for the rung and
    /// resolution cost).
    Id,
    /// Print the paths a changeset has journaled.
    Journal {
        /// Changeset to read. Defaults to this session's own.
        #[arg(long)]
        id: Option<String>,
    },
    /// List every changeset on disk, flagging orphans.
    List,
    /// Re-point this session at an existing (usually orphaned) changeset.
    Adopt {
        /// Changeset id to adopt.
        id: String,
    },
    /// Delete a changeset's journal.
    Discard {
        /// Changeset id to discard.
        id: String,
        /// Confirm the deletion. Required — discarding a journal is
        /// irreversible.
        #[arg(long)]
        force: bool,
    },
    /// Remove leases whose owning process is gone or whose pid was recycled.
    Gc,
}

#[cfg(feature = "ext-worktrees")]
#[derive(Subcommand)]
pub(crate) enum WorktreeCommand {
    /// Create (or reuse) a worktree for a plan item.
    ///
    /// The item is `<roadmap>/<phase-stem-or-number>`, `task/<slug>`, or a bare
    /// `<roadmap>` (one worktree on `roadmap/<slug>` shared by all its phases).
    Add {
        /// Plan item to key the worktree/branch to.
        item: String,
        /// Base ref to branch from (defaults to the invoking checkout's
        /// current branch, falling back to HEAD if detached).
        #[arg(long)]
        base: Option<String>,
        /// Project to resolve the item against.
        #[arg(long)]
        project: Option<String>,
    },
    /// List rdm-managed worktrees in the current project repo.
    List,
    /// Report the plan item the current checkout corresponds to.
    ///
    /// Detection prefers the rdm worktree marker; otherwise the item is inferred
    /// from the branch name (`phase/<roadmap>/<stem>`, `task/<slug>`, or
    /// `roadmap/<slug>`), so a
    /// hand-made worktree or the main checkout sitting on an item branch is also
    /// recognized. Prints "Not in an rdm worktree." (text) / `null` (JSON) and
    /// exits 0 when the checkout is on neither — e.g. the main checkout on
    /// `main`. The `rdm-do` skill uses this to decide whether to reuse the
    /// current worktree or create a new one. With a resolvable project, the
    /// JSON also carries the item's `status` (or a roadmap's progress).
    Current {
        /// Project to load the item's status from (best-effort: without one,
        /// the status is omitted).
        #[arg(long)]
        project: Option<String>,
    },
    /// Remove an rdm-managed worktree by item or path.
    Remove {
        /// Item (`<roadmap>/<phase-stem-or-number>`, `task/<slug>`, or
        /// `<roadmap>`) or worktree path.
        target: String,
        /// Also delete the worktree's branch.
        #[arg(long)]
        delete_branch: bool,
        /// Remove even if dirty (and force-delete the branch).
        #[arg(long)]
        force: bool,
        /// Project to resolve a phase-number item against.
        #[arg(long)]
        project: Option<String>,
    },
    /// Remove every worktree whose plan item is already `done`, in one pass.
    ///
    /// Enumerates rdm-managed worktrees, keeps only those whose item resolves to
    /// a `done` status, and removes them. Dirty worktrees are skipped unless
    /// `--force`; `--delete-branch` also deletes each pruned branch; `--dry-run`
    /// reports what would be removed without removing anything.
    Prune {
        /// Project to resolve worktree items against.
        #[arg(long)]
        project: Option<String>,
        /// Also delete each pruned worktree's branch.
        #[arg(long)]
        delete_branch: bool,
        /// Prune even dirty worktrees (and force-delete their branches).
        #[arg(long)]
        force: bool,
        /// Report what would be pruned without removing anything.
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Subcommand)]
pub(crate) enum ConfigCommand {
    /// Get the resolved value of a config key.
    Get {
        /// Config key (e.g. default_project, default_format, remote.default,
        /// root, server.quick_filters, dispatch.verify).
        key: String,
        /// Print only the value, with no `(source: ...)` annotation, and print
        /// nothing at all when the key is unset. Intended for scripts and
        /// agents that consume the value verbatim.
        #[arg(long)]
        raw: bool,
        /// Resolve the key for this project, reporting a `[projects.<name>]`
        /// override when one is set. Only the project-scopable keys
        /// (dispatch.verify, gates.reviewed, default_branch, max_refutations)
        /// are accepted. Never taken from RDM_PROJECT or default_project.
        #[arg(long)]
        project: Option<String>,
    },
    /// Set a config key.
    Set {
        /// Config key to set.
        key: String,
        /// Value to set. For `server.quick_filters`, use the
        /// `Label:tag,Label2:tag2` form (e.g. `Bug:bug,Refactor:refactor`);
        /// an empty string clears all chips. `dispatch.verify` is repo-only
        /// (rejected with `--global`) and takes one non-empty command string.
        value: String,
        /// Write to global config instead of repo config.
        #[arg(long)]
        global: bool,
        /// Write a per-project override to `[projects.<name>]` in the repo
        /// config instead of the plan-repo-wide value. Only the
        /// project-scopable keys (dispatch.verify, gates.reviewed,
        /// default_branch, max_refutations) are accepted. Never taken from
        /// RDM_PROJECT or default_project.
        #[arg(long, conflicts_with = "global")]
        project: Option<String>,
    },
    /// List all config keys with their resolved values and sources.
    List {
        /// List only the project-scopable keys (dispatch.verify,
        /// gates.reviewed, default_branch, max_refutations), each resolved
        /// for this project. Never taken from RDM_PROJECT or default_project.
        #[arg(long)]
        project: Option<String>,
    },
}

/// Item type argument for `--type` flag.
#[cfg(feature = "ext-search")]
#[derive(Debug, Clone, Copy, ValueEnum)]
pub(crate) enum ItemKindArg {
    Roadmap,
    Phase,
    Task,
    Review,
}

#[cfg(feature = "ext-search")]
impl From<ItemKindArg> for ItemKind {
    fn from(arg: ItemKindArg) -> Self {
        match arg {
            ItemKindArg::Roadmap => ItemKind::Roadmap,
            ItemKindArg::Phase => ItemKind::Phase,
            ItemKindArg::Task => ItemKind::Task,
            ItemKindArg::Review => ItemKind::Review,
        }
    }
}

/// Output format for command results.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum OutputFormat {
    #[value(alias = "text")]
    Human,
    Json,
    Table,
    Markdown,
}

impl std::str::FromStr for OutputFormat {
    type Err = String;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s {
            "human" | "text" => Ok(Self::Human),
            "json" => Ok(Self::Json),
            "table" => Ok(Self::Table),
            "markdown" => Ok(Self::Markdown),
            _ => Err(format!("unknown format: {s}")),
        }
    }
}

impl std::fmt::Display for OutputFormat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Human => write!(f, "human"),
            Self::Json => write!(f, "json"),
            Self::Table => write!(f, "table"),
            Self::Markdown => write!(f, "markdown"),
        }
    }
}
