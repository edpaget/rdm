//! The clap command-line type tree for `rdm`.
//!
//! Holds the top-level [`Cli`] parser, the [`Command`] enum, every subcommand
//! enum, and the small value-enum helpers ([`OutputFormat`]).
//! `main.rs` re-exports these (`pub(crate) use cli::*`) so command modules keep
//! referring to `crate::OutputFormat`, etc.

use std::path::PathBuf;

use clap::{Parser, Subcommand, ValueEnum};
#[cfg(feature = "server")]
use rdm_core::config::HookUrl;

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
    /// Remove the post-merge/post-commit git hook shims an older rdm release installed.
    #[cfg(feature = "git")]
    Hook {
        #[command(subcommand)]
        command: HookCommand,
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
        /// Hostname to answer for besides `localhost` and the loopback
        /// addresses, while bound to loopback.
        ///
        /// A plain hostname, valid on any port (e.g. `rdm.example`), for a
        /// proxy on this machine that passes its own hostname on. Repeat to
        /// add more. Overrides the `RDM_SERVER_ALLOWED_HOSTS` env var
        /// (comma-separated). Without effect on a non-loopback `--bind`,
        /// which answers for any host.
        #[arg(long = "allowed-host", value_name = "HOST")]
        allowed_host: Vec<String>,
        #[command(flatten)]
        access: AccessArgs,
        #[command(flatten)]
        sync: SyncArgs,
        /// Quick-filter chip to render on list pages.
        ///
        /// Format: `Label:tag` (e.g. `Bugs:bug`). Repeat to add more.
        /// Overrides any `[server.quick_filters]` from `rdm.toml` and the
        /// `RDM_SERVER_QUICK_FILTERS` env var.
        #[arg(long = "quick-filter")]
        quick_filter: Vec<String>,
        /// Commit this server's changeset after every mutation, instead of
        /// only staging it. Also `RDM_SERVER_AUTOCOMMIT=1` (or `true`).
        #[arg(long)]
        autocommit: bool,
        /// The changeset every mutation this server makes is attributed to,
        /// and the one `X-Rdm-Changeset` names. Defaults to `RDM_SESSION`,
        /// else the changeset the plan repo resolves.
        #[arg(long, value_name = "ID")]
        changeset: Option<String>,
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

/// Whether requests to `rdm serve` may reach the plan repo's git remotes.
#[cfg(feature = "server")]
#[derive(clap::Args, Debug, Default)]
pub struct SyncArgs {
    /// Let requests fetch, pull and push the plan repo's configured remotes.
    ///
    /// git runs as you, with your credentials, and never asks for one. With
    /// `--access-*` settings a request needs the `sync` level; without them
    /// every request may. Adding a remote, removing one and forcing a push
    /// are never served. Also `RDM_SERVER_ALLOW_SYNC=1` (or `true`), else
    /// `server.allow_sync` in your own configuration; the plan repo's is
    /// never read.
    #[arg(long)]
    pub allow_sync: bool,
    /// How many seconds each fetch, pull or push may wait for the remote, from
    /// 1 to 3600. Defaults to `RDM_SERVER_SYNC_TIMEOUT`, else
    /// `server.sync_timeout` in your own configuration, else 45.
    #[arg(long, value_name = "SECONDS")]
    pub sync_timeout: Option<String>,
}

/// Whose word `rdm serve` takes for what a request may do. Without any of
/// these every request may read, write and commit, and with
/// `--allow-sync` sync.
#[cfg(feature = "server")]
#[derive(clap::Args, Debug, Default)]
pub struct AccessArgs {
    /// Header a proxy on this machine names the user in, such as
    /// `Tailscale-User-Login`.
    ///
    /// Turns access levels on: a request without it is refused, and one with
    /// it may do what `--access-capability` or `--access-level` gives the
    /// user. Goes with neither `--access-cloudflare` nor `--access-hook`. Needs
    /// a loopback `--bind`, since whoever reaches the server directly could
    /// write the header. Overrides the
    /// `RDM_SERVER_ACCESS_USER_HEADER` env var, which overrides
    /// `server.access.user_header` in your own configuration; the plan
    /// repo's is never read. The other `--access-*` flags do the same.
    #[arg(long = "access-user-header", value_name = "NAME")]
    pub user_header: Option<String>,
    /// Header the proxy lists the user's capabilities in, such as
    /// `Tailscale-App-Capabilities`: a JSON object. Needs
    /// `--access-capability`.
    #[arg(long = "access-capability-header", value_name = "NAME")]
    pub capability_header: Option<String>,
    /// Capability whose entries hold the user's level, as
    /// `{"level": "write"}`; the highest counts.
    #[arg(long = "access-capability", value_name = "NAME")]
    pub capability: Option<String>,
    /// Level of every user the proxy names, instead of a capability: `read`,
    /// `write`, `commit` or `sync`, each including the ones before it.
    #[arg(long = "access-level", value_name = "LEVEL")]
    pub level: Option<String>,
    /// Take the user from the token Cloudflare Access adds to each request
    /// (`Cf-Access-Jwt-Assertion`), instead of from a header. Needs
    /// `--access-level`, which every user then has, and a loopback `--bind`.
    ///
    /// rdm does not check the token's signature: `cloudflared` on this
    /// machine must validate it (`access.required`). A request without a
    /// token, or with one that names no user, is refused. Also
    /// `RDM_SERVER_ACCESS_CLOUDFLARE=1` (or `true`), else
    /// `server.access.cloudflare` in your own configuration.
    #[arg(long = "access-cloudflare")]
    pub cloudflare: bool,
    /// Ask a service of your own on this machine what each request may do: the
    /// URL of an authorization hook, such as `http://127.0.0.1:9000/authorize`.
    ///
    /// Before anything runs, the hook is sent the request's
    /// `--access-hook-headers`, the level needed and the operation's name, and
    /// answers whether to allow it, and whose it is. It must be `http` on
    /// `localhost` or a loopback address. A hook that fails or does not answer
    /// refuses the request. Goes with no other source of the user, and with no
    /// level or capability. When its path or query holds a secret, use
    /// `RDM_SERVER_ACCESS_HOOK` or `server.access.hook` in your own
    /// configuration: other users can see a program's arguments.
    #[arg(long = "access-hook", value_name = "URL")]
    pub hook: Option<HookUrl>,
    /// Headers of each request to send the hook, comma-separated, such as
    /// `Authorization` or `Cookie`.
    #[arg(long = "access-hook-headers", value_name = "NAMES")]
    pub hook_headers: Option<String>,
    /// How many seconds the hook has for each answer, from 1 to 60. Defaults
    /// to 5.
    #[arg(long = "access-hook-timeout", value_name = "SECONDS")]
    pub hook_timeout: Option<String>,
}
