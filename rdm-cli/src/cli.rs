//! The clap command-line type tree for `rdm`.
//!
//! Holds the top-level [`Cli`] parser, the [`Command`] enum, every subcommand
//! enum, and the small value-enum helpers ([`OutputFormat`]).
//! `main.rs` re-exports these (`pub(crate) use cli::*`) so command modules keep
//! referring to `crate::OutputFormat`, etc.

use std::path::PathBuf;

use clap::{Parser, Subcommand, ValueEnum};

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
    /// Inspect this session's changeset identity and journal.
    Session {
        #[command(subcommand)]
        command: SessionCommand,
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

/// Observation and orphan-recovery surface over session identity.
///
/// Every subcommand is read-only except `adopt`, `discard`, and `gc`, and none
/// of them touch plan data — session state lives outside the committable tree.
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
