/// Plan repo configuration (`rdm.toml`) and global configuration.
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

/// Valid values for the `default_format` config key.
pub const VALID_FORMATS: &[&str] = &["human", "json", "table", "markdown"];

/// All known configuration keys.
pub const KNOWN_KEYS: &[&str] = &[
    "default_project",
    "default_format",
    "remote.default",
    "root",
    "default_branch",
    "server.quick_filters",
    "max_refutations",
    "dispatch.verify",
    "gates.reviewed",
    "guidance.documents",
    "min_rdm_version",
    "server.access.user_header",
    "server.access.capability_header",
    "server.access.capability",
    "server.access.level",
    "server.access.cloudflare",
    "server.access.hook",
    "server.access.hook_headers",
    "server.access.hook_timeout",
    "server.allow_sync",
    "server.sync_timeout",
];

/// Keys that may only be set in the global config (not in a repo `rdm.toml`).
///
/// What `rdm serve` lets a request do (`server.access.*`, `server.allow_sync`
/// and `server.sync_timeout`) is the operator's decision: anyone who can
/// change the plan repo could widen it there.
pub const GLOBAL_ONLY_KEYS: &[&str] = &[
    "root",
    "server.access.user_header",
    "server.access.capability_header",
    "server.access.capability",
    "server.access.level",
    "server.access.cloudflare",
    "server.access.hook",
    "server.access.hook_headers",
    "server.access.hook_timeout",
    "server.allow_sync",
    "server.sync_timeout",
];

/// How many seconds one network command of a fetch, pull or push that
/// `rdm serve` runs may take, without a `server.sync_timeout`.
///
/// Less than the 60 s after which many proxies give a request up.
pub const DEFAULT_SYNC_TIMEOUT: u64 = 45;

/// How many seconds the authorization hook of `rdm serve` has for an answer,
/// without a `server.access.hook_timeout`.
pub const DEFAULT_HOOK_TIMEOUT: u64 = 5;

/// Keys that may only be set in the repo config (not in the global config).
pub const REPO_ONLY_KEYS: &[&str] = &[
    "server.quick_filters",
    "dispatch.verify",
    "gates.reviewed",
    "guidance.documents",
    "min_rdm_version",
];

/// Keys that may be overridden per project in a `[projects.<name>]` table of
/// the repo `rdm.toml`.
///
/// This is the only allowlist: a key not listed here is refused by
/// [`resolve_scoped_value`] with [`Error::KeyNotProjectScopable`], so no key
/// becomes project-scopable by accident.
pub const PROJECT_SCOPABLE_KEYS: &[&str] = &[
    "dispatch.verify",
    "gates.reviewed",
    "default_branch",
    "max_refutations",
    "guidance.documents",
];

/// Where a configuration value was resolved from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigSource {
    /// Provided via a CLI flag.
    Flag,
    /// Provided via an environment variable.
    Env,
    /// Read from a `[projects.<name>]` override table in the repo-level
    /// `rdm.toml`.
    Project,
    /// Read from the repo-level `rdm.toml`.
    Repo,
    /// Read from the global config file.
    Global,
    /// A built-in default.
    Default,
}

impl fmt::Display for ConfigSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigSource::Flag => write!(f, "CLI flag"),
            ConfigSource::Env => write!(f, "environment variable"),
            ConfigSource::Project => write!(f, "project config"),
            ConfigSource::Repo => write!(f, "repo config"),
            ConfigSource::Global => write!(f, "global config"),
            ConfigSource::Default => write!(f, "default"),
        }
    }
}

/// A resolved configuration value together with its source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedValue<T> {
    /// The resolved value.
    pub value: T,
    /// Where the value came from.
    pub source: ConfigSource,
}

/// Configuration for the default git remote.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct RemoteConfig {
    /// The default remote name used by `rdm push` and `rdm pull`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
}

/// A named tag preset rendered as a clickable chip on the HTTP server's HTML
/// list views.
///
/// Clicking a chip navigates to the same page with `?tag=<tag>` set so the
/// user filters by tag without typing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuickFilter {
    /// User-facing label rendered on the chip.
    pub label: String,
    /// Tag value to filter by when this chip is clicked.
    pub tag: String,
}

/// Configuration for the `rdm serve` HTTP server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ServerConfig {
    /// Quick-filter chips rendered on the roadmap, phase, and task list views.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub quick_filters: Vec<QuickFilter>,
}

/// Configuration for the autonomous dispatch lane (`[dispatch]` table).
///
/// Repo-only: a verify command is a property of a project, never of a user, so
/// this table has no counterpart on [`GlobalConfig`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct DispatchConfig {
    /// The single command the dispatch pipeline runs once per implementation
    /// attempt, whose exit code gates the phase.
    ///
    /// rdm never decomposes, reorders, or partially runs it — timeouts,
    /// ordering, parallelism and output formatting belong to whatever task
    /// runner the command invokes. See `docs/verify-gate.md`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verify: Option<String>,
}

/// Configuration for rdm's write-time gates (`[gates]` table).
///
/// Repo-only: whether a project enforces the `reviewed` transition gate is a
/// property of the project's process, never of a user, so this table has no
/// counterpart on [`GlobalConfig`] — the same treatment [`DispatchConfig`]
/// gets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct GatesConfig {
    /// When `true`, `phase update --status reviewed` and `task update --status
    /// reviewed` refuse unless an approved implementation plan, an approving
    /// `change/` review naming it, and a clean worktree all exist.
    ///
    /// Defaults to `false`: the gate is opt-in, so enabling core-enforced
    /// gates is always a deliberate act and no existing plan repo changes
    /// behavior on upgrade. See `docs/core-enforced-gates.md`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reviewed: Option<bool>,
}

/// Configuration of a project's guidance documents (`[guidance]` table).
///
/// Repo-only: where a project keeps its rules is a property of the project,
/// never of a user, so this table has no counterpart on [`GlobalConfig`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct GuidanceConfig {
    /// The glob matching the project's guidance documents, from the root of
    /// its source repository; [`DEFAULT_GUIDANCE_DOCUMENTS`] when unset.
    ///
    /// Read it through [`resolve_guidance_documents`]. See
    /// `docs/guidance.md`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub documents: Option<String>,
}

/// Per-project overrides of the project-scopable keys (`[projects.<name>]`).
///
/// Has the same TOML shape as the matching [`Config`] fields, so
/// `[projects.a.dispatch] verify = "..."` mirrors `[dispatch] verify = "..."`.
/// Only the keys in [`PROJECT_SCOPABLE_KEYS`] have a field here. Like
/// [`Config`], unknown keys are ignored rather than rejected: a repo config
/// that fails to parse falls back to the default config, so a strict mode
/// would turn one typo into silently dropping the whole file.
///
/// Repo-only: the global config has no project layer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ProjectOverrides {
    /// Per-project override of [`Config::default_branch`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_branch: Option<String>,
    /// Per-project override of [`Config::dispatch`] (`[projects.<name>.dispatch]`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dispatch: Option<DispatchConfig>,
    /// Per-project override of [`Config::gates`] (`[projects.<name>.gates]`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gates: Option<GatesConfig>,
    /// Per-project override of [`Config::max_refutations`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_refutations: Option<u64>,
    /// Per-project override of [`Config::guidance`] (`[projects.<name>.guidance]`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guidance: Option<GuidanceConfig>,
}

impl ProjectOverrides {
    /// Returns this project's override for a project-scopable `key`, in the
    /// string form `rdm config get` prints (booleans as `true`/`false`).
    ///
    /// Returns `None` when the key is not overridden, or is not one of
    /// [`PROJECT_SCOPABLE_KEYS`].
    #[must_use]
    pub fn value(&self, key: &str) -> Option<String> {
        scopable_field(
            key,
            ScopableFields {
                default_branch: &self.default_branch,
                dispatch: &self.dispatch,
                gates: &self.gates,
                max_refutations: self.max_refutations,
                guidance: &self.guidance,
            },
        )
    }
}

/// The project-scopable fields [`Config`] and [`ProjectOverrides`] share.
struct ScopableFields<'a> {
    default_branch: &'a Option<String>,
    dispatch: &'a Option<DispatchConfig>,
    gates: &'a Option<GatesConfig>,
    max_refutations: Option<u64>,
    guidance: &'a Option<GuidanceConfig>,
}

/// Reads one project-scopable key out of the fields [`Config`] and
/// [`ProjectOverrides`] share, so both accessors print identical forms.
///
/// `max_refutations` prints as a decimal number; `0` is a value, not unset.
fn scopable_field(key: &str, fields: ScopableFields<'_>) -> Option<String> {
    match key {
        "default_branch" => fields.default_branch.clone(),
        "dispatch.verify" => fields.dispatch.as_ref().and_then(|d| d.verify.clone()),
        "gates.reviewed" => fields
            .gates
            .as_ref()
            .and_then(|g| g.reviewed)
            .map(|b| b.to_string()),
        "max_refutations" => fields.max_refutations.map(|n| n.to_string()),
        "guidance.documents" => fields.guidance.as_ref().and_then(|g| g.documents.clone()),
        _ => None,
    }
}

/// Global configuration stored at `~/.config/rdm/config.toml`.
///
/// Fields here act as fallback defaults for repo-level config and CLI flags.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct GlobalConfig {
    /// Default plan repo root path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<PathBuf>,

    /// The default project to use when `--project` is not specified.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_project: Option<String>,

    /// Default output format (human, json, table, markdown).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_format: Option<String>,

    /// Git remote configuration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<RemoteConfig>,

    /// The default branch name (e.g. `"main"`): the base for review and
    /// land, and what `rdm info` reports.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_branch: Option<String>,

    /// The `[models]` table, kept as written so that rewriting the file
    /// keeps it. The models extension owns the table, reading and
    /// validating it from the file's text; core never reads or validates
    /// it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub models: Option<toml::Value>,

    /// Per-run refutation budget for the review engines. See
    /// [`Config::max_refutations`] for the repo-level counterpart and
    /// [`resolve_max_refutations`] for the full resolution rule.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_refutations: Option<u64>,

    /// The executable extensions this user trusts (`[extensions.trusted]`).
    ///
    /// Global-only: a plan repo can require an extension
    /// ([`Config::extensions`]) but never make one runnable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extensions: Option<GlobalExtensionsConfig>,

    /// What `rdm serve` lets each request do (`[server]`).
    ///
    /// Global-only ([`GLOBAL_ONLY_KEYS`]): a plan repo that sets it is warned
    /// about ([`repo_server_keys`]) and otherwise ignored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<GlobalServerConfig>,
}

/// `text` with `*` for each byte of a line after its `://`, so that an error
/// that quotes the line in the same place shows no URL a secret is part of.
fn without_urls(text: &str) -> String {
    let hidden = text.split_inclusive('\n').map(|line| {
        let Some(at) = line.find("://") else {
            return line.to_string();
        };
        let (kept, url) = line.split_at(at + "://".len());
        let (url, end) = url.split_at(url.trim_end_matches(['\r', '\n']).len());
        format!("{kept}{}{end}", "*".repeat(url.len()))
    });
    hidden.collect()
}

/// `value` up to its first `://`: a URL that ended up where something else
/// belongs may hold a secret, which no error may repeat.
fn without_url(value: &str) -> String {
    match value.split_once("://") {
        Some((scheme, _)) => format!("{scheme}://(hidden)"),
        None => value.to_string(),
    }
}

/// `err`, met in `text`, showing no URL: neither in the line it quotes
/// ([`without_urls`]) nor in its message, which can repeat a value of the wrong
/// type or an unknown key.
fn shows_no_url(mut err: toml::de::Error, text: &str) -> toml::de::Error {
    err.set_input(Some(&without_urls(text)));
    let message = err.message();
    if !message.contains("://") {
        return err;
    }
    // What was expected comes after the value or key, and quotes nothing.
    let ends = ["\", expected ", "`, expected "];
    let end = ends.iter().filter_map(|end| message.rfind(end)).max();
    let (found, expected) = message.split_at(end.unwrap_or(message.len()));
    let shown = format!("{}{expected}", without_url(found));
    let whole = err.to_string().replace(message, &shown);
    // An error's message cannot be set, so this is one that says it all.
    serde::de::Error::custom(whole.trim_end())
}

/// The global config's `[server]` table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct GlobalServerConfig {
    /// `[server.access]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub access: Option<GlobalAccessConfig>,
    /// Whether the server lets requests fetch, pull and push.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_sync: Option<bool>,
    /// How many seconds each of those may take, as [`parse_sync_timeout`]
    /// takes it. Kept as written; `rdm serve` checks it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sync_timeout: Option<u64>,
}

/// The global config's `[server.access]` table: how `rdm serve` tells what a
/// request may do. Kept as written; `rdm serve` checks the values, and that
/// they make sense together.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct GlobalAccessConfig {
    /// The header a trusted proxy names the user in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_header: Option<String>,
    /// The header it lists the user's capabilities in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capability_header: Option<String>,
    /// The capability whose entries hold the user's level.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capability: Option<String>,
    /// The level of every user the proxy names, instead of a capability.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<String>,
    /// Whether the user is the one Cloudflare Access's token names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cloudflare: Option<bool>,
    /// The authorization hook, which decides instead of all of these.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hook: Option<HookUrl>,
    /// The headers of a request the hook is sent, comma-separated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hook_headers: Option<String>,
    /// How many seconds the hook has for an answer, as [`parse_hook_timeout`]
    /// takes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hook_timeout: Option<u64>,
}

/// The URL of the authorization hook of `rdm serve`, as it was given. It may
/// be no URL at all: `rdm serve` checks it.
///
/// Its path and query may hold a secret, so only [`as_str`](Self::as_str) and
/// the configuration file have them. Its [`Display`](fmt::Display) and
/// [`Debug`](fmt::Debug) forms show the scheme, host and port, and that more
/// is hidden.
///
/// # Examples
///
/// ```
/// use rdm_core::config::HookUrl;
///
/// let url = HookUrl::from("http://127.0.0.1:9000/authorize?key=secret".to_string());
/// assert_eq!(url.to_string(), "http://127.0.0.1:9000/(hidden)");
/// let url = HookUrl::from("http://127.0.0.1:9000".to_string());
/// assert_eq!(url.to_string(), "http://127.0.0.1:9000");
/// ```
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct HookUrl(String);

impl HookUrl {
    /// All of it.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<String> for HookUrl {
    fn from(url: String) -> Self {
        HookUrl(url)
    }
}

impl fmt::Display for HookUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let origin = |url: &str| {
            let rest = url.strip_prefix("http://")?;
            let end = rest.find(['/', '?', '#', '\\']).unwrap_or(rest.len());
            let (host, rest) = rest.split_at(end);
            let plain = |b: u8| b.is_ascii_alphanumeric() || b".-:[]".contains(&b);
            // Whatever else is before the path is no host: a password, say.
            (!host.is_empty() && host.bytes().all(plain))
                .then(|| (host.to_string(), !matches!(rest, "" | "/")))
        };
        match origin(&self.0) {
            Some((host, false)) => write!(f, "http://{host}"),
            Some((host, true)) => write!(f, "http://{host}/(hidden)"),
            None => f.write_str("(hidden)"),
        }
    }
}

impl fmt::Debug for HookUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "HookUrl({self})")
    }
}

impl GlobalAccessConfig {
    /// The setting of the key `server.access.<name>` as text, not yet fit to
    /// be [`shown`], or `None` when it is unset or there is no such key.
    fn field(&self, name: &str) -> Option<String> {
        match name {
            "user_header" => self.user_header.clone(),
            "capability_header" => self.capability_header.clone(),
            "capability" => self.capability.clone(),
            "level" => self.level.clone(),
            "cloudflare" => self.cloudflare.map(|on| on.to_string()),
            "hook" => self.hook.as_ref().map(|url| url.as_str().to_string()),
            "hook_headers" => self.hook_headers.clone(),
            "hook_timeout" => self.hook_timeout.map(|secs| secs.to_string()),
            _ => None,
        }
    }
}

/// The keys `toml`, a plan repo's `rdm.toml`, sets that decide what `rdm
/// serve` lets a request do and have no effect there ([`GLOBAL_ONLY_KEYS`]):
/// `server.allow_sync`, `server.sync_timeout`, and each of `[server.access]`,
/// one that no rdm knows included. Text that is not TOML has none.
///
/// # Examples
///
/// ```
/// use rdm_core::config::repo_server_keys;
///
/// let toml = "[server.access]\nlevel = \"sync\"\n";
/// assert_eq!(repo_server_keys(toml), ["server.access.level"]);
/// assert!(repo_server_keys("default_project = \"p\"\n").is_empty());
/// ```
#[must_use]
pub fn repo_server_keys(toml: &str) -> Vec<String> {
    let config: toml::Table = toml.parse().unwrap_or_default();
    let Some(server) = config.get("server") else {
        return Vec::new();
    };
    let mut keys: Vec<String> = match server.get("access") {
        Some(toml::Value::Table(access)) => access
            .keys()
            .map(|key| format!("server.access.{key}"))
            .collect(),
        Some(_) => vec!["server.access".to_string()],
        None => Vec::new(),
    };
    for key in ["allow_sync", "sync_timeout"] {
        if server.get(key).is_some() {
            keys.push(format!("server.{key}"));
        }
    }
    keys
}

/// The global config's `[extensions]` table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct GlobalExtensionsConfig {
    /// The trusted executable extensions, by name
    /// (`[extensions.trusted.<name>]`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub trusted: BTreeMap<String, TrustedExtension>,
}

/// One trusted executable extension: `[extensions.trusted.<name>]`.
///
/// Trust is pinned to the path as given, not to the file's contents or the
/// target of a symlink at it: whatever executable is at the path when rdm
/// runs is the extension, so replacing it there needs no re-trust.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrustedExtension {
    /// The executable's absolute path.
    pub path: PathBuf,
}

/// A plan repo's `[extensions]` table in `rdm.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct RepoExtensionsConfig {
    /// The extensions the repo requires, by name, each with a semantic
    /// version range (`[extensions.required] <name> = "<range>"`).
    #[serde(default)]
    pub required: BTreeMap<String, String>,
}

impl GlobalConfig {
    /// Parses a `GlobalConfig` from a TOML string.
    ///
    /// # Errors
    ///
    /// Returns [`Error::ConfigParse`] if the string is not valid TOML or does
    /// not match the expected config schema. Returns [`Error::InvalidConfigValue`]
    /// if a field value fails validation.
    pub fn from_toml(s: &str) -> Result<Self> {
        let config: Self = toml::from_str(s).map_err(|err| shows_no_url(err, s))?;
        config.validate()?;
        Ok(config)
    }

    /// Serializes the global config to a TOML string.
    ///
    /// # Errors
    ///
    /// Returns [`Error::ConfigSerialize`] if serialization fails.
    pub fn to_toml(&self) -> Result<String> {
        Ok(toml::to_string_pretty(self)?)
    }

    /// Validates the global config values.
    ///
    /// # Errors
    ///
    /// Returns [`Error::InvalidConfigValue`] if `default_format` is set to an
    /// unrecognized value.
    ///
    /// Also returns [`Error::InvalidConfigValue`] if a trusted extension's
    /// name is not lowercase kebab-case or its `path` is not absolute — a
    /// relative path would be looked up on `PATH`, which never makes an
    /// executable trusted.
    pub fn validate(&self) -> Result<()> {
        validate_format(&self.default_format)?;
        for (name, path) in self.trusted_extensions() {
            validate_trusted(name, path)?;
        }
        Ok(())
    }

    /// The trusted executable extensions, by name, with their paths.
    pub fn trusted_extensions(&self) -> impl Iterator<Item = (&str, &Path)> {
        self.extensions.iter().flat_map(|extensions| {
            extensions
                .trusted
                .iter()
                .map(|(name, trusted)| (name.as_str(), trusted.path.as_path()))
        })
    }

    /// Trusts the executable at `path` as extension `name`, returning the
    /// path it replaces when `name` was already trusted.
    ///
    /// ```
    /// use rdm_core::config::GlobalConfig;
    /// use std::path::Path;
    ///
    /// let mut global = GlobalConfig::default();
    /// assert_eq!(global.trust("acme", Path::new("/opt/acme")).unwrap(), None);
    /// let replaced = global.trust("acme", Path::new("/usr/bin/acme")).unwrap();
    /// assert_eq!(replaced.as_deref(), Some(Path::new("/opt/acme")));
    /// assert!(global.trust("acme", Path::new("acme")).is_err());
    /// ```
    ///
    /// # Errors
    ///
    /// Returns [`Error::InvalidConfigValue`] if `name` is not lowercase
    /// kebab-case or `path` is not absolute.
    pub fn trust(&mut self, name: &str, path: &Path) -> Result<Option<PathBuf>> {
        validate_trusted(name, path)?;
        let replaced = self
            .extensions
            .get_or_insert_with(GlobalExtensionsConfig::default)
            .trusted
            .insert(
                name.to_string(),
                TrustedExtension {
                    path: path.to_path_buf(),
                },
            );
        Ok(replaced.map(|trusted| trusted.path))
    }

    /// Stops trusting extension `name`, returning the path it was trusted
    /// at.
    ///
    /// # Errors
    ///
    /// Returns [`Error::ExtensionNotTrusted`] if `name` is not trusted.
    pub fn untrust(&mut self, name: &str) -> Result<PathBuf> {
        let removed = self
            .extensions
            .as_mut()
            .and_then(|extensions| extensions.trusted.remove(name))
            .ok_or_else(|| Error::ExtensionNotTrusted {
                name: name.to_string(),
            })?;
        if self
            .extensions
            .as_ref()
            .is_some_and(|extensions| extensions.trusted.is_empty())
        {
            self.extensions = None;
        }
        Ok(removed.path)
    }
}

/// Whether `name` is an extension name: lowercase kebab-case, the rule
/// `rdm_host::manifest::is_kebab_case` applies to a manifest's name.
fn is_extension_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_lowercase())
        && name.split('-').all(|word| {
            !word.is_empty()
                && word
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        })
}

/// Refuses an extension name that is not lowercase kebab-case; `key` names
/// where it was given.
fn validate_extension_name(key: &str, name: &str) -> Result<()> {
    if is_extension_name(name) {
        return Ok(());
    }
    Err(Error::InvalidConfigValue {
        key: key.to_string(),
        value: name.to_string(),
        valid: "a lowercase kebab-case extension name such as acme-lint".to_string(),
    })
}

/// Refuses a trust entry whose name is not kebab-case or whose path is not
/// absolute.
fn validate_trusted(name: &str, path: &Path) -> Result<()> {
    let key = format!("extensions.trusted.{name}");
    validate_extension_name(&key, name)?;
    if !path.is_absolute() {
        return Err(Error::InvalidConfigValue {
            key: format!("{key}.path"),
            value: path.display().to_string(),
            valid: "an absolute path to the executable — a relative path would be looked up \
                    on PATH, which never makes an executable trusted"
                .to_string(),
        });
    }
    Ok(())
}

/// Parses one `[extensions.required]` entry: `name` must be kebab-case and
/// `range` a semantic version range.
fn parse_required(name: &str, range: &str) -> Result<semver::VersionReq> {
    let key = format!("extensions.required.{name}");
    validate_extension_name(&key, name)?;
    semver::VersionReq::parse(range).map_err(|_| Error::InvalidConfigValue {
        key,
        value: range.to_string(),
        valid: "a semantic version range such as \"^1.2\"".to_string(),
    })
}

/// The extensions a plan repo's `rdm.toml` requires, by name, each with
/// its version range.
///
/// Reads only the `[extensions]` table from the raw TOML, so it runs before
/// (and independently of) [`Config::from_toml`], like
/// [`check_min_rdm_version`]. TOML that does not parse at all, or has no
/// `extensions` key, requires nothing: the existing config loaders report
/// it.
///
/// ```
/// use rdm_core::config::required_extensions;
///
/// let required = required_extensions("[extensions.required]\nacme = \"^1.2\"\n").unwrap();
/// assert!(required["acme"].matches(&semver::Version::new(1, 4, 0)));
/// assert!(required_extensions("[extensions.trusted.acme]\npath = \"/opt/acme\"\n").is_err());
/// ```
///
/// # Errors
///
/// Returns [`Error::RepoExtensionKeyNotAllowed`] for any key under
/// `[extensions]` other than `required`, and [`Error::InvalidConfigValue`]
/// when `extensions` or `extensions.required` is not a table, or an entry's
/// name is not kebab-case or its value is not a string holding a version
/// range — a repo can never name a path or a command.
pub fn required_extensions(rdm_toml: &str) -> Result<BTreeMap<String, semver::VersionReq>> {
    let Ok(table) = rdm_toml.parse::<toml::Table>() else {
        return Ok(BTreeMap::new());
    };
    let Some(extensions) = table.get("extensions") else {
        return Ok(BTreeMap::new());
    };
    let Some(extensions) = extensions.as_table() else {
        return Err(Error::InvalidConfigValue {
            key: "extensions".to_string(),
            value: extensions.to_string(),
            valid: "a table holding only [extensions.required]".to_string(),
        });
    };
    if let Some(key) = extensions.keys().find(|key| *key != "required") {
        return Err(Error::RepoExtensionKeyNotAllowed {
            key: format!("extensions.{key}"),
        });
    }
    let Some(required) = extensions.get("required") else {
        return Ok(BTreeMap::new());
    };
    let Some(required) = required.as_table() else {
        return Err(Error::InvalidConfigValue {
            key: "extensions.required".to_string(),
            value: required.to_string(),
            valid: "a table of <name> = \"<version range>\" entries".to_string(),
        });
    };
    required
        .iter()
        .map(|(name, value)| {
            let Some(range) = value.as_str() else {
                return Err(Error::InvalidConfigValue {
                    key: format!("extensions.required.{name}"),
                    value: value.to_string(),
                    valid: "a version range string such as \"^1\" — rdm.toml cannot name an \
                            extension's path or command; trust an executable with \
                            `rdm ext trust <name> --path <executable>`"
                        .to_string(),
                });
            };
            Ok((name.clone(), parse_required(name, range)?))
        })
        .collect()
}

/// Configuration stored in `rdm.toml` at the plan repo root.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Config {
    /// The default project to use when `--project` is not specified.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_project: Option<String>,

    /// Default output format (human, json, table, markdown).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_format: Option<String>,

    /// Git remote configuration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<RemoteConfig>,

    /// The default branch name (e.g. `"main"`): the base for review and
    /// land, and what `rdm info` reports.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_branch: Option<String>,

    /// HTTP server configuration (`[server]` table).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<ServerConfig>,

    /// The `[models]` table, kept as written so that rewriting the file
    /// keeps it. The models extension owns the table, reading and
    /// validating it from the file's text; core never reads or validates
    /// it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub models: Option<toml::Value>,

    /// Per-run refutation budget for the review engines: at most this many
    /// consolidated review units (distinct defects) are graded by a refuter
    /// per review run; the rest pass through un-refuted.
    ///
    /// Unset means the engine's built-in default (`DEFAULT_MAX_REFUTATIONS`)
    /// applies. `0` is a legal, meaningful value — "grade nothing" — and is
    /// NOT treated as unset. See [`resolve_max_refutations`] for the env and
    /// per-project overrides.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_refutations: Option<u64>,

    /// Autonomous dispatch-lane configuration (`[dispatch]` table).
    ///
    /// Repo-only — deliberately absent from [`GlobalConfig`], and carried
    /// through [`Config::with_global_defaults`] unchanged with no global
    /// fallback.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dispatch: Option<DispatchConfig>,

    /// Write-time gate configuration (`[gates]` table).
    ///
    /// Repo-only — deliberately absent from [`GlobalConfig`], and carried
    /// through [`Config::with_global_defaults`] unchanged with no global
    /// fallback.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gates: Option<GatesConfig>,

    /// Where the project's guidance documents are (`[guidance]` table).
    ///
    /// Repo-only — deliberately absent from [`GlobalConfig`], and carried
    /// through [`Config::with_global_defaults`] unchanged with no global
    /// fallback.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guidance: Option<GuidanceConfig>,

    /// Per-project overrides of the project-scopable keys, keyed by project
    /// name (`[projects.<name>]` tables).
    ///
    /// Repo-only, and carried through [`Config::with_global_defaults`]
    /// unchanged. Resolve a value through [`resolve_scoped_value`] rather than
    /// reading this map directly, so every consumer applies the same
    /// precedence.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub projects: BTreeMap<String, ProjectOverrides>,

    /// The minimum rdm version allowed to operate on this plan repo, as
    /// spelled in `rdm.toml` (a strict semantic version such as `0.25.0`).
    ///
    /// Repo-only — deliberately absent from [`GlobalConfig`], and carried
    /// through [`Config::with_global_defaults`] unchanged. Enforced by
    /// [`check_min_rdm_version`] before the config is loaded; kept here so
    /// config round trips preserve it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_rdm_version: Option<String>,

    /// The extensions this repo requires (`[extensions.required]`).
    ///
    /// Repo-only — the global config's `[extensions]` table says which
    /// executables are trusted, a different thing — and carried through
    /// [`Config::with_global_defaults`] unchanged. Enforced from the raw
    /// TOML by [`required_extensions`] before any command runs; kept here
    /// so config round trips preserve it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extensions: Option<RepoExtensionsConfig>,
}

impl Config {
    /// Parses a `Config` from a TOML string.
    ///
    /// # Errors
    ///
    /// Returns [`Error::ConfigParse`] if the string is not valid TOML or does
    /// not match the expected config schema. Returns [`Error::InvalidConfigValue`]
    /// if a field value fails validation.
    pub fn from_toml(s: &str) -> Result<Self> {
        let config: Self = toml::from_str(s)?;
        config.validate()?;
        Ok(config)
    }

    /// Serializes the config to a TOML string.
    ///
    /// # Errors
    ///
    /// Returns [`Error::ConfigSerialize`] if serialization fails.
    pub fn to_toml(&self) -> Result<String> {
        Ok(toml::to_string_pretty(self)?)
    }

    /// Validates the config values.
    ///
    /// # Errors
    ///
    /// Returns [`Error::InvalidConfigValue`] if `default_format` is set to an
    /// unrecognized value, or if `min_rdm_version` is set but is not a strict semantic version (see
    /// [`parse_min_rdm_version`]), or if an `[extensions.required]` entry's
    /// name is not lowercase kebab-case or its range is not a semantic
    /// version range.
    pub fn validate(&self) -> Result<()> {
        validate_format(&self.default_format)?;
        if let Some(v) = &self.min_rdm_version {
            parse_min_rdm_version(v)?;
        }
        if let Some(extensions) = &self.extensions {
            for (name, range) in &extensions.required {
                parse_required(name, range)?;
            }
        }
        Ok(())
    }

    /// Returns a new `Config` where `None` fields are filled from the
    /// given [`GlobalConfig`] defaults.
    ///
    /// Fields that are already `Some` in `self` are preserved. The
    /// `[models]` table is not merged: the result carries the repo's own
    /// (see [`Config::models`]).
    pub fn with_global_defaults(&self, global: &GlobalConfig) -> Config {
        Config {
            default_project: self
                .default_project
                .clone()
                .or_else(|| global.default_project.clone()),
            default_format: self
                .default_format
                .clone()
                .or_else(|| global.default_format.clone()),
            remote: self.remote.clone().or_else(|| global.remote.clone()),
            default_branch: self
                .default_branch
                .clone()
                .or_else(|| global.default_branch.clone()),
            server: self.server.clone(),
            // The models extension merges `[models]` from the two files
            // itself; core keeps the repo's table as written.
            models: self.models.clone(),
            // A repo `Some(0)` wins: `0` is a deliberate value, not "unset".
            max_refutations: self.max_refutations.or(global.max_refutations),
            // Repo-only: no global fallback exists to fall back TO.
            dispatch: self.dispatch.clone(),
            gates: self.gates.clone(),
            guidance: self.guidance.clone(),
            // The global config has no project layer.
            projects: self.projects.clone(),
            // Repo-only: a format floor describes the repo, not the machine.
            min_rdm_version: self.min_rdm_version.clone(),
            // Repo-only: what the repo requires, not what the machine trusts.
            extensions: self.extensions.clone(),
        }
    }

    /// Returns the plan-repo-wide value of a project-scopable `key`, in the
    /// string form `rdm config get` prints (booleans as `true`/`false`).
    ///
    /// Returns `None` when the key is unset, or is not one of
    /// [`PROJECT_SCOPABLE_KEYS`].
    #[must_use]
    pub fn scopable_value(&self, key: &str) -> Option<String> {
        scopable_field(
            key,
            ScopableFields {
                default_branch: &self.default_branch,
                dispatch: &self.dispatch,
                gates: &self.gates,
                max_refutations: self.max_refutations,
                guidance: &self.guidance,
            },
        )
    }
}

/// Resolves a project-scopable `key` for `project`, returning the value and
/// where it came from.
///
/// This is the single project-aware resolution rule: `rdm config get`/`list`
/// and every consumer of a project-scopable key read through it, so what
/// `config get` reports and what a consumer does never disagree.
///
/// Precedence:
///
/// 1. The environment: for `gates.reviewed` only, `RDM_REVIEWED_GATE` — the
///    variable the `reviewed` gate has always honored, so it comes first;
///    then the
///    generic `RDM_<KEY>` (dots become underscores, e.g.
///    `RDM_DISPATCH_VERIFY`). Every value of the boolean key
///    (`gates.reviewed`) must be the literal `"true"` or `"false"`; a
///    `max_refutations` value must parse under [`parse_max_refutations`] and
///    is returned as its canonical number (`" +4 "` becomes `"4"`); other
///    keys' values are returned raw.
/// 2. `repo.projects[project]`, when `project` is `Some`.
/// 3. The plan-repo-wide value in `repo`.
/// 4. `global`, only for keys not in [`REPO_ONLY_KEYS`].
/// 5. `None` — typed defaults belong to the consumer.
///
/// `dispatch.verify` and `guidance.documents` are trimmed at every layer
/// (environment, project, repo), and a blank value at any layer counts as
/// unset, so resolution falls through to the next layer; blank everywhere
/// resolves to `None`. A blank `RDM_MAX_REFUTATIONS` is likewise unset. A
/// `max_refutations` of `0` is a value, not unset.
///
/// `repo` must be the repo config as read from `rdm.toml`, not one already
/// merged with the global config, or step 4's repo-only rule is bypassed.
/// `env` is injected so the rule stays a pure function; pass
/// `|k| std::env::var(k).ok()` for the process environment.
///
/// # Errors
///
/// Returns [`Error::KeyNotProjectScopable`] if `key` is not one of
/// [`PROJECT_SCOPABLE_KEYS`], and [`Error::InvalidConfigValue`] (naming the
/// variable) if an environment override of a boolean key is anything other
/// than the literal `"true"` or `"false"`, or if `RDM_MAX_REFUTATIONS` is not
/// a non-negative integer.
pub fn resolve_scoped_value(
    key: &str,
    project: Option<&str>,
    repo: &Config,
    global: &GlobalConfig,
    env: impl Fn(&str) -> Option<String>,
) -> Result<Option<ResolvedValue<String>>> {
    if !PROJECT_SCOPABLE_KEYS.contains(&key) {
        return Err(Error::KeyNotProjectScopable {
            key: key.to_string(),
        });
    }
    let found = |value: String, source: ConfigSource| Ok(Some(ResolvedValue { value, source }));

    if key == "gates.reviewed"
        && let Some(v) = env("RDM_REVIEWED_GATE")
    {
        return found(parse_reviewed_gate_env(&v)?.to_string(), ConfigSource::Env);
    }
    let generic_env = format!("RDM_{}", key.to_uppercase().replace('.', "_"));
    // Every layer's value passes through `present`: a blank `dispatch.verify`
    // at any layer is unset, so it falls through to the next layer instead of
    // letting a verification gate pass without running anything, and a blank
    // `guidance.documents` likewise, since it could match nothing. A blank
    // `max_refutations` (only the env layer can be blank) is unset too.
    let present = |v: String| match key {
        "dispatch.verify" | "guidance.documents" => {
            let t = v.trim();
            (!t.is_empty()).then(|| t.to_string())
        }
        "max_refutations" => (!v.trim().is_empty()).then_some(v),
        _ => Some(v),
    };
    let generic = env(&generic_env).and_then(present);
    if let Some(v) = generic {
        let v = match key {
            "gates.reviewed" => parse_bool_env(&generic_env, &v)?.to_string(),
            "max_refutations" => parse_max_refutations(&generic_env, &v)?.to_string(),
            _ => v,
        };
        return found(v, ConfigSource::Env);
    }
    if let Some(v) = project
        .and_then(|p| repo.projects.get(p))
        .and_then(|o| o.value(key))
        .and_then(present)
    {
        return found(v, ConfigSource::Project);
    }
    if let Some(v) = repo.scopable_value(key).and_then(present) {
        return found(v, ConfigSource::Repo);
    }
    if !REPO_ONLY_KEYS.contains(&key) {
        let global_value = match key {
            "default_branch" => global.default_branch.clone(),
            "max_refutations" => global.max_refutations.map(|n| n.to_string()),
            _ => None,
        };
        if let Some(v) = global_value {
            return found(v, ConfigSource::Global);
        }
    }
    Ok(None)
}

/// Loads `<plan_root>/rdm.toml` and resolves a project-scopable `key` for
/// `project` through [`resolve_scoped_value`], reading the process
/// environment.
///
/// The entry point for callers that hold a plan root but no already-loaded
/// [`Config`], such as the HTTP server. A missing or malformed `rdm.toml`
/// counts as the default config.
///
/// # Errors
///
/// Returns the same errors as [`resolve_scoped_value`].
pub fn resolve_scoped_value_at(
    plan_root: &Path,
    global: &GlobalConfig,
    key: &str,
    project: Option<&str>,
) -> Result<Option<ResolvedValue<String>>> {
    resolve_scoped_value_at_with_env(plan_root, global, key, project, |k| std::env::var(k).ok())
}

fn resolve_scoped_value_at_with_env(
    plan_root: &Path,
    global: &GlobalConfig,
    key: &str,
    project: Option<&str>,
    env: impl Fn(&str) -> Option<String>,
) -> Result<Option<ResolvedValue<String>>> {
    let config = std::fs::read_to_string(plan_root.join(REPO_CONFIG_FILE))
        .ok()
        .and_then(|c| Config::from_toml(&c).ok())
        .unwrap_or_default();
    resolve_scoped_value(key, project, &config, global, env)
}

/// Parses the `RDM_SERVER_QUICK_FILTERS` env var into a list of [`QuickFilter`].
///
/// Format: `Label1:tag1,Label2:tag2`. Whitespace around items and around the
/// `:` separator is trimmed. Returns `Ok(vec![])` if `value` is empty.
///
/// # Errors
///
/// Returns [`Error::InvalidConfigValue`] if any item does not contain a `:`
/// separator, or if either side of the `:` is empty after trimming.
pub fn parse_quick_filters_env(value: &str) -> Result<Vec<QuickFilter>> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    trimmed
        .split(',')
        .map(|item| {
            let (label, tag) = item
                .split_once(':')
                .ok_or_else(|| Error::InvalidConfigValue {
                    key: "RDM_SERVER_QUICK_FILTERS".to_string(),
                    value: item.to_string(),
                    valid: "Label:tag (comma-separated for multiple)".to_string(),
                })?;
            let label = label.trim();
            let tag = tag.trim();
            if label.is_empty() || tag.is_empty() {
                return Err(Error::InvalidConfigValue {
                    key: "RDM_SERVER_QUICK_FILTERS".to_string(),
                    value: item.to_string(),
                    valid: "Label:tag with non-empty label and tag".to_string(),
                });
            }
            Ok(QuickFilter {
                label: label.to_string(),
                tag: tag.to_string(),
            })
        })
        .collect()
}

/// Formats a list of [`QuickFilter`]s back into the `Label:tag,...` form
/// accepted by [`parse_quick_filters_env`].
///
/// Returns an empty string for an empty slice.
pub fn format_quick_filters(filters: &[QuickFilter]) -> String {
    filters
        .iter()
        .map(|f| format!("{}:{}", f.label, f.tag))
        .collect::<Vec<_>>()
        .join(",")
}

/// Parses a boolean env var override that accepts only the literal `"true"`
/// or `"false"`, naming `var` in the error.
fn parse_bool_env(var: &str, value: &str) -> Result<bool> {
    match value {
        "true" => Ok(true),
        "false" => Ok(false),
        other => Err(Error::InvalidConfigValue {
            key: var.to_string(),
            value: other.to_string(),
            valid: "true or false".to_string(),
        }),
    }
}

/// Parses the `RDM_REVIEWED_GATE` env var into a boolean.
///
/// Accepts only the literal, case-sensitive strings `"true"` and `"false"`:
/// this is a loud override rather than a fuzzy boolean parse, so a typo
/// (`"1"`, `"yes"`, `"True"`, an empty string) surfaces as an error instead
/// of silently resolving to `false` and quietly disabling the gate.
///
/// # Errors
///
/// Returns [`Error::InvalidConfigValue`] if `value` is anything other than
/// `"true"` or `"false"`.
pub fn parse_reviewed_gate_env(value: &str) -> Result<bool> {
    parse_bool_env("RDM_REVIEWED_GATE", value)
}

/// The name of the repo-level config file at a plan root.
pub const REPO_CONFIG_FILE: &str = "rdm.toml";

/// The name of the extension that enforces the `reviewed` transition gate:
/// the built-in `gates` extension (`rdm-ext-gates`).
pub const GATES_EXTENSION: &str = "gates";

/// The extensions a plan repo's `rdm.toml` requires without naming them:
/// [`GATES_EXTENSION`] at any version (`*`) whenever the `reviewed` gate is
/// enabled anywhere in the repo.
///
/// The gate is enabled when [`resolve_reviewed_gate`] resolves `true` for
/// the repo as a whole or for any `[projects.<name>]` table, with `env` as
/// the environment. A gate that is on but enforced by nothing would let
/// every `reviewed` write through, so the requirement makes a build without
/// the extension refuse the repo instead. It fails closed: an invalid
/// `RDM_REVIEWED_GATE`/`RDM_GATES_REVIEWED` value requires the extension
/// too. TOML that does not parse into a [`Config`] implies nothing, as
/// [`reviewed_gate_enabled_at`] reads it as the default config: an
/// unreadable config is never the thing that enables a gate.
///
/// ```
/// use rdm_core::config::{GATES_EXTENSION, implied_requirements};
///
/// let none = |_: &str| None;
/// let implied = implied_requirements("[gates]\nreviewed = true\n", none);
/// assert!(implied.contains_key(GATES_EXTENSION));
/// assert!(implied_requirements("", none).is_empty());
/// ```
#[must_use]
pub fn implied_requirements(
    rdm_toml: &str,
    env: impl Fn(&str) -> Option<String>,
) -> BTreeMap<String, semver::VersionReq> {
    let Ok(config) = Config::from_toml(rdm_toml) else {
        return BTreeMap::new();
    };
    let enabled =
        |project: Option<&str>| resolve_reviewed_gate(project, &config, &env).unwrap_or(true);
    let gated = enabled(None) || config.projects.keys().any(|p| enabled(Some(p)));
    if gated {
        BTreeMap::from([(GATES_EXTENSION.to_string(), semver::VersionReq::STAR)])
    } else {
        BTreeMap::new()
    }
}

/// Resolves whether the core-enforced `reviewed` transition gate is enforcing
/// for `project`.
///
/// This is the **single rule** every interface shares. `rdm-cli`, `rdm-server`
/// and any future front end call it (or [`reviewed_gate_enabled_at`]) rather
/// than re-deriving the precedence, so the surfaces can never disagree about
/// when the gate is on: an operator who sets `RDM_REVIEWED_GATE=true` gets the
/// same answer from `rdm phase update` and from a `PATCH /phases/{id}`.
///
/// It is a boolean projection of [`resolve_scoped_value`] for
/// `gates.reviewed`, so the precedence is that function's: `RDM_REVIEWED_GATE`
/// → the generic `RDM_GATES_REVIEWED` → `[projects.<project>] gates.reviewed`
/// → the plan-repo-wide `gates.reviewed` → `false`. `gates.reviewed` is
/// repo-only, so the global config is never read.
///
/// Defaulting to `false` is load-bearing: the gate is opt-in, so no existing
/// plan repo changes behavior on upgrade.
///
/// `repo` must be the repo config as read from `rdm.toml`, not one already
/// merged with the global config. `env` is injected so the rule stays a pure
/// function; pass `|k| std::env::var(k).ok()` for the process environment.
///
/// # Errors
///
/// Returns [`Error::InvalidConfigValue`] (naming the variable) if
/// `RDM_REVIEWED_GATE` or `RDM_GATES_REVIEWED` is set to anything other than
/// the literal `"true"` or `"false"` — a typo disables nothing silently.
pub fn resolve_reviewed_gate(
    project: Option<&str>,
    repo: &Config,
    env: impl Fn(&str) -> Option<String>,
) -> Result<bool> {
    resolve_scoped_bool(
        "gates.reviewed",
        project,
        repo,
        &GlobalConfig::default(),
        env,
    )
}

/// Resolves the default (trunk) branch name for `project`, with its source.
///
/// A projection of [`resolve_scoped_value`] for `default_branch`, so the
/// precedence is that function's: `RDM_DEFAULT_BRANCH` →
/// `[projects.<project>] default_branch` → the plan-repo-wide
/// `default_branch` → the global `default_branch` → `"main"` (reported as
/// [`ConfigSource::Default`]). A `None` project skips the project table.
///
/// `repo` must be the repo config as read from `rdm.toml`, not one already
/// merged with `global`. `env` is injected so the rule stays a pure function;
/// pass `|k| std::env::var(k).ok()` for the process environment.
///
/// # Examples
///
/// ```
/// use rdm_core::config::{resolve_default_branch, Config, ConfigSource, GlobalConfig};
///
/// let repo = Config::from_toml("[projects.a]\ndefault_branch = \"develop\"\n").unwrap();
/// let global = GlobalConfig::default();
///
/// let a = resolve_default_branch(Some("a"), &repo, &global, |_| None).unwrap();
/// assert_eq!(a.value, "develop");
/// assert_eq!(a.source, ConfigSource::Project);
///
/// let b = resolve_default_branch(Some("b"), &repo, &global, |_| None).unwrap();
/// assert_eq!(b.value, "main");
/// assert_eq!(b.source, ConfigSource::Default);
/// ```
///
/// # Errors
///
/// Returns the same errors as [`resolve_scoped_value`]; for `default_branch`
/// none of its error conditions apply.
pub fn resolve_default_branch(
    project: Option<&str>,
    repo: &Config,
    global: &GlobalConfig,
    env: impl Fn(&str) -> Option<String>,
) -> Result<ResolvedValue<String>> {
    Ok(
        resolve_scoped_value("default_branch", project, repo, global, env)?.unwrap_or_else(|| {
            ResolvedValue {
                value: "main".to_string(),
                source: ConfigSource::Default,
            }
        }),
    )
}

/// Where a project's guidance documents are when `guidance.documents` is
/// unset.
pub const DEFAULT_GUIDANCE_DOCUMENTS: &str = "docs/guidance/*.md";

/// Checks a `guidance.documents` value, returning it trimmed.
///
/// The value is a glob from the source repository's root. This refuses one
/// that could match no path there; whether it is a well-formed glob is
/// found when it is used, since core has no glob engine.
///
/// # Examples
///
/// ```
/// use rdm_core::config::check_guidance_documents;
///
/// assert_eq!(check_guidance_documents(" rules/**/*.md ").unwrap(), "rules/**/*.md");
/// assert!(check_guidance_documents("/rules/*.md").is_err());
/// ```
///
/// # Errors
///
/// Returns [`Error::InvalidConfigValue`] for a value that is blank, starts
/// with `/` or `!`, or has an empty, `.` or `..` segment (one trailing `/`,
/// meaning everything beneath, is allowed).
pub fn check_guidance_documents(value: &str) -> Result<String> {
    let glob = value.trim();
    let named = glob.strip_suffix('/').unwrap_or(glob);
    let matchless = glob.starts_with('!') || named.split('/').any(|s| matches!(s, "" | "." | ".."));
    if matchless {
        return Err(Error::InvalidConfigValue {
            key: "guidance.documents".to_string(),
            value: value.to_string(),
            valid: "a glob relative to the source repository's root, such as \
                    docs/guidance/*.md, with no leading `/` or `!` and no empty, `.` or `..` \
                    segment"
                .to_string(),
        });
    }
    Ok(glob.to_string())
}

/// Resolves the glob matching `project`'s guidance documents, with its
/// source.
///
/// A projection of [`resolve_scoped_value`] for `guidance.documents`, so the
/// precedence is that function's: `RDM_GUIDANCE_DOCUMENTS` →
/// `[projects.<project>.guidance] documents` → the plan-repo-wide
/// `[guidance] documents` → [`DEFAULT_GUIDANCE_DOCUMENTS`] (reported as
/// [`ConfigSource::Default`]). A blank value at any layer is unset, and the
/// key is repo-only, so `global` never supplies one.
///
/// `repo` must be the repo config as read from `rdm.toml`, not one already
/// merged with `global`. `env` is injected so the rule stays a pure function;
/// pass `|k| std::env::var(k).ok()` for the process environment.
///
/// # Examples
///
/// ```
/// use rdm_core::config::{resolve_guidance_documents, Config, ConfigSource, GlobalConfig};
///
/// let repo = Config::from_toml("[projects.a.guidance]\ndocuments = \"rules/*.md\"\n").unwrap();
/// let global = GlobalConfig::default();
///
/// let a = resolve_guidance_documents(Some("a"), &repo, &global, |_| None).unwrap();
/// assert_eq!((a.value.as_str(), a.source), ("rules/*.md", ConfigSource::Project));
///
/// let b = resolve_guidance_documents(Some("b"), &repo, &global, |_| None).unwrap();
/// assert_eq!((b.value.as_str(), b.source), ("docs/guidance/*.md", ConfigSource::Default));
/// ```
///
/// # Errors
///
/// The error of [`check_guidance_documents`], from whichever layer the value
/// came.
pub fn resolve_guidance_documents(
    project: Option<&str>,
    repo: &Config,
    global: &GlobalConfig,
    env: impl Fn(&str) -> Option<String>,
) -> Result<ResolvedValue<String>> {
    match resolve_scoped_value("guidance.documents", project, repo, global, env)? {
        Some(ResolvedValue { value, source }) => Ok(ResolvedValue {
            value: check_guidance_documents(&value)?,
            source,
        }),
        None => Ok(ResolvedValue {
            value: DEFAULT_GUIDANCE_DOCUMENTS.to_string(),
            source: ConfigSource::Default,
        }),
    }
}

/// Resolves a boolean project-scopable key, mapping "unset everywhere" to
/// `false`.
///
/// Config layers come from typed `bool` fields and env values were already
/// validated by [`resolve_scoped_value`], so the resolved string is always
/// `"true"` or `"false"`.
fn resolve_scoped_bool(
    key: &str,
    project: Option<&str>,
    repo: &Config,
    global: &GlobalConfig,
    env: impl Fn(&str) -> Option<String>,
) -> Result<bool> {
    Ok(resolve_scoped_value(key, project, repo, global, env)?
        .is_some_and(|resolved| resolved.value == "true"))
}

/// The environment variable that overrides the `max_refutations` config key.
pub const MAX_REFUTATIONS_ENV: &str = "RDM_MAX_REFUTATIONS";

/// Parses one `max_refutations` value with exactly the grammar the review
/// engine's `resolveRefutationBudget` accepts for a string: surrounding
/// whitespace is trimmed, a single leading `+` is allowed, and the rest must
/// be ASCII digits forming a non-negative integer. A leading `-` is rejected
/// (the engine rejects `-0` too), as is anything else.
///
/// `key` names the source in the error so a malformed override is actionable.
///
/// # Errors
///
/// Returns [`Error::InvalidConfigValue`] if `value` is not in that grammar or
/// does not fit in a `u64`.
pub fn parse_max_refutations(key: &str, value: &str) -> Result<u64> {
    let trimmed = value.trim();
    let digits = trimmed.strip_prefix('+').unwrap_or(trimmed);
    let invalid = || Error::InvalidConfigValue {
        key: key.to_string(),
        value: value.to_string(),
        valid: "a non-negative integer (0 means grade nothing)".to_string(),
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(invalid());
    }
    digits.parse::<u64>().map_err(|_| invalid())
}

/// Parses `value` as a setting of `rdm serve` that is on or off: `1` or
/// `true`, `0` or `false`. `key` names the source in the error.
///
/// # Errors
///
/// Returns [`Error::InvalidConfigValue`] for anything else.
///
/// # Examples
///
/// ```
/// use rdm_core::config::parse_switch;
///
/// assert!(parse_switch("server.allow_sync", "true")?);
/// assert!(!parse_switch("server.allow_sync", "0")?);
/// assert!(parse_switch("server.allow_sync", "yes").is_err());
/// # Ok::<(), rdm_core::error::Error>(())
/// ```
pub fn parse_switch(key: &str, value: &str) -> Result<bool> {
    match value {
        "1" | "true" => Ok(true),
        "0" | "false" => Ok(false),
        _ => Err(Error::InvalidConfigValue {
            key: key.to_string(),
            value: without_url(value),
            valid: "true, false, 1 or 0".to_string(),
        }),
    }
}

/// Parses `value` as how many seconds a fetch, pull or push of `rdm serve`
/// may take, from 1 to 3600. `key` names the source in the error.
///
/// # Errors
///
/// Returns [`Error::InvalidConfigValue`] for anything else.
///
/// # Examples
///
/// ```
/// use rdm_core::config::parse_sync_timeout;
///
/// assert_eq!(parse_sync_timeout("server.sync_timeout", "90")?, 90);
/// assert!(parse_sync_timeout("server.sync_timeout", "0").is_err());
/// # Ok::<(), rdm_core::error::Error>(())
/// ```
pub fn parse_sync_timeout(key: &str, value: &str) -> Result<u64> {
    parse_seconds(key, value, 3600)
}

/// Parses `value` as how many seconds the authorization hook of `rdm serve`
/// has for an answer, from 1 to 60. `key` names the source in the error.
///
/// # Errors
///
/// Returns [`Error::InvalidConfigValue`] for anything else.
///
/// # Examples
///
/// ```
/// use rdm_core::config::parse_hook_timeout;
///
/// assert_eq!(parse_hook_timeout("server.access.hook_timeout", "10")?, 10);
/// assert!(parse_hook_timeout("server.access.hook_timeout", "0").is_err());
/// # Ok::<(), rdm_core::error::Error>(())
/// ```
pub fn parse_hook_timeout(key: &str, value: &str) -> Result<u64> {
    parse_seconds(key, value, 60)
}

/// Parses `value` as a number of seconds from 1 to `most`.
fn parse_seconds(key: &str, value: &str, most: u64) -> Result<u64> {
    value
        .parse()
        .ok()
        .filter(|secs| (1..=most).contains(secs))
        .ok_or_else(|| Error::InvalidConfigValue {
            key: key.to_string(),
            value: without_url(value),
            valid: format!("a number of seconds from 1 to {most}"),
        })
}

/// Resolves the per-run refutation budget for `project`, with its source.
///
/// A projection of [`resolve_scoped_value`] for `max_refutations`, so the
/// precedence is that function's: `RDM_MAX_REFUTATIONS` →
/// `[projects.<project>] max_refutations` → the plan-repo-wide
/// `max_refutations` → the global `max_refutations` → `None`. `None` means
/// unset: the caller omits the value and the review engine applies its own
/// `DEFAULT_MAX_REFUTATIONS`. A `None` project skips the project table.
///
/// A set-but-blank env value counts as unset. Any other env value must parse
/// under [`parse_max_refutations`], the same grammar the engine's
/// `resolveRefutationBudget` accepts.
///
/// `0` is a meaningful value ("grade nothing, pass every unit through
/// un-refuted"), not unset, and resolves to `0` from any layer.
///
/// `repo` must be the repo config as read from `rdm.toml`, not one already
/// merged with `global`. `env` is injected so the rule stays a pure function;
/// pass `|k| std::env::var(k).ok()` for the process environment.
///
/// # Examples
///
/// ```
/// use rdm_core::config::{resolve_max_refutations, Config, ConfigSource, GlobalConfig};
///
/// let repo = Config::from_toml("max_refutations = 5\n\n[projects.a]\nmax_refutations = 0\n")
///     .unwrap();
/// let global = GlobalConfig::default();
///
/// let a = resolve_max_refutations(Some("a"), &repo, &global, |_| None).unwrap().unwrap();
/// assert_eq!((a.value, a.source), (0, ConfigSource::Project));
///
/// let b = resolve_max_refutations(Some("b"), &repo, &global, |_| None).unwrap().unwrap();
/// assert_eq!((b.value, b.source), (5, ConfigSource::Repo));
/// ```
///
/// # Errors
///
/// Returns [`Error::InvalidConfigValue`] naming `RDM_MAX_REFUTATIONS` if the
/// env value is set, non-blank, and not a non-negative integer.
pub fn resolve_max_refutations(
    project: Option<&str>,
    repo: &Config,
    global: &GlobalConfig,
    env: impl Fn(&str) -> Option<String>,
) -> Result<Option<ResolvedValue<u64>>> {
    resolve_scoped_value("max_refutations", project, repo, global, env)?
        .map(|resolved| {
            Ok(ResolvedValue {
                value: parse_max_refutations("max_refutations", &resolved.value)?,
                source: resolved.source,
            })
        })
        .transpose()
}

/// Loads `<plan_root>/rdm.toml` and resolves the `reviewed`-gate flag for
/// `project` through [`resolve_reviewed_gate`], reading the process
/// environment.
///
/// This is the entry point for callers that hold a plan root but no
/// already-loaded [`Config`] — the HTTP server, which re-reads the key on each
/// mutation so an operator toggling the gate need not restart a long-lived
/// process. A missing or malformed `rdm.toml` resolves as the default config,
/// so it never enables the gate: the gate is opt-in, and an unreadable config
/// must never be the thing that turns it on.
///
/// # Errors
///
/// Returns the same errors as [`resolve_reviewed_gate`].
pub fn reviewed_gate_enabled_at(plan_root: &Path, project: &str) -> Result<bool> {
    reviewed_gate_enabled_at_with_env(plan_root, project, |k| std::env::var(k).ok())
}

fn reviewed_gate_enabled_at_with_env(
    plan_root: &Path,
    project: &str,
    env: impl Fn(&str) -> Option<String>,
) -> Result<bool> {
    let config = std::fs::read_to_string(plan_root.join(REPO_CONFIG_FILE))
        .ok()
        .and_then(|c| Config::from_toml(&c).ok())
        .unwrap_or_default();
    resolve_reviewed_gate(Some(project), &config, env)
}

/// The remotes a plan repo's config names for its version-control
/// operations, which every interface sets on the call context of the
/// host's plan-repo operations (`repo.status`, `remote.fetch` and the
/// rest).
///
/// # Examples
///
/// ```
/// use rdm_core::config::{Config, ConfiguredRemotes, GlobalConfig, RemoteConfig};
///
/// let global = GlobalConfig {
///     remote: Some(RemoteConfig { default: Some("origin".to_string()) }),
///     ..Default::default()
/// };
/// let remotes = ConfiguredRemotes::new(&Config::default(), &global);
/// assert_eq!(remotes.status, None);
/// assert_eq!(remotes.default.as_deref(), Some("origin"));
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConfiguredRemotes {
    /// The remote `rdm status` reports sync against: the plan repo's own
    /// `remote.default`. A global `remote.default` never sets it, so a
    /// machine-wide default does not change what a repo's status reports.
    pub status: Option<String>,
    /// The remote `rdm remote fetch`, `push` and `pull` use when none is
    /// named: `remote.default`, the global config's filling in when the
    /// plan repo sets no `[remote]` table.
    pub default: Option<String>,
}

impl ConfiguredRemotes {
    /// The remotes `repo`, a plan repo's `rdm.toml` as written, and
    /// `global`, the global config, name.
    #[must_use]
    pub fn new(repo: &Config, global: &GlobalConfig) -> ConfiguredRemotes {
        let named = |config: &Config| {
            config
                .remote
                .as_ref()
                .and_then(|remote| remote.default.clone())
        };
        ConfiguredRemotes {
            status: named(repo),
            default: named(&repo.with_global_defaults(global)),
        }
    }

    /// The remotes `<plan_root>/rdm.toml` and the global config file
    /// ([`crate::root::load_global_config`]) name, read now.
    ///
    /// The entry point for callers that hold a plan root but no loaded
    /// config — the HTTP server, which reads them on each call so a
    /// long-lived process sees a `remote.default` set after it started. A
    /// missing or malformed file names no remote.
    #[must_use]
    pub fn at(plan_root: &Path) -> ConfiguredRemotes {
        let repo = std::fs::read_to_string(plan_root.join(REPO_CONFIG_FILE))
            .ok()
            .and_then(|c| Config::from_toml(&c).ok())
            .unwrap_or_default();
        ConfiguredRemotes::new(&repo, &crate::root::load_global_config())
    }
}

/// Validates that a `default_format` value (if present) is one of the known formats.
fn validate_format(format: &Option<String>) -> Result<()> {
    if let Some(f) = format
        && !VALID_FORMATS.contains(&f.as_str())
    {
        return Err(Error::InvalidConfigValue {
            key: "default_format".to_string(),
            value: f.clone(),
            valid: VALID_FORMATS.join(", "),
        });
    }
    Ok(())
}

/// The `rdm.toml` key declaring the minimum rdm version for a plan repo.
const MIN_RDM_VERSION_KEY: &str = "min_rdm_version";

/// Parses a `min_rdm_version` value as a strict semantic version.
///
/// # Errors
///
/// Returns [`Error::InvalidConfigValue`] if `value` is not a strict semantic
/// version (no `v` prefix, no surrounding whitespace, all three components).
pub fn parse_min_rdm_version(value: &str) -> Result<semver::Version> {
    semver::Version::parse(value).map_err(|_| invalid_min_rdm_version(value))
}

fn invalid_min_rdm_version(value: &str) -> Error {
    Error::InvalidConfigValue {
        key: MIN_RDM_VERSION_KEY.to_string(),
        value: value.to_string(),
        valid: "a semantic version such as 0.25.0".to_string(),
    }
}

/// Refuses a plan repo whose `rdm.toml` declares a `min_rdm_version` newer
/// than this rdm.
///
/// Reads only the `min_rdm_version` key from the raw TOML, so it runs before
/// (and independently of) [`Config::from_toml`]: a newer repo's other keys
/// cannot mask the version refusal. TOML that does not parse at all, or a
/// file without the key, is accepted — the existing config loaders handle it.
///
/// # Errors
///
/// Returns [`Error::RepoRequiresNewerRdm`] if the declared minimum is above
/// this rdm's version (a pre-release sorts below its release), and
/// [`Error::InvalidConfigValue`] if the key is present but malformed.
pub fn check_min_rdm_version(rdm_toml: &str) -> Result<()> {
    check_min_rdm_version_against(rdm_toml, &running_version())
}

/// The first rdm release that reads roadmap `phases` and `dependencies`
/// spelled as `rdm:` links.
///
/// A repo rdm has written a link-spelled reference into declares at least
/// this version (see [`links_min_rdm_version`]), so a release that guards
/// `min_rdm_version` but cannot read links refuses the repo instead of
/// misreading it.
pub const LINKS_MIN_RDM_VERSION: &str = "0.24.2";

/// The version of this rdm.
fn running_version() -> semver::Version {
    semver::Version::parse(env!("CARGO_PKG_VERSION"))
        .expect("the crate version is a valid semantic version")
}

/// The minimum rdm version this rdm stamps into a repo when it writes a
/// link-spelled reference: [`LINKS_MIN_RDM_VERSION`], or this rdm's own
/// version when that is lower (a development build), so the stamp never
/// locks out the rdm that wrote it.
pub fn links_min_rdm_version() -> semver::Version {
    links_floor_for(&running_version())
}

/// [`links_min_rdm_version`] for an rdm running as `running`.
fn links_floor_for(running: &semver::Version) -> semver::Version {
    let floor = semver::Version::parse(LINKS_MIN_RDM_VERSION)
        .expect("LINKS_MIN_RDM_VERSION is a valid semantic version");
    if floor.cmp_precedence(running) == std::cmp::Ordering::Greater {
        running.clone()
    } else {
        floor
    }
}

/// The `min_rdm_version` key alone, with where its value sits in the source.
#[derive(Deserialize)]
struct MinRdmVersionProbe {
    min_rdm_version: Option<toml::Spanned<toml::Value>>,
}

/// Raises the `min_rdm_version` declared by `rdm_toml` to at least `floor`.
///
/// Returns `Ok(None)` when the declared minimum is already at or above
/// `floor` — the value is never lowered, and an equal value is not
/// rewritten. Otherwise returns the new file text, changed only where the
/// value is: an existing value is replaced in place, and an absent key is
/// added as the first line. Comments, key order, tables, and keys rdm does
/// not know are kept byte for byte.
///
/// ```
/// use rdm_core::config::raise_min_rdm_version;
///
/// let floor = semver::Version::new(0, 24, 2);
/// let raised = raise_min_rdm_version("# repo\nmin_rdm_version = \"0.1.0\"\n", &floor).unwrap();
/// assert_eq!(raised.as_deref(), Some("# repo\nmin_rdm_version = \"0.24.2\"\n"));
/// assert_eq!(raise_min_rdm_version("min_rdm_version = \"1.0.0\"\n", &floor).unwrap(), None);
/// ```
///
/// # Errors
///
/// Returns [`Error::ConfigParse`] if `rdm_toml` is not valid TOML, and
/// [`Error::InvalidConfigValue`] if the declared `min_rdm_version` is not a
/// string holding a semantic version.
pub fn raise_min_rdm_version(rdm_toml: &str, floor: &semver::Version) -> Result<Option<String>> {
    let probe: MinRdmVersionProbe = toml::from_str(rdm_toml)?;
    let stamped = format!("\"{floor}\"");
    let Some(spanned) = probe.min_rdm_version else {
        return Ok(Some(format!(
            "{MIN_RDM_VERSION_KEY} = {stamped}\n{rdm_toml}"
        )));
    };
    let Some(spelled) = spanned.get_ref().as_str() else {
        return Err(invalid_min_rdm_version(&spanned.get_ref().to_string()));
    };
    let declared = parse_min_rdm_version(spelled)?;
    if declared.cmp_precedence(floor) != std::cmp::Ordering::Less {
        return Ok(None);
    }
    let span = spanned.span();
    Ok(Some(format!(
        "{}{stamped}{}",
        &rdm_toml[..span.start],
        &rdm_toml[span.end..]
    )))
}

fn check_min_rdm_version_against(rdm_toml: &str, running: &semver::Version) -> Result<()> {
    let Ok(table) = rdm_toml.parse::<toml::Table>() else {
        return Ok(());
    };
    let Some(value) = table.get(MIN_RDM_VERSION_KEY) else {
        return Ok(());
    };
    let Some(spelled) = value.as_str() else {
        return Err(invalid_min_rdm_version(&value.to_string()));
    };
    let required = parse_min_rdm_version(spelled)?;
    if required.cmp_precedence(running) == std::cmp::Ordering::Greater {
        return Err(Error::RepoRequiresNewerRdm {
            required: spelled.to_string(),
            running: running.to_string(),
        });
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Key-by-key access: `rdm config get`/`list`/`set` and the `config.*`
// operations read and write configuration one named key at a time.
// ---------------------------------------------------------------------------

/// Config keys rdm once read and no longer does. A config file that still
/// sets one loads, because unknown keys are ignored; [`validate_key`] names
/// it as retired rather than as a typo.
pub const RETIRED_KEYS: &[&str] = &["plan_review", "hook_timeout_secs"];

/// Validates that `key` is one of [`KNOWN_KEYS`].
///
/// # Errors
///
/// Returns [`Error::RetiredConfigKey`] if `key` is one of [`RETIRED_KEYS`],
/// and [`Error::UnknownConfigKey`] if it is otherwise not a known key.
pub fn validate_key(key: &str) -> Result<()> {
    if RETIRED_KEYS.contains(&key) {
        return Err(Error::RetiredConfigKey {
            key: key.to_string(),
        });
    }
    if !KNOWN_KEYS.contains(&key) {
        return Err(Error::UnknownConfigKey {
            key: key.to_string(),
        });
    }
    Ok(())
}

/// Whether `key` may be overridden per project ([`PROJECT_SCOPABLE_KEYS`]).
#[must_use]
pub fn is_scopable(key: &str) -> bool {
    PROJECT_SCOPABLE_KEYS.contains(&key)
}

/// Whether `key` may only be set in the global config ([`GLOBAL_ONLY_KEYS`]).
#[must_use]
pub fn is_global_only(key: &str) -> bool {
    GLOBAL_ONLY_KEYS.contains(&key)
}

/// The generic `RDM_<KEY>` environment override of `key`: upper-cased, with
/// dots as underscores (`dispatch.verify` → `RDM_DISPATCH_VERIFY`).
#[must_use]
pub fn env_key(key: &str) -> String {
    format!("RDM_{}", key.to_uppercase().replace('.', "_"))
}

/// The value of `key` in a repo config, in the string form `rdm config get`
/// prints, or `None` when it is unset there (or not a repo key).
#[must_use]
pub fn repo_value(config: &Config, key: &str) -> Option<String> {
    match key {
        "default_project" => config.default_project.clone(),
        "default_format" => config.default_format.clone(),
        "remote.default" => config.remote.as_ref().and_then(|r| r.default.clone()),
        "default_branch" | "dispatch.verify" | "gates.reviewed" | "max_refutations"
        | "guidance.documents" => config.scopable_value(key),
        // NOTE: a malformed RDM_SERVER_QUICK_FILTERS env value is echoed
        // back raw with "(source: environment variable)" by the generic
        // resolution chain in [`resolve_key`] — a pre-existing quirk of how
        // config get/list check the env var directly, shared with every
        // other key.
        "min_rdm_version" => config.min_rdm_version.clone(),
        "server.quick_filters" => config
            .server
            .as_ref()
            .map(|s| format_quick_filters(&s.quick_filters)),
        _ => None,
    }
}

/// The value of `key` in the global config, in the string form `rdm config
/// get` prints, or `None` when it is unset there (or not a global key).
#[must_use]
pub fn global_value(config: &GlobalConfig, key: &str) -> Option<String> {
    match key {
        "root" => config.root.as_ref().map(|p| p.display().to_string()),
        "default_project" => config.default_project.clone(),
        "default_format" => config.default_format.clone(),
        "remote.default" => config.remote.as_ref().and_then(|r| r.default.clone()),
        "default_branch" => config.default_branch.clone(),
        "max_refutations" => config.max_refutations.map(|n| n.to_string()),
        "server.allow_sync" => config.server.as_ref()?.allow_sync.map(|on| on.to_string()),
        "server.sync_timeout" => config.server.as_ref()?.sync_timeout.map(|n| n.to_string()),
        _ => {
            let name = key.strip_prefix("server.access.")?;
            let access = config.server.as_ref()?.access.as_ref()?;
            access.field(name).map(|value| shown(key, value))
        }
    }
}

/// Resolves `key` across the repo and global configs only: the repo value,
/// else the global one, else `None`. No environment layer, no project layer.
#[must_use]
pub fn resolve_unscoped(
    key: &str,
    repo: &Config,
    global: &GlobalConfig,
) -> Option<ResolvedValue<String>> {
    if let Some(value) = repo_value(repo, key) {
        return Some(ResolvedValue {
            value,
            source: ConfigSource::Repo,
        });
    }
    global_value(global, key).map(|value| ResolvedValue {
        value,
        source: ConfigSource::Global,
    })
}

/// Resolves one configuration key the way `rdm config get` reports it.
///
/// - A project-scopable key resolves through [`resolve_scoped_value`], for
///   `project` when given.
/// - Any other key refuses a `project`; otherwise its generic `RDM_<KEY>`
///   override ([`env_key`]) wins, else [`resolve_unscoped`].
///
/// `repo` supplies the repo config as read from `rdm.toml` (not merged with
/// `global`); it is called only when a layer needs it, so a key an
/// environment override decides never reads `rdm.toml`. `env` is injected so
/// the rule stays a pure function; pass `|k| std::env::var(k).ok()` for the
/// process environment.
///
/// # Errors
///
/// Returns the errors of [`validate_key`] for an unknown or retired key,
/// [`Error::KeyNotProjectScopable`] if `project` is given for a key that is
/// not project-scopable, and the errors of [`resolve_scoped_value`].
pub fn resolve_key(
    key: &str,
    project: Option<&str>,
    repo: impl FnOnce() -> Config,
    global: &GlobalConfig,
    env: impl Fn(&str) -> Option<String>,
) -> Result<Option<ResolvedValue<String>>> {
    validate_key(key)?;
    if is_scopable(key) {
        return resolve_scoped_value(key, project, &repo(), global, env);
    }
    if project.is_some() {
        return Err(Error::KeyNotProjectScopable {
            key: key.to_string(),
        });
    }
    if let Some(value) = env(&env_key(key)) {
        return Ok(Some(ResolvedValue {
            value: shown(key, value),
            source: ConfigSource::Env,
        }));
    }
    Ok(resolve_unscoped(key, &repo(), global))
}

/// `value`, of `key`, without what may not be shown of it: the path and query
/// of `server.access.hook` ([`HookUrl`]), also when that URL was given to one
/// of the settings beside it, which take none.
///
/// A value of the user's configuration or the environment is shown to more
/// than the user: `rdm serve` answers `config.get` and `config.list` to
/// whoever may read.
#[must_use]
pub fn shown(key: &str, value: String) -> String {
    match key {
        "server.access.hook" => HookUrl::from(value).to_string(),
        "server.access.cloudflare"
        | "server.access.hook_headers"
        | "server.access.hook_timeout" => without_url(&value),
        _ => value,
    }
}

/// Resolves every key `rdm config list` lists, in its order, through
/// [`resolve_key`]: the [`PROJECT_SCOPABLE_KEYS`] when `project` is given
/// (`--project` narrows the listing to the keys it can resolve), else every
/// one of [`KNOWN_KEYS`].
///
/// One key's failure (an invalid environment override, say) is that key's
/// entry, so it never hides the other keys' values.
pub fn resolve_keys(
    project: Option<&str>,
    repo: &Config,
    global: &GlobalConfig,
    env: impl Fn(&str) -> Option<String>,
) -> Vec<(&'static str, Result<Option<ResolvedValue<String>>>)> {
    let keys = if project.is_some() {
        PROJECT_SCOPABLE_KEYS
    } else {
        KNOWN_KEYS
    };
    keys.iter()
        .map(|key| {
            (
                *key,
                resolve_key(key, project, || repo.clone(), global, &env),
            )
        })
        .collect()
}

/// Checks that `key` may be written to the repo config, or to `project`'s
/// `[projects.<name>]` overrides when `project` is given, before any value
/// is looked at.
///
/// # Errors
///
/// Returns the errors of [`validate_key`];
/// [`Error::KeyNotProjectScopable`] for a `project` write of a key that is
/// not project-scopable; and [`Error::ConfigKeyGlobalOnly`] for a repo write
/// of a global-only key.
pub fn check_settable(key: &str, project: Option<&str>) -> Result<()> {
    validate_key(key)?;
    match project {
        Some(_) if !is_scopable(key) => Err(Error::KeyNotProjectScopable {
            key: key.to_string(),
        }),
        None if is_global_only(key) => Err(Error::ConfigKeyGlobalOnly {
            key: key.to_string(),
        }),
        _ => Ok(()),
    }
}

/// Sets `key` to `value` in a repo config, or in `project`'s
/// `[projects.<name>]` overrides when `project` is given, validating the
/// value as `rdm config set` does. Save the result with
/// [`crate::io::save_config`].
///
/// # Errors
///
/// Returns the errors of [`check_settable`], and an error naming the problem
/// when `value` is not valid for `key`: [`Error::InvalidConfigValue`],
/// [`Error::InvalidConfigBool`], [`Error::EmptyVerifyCommand`],
/// [`Error::InvalidQuickFilters`] or [`Error::MinRdmVersionTooNew`].
pub fn set_key(config: &mut Config, key: &str, value: &str, project: Option<&str>) -> Result<()> {
    check_settable(key, project)?;
    match project {
        Some(project) => set_project_field(
            config.projects.entry(project.to_string()).or_default(),
            key,
            value,
        ),
        None => set_repo_field(config, key, value),
    }
}

/// Sets a field on a repo config by key name, with validation.
fn set_repo_field(config: &mut Config, key: &str, value: &str) -> Result<()> {
    match key {
        "default_project" => config.default_project = Some(value.to_string()),
        "default_format" => {
            config.default_format = Some(value.to_string());
            config.validate()?;
        }
        "remote.default" => {
            config.remote.get_or_insert_with(Default::default).default = Some(value.to_string());
        }
        "default_branch" => config.default_branch = Some(value.to_string()),
        "max_refutations" => {
            config.max_refutations = Some(parse_max_refutations(key, value)?);
        }
        "min_rdm_version" => {
            parse_min_rdm_version(value)?;
            // Refuse a minimum this binary would itself fail, so the write cannot
            // lock the user out of every later command (including the undo).
            if check_min_rdm_version(&format!("min_rdm_version = \"{value}\"")).is_err() {
                return Err(Error::MinRdmVersionTooNew {
                    value: value.to_string(),
                    running: running_version().to_string(),
                });
            }
            config.min_rdm_version = Some(value.to_string());
        }
        "server.quick_filters" => {
            let filters =
                parse_quick_filters_env(value).map_err(|_| Error::InvalidQuickFilters {
                    value: value.to_string(),
                })?;
            config
                .server
                .get_or_insert_with(Default::default)
                .quick_filters = filters;
        }
        "dispatch.verify" => {
            config.dispatch.get_or_insert_with(Default::default).verify =
                Some(validate_verify_command(value)?);
        }
        "gates.reviewed" => {
            config.gates.get_or_insert_with(Default::default).reviewed = Some(parse_bool(value)?);
        }
        "guidance.documents" => {
            let documents = check_guidance_documents(value)?;
            config
                .guidance
                .get_or_insert_with(Default::default)
                .documents = Some(documents);
        }
        _ if is_global_only(key) => {
            return Err(Error::ConfigKeyGlobalOnly {
                key: key.to_string(),
            });
        }
        _ => {
            return Err(Error::UnknownConfigKey {
                key: key.to_string(),
            });
        }
    }
    Ok(())
}

/// Sets a field on one project's overrides, with the same validation
/// [`set_repo_field`] applies to the plan-repo-wide value.
fn set_project_field(overrides: &mut ProjectOverrides, key: &str, value: &str) -> Result<()> {
    match key {
        "default_branch" => overrides.default_branch = Some(value.to_string()),
        "dispatch.verify" => {
            overrides
                .dispatch
                .get_or_insert_with(Default::default)
                .verify = Some(validate_verify_command(value)?);
        }
        "gates.reviewed" => {
            overrides
                .gates
                .get_or_insert_with(Default::default)
                .reviewed = Some(parse_bool(value)?);
        }
        "max_refutations" => {
            overrides.max_refutations = Some(parse_max_refutations(key, value)?);
        }
        "guidance.documents" => {
            let documents = check_guidance_documents(value)?;
            overrides
                .guidance
                .get_or_insert_with(Default::default)
                .documents = Some(documents);
        }
        _ => {
            return Err(Error::KeyNotProjectScopable {
                key: key.to_string(),
            });
        }
    }
    Ok(())
}

/// Validates a `dispatch.verify` value, returning the trimmed command.
fn validate_verify_command(value: &str) -> Result<String> {
    let cmd = value.trim();
    if cmd.is_empty() {
        return Err(Error::EmptyVerifyCommand);
    }
    Ok(cmd.to_string())
}

/// Parses a config boolean: the literal `true` or `false`.
fn parse_bool(value: &str) -> Result<bool> {
    match value {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(Error::InvalidConfigBool {
            value: value.to_string(),
        }),
    }
}

/// Resolves `project`'s verification command, `dispatch.verify`, with its
/// source: what `rdm verify resolve` reports and `rdm verify run` runs.
///
/// A projection of [`resolve_scoped_value`] — the same resolver `rdm config
/// get dispatch.verify --raw --project <p>` uses — so the two surfaces can
/// never disagree about what is configured: `RDM_DISPATCH_VERIFY`, then
/// `[projects.<project>]`, then the plan-repo-wide value, each trimmed and
/// blank counting as unset. `repo` and `env` are as for
/// [`resolve_scoped_value`].
///
/// # Errors
///
/// Returns the errors of [`resolve_scoped_value`]; for `dispatch.verify`
/// none of its error conditions apply.
pub fn resolve_verify(
    project: &str,
    repo: &Config,
    global: &GlobalConfig,
    env: impl Fn(&str) -> Option<String>,
) -> Result<Option<ResolvedValue<String>>> {
    resolve_scoped_value("dispatch.verify", Some(project), repo, global, env)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> semver::Version {
        semver::Version::parse(s).unwrap()
    }

    #[test]
    fn min_rdm_version_absent_is_ok() {
        check_min_rdm_version_against("", &v("0.25.0")).unwrap();
        check_min_rdm_version_against("default_format = \"json\"", &v("0.25.0")).unwrap();
    }

    #[test]
    fn min_rdm_version_newer_than_running_refuses_naming_both() {
        let err = check_min_rdm_version_against("min_rdm_version = \"0.26.0\"", &v("0.25.0"))
            .unwrap_err();
        assert!(err.to_string().contains("0.26.0"));
        match err {
            Error::RepoRequiresNewerRdm { required, running } => {
                assert_eq!(required, "0.26.0");
                assert_eq!(running, "0.25.0");
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn min_rdm_version_equal_or_lower_is_ok() {
        for min in ["0.25.0", "0.1.0"] {
            check_min_rdm_version_against(&format!("min_rdm_version = \"{min}\""), &v("0.25.0"))
                .unwrap();
        }
    }

    #[test]
    fn prerelease_binary_is_below_its_release_minimum() {
        assert!(matches!(
            check_min_rdm_version_against("min_rdm_version = \"0.25.0\"", &v("0.25.0-dev")),
            Err(Error::RepoRequiresNewerRdm { .. })
        ));
        check_min_rdm_version_against("min_rdm_version = \"0.25.0-rc.1\"", &v("0.25.0")).unwrap();
    }

    #[test]
    fn build_metadata_is_ignored() {
        check_min_rdm_version_against("min_rdm_version = \"0.25.0\"", &v("0.25.0+abc")).unwrap();
    }

    #[test]
    fn malformed_min_rdm_version_refuses() {
        for raw in ["\"0.25\"", "\"v0.25.0\"", "\"latest\"", "\" 0.25.0\"", "25"] {
            let err =
                check_min_rdm_version_against(&format!("min_rdm_version = {raw}"), &v("0.25.0"))
                    .unwrap_err();
            assert!(
                matches!(&err, Error::InvalidConfigValue { key, .. } if key == "min_rdm_version"),
                "{raw}: {err:?}"
            );
        }
    }

    #[test]
    fn guard_reads_key_even_when_rest_of_config_is_invalid() {
        let toml = "default_format = \"future\"\nmin_rdm_version = \"999.0.0\"\n";
        assert!(matches!(
            check_min_rdm_version_against(toml, &v("0.25.0")),
            Err(Error::RepoRequiresNewerRdm { .. })
        ));
    }

    #[test]
    fn links_floor_never_exceeds_the_running_version() {
        assert_eq!(links_floor_for(&v("0.24.1")), v("0.24.1"));
        assert_eq!(links_floor_for(&v("0.24.2")), v("0.24.2"));
        assert_eq!(links_floor_for(&v("0.30.0")), v("0.24.2"));
        assert_eq!(links_floor_for(&v("0.24.2-rc.1")), v("0.24.2-rc.1"));
    }

    #[test]
    fn links_min_rdm_version_never_locks_out_this_rdm() {
        let stamped = format!("min_rdm_version = \"{}\"", links_min_rdm_version());
        check_min_rdm_version(&stamped).unwrap();
    }

    const OTHER_CONFIG_TOP: &str = "# top\ndefault_format = \"json\"\n";
    const OTHER_CONFIG: &str = "# shared plan repo\ndefault_project = \"fbm\" # inline\nfuture_key = [1, 2]\n\n[server]\nport = 8400\n";

    #[test]
    fn raise_inserts_an_absent_key_first_and_keeps_every_other_byte() {
        let raised = raise_min_rdm_version(OTHER_CONFIG, &v("0.24.2"))
            .unwrap()
            .unwrap();
        assert_eq!(
            raised,
            format!("min_rdm_version = \"0.24.2\"\n{OTHER_CONFIG}")
        );
        let table: toml::Table = raised.parse().unwrap();
        assert_eq!(table["min_rdm_version"].as_str(), Some("0.24.2"));
        assert_eq!(table["server"]["port"].as_integer(), Some(8400));
    }

    #[test]
    fn raise_replaces_only_a_lower_value() {
        for spelled in ["\"0.1.0\"", "'0.1.0'"] {
            let toml =
                format!("{OTHER_CONFIG_TOP}min_rdm_version = {spelled} # why\n{OTHER_CONFIG}");
            let raised = raise_min_rdm_version(&toml, &v("0.24.2")).unwrap().unwrap();
            assert_eq!(
                raised,
                format!("{OTHER_CONFIG_TOP}min_rdm_version = \"0.24.2\" # why\n{OTHER_CONFIG}"),
                "{spelled}"
            );
            check_min_rdm_version_against(&raised, &v("0.24.2")).unwrap();
        }
    }

    #[test]
    fn raise_leaves_an_equal_or_higher_value_alone() {
        for min in ["0.24.2", "9.0.0"] {
            let toml = format!("min_rdm_version = \"{min}\"\n");
            assert_eq!(raise_min_rdm_version(&toml, &v("0.24.2")).unwrap(), None);
        }
    }

    #[test]
    fn raise_refuses_a_malformed_value() {
        for raw in ["\"latest\"", "25"] {
            let err = raise_min_rdm_version(&format!("min_rdm_version = {raw}\n"), &v("0.24.2"))
                .unwrap_err();
            assert!(
                matches!(&err, Error::InvalidConfigValue { key, .. } if key == "min_rdm_version"),
                "{raw}: {err:?}"
            );
        }
        assert!(matches!(
            raise_min_rdm_version("invalid = [", &v("0.24.2")),
            Err(Error::ConfigParse(_))
        ));
    }

    #[test]
    fn guard_ignores_unparseable_toml() {
        check_min_rdm_version_against("invalid = [", &v("0.25.0")).unwrap();
    }

    #[test]
    fn config_round_trips_min_rdm_version() {
        let config = Config::from_toml("min_rdm_version = \"0.25.0\"").unwrap();
        assert_eq!(config.min_rdm_version.as_deref(), Some("0.25.0"));
        let again = Config::from_toml(&config.to_toml().unwrap()).unwrap();
        assert_eq!(again.min_rdm_version.as_deref(), Some("0.25.0"));
    }

    #[test]
    fn with_global_defaults_carries_min_rdm_version() {
        let config = Config::from_toml("min_rdm_version = \"0.25.0\"").unwrap();
        let merged = config.with_global_defaults(&GlobalConfig::default());
        assert_eq!(merged.min_rdm_version.as_deref(), Some("0.25.0"));
    }

    #[test]
    fn validate_rejects_malformed_min_rdm_version() {
        assert!(matches!(
            Config::from_toml("min_rdm_version = \"latest\""),
            Err(Error::InvalidConfigValue { .. })
        ));
    }

    #[test]
    fn parse_minimal_config() {
        let toml_str = r#"default_project = "fbm""#;
        let config = Config::from_toml(toml_str).unwrap();
        assert_eq!(config.default_project, Some("fbm".to_string()));
    }

    #[test]
    fn parse_empty_config() {
        let config = Config::from_toml("").unwrap();
        assert_eq!(config.default_project, None);
    }

    #[test]
    fn config_round_trip() {
        let config = Config {
            default_project: Some("fbm".to_string()),
            ..Default::default()
        };
        let toml_str = config.to_toml().unwrap();
        let parsed = Config::from_toml(&toml_str).unwrap();
        assert_eq!(parsed, config);
    }

    #[test]
    fn empty_config_round_trip() {
        let config = Config::default();
        let toml_str = config.to_toml().unwrap();
        let parsed = Config::from_toml(&toml_str).unwrap();
        assert_eq!(parsed, config);
    }

    #[test]
    fn config_with_remote_round_trip() {
        let config = Config {
            default_project: Some("fbm".to_string()),
            remote: Some(RemoteConfig {
                default: Some("origin".to_string()),
            }),
            ..Default::default()
        };
        let toml_str = config.to_toml().unwrap();
        let parsed = Config::from_toml(&toml_str).unwrap();
        assert_eq!(parsed, config);
        assert_eq!(parsed.remote.unwrap().default, Some("origin".to_string()));
    }

    #[test]
    fn config_without_remote_parses() {
        let toml_str = r#"default_project = "fbm""#;
        let config = Config::from_toml(toml_str).unwrap();
        assert_eq!(config.remote, None);
    }

    #[test]
    fn a_plan_repo_s_server_keys_are_listed_whatever_they_are() {
        for (toml, keys) in [
            ("", &[][..]),
            ("[server]\nquick_filters = []\n", &[]),
            ("[server.access]\n", &[]),
            (
                "[server.access]\nlevel = \"sync\"\nuser_header = 3\nlevle = \"read\"\n",
                &[
                    "server.access.level",
                    "server.access.levle",
                    "server.access.user_header",
                ],
            ),
            ("server.access.level = \"x\"\n", &["server.access.level"]),
            ("[server]\naccess = \"open\"\n", &["server.access"]),
            ("server = \"open\"\n", &[]),
            (
                "[server]\nsync_timeout = \"long\"\nallow_sync = true\n[server.access]\nlevel = 1\n",
                &[
                    "server.access.level",
                    "server.allow_sync",
                    "server.sync_timeout",
                ],
            ),
            ("[server.access]\nlevel =\n", &[]),
        ] {
            let mut listed = repo_server_keys(toml);
            listed.sort();
            assert_eq!(listed, keys, "{toml}");
        }
    }

    #[test]
    fn access_settings_are_read_from_the_global_config_only() {
        let text = "[server]\nallow_sync = false\nsync_timeout = 90\n\
                    [server.access]\nuser_header = \"X-User\"\ncapability_header = \"X-Caps\"\n\
                    capability = \"example.com/cap/rdm\"\nlevel = \"read\"\n\
                    cloudflare = false\nhook = \"http://127.0.0.1:9000/x?key=secret\"\n\
                    hook_headers = \"Authorization, Cookie\"\nhook_timeout = 9\n";
        let global = GlobalConfig::from_toml(text).unwrap();
        let again = GlobalConfig::from_toml(&global.to_toml().unwrap()).unwrap();
        assert_eq!(again, global, "rewriting the file keeps it");

        let repo = Config::from_toml(&text.replace("X-", "Repo-")).unwrap();
        let none = |_: &str| None;
        for (key, value) in [
            ("server.access.user_header", "X-User"),
            ("server.access.capability_header", "X-Caps"),
            ("server.access.capability", "example.com/cap/rdm"),
            ("server.access.level", "read"),
            ("server.access.cloudflare", "false"),
            ("server.access.hook", "http://127.0.0.1:9000/(hidden)"),
            ("server.access.hook_headers", "Authorization, Cookie"),
            ("server.access.hook_timeout", "9"),
            ("server.allow_sync", "false"),
            ("server.sync_timeout", "90"),
        ] {
            let resolved = resolve_key(key, None, || repo.clone(), &global, none)
                .unwrap()
                .unwrap();
            assert_eq!(resolved.value, value);
            assert_eq!(resolved.source, ConfigSource::Global);
            let unset = GlobalConfig::default();
            let resolved = resolve_key(key, None, || repo.clone(), &unset, none).unwrap();
            assert_eq!(resolved, None, "{key} from the plan repo");
            assert!(matches!(
                set_key(&mut repo.clone(), key, value, None),
                Err(Error::ConfigKeyGlobalOnly { .. })
            ));
        }
        for typo in [
            "[server.access]\nlevle = \"read\"\n",
            "[server.acess]\nlevel = \"read\"\n",
        ] {
            assert!(GlobalConfig::from_toml(typo).is_err(), "{typo}");
        }
    }

    #[test]
    fn a_hook_s_path_and_query_are_shown_nowhere() {
        for (url, shown) in [
            ("http://127.0.0.1:9000", "http://127.0.0.1:9000"),
            ("http://[::1]:9000/", "http://[::1]:9000"),
            ("http://localhost/s3cret", "http://localhost/(hidden)"),
            ("http://localhost?s3cret", "http://localhost/(hidden)"),
            ("http://localhost#s3cret", "http://localhost/(hidden)"),
            ("http://localhost\\s3cret", "http://localhost/(hidden)"),
            ("http://ed:s3cret@localhost/", "(hidden)"),
            ("https://localhost/s3cret", "(hidden)"),
            ("s3cret", "(hidden)"),
            ("http:///s3cret", "(hidden)"),
            ("", "(hidden)"),
        ] {
            let access = GlobalAccessConfig {
                hook: Some(url.to_string().into()),
                ..Default::default()
            };
            assert!(!format!("{access:?}").contains("s3cret"), "{access:?}");
            let global = GlobalConfig {
                server: Some(GlobalServerConfig {
                    access: Some(access),
                    ..Default::default()
                }),
                ..Default::default()
            };
            // The file keeps it whole.
            let again = GlobalConfig::from_toml(&global.to_toml().unwrap()).unwrap();
            assert_eq!(again, global);

            let given = |key: &str| (key == "RDM_SERVER_ACCESS_HOOK").then(|| url.to_string());
            let nothing = |_: &str| None;
            let list = [
                resolve_keys(None, &Config::default(), &global, nothing),
                resolve_keys(None, &Config::default(), &GlobalConfig::default(), given),
            ];
            for keys in list {
                let hook = keys
                    .into_iter()
                    .find(|(key, _)| *key == "server.access.hook")
                    .unwrap();
                assert_eq!(hook.1.unwrap().unwrap().value, shown, "{url}");
            }
        }
    }

    /// A mistake in the file is shown where it is, but not what it may hide.
    #[test]
    fn a_parse_error_shows_no_url() {
        for (text, line) in [
            (
                "[server.access]\nhook = \"http://127.0.0.1:9000/s3cret\n",
                "line 2",
            ),
            (
                "[server.access]\n\nhok = \"http://127.0.0.1/\u{fc}s3cret\"\n",
                "line 3",
            ),
        ] {
            let said = GlobalConfig::from_toml(text).unwrap_err().to_string();
            assert!(said.contains(line), "{said}");
            assert!(!said.contains("s3cret"), "{said}");
        }
        // The message has the value or the key too, where it is out of place.
        const URL: &str = "http://127.0.0.1:9000/s3cret?key=\u{fc}s3cret";
        for (text, line, says) in [
            (
                format!("[server]\naccess = \"{URL}\"\n"),
                2,
                "string \"http://(hidden)\", expected struct",
            ),
            (format!("server = \"{URL}\"\n"), 1, "expected struct"),
            (
                format!("[server.access]\n\nhook_timeout = \"{URL}\" # s3cret\n"),
                3,
                "expected u64",
            ),
            (
                format!("[server.access]\ncloudflare = '{URL}\"s3cret'\n"),
                2,
                "expected a boolean",
            ),
            (
                format!("[server.access]\ncloudflare = \"\"\"{URL}\ns3cret\"\"\"\n"),
                2,
                "expected a boolean",
            ),
            (
                format!("[server.access]\nhook_headers = [\"{URL}\"]\n"),
                2,
                "expected a string",
            ),
            (
                format!("[server.access]\n\"{URL}\\ns3cret\" = 1\n"),
                2,
                "unknown field `http://(hidden)`, expected one of `user_header`",
            ),
        ] {
            let said = GlobalConfig::from_toml(&text).unwrap_err().to_string();
            assert!(said.contains(&format!("at line {line}, ")), "{said}");
            assert!(said.contains(says), "{said}");
            assert!(!said.contains("s3cret"), "{said}");
        }
        let said = GlobalConfig::from_toml("default_format = 3\n").unwrap_err();
        assert!(said.to_string().contains("default_format = 3"), "{said}");
    }

    #[test]
    fn a_url_given_to_a_setting_beside_the_hook_is_not_shown() {
        const URL: &str = "http://127.0.0.1:9000/s3cret";
        for refused in [
            parse_switch("server.access.cloudflare", URL).unwrap_err(),
            parse_hook_timeout("server.access.hook_timeout", URL).unwrap_err(),
        ] {
            let said = refused.to_string();
            assert!(said.contains("'http://(hidden)'"), "{said}");
        }

        let text = format!("[server.access]\nhook_headers = \"{URL}\"\n");
        let global = GlobalConfig::from_toml(&text).unwrap();
        let headers = global_value(&global, "server.access.hook_headers");
        assert_eq!(headers.as_deref(), Some("http://(hidden)"));
        for key in [
            "server.access.cloudflare",
            "server.access.hook_headers",
            "server.access.hook_timeout",
        ] {
            let env = |asked: &str| (asked == env_key(key)).then(|| URL.to_string());
            let given = resolve_key(key, None, Config::default, &GlobalConfig::default(), env);
            assert_eq!(given.unwrap().unwrap().value, "http://(hidden)", "{key}");
        }
    }

    #[test]
    fn config_with_quick_filters_round_trip() {
        let toml_str = r#"
[server]
quick_filters = [
    { label = "Bugs", tag = "bug" },
    { label = "UI", tag = "ui" },
]
"#;
        let config = Config::from_toml(toml_str).unwrap();
        let server = config.server.as_ref().expect("server section parsed");
        assert_eq!(server.quick_filters.len(), 2);
        assert_eq!(server.quick_filters[0].label, "Bugs");
        assert_eq!(server.quick_filters[0].tag, "bug");
        assert_eq!(server.quick_filters[1].label, "UI");
        assert_eq!(server.quick_filters[1].tag, "ui");

        let serialized = config.to_toml().unwrap();
        let reparsed = Config::from_toml(&serialized).unwrap();
        assert_eq!(reparsed, config);
    }

    #[test]
    fn parse_quick_filters_env_basic() {
        let parsed = parse_quick_filters_env("Bugs:bug,UI:ui").unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].label, "Bugs");
        assert_eq!(parsed[0].tag, "bug");
        assert_eq!(parsed[1].label, "UI");
        assert_eq!(parsed[1].tag, "ui");
    }

    #[test]
    fn parse_quick_filters_env_trims_whitespace() {
        let parsed = parse_quick_filters_env("  Bugs : bug , UI : ui  ").unwrap();
        assert_eq!(parsed[0].label, "Bugs");
        assert_eq!(parsed[0].tag, "bug");
        assert_eq!(parsed[1].label, "UI");
    }

    #[test]
    fn parse_quick_filters_env_empty() {
        let parsed = parse_quick_filters_env("").unwrap();
        assert!(parsed.is_empty());
        let parsed = parse_quick_filters_env("   ").unwrap();
        assert!(parsed.is_empty());
    }

    #[test]
    fn parse_quick_filters_env_missing_separator_rejected() {
        let err = parse_quick_filters_env("Bugs").unwrap_err();
        match err {
            Error::InvalidConfigValue { key, .. } => {
                assert_eq!(key, "RDM_SERVER_QUICK_FILTERS");
            }
            other => panic!("unexpected error: {other:?}"),
        }
    }

    #[test]
    fn parse_quick_filters_env_empty_side_rejected() {
        assert!(parse_quick_filters_env("Bugs:").is_err());
        assert!(parse_quick_filters_env(":bug").is_err());
    }

    #[test]
    fn format_quick_filters_basic() {
        let filters = vec![
            QuickFilter {
                label: "Bugs".to_string(),
                tag: "bug".to_string(),
            },
            QuickFilter {
                label: "UI".to_string(),
                tag: "ui".to_string(),
            },
        ];
        assert_eq!(format_quick_filters(&filters), "Bugs:bug,UI:ui");
    }

    #[test]
    fn format_quick_filters_empty() {
        assert_eq!(format_quick_filters(&[]), "");
    }

    #[test]
    fn quick_filters_format_parse_round_trip() {
        let filters = parse_quick_filters_env("Bugs:bug,Refactor:refactor").unwrap();
        let formatted = format_quick_filters(&filters);
        let reparsed = parse_quick_filters_env(&formatted).unwrap();
        assert_eq!(reparsed, filters);
    }

    #[test]
    fn parse_global_config_with_root() {
        let toml_str = r#"
root = "/some/path"
default_project = "myproj"

[remote]
default = "upstream"
"#;
        let config = GlobalConfig::from_toml(toml_str).unwrap();
        assert_eq!(config.root, Some(PathBuf::from("/some/path")));
        assert_eq!(config.default_project, Some("myproj".to_string()));
        assert_eq!(
            config.remote,
            Some(RemoteConfig {
                default: Some("upstream".to_string())
            })
        );
    }

    #[test]
    fn parse_global_config_empty() {
        let config = GlobalConfig::from_toml("").unwrap();
        assert_eq!(config.root, None);
        assert_eq!(config.default_project, None);
        assert_eq!(config.remote, None);
        assert_eq!(config.default_branch, None);
        assert_eq!(config.models, None);
    }

    /// Core never reads `[models]`: a table the models extension would
    /// refuse still parses, and a rewrite keeps its keys in the order
    /// written, unknown ones included.
    #[test]
    fn a_models_table_is_kept_as_written() {
        let toml_str = "[models]\nzeta = 1\nsmall = \"haiku\"\n\n\
                        [models.profiles.codex.small]\neffort = \"max\"\n";
        let config = Config::from_toml(toml_str).unwrap();
        assert_eq!(config.to_toml().unwrap(), toml_str);
        let global = GlobalConfig::from_toml(toml_str).unwrap();
        assert_eq!(global.to_toml().unwrap(), toml_str);
        assert!(Config::from_toml("models = 3\n").is_ok());
    }

    #[test]
    fn parse_global_config_tolerates_retired_auto_init_key() {
        // `auto_init` backed a now-removed command and no longer exists as a
        // field. A global config file left over from before its retirement
        // must still parse rather than erroring out and bricking every
        // command.
        let toml_str = r#"
root = "/some/path"
auto_init = true
"#;
        let config = GlobalConfig::from_toml(toml_str).unwrap();
        assert_eq!(config.root, Some(PathBuf::from("/some/path")));
    }

    #[test]
    fn config_files_tolerate_the_retired_plan_review_key() {
        // `plan_review` enabled a tag stamp that no longer exists. Plan repos
        // and global configs that still set it, at the top level or under
        // `[projects.<name>]`, must parse with every other key intact.
        let global = GlobalConfig::from_toml("root = \"/some/path\"\nplan_review = true\n")
            .expect("a global config that sets plan_review parses");
        assert_eq!(global.root, Some(PathBuf::from("/some/path")));

        let repo = Config::from_toml(
            r#"
default_branch = "trunk"
plan_review = true

[projects.a]
plan_review = false
max_refutations = 3

[projects.b]
plan_review = "not even a boolean"
"#,
        )
        .expect("a repo config that sets plan_review parses");
        assert_eq!(repo.default_branch.as_deref(), Some("trunk"));
        assert_eq!(repo.projects["a"].max_refutations, Some(3));
        assert_eq!(repo.projects["b"], ProjectOverrides::default());

        // The retired key is dropped when the typed config is written back.
        let rewritten = repo.to_toml().unwrap();
        assert!(!rewritten.contains("plan_review"), "{rewritten}");
        assert!(!KNOWN_KEYS.contains(&"plan_review"));
    }

    #[test]
    fn config_files_tolerate_the_retired_hook_timeout_secs_key() {
        // `hook_timeout_secs` bounded the retired `rdm hook post-merge` /
        // `post-commit` runs. Plan repos and global configs that still set
        // it must parse with every other key intact.
        let global = GlobalConfig::from_toml("root = \"/some/path\"\nhook_timeout_secs = 45\n")
            .expect("a global config that sets hook_timeout_secs parses");
        assert_eq!(global.root, Some(PathBuf::from("/some/path")));

        let repo = Config::from_toml(
            r#"
default_branch = "trunk"
hook_timeout_secs = 45
max_refutations = 3
"#,
        )
        .expect("a repo config that sets hook_timeout_secs parses");
        assert_eq!(repo.default_branch.as_deref(), Some("trunk"));
        assert_eq!(repo.max_refutations, Some(3));

        // The retired key is dropped when the typed config is written back.
        let rewritten = repo.to_toml().unwrap();
        assert!(!rewritten.contains("hook_timeout_secs"), "{rewritten}");
        let rewritten_global = global.to_toml().unwrap();
        assert!(
            !rewritten_global.contains("hook_timeout_secs"),
            "{rewritten_global}"
        );
        assert!(!KNOWN_KEYS.contains(&"hook_timeout_secs"));
    }

    #[test]
    fn global_config_round_trip() {
        let config = GlobalConfig {
            root: Some(PathBuf::from("/plans")),
            default_project: Some("proj".to_string()),
            remote: Some(RemoteConfig {
                default: Some("origin".to_string()),
            }),
            ..Default::default()
        };
        let toml_str = config.to_toml().unwrap();
        let parsed = GlobalConfig::from_toml(&toml_str).unwrap();
        assert_eq!(parsed, config);
    }

    #[test]
    fn config_with_global_defaults() {
        let repo_config = Config {
            default_project: Some("repo-proj".to_string()),
            ..Default::default()
        };
        let global = GlobalConfig {
            root: Some(PathBuf::from("/global")),
            default_project: Some("global-proj".to_string()),
            remote: Some(RemoteConfig {
                default: Some("upstream".to_string()),
            }),
            ..Default::default()
        };
        let merged = repo_config.with_global_defaults(&global);
        // repo config wins for default_project
        assert_eq!(merged.default_project, Some("repo-proj".to_string()));
        // global fills in remote
        assert_eq!(
            merged.remote,
            Some(RemoteConfig {
                default: Some("upstream".to_string())
            })
        );
    }

    #[test]
    fn remote_config_omitted_when_none() {
        let config = Config {
            default_project: Some("fbm".to_string()),
            ..Default::default()
        };
        let toml_str = config.to_toml().unwrap();
        assert!(!toml_str.contains("[remote]"));
    }

    // --- default_format tests ---

    #[test]
    fn parse_config_with_default_format() {
        let toml_str = r#"default_format = "json""#;
        let config = Config::from_toml(toml_str).unwrap();
        assert_eq!(config.default_format, Some("json".to_string()));
    }

    #[test]
    fn config_default_format_round_trip() {
        let config = Config {
            default_format: Some("table".to_string()),
            ..Default::default()
        };
        let toml_str = config.to_toml().unwrap();
        let parsed = Config::from_toml(&toml_str).unwrap();
        assert_eq!(parsed, config);
    }

    #[test]
    fn global_config_with_default_format() {
        let toml_str = r#"default_format = "markdown""#;
        let config = GlobalConfig::from_toml(toml_str).unwrap();
        assert_eq!(config.default_format, Some("markdown".to_string()));
    }

    #[test]
    fn validate_config_invalid_format() {
        let toml_str = r#"default_format = "xml""#;
        let err = Config::from_toml(toml_str).unwrap_err();
        let msg = err.to_string();
        assert!(
            msg.contains("xml"),
            "error should mention the invalid value"
        );
        assert!(
            msg.contains("default_format"),
            "error should mention the key"
        );
    }

    #[test]
    fn validate_config_valid_formats() {
        for fmt in VALID_FORMATS {
            let toml_str = format!("default_format = \"{fmt}\"");
            Config::from_toml(&toml_str).unwrap_or_else(|e| panic!("'{fmt}' should be valid: {e}"));
        }
    }

    #[test]
    fn with_global_defaults_includes_format() {
        let repo_config = Config::default();
        let global = GlobalConfig {
            default_format: Some("json".to_string()),
            ..Default::default()
        };
        let merged = repo_config.with_global_defaults(&global);
        assert_eq!(merged.default_format, Some("json".to_string()));
    }

    #[test]
    fn with_global_defaults_repo_format_wins() {
        let repo_config = Config {
            default_format: Some("table".to_string()),
            ..Default::default()
        };
        let global = GlobalConfig {
            default_format: Some("json".to_string()),
            ..Default::default()
        };
        let merged = repo_config.with_global_defaults(&global);
        assert_eq!(merged.default_format, Some("table".to_string()));
    }

    #[test]
    fn with_global_defaults_includes_default_branch() {
        let repo_config = Config::default();
        let global = GlobalConfig {
            default_branch: Some("trunk".to_string()),
            ..Default::default()
        };
        let merged = repo_config.with_global_defaults(&global);
        assert_eq!(merged.default_branch, Some("trunk".to_string()));
    }

    #[test]
    fn with_global_defaults_repo_default_branch_wins() {
        let repo_config = Config {
            default_branch: Some("develop".to_string()),
            ..Default::default()
        };
        let global = GlobalConfig {
            default_branch: Some("trunk".to_string()),
            ..Default::default()
        };
        let merged = repo_config.with_global_defaults(&global);
        assert_eq!(merged.default_branch, Some("develop".to_string()));
    }

    #[test]
    fn config_with_default_branch_round_trip() {
        let config = Config {
            default_branch: Some("develop".to_string()),
            ..Default::default()
        };
        let toml_str = config.to_toml().unwrap();
        let parsed = Config::from_toml(&toml_str).unwrap();
        assert_eq!(parsed, config);
        assert_eq!(parsed.default_branch, Some("develop".to_string()));
    }

    // --- ConfigSource display tests ---

    #[test]
    fn config_source_display() {
        assert_eq!(ConfigSource::Flag.to_string(), "CLI flag");
        assert_eq!(ConfigSource::Env.to_string(), "environment variable");
        assert_eq!(ConfigSource::Repo.to_string(), "repo config");
        assert_eq!(ConfigSource::Global.to_string(), "global config");
        assert_eq!(ConfigSource::Default.to_string(), "default");
        assert_eq!(ConfigSource::Project.to_string(), "project config");
    }

    // --- max_refutations tests ---

    /// One table, shared by every grammar test below, of what the review
    /// engine's `resolveRefutationBudget` does with each string: `Some(n)` it
    /// accepts as `n`, `None` it rejects.
    const REFUTATION_BUDGET_GRAMMAR: &[(&str, Option<u64>)] = &[
        ("5", Some(5)),
        (" 5 ", Some(5)),
        ("+5", Some(5)),
        ("0", Some(0)),
        ("+0", Some(0)),
        ("007", Some(7)),
        ("-1", None),
        ("-0", None),
        ("5abc", None),
        ("abc", None),
        ("1.5", None),
        ("1e3", None),
        ("++5", None),
        ("+", None),
    ];

    #[test]
    fn parse_max_refutations_matches_the_engine_grammar() {
        for (input, expected) in REFUTATION_BUDGET_GRAMMAR {
            let got = parse_max_refutations("max_refutations", input).ok();
            assert_eq!(got, *expected, "input {input:?}");
        }
    }

    /// `resolve_max_refutations` with `project` and an env holding only
    /// `RDM_MAX_REFUTATIONS = env_value`, returned as `(value, source)`.
    fn budget(
        project: Option<&str>,
        repo: &Config,
        global: &GlobalConfig,
        env_value: Option<&str>,
    ) -> Result<Option<(u64, ConfigSource)>> {
        let env = |k: &str| {
            (k == MAX_REFUTATIONS_ENV)
                .then(|| env_value.map(str::to_string))
                .flatten()
        };
        Ok(resolve_max_refutations(project, repo, global, env)?.map(|r| (r.value, r.source)))
    }

    #[test]
    fn resolve_max_refutations_env_matches_the_engine_grammar() {
        let config = Config {
            max_refutations: Some(9),
            ..Default::default()
        };
        let global = GlobalConfig::default();
        for (input, expected) in REFUTATION_BUDGET_GRAMMAR {
            match (budget(None, &config, &global, Some(input)), expected) {
                (Ok(got), Some(n)) => {
                    assert_eq!(got, Some((*n, ConfigSource::Env)), "input {input:?}")
                }
                (Err(Error::InvalidConfigValue { key, .. }), None) => {
                    assert_eq!(key, "RDM_MAX_REFUTATIONS", "input {input:?}")
                }
                (other, _) => panic!("input {input:?}: unexpected {other:?}"),
            }
        }
    }

    #[test]
    fn resolve_max_refutations_env_is_reported_as_its_canonical_number() {
        let got = resolve_scoped_value(
            "max_refutations",
            None,
            &Config::default(),
            &GlobalConfig::default(),
            env_of(&[("RDM_MAX_REFUTATIONS", " +4 ")]),
        )
        .unwrap();
        assert_eq!(got, resolved("4", ConfigSource::Env));
    }

    #[test]
    fn resolve_max_refutations_blank_env_falls_through_to_config() {
        let config = Config {
            max_refutations: Some(3),
            ..Default::default()
        };
        let global = GlobalConfig::default();
        for blank in ["", "   ", "\t"] {
            assert_eq!(
                budget(None, &config, &global, Some(blank)).unwrap(),
                Some((3, ConfigSource::Repo)),
                "env {blank:?}"
            );
        }
    }

    #[test]
    fn max_refutations_repo_wins_over_global() {
        let repo = Config {
            max_refutations: Some(2),
            ..Default::default()
        };
        let global = GlobalConfig {
            max_refutations: Some(8),
            ..Default::default()
        };
        assert_eq!(
            budget(None, &repo, &global, None).unwrap(),
            Some((2, ConfigSource::Repo))
        );
        assert_eq!(
            budget(None, &Config::default(), &global, None).unwrap(),
            Some((8, ConfigSource::Global))
        );
        // The merge other readers use agrees.
        assert_eq!(repo.with_global_defaults(&global).max_refutations, Some(2));
    }

    #[test]
    fn max_refutations_env_wins_over_config() {
        let repo = Config {
            max_refutations: Some(2),
            ..Default::default()
        };
        let global = GlobalConfig {
            max_refutations: Some(8),
            ..Default::default()
        };
        assert_eq!(
            budget(None, &repo, &global, Some("4")).unwrap(),
            Some((4, ConfigSource::Env))
        );
    }

    #[test]
    fn max_refutations_resolves_env_then_project_then_repo_then_global() {
        let global = GlobalConfig {
            max_refutations: Some(8),
            ..Default::default()
        };
        let full = Config::from_toml("max_refutations = 5\n\n[projects.p]\nmax_refutations = 2\n")
            .unwrap();
        assert_eq!(
            budget(Some("p"), &full, &global, Some("4")).unwrap(),
            Some((4, ConfigSource::Env))
        );
        assert_eq!(
            budget(Some("p"), &full, &global, None).unwrap(),
            Some((2, ConfigSource::Project))
        );
        let repo_only = Config::from_toml("max_refutations = 5\n").unwrap();
        assert_eq!(
            budget(Some("p"), &repo_only, &global, None).unwrap(),
            Some((5, ConfigSource::Repo))
        );
        assert_eq!(
            budget(Some("p"), &Config::default(), &global, None).unwrap(),
            Some((8, ConfigSource::Global))
        );
        assert_eq!(
            budget(
                Some("p"),
                &Config::default(),
                &GlobalConfig::default(),
                None
            )
            .unwrap(),
            None
        );
    }

    #[test]
    fn max_refutations_project_zero_is_a_value_not_a_fall_through() {
        let repo = Config::from_toml("max_refutations = 5\n\n[projects.p]\nmax_refutations = 0\n")
            .unwrap();
        let global = GlobalConfig {
            max_refutations: Some(8),
            ..Default::default()
        };
        assert_eq!(
            budget(Some("p"), &repo, &global, None).unwrap(),
            Some((0, ConfigSource::Project))
        );
        assert_eq!(
            budget(Some("q"), &repo, &global, None).unwrap(),
            Some((5, ConfigSource::Repo))
        );
        assert_eq!(
            budget(None, &repo, &global, None).unwrap(),
            Some((5, ConfigSource::Repo))
        );
    }

    #[test]
    fn max_refutations_blank_env_falls_to_project_and_malformed_env_is_an_error() {
        let repo = Config::from_toml("max_refutations = 5\n\n[projects.p]\nmax_refutations = 1\n")
            .unwrap();
        let global = GlobalConfig::default();
        assert_eq!(
            budget(Some("p"), &repo, &global, Some("  ")).unwrap(),
            Some((1, ConfigSource::Project))
        );
        let err = budget(Some("p"), &repo, &global, Some("5x")).unwrap_err();
        assert!(
            matches!(&err, Error::InvalidConfigValue { key, .. } if key == "RDM_MAX_REFUTATIONS"),
            "got {err:?}"
        );
    }

    #[test]
    fn max_refutations_zero_is_not_unset() {
        let repo_zero = Config {
            max_refutations: Some(0),
            ..Default::default()
        };
        let global_eight = GlobalConfig {
            max_refutations: Some(8),
            ..Default::default()
        };
        assert_eq!(
            budget(None, &repo_zero, &global_eight, None).unwrap(),
            Some((0, ConfigSource::Repo))
        );

        let global_zero = GlobalConfig {
            max_refutations: Some(0),
            ..Default::default()
        };
        assert_eq!(
            budget(None, &Config::default(), &global_zero, None).unwrap(),
            Some((0, ConfigSource::Global))
        );

        let repo_five = Config {
            max_refutations: Some(5),
            ..Default::default()
        };
        assert_eq!(
            budget(None, &repo_five, &global_eight, Some("0")).unwrap(),
            Some((0, ConfigSource::Env))
        );
    }

    #[test]
    fn max_refutations_unset_resolves_to_none() {
        assert_eq!(
            budget(None, &Config::default(), &GlobalConfig::default(), None).unwrap(),
            None
        );
    }

    #[test]
    fn max_refutations_round_trips_through_toml() {
        let config = Config {
            max_refutations: Some(0),
            ..Default::default()
        };
        let parsed = Config::from_toml(&config.to_toml().unwrap()).unwrap();
        assert_eq!(parsed.max_refutations, Some(0));
        let global = GlobalConfig {
            max_refutations: Some(7),
            ..Default::default()
        };
        let parsed = GlobalConfig::from_toml(&global.to_toml().unwrap()).unwrap();
        assert_eq!(parsed.max_refutations, Some(7));
        assert!(KNOWN_KEYS.contains(&"max_refutations"));
    }
    #[test]
    fn dispatch_verify_toml_roundtrip() {
        let toml_str = "[dispatch]\nverify = \"bash scripts/ci.sh\"\n";
        let config = Config::from_toml(toml_str).unwrap();
        let dispatch = config.dispatch.clone().expect("dispatch section parsed");
        assert_eq!(dispatch.verify, Some("bash scripts/ci.sh".to_string()));
        let round = Config::from_toml(&config.to_toml().unwrap()).unwrap();
        assert_eq!(round, config);
    }

    #[test]
    fn dispatch_table_omitted_when_unset() {
        let config = Config::default();
        let toml_str = config.to_toml().unwrap();
        assert!(
            !toml_str.contains("[dispatch]"),
            "an untouched repo config must gain no [dispatch] table: {toml_str}"
        );
    }

    #[test]
    fn dispatch_verify_is_a_known_repo_only_key() {
        assert!(KNOWN_KEYS.contains(&"dispatch.verify"));
        assert!(REPO_ONLY_KEYS.contains(&"dispatch.verify"));
        assert!(!GLOBAL_ONLY_KEYS.contains(&"dispatch.verify"));
    }

    #[test]
    fn with_global_defaults_carries_dispatch_through() {
        let repo_config = Config {
            dispatch: Some(DispatchConfig {
                verify: Some("bash scripts/ci.sh".to_string()),
            }),
            ..Default::default()
        };
        let global = GlobalConfig::default();
        let merged = repo_config.with_global_defaults(&global);
        assert_eq!(
            merged.dispatch.and_then(|d| d.verify),
            Some("bash scripts/ci.sh".to_string())
        );
        // A global config cannot supply one: an unset repo value stays unset.
        let empty = Config::default().with_global_defaults(&global);
        assert_eq!(empty.dispatch, None);
    }

    // --- gates.reviewed tests ---

    #[test]
    fn parse_reviewed_gate_env_true_and_false() {
        assert!(parse_reviewed_gate_env("true").unwrap());
        assert!(!parse_reviewed_gate_env("false").unwrap());
    }

    #[test]
    fn parse_reviewed_gate_env_invalid_rejected() {
        for bad in ["1", "yes", "True", "", "on"] {
            let err = parse_reviewed_gate_env(bad).unwrap_err();
            assert!(
                err.to_string().contains("RDM_REVIEWED_GATE"),
                "expected the key named in: {err}"
            );
        }
    }

    #[test]
    fn gates_reviewed_toml_roundtrip() {
        let toml_str = "[gates]\nreviewed = true\n";
        let config = Config::from_toml(toml_str).unwrap();
        let gates = config.gates.clone().expect("gates section parsed");
        assert_eq!(gates.reviewed, Some(true));
        let back = config.to_toml().unwrap();
        assert!(back.contains("[gates]"), "round-tripped: {back}");
        assert!(back.contains("reviewed = true"), "round-tripped: {back}");
    }

    #[test]
    fn gates_table_omitted_when_unset() {
        let config = Config::default();
        let toml_str = config.to_toml().unwrap();
        assert!(
            !toml_str.contains("[gates]"),
            "an unset gates table must not be serialized: {toml_str}"
        );
    }

    #[test]
    fn gates_is_repo_only_and_survives_global_merge() {
        let repo_config = Config {
            gates: Some(GatesConfig {
                reviewed: Some(true),
            }),
            ..Default::default()
        };
        let global = GlobalConfig::default();
        let merged = repo_config.with_global_defaults(&global);
        assert_eq!(
            merged.gates.and_then(|g| g.reviewed),
            Some(true),
            "the repo-only gates table must survive the global merge unchanged"
        );
        assert!(REPO_ONLY_KEYS.contains(&"gates.reviewed"));
        assert!(KNOWN_KEYS.contains(&"gates.reviewed"));
    }

    // --- the shared resolution rule every interface calls ---

    fn gates_config(reviewed: Option<bool>) -> Config {
        Config {
            gates: Some(GatesConfig { reviewed }),
            ..Default::default()
        }
    }

    #[test]
    fn resolve_reviewed_gate_env_wins_over_config_in_both_directions() {
        let on = gates_config(Some(true));
        let off = gates_config(Some(false));
        let env_false = env_of(&[("RDM_REVIEWED_GATE", "false")]);
        let env_true = env_of(&[("RDM_REVIEWED_GATE", "true")]);
        assert!(!resolve_reviewed_gate(None, &on, &env_false).unwrap());
        assert!(resolve_reviewed_gate(None, &off, &env_true).unwrap());
    }

    #[test]
    fn resolve_reviewed_gate_falls_back_to_config_then_false() {
        assert!(resolve_reviewed_gate(None, &gates_config(Some(true)), no_env).unwrap());
        assert!(!resolve_reviewed_gate(None, &gates_config(Some(false)), no_env).unwrap());
        assert!(!resolve_reviewed_gate(None, &gates_config(None), no_env).unwrap());
        assert!(!resolve_reviewed_gate(None, &Config::default(), no_env).unwrap());
    }

    #[test]
    fn resolve_reviewed_gate_rejects_a_junk_env_value() {
        let err = resolve_reviewed_gate(
            None,
            &gates_config(Some(true)),
            env_of(&[("RDM_REVIEWED_GATE", "yes")]),
        )
        .unwrap_err();
        assert!(
            err.to_string().contains("RDM_REVIEWED_GATE"),
            "expected the key named in: {err}"
        );
    }

    #[test]
    fn resolve_reviewed_gate_honors_the_generic_rdm_gates_reviewed() {
        // The generic `RDM_<KEY>` layer is a second env override the gate
        // enforces: it enables the gate over an unset config...
        let enabled = resolve_reviewed_gate(
            None,
            &Config::default(),
            env_of(&[("RDM_GATES_REVIEWED", "true")]),
        )
        .unwrap();
        assert!(enabled);
        // ...disables it over an enabling one...
        assert!(
            !resolve_reviewed_gate(
                None,
                &gates_config(Some(true)),
                env_of(&[("RDM_GATES_REVIEWED", "false")]),
            )
            .unwrap()
        );
        // ...but RDM_REVIEWED_GATE wins when both are set, in both directions.
        let both_on = env_of(&[
            ("RDM_REVIEWED_GATE", "true"),
            ("RDM_GATES_REVIEWED", "false"),
        ]);
        let both_off = env_of(&[
            ("RDM_REVIEWED_GATE", "false"),
            ("RDM_GATES_REVIEWED", "true"),
        ]);
        assert!(resolve_reviewed_gate(None, &Config::default(), both_on).unwrap());
        assert!(!resolve_reviewed_gate(None, &Config::default(), both_off).unwrap());
        // An invalid value is a loud error naming the variable.
        let err = resolve_reviewed_gate(
            None,
            &Config::default(),
            env_of(&[("RDM_GATES_REVIEWED", "yes")]),
        )
        .unwrap_err();
        assert!(
            matches!(&err, Error::InvalidConfigValue { key, .. } if key == "RDM_GATES_REVIEWED"),
            "got {err:?}"
        );
    }

    #[test]
    fn resolve_reviewed_gate_honors_a_project_override() {
        let config = Config::from_toml(
            "[gates]\nreviewed = false\n\n[projects.a.gates]\nreviewed = true\n\n[projects.b]\nplan_review = true\n",
        )
        .unwrap();
        // The project override beats the plan-repo-wide value...
        assert!(resolve_reviewed_gate(Some("a"), &config, no_env).unwrap());
        // ...and a project without one (or no project) reads the repo value.
        assert!(!resolve_reviewed_gate(Some("b"), &config, no_env).unwrap());
        assert!(!resolve_reviewed_gate(Some("c"), &config, no_env).unwrap());
        assert!(!resolve_reviewed_gate(None, &config, no_env).unwrap());
        // A project override that disables it beats an enabling repo value.
        let config =
            Config::from_toml("[gates]\nreviewed = true\n\n[projects.a.gates]\nreviewed = false\n")
                .unwrap();
        assert!(!resolve_reviewed_gate(Some("a"), &config, no_env).unwrap());
        assert!(resolve_reviewed_gate(Some("b"), &config, no_env).unwrap());
        // The env still wins over a project override.
        assert!(
            resolve_reviewed_gate(Some("a"), &config, env_of(&[("RDM_REVIEWED_GATE", "true")]))
                .unwrap()
        );
    }

    #[test]
    fn resolve_default_branch_defaults_to_main() {
        let resolved = resolve_default_branch(
            Some("a"),
            &Config::default(),
            &GlobalConfig::default(),
            no_env,
        )
        .unwrap();
        assert_eq!(resolved.value, "main");
        assert_eq!(resolved.source, ConfigSource::Default);
    }

    #[test]
    fn resolve_default_branch_precedence() {
        let config = Config::from_toml(
            "default_branch = \"repo-branch\"\n\n[projects.a]\ndefault_branch = \"a-branch\"\n",
        )
        .unwrap();
        let global = GlobalConfig {
            default_branch: Some("global-branch".to_string()),
            ..Default::default()
        };
        // Project override beats the plan-repo-wide value.
        let a = resolve_default_branch(Some("a"), &config, &global, no_env).unwrap();
        assert_eq!(
            (a.value.as_str(), a.source),
            ("a-branch", ConfigSource::Project)
        );
        // A project without an override falls back to the plan-repo-wide value.
        let b = resolve_default_branch(Some("b"), &config, &global, no_env).unwrap();
        assert_eq!(
            (b.value.as_str(), b.source),
            ("repo-branch", ConfigSource::Repo)
        );
        // `None` skips the project table.
        let none = resolve_default_branch(None, &config, &global, no_env).unwrap();
        assert_eq!(none.value, "repo-branch");
        // The plan-repo-wide value beats global; global applies when it is unset.
        let g = resolve_default_branch(Some("b"), &Config::default(), &global, no_env).unwrap();
        assert_eq!(
            (g.value.as_str(), g.source),
            ("global-branch", ConfigSource::Global)
        );
        // The environment beats a project override.
        let e = resolve_default_branch(
            Some("a"),
            &config,
            &global,
            env_of(&[("RDM_DEFAULT_BRANCH", "env-branch")]),
        )
        .unwrap();
        assert_eq!(
            (e.value.as_str(), e.source),
            ("env-branch", ConfigSource::Env)
        );
    }

    #[test]
    fn reviewed_gate_enabled_at_reads_the_repo_config() {
        let dir = tempfile::tempdir().unwrap();
        let at = |p: &str| reviewed_gate_enabled_at_with_env(dir.path(), p, no_env).unwrap();
        // No rdm.toml at all — opt-in means off, never an error.
        assert!(!at("demo"));

        std::fs::write(
            dir.path().join(REPO_CONFIG_FILE),
            "[gates]\nreviewed = true\n",
        )
        .unwrap();
        assert!(at("demo"));

        std::fs::write(
            dir.path().join(REPO_CONFIG_FILE),
            "[gates]\nreviewed = false\n",
        )
        .unwrap();
        assert!(!at("demo"));

        // A project override is read for that project only.
        std::fs::write(
            dir.path().join(REPO_CONFIG_FILE),
            "[projects.a.gates]\nreviewed = true\n",
        )
        .unwrap();
        assert!(at("a"));
        assert!(!at("b"));
    }

    #[test]
    fn reviewed_gate_enabled_at_never_enables_on_a_malformed_config() {
        // An unreadable config must not be the thing that turns a gate on.
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(REPO_CONFIG_FILE),
            "this is not = = toml [[[",
        )
        .unwrap();
        assert!(!reviewed_gate_enabled_at_with_env(dir.path(), "demo", no_env).unwrap());
    }

    // --- [projects.<name>] override layer ---

    fn no_env(_: &str) -> Option<String> {
        None
    }

    fn env_of(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
        move |k| {
            pairs
                .iter()
                .find(|(name, _)| *name == k)
                .map(|(_, v)| (*v).to_string())
        }
    }

    /// A repo config with `value` set plan-repo-wide for every scopable key,
    /// and `[projects.a]` overriding every one of them with `a-value`. It
    /// also sets the retired `plan_review` key at both levels, which every
    /// reader must ignore.
    fn layered_config() -> Config {
        Config::from_toml(
            r#"
default_branch = "repo-branch"
plan_review = false
max_refutations = 5

[dispatch]
verify = "repo-verify"

[gates]
reviewed = false

[guidance]
documents = "repo/*.md"

[projects.a]
default_branch = "a-branch"
plan_review = true
max_refutations = 0

[projects.a.dispatch]
verify = "a-verify"

[projects.a.gates]
reviewed = true

[projects.a.guidance]
documents = "a/*.md"
"#,
        )
        .unwrap()
    }

    fn global_with_scopables() -> GlobalConfig {
        GlobalConfig {
            default_branch: Some("global-branch".to_string()),
            max_refutations: Some(8),
            ..Default::default()
        }
    }

    fn resolved(value: &str, source: ConfigSource) -> Option<ResolvedValue<String>> {
        Some(ResolvedValue {
            value: value.to_string(),
            source,
        })
    }

    #[test]
    fn project_scopable_keys_are_the_known_scopable_keys() {
        assert_eq!(
            PROJECT_SCOPABLE_KEYS,
            &[
                "dispatch.verify",
                "gates.reviewed",
                "default_branch",
                "max_refutations",
                "guidance.documents"
            ]
        );
        for key in PROJECT_SCOPABLE_KEYS {
            assert!(KNOWN_KEYS.contains(key), "{key} must be a known key");
        }
    }

    #[test]
    fn projects_table_round_trips() {
        let config = layered_config();
        let a = config.projects.get("a").expect("[projects.a] parsed");
        assert_eq!(
            a.dispatch.as_ref().and_then(|d| d.verify.as_deref()),
            Some("a-verify")
        );
        let back = Config::from_toml(&config.to_toml().unwrap()).unwrap();
        assert_eq!(back, config);
    }

    #[test]
    fn config_without_projects_serializes_no_projects_table() {
        let config = Config {
            default_project: Some("fbm".to_string()),
            ..Default::default()
        };
        let toml_str = config.to_toml().unwrap();
        assert!(
            !toml_str.contains("projects"),
            "an untouched repo config must gain no [projects] table: {toml_str}"
        );
    }

    #[test]
    fn projects_survive_the_global_merge_unchanged() {
        let config = layered_config();
        let merged = config.with_global_defaults(&global_with_scopables());
        assert_eq!(merged.projects, config.projects);
    }

    #[test]
    fn scopable_value_reads_each_key_in_the_config_get_string_form() {
        let config = layered_config();
        assert_eq!(
            config.scopable_value("dispatch.verify").as_deref(),
            Some("repo-verify")
        );
        assert_eq!(
            config.scopable_value("gates.reviewed").as_deref(),
            Some("false")
        );
        assert_eq!(
            config.scopable_value("default_branch").as_deref(),
            Some("repo-branch")
        );
        assert_eq!(
            config.scopable_value("max_refutations").as_deref(),
            Some("5")
        );
        assert_eq!(
            config.scopable_value("guidance.documents").as_deref(),
            Some("repo/*.md")
        );
        assert_eq!(config.scopable_value("remote.default"), None);
        assert_eq!(config.scopable_value("plan_review"), None);
        let a = &config.projects["a"];
        assert_eq!(a.value("dispatch.verify").as_deref(), Some("a-verify"));
        assert_eq!(a.value("gates.reviewed").as_deref(), Some("true"));
        assert_eq!(a.value("plan_review"), None);
        assert_eq!(a.value("default_branch").as_deref(), Some("a-branch"));
        assert_eq!(a.value("max_refutations").as_deref(), Some("0"));
        assert_eq!(a.value("guidance.documents").as_deref(), Some("a/*.md"));
        assert_eq!(ProjectOverrides::default().value("default_branch"), None);
    }

    #[test]
    fn resolver_env_beats_project_for_every_key() {
        let config = layered_config();
        let global = global_with_scopables();
        let env = env_of(&[
            ("RDM_DISPATCH_VERIFY", "env-verify"),
            ("RDM_GATES_REVIEWED", "false"),
            ("RDM_DEFAULT_BRANCH", "env-branch"),
            ("RDM_MAX_REFUTATIONS", "7"),
            ("RDM_GUIDANCE_DOCUMENTS", "env/*.md"),
        ]);
        for (key, want) in [
            ("dispatch.verify", "env-verify"),
            ("gates.reviewed", "false"),
            ("default_branch", "env-branch"),
            ("max_refutations", "7"),
            ("guidance.documents", "env/*.md"),
        ] {
            assert_eq!(
                resolve_scoped_value(key, Some("a"), &config, &global, &env).unwrap(),
                resolved(want, ConfigSource::Env),
                "{key}"
            );
        }
    }

    #[test]
    fn resolver_treats_a_blank_verify_env_as_unset() {
        let config = layered_config();
        let global = global_with_scopables();
        for blank in ["", "  \t "] {
            let env = move |k: &str| (k == "RDM_DISPATCH_VERIFY").then(|| blank.to_string());
            assert_eq!(
                resolve_scoped_value("dispatch.verify", Some("a"), &config, &global, env).unwrap(),
                resolved("a-verify", ConfigSource::Project),
                "{blank:?}"
            );
            assert_eq!(
                resolve_scoped_value("dispatch.verify", None, &Config::default(), &global, env)
                    .unwrap(),
                None,
                "{blank:?}"
            );
        }
    }

    #[test]
    fn resolver_treats_a_blank_verify_as_unset_at_every_layer() {
        let global = global_with_scopables();
        let blank_env = |k: &str| (k == "RDM_DISPATCH_VERIFY").then(|| "  ".to_string());
        let toml =
            "[dispatch]\nverify = \"  echo repo  \"\n[projects.a.dispatch]\nverify = \"  \"\n";
        let config = Config::from_toml(toml).unwrap();
        assert_eq!(
            resolve_scoped_value("dispatch.verify", Some("a"), &config, &global, blank_env)
                .unwrap(),
            resolved("echo repo", ConfigSource::Repo)
        );
        let blank_repo = Config::from_toml("[dispatch]\nverify = \" \t \"\n").unwrap();
        assert_eq!(
            resolve_scoped_value("dispatch.verify", None, &blank_repo, &global, no_env).unwrap(),
            None
        );
        let all_blank =
            Config::from_toml("[dispatch]\nverify = \"\"\n[projects.a.dispatch]\nverify = \" \"\n")
                .unwrap();
        assert_eq!(
            resolve_scoped_value("dispatch.verify", Some("a"), &all_blank, &global, blank_env)
                .unwrap(),
            None
        );
    }

    #[test]
    fn resolver_project_beats_repo_for_every_key() {
        let config = layered_config();
        let global = global_with_scopables();
        for (key, want) in [
            ("dispatch.verify", "a-verify"),
            ("gates.reviewed", "true"),
            ("default_branch", "a-branch"),
            ("max_refutations", "0"),
            ("guidance.documents", "a/*.md"),
        ] {
            assert_eq!(
                resolve_scoped_value(key, Some("a"), &config, &global, no_env).unwrap(),
                resolved(want, ConfigSource::Project),
                "{key}"
            );
        }
    }

    #[test]
    fn resolver_unknown_project_and_no_project_fall_through_to_repo() {
        let config = layered_config();
        let global = global_with_scopables();
        for project in [Some("b"), None] {
            for (key, want) in [
                ("dispatch.verify", "repo-verify"),
                ("gates.reviewed", "false"),
                ("default_branch", "repo-branch"),
                ("max_refutations", "5"),
                ("guidance.documents", "repo/*.md"),
            ] {
                assert_eq!(
                    resolve_scoped_value(key, project, &config, &global, no_env).unwrap(),
                    resolved(want, ConfigSource::Repo),
                    "{key} for {project:?}"
                );
            }
        }
    }

    #[test]
    fn resolver_falls_back_to_global_only_where_the_key_allows_it() {
        let config = Config::default();
        let global = global_with_scopables();
        assert_eq!(
            resolve_scoped_value("default_branch", Some("a"), &config, &global, no_env).unwrap(),
            resolved("global-branch", ConfigSource::Global)
        );
        assert_eq!(
            resolve_scoped_value("max_refutations", Some("a"), &config, &global, no_env).unwrap(),
            resolved("8", ConfigSource::Global)
        );
        for key in ["dispatch.verify", "gates.reviewed", "guidance.documents"] {
            assert_eq!(
                resolve_scoped_value(key, Some("a"), &config, &global, no_env).unwrap(),
                None,
                "{key} is repo-only and must never resolve from global config"
            );
        }
    }

    #[test]
    fn resolver_honors_rdm_reviewed_gate_for_gates_reviewed() {
        let config = layered_config();
        let global = GlobalConfig::default();
        assert_eq!(
            resolve_scoped_value(
                "gates.reviewed",
                Some("a"),
                &config,
                &global,
                env_of(&[("RDM_REVIEWED_GATE", "false")])
            )
            .unwrap(),
            resolved("false", ConfigSource::Env)
        );
        // RDM_REVIEWED_GATE — the variable the gate itself honors — wins
        // when both are set, so the resolver agrees with the gate.
        const GATE_ON: &[(&str, &str)] = &[
            ("RDM_REVIEWED_GATE", "true"),
            ("RDM_GATES_REVIEWED", "false"),
        ];
        const GATE_OFF: &[(&str, &str)] = &[
            ("RDM_REVIEWED_GATE", "false"),
            ("RDM_GATES_REVIEWED", "true"),
        ];
        for (pairs, gate) in [(GATE_ON, "true"), (GATE_OFF, "false")] {
            let both = env_of(pairs);
            let gate_decision = resolve_reviewed_gate(None, &config, &both).unwrap();
            assert_eq!(
                resolve_scoped_value("gates.reviewed", None, &config, &global, &both).unwrap(),
                resolved(&gate_decision.to_string(), ConfigSource::Env)
            );
            assert_eq!(gate_decision.to_string(), gate);
        }
        // RDM_REVIEWED_GATE applies to gates.reviewed only.
        assert_eq!(
            resolve_scoped_value(
                "default_branch",
                None,
                &config,
                &global,
                env_of(&[("RDM_REVIEWED_GATE", "true")])
            )
            .unwrap(),
            resolved("repo-branch", ConfigSource::Repo)
        );
    }

    #[test]
    fn resolver_rejects_an_invalid_rdm_reviewed_gate() {
        let err = resolve_scoped_value(
            "gates.reviewed",
            None,
            &Config::default(),
            &GlobalConfig::default(),
            env_of(&[("RDM_REVIEWED_GATE", "yes")]),
        )
        .unwrap_err();
        assert!(
            matches!(&err, Error::InvalidConfigValue { key, .. } if key == "RDM_REVIEWED_GATE"),
            "got {err:?}"
        );
    }

    #[test]
    fn resolver_rejects_an_invalid_generic_boolean_env_value() {
        let (key, var) = ("gates.reviewed", "RDM_GATES_REVIEWED");
        for bad in ["yes", "True", "1", ""] {
            let err = resolve_scoped_value(
                key,
                None,
                &Config::default(),
                &GlobalConfig::default(),
                |k: &str| (k == var).then(|| bad.to_string()),
            )
            .unwrap_err();
            assert!(
                matches!(&err, Error::InvalidConfigValue { key, value, .. }
                    if key == var && value == bad),
                "{var}={bad:?}: got {err:?}"
            );
        }
    }

    #[test]
    fn resolver_refuses_the_retired_plan_review_key_and_never_reads_its_variable() {
        let config = layered_config();
        let global = global_with_scopables();
        let err =
            resolve_scoped_value("plan_review", Some("a"), &config, &global, no_env).unwrap_err();
        assert!(
            matches!(&err, Error::KeyNotProjectScopable { key } if key == "plan_review"),
            "got {err:?}"
        );
        // A value `RDM_PLAN_REVIEW` used to reject changes no other key.
        let junk = env_of(&[("RDM_PLAN_REVIEW", "yes")]);
        for key in PROJECT_SCOPABLE_KEYS {
            assert_eq!(
                resolve_scoped_value(key, Some("a"), &config, &global, &junk).unwrap(),
                resolve_scoped_value(key, Some("a"), &config, &global, no_env).unwrap(),
                "{key}"
            );
        }
    }

    #[test]
    fn resolver_refuses_a_non_scopable_key_naming_the_scopable_ones() {
        let err = resolve_scoped_value(
            "remote.default",
            Some("a"),
            &Config::default(),
            &GlobalConfig::default(),
            no_env,
        )
        .unwrap_err();
        assert!(
            matches!(&err, Error::KeyNotProjectScopable { key } if key == "remote.default"),
            "got {err:?}"
        );
        let msg = err.to_string();
        assert!(msg.contains("remote.default"), "{msg}");
        for key in PROJECT_SCOPABLE_KEYS {
            assert!(msg.contains(key), "{key} missing from: {msg}");
        }
    }

    #[test]
    fn resolve_scoped_value_at_reads_the_plan_root() {
        let dir = tempfile::tempdir().unwrap();
        let global = GlobalConfig::default();
        // A missing rdm.toml resolves like a default config.
        assert_eq!(
            resolve_scoped_value_at_with_env(
                dir.path(),
                &global,
                "dispatch.verify",
                Some("a"),
                no_env
            )
            .unwrap(),
            None
        );
        std::fs::write(
            dir.path().join(REPO_CONFIG_FILE),
            layered_config().to_toml().unwrap(),
        )
        .unwrap();
        for project in [Some("a"), Some("b"), None] {
            for key in PROJECT_SCOPABLE_KEYS {
                assert_eq!(
                    resolve_scoped_value_at_with_env(dir.path(), &global, key, project, no_env)
                        .unwrap(),
                    resolve_scoped_value(key, project, &layered_config(), &global, no_env).unwrap(),
                    "{key} for {project:?}"
                );
            }
        }
        // A malformed rdm.toml also counts as default.
        std::fs::write(dir.path().join(REPO_CONFIG_FILE), "not = = toml [[[").unwrap();
        assert_eq!(
            resolve_scoped_value_at_with_env(
                dir.path(),
                &global,
                "dispatch.verify",
                Some("a"),
                no_env
            )
            .unwrap(),
            None
        );
    }

    #[test]
    fn guidance_documents_round_trip_and_survive_the_global_merge() {
        let toml = "[guidance]\ndocuments = \"rules/*.md\"\n";
        let config = Config::from_toml(toml).unwrap();
        assert_eq!(
            config.guidance,
            Some(GuidanceConfig {
                documents: Some("rules/*.md".to_string())
            })
        );
        let back = Config::from_toml(&config.to_toml().unwrap()).unwrap();
        assert_eq!(back, config);
        let merged = config.with_global_defaults(&GlobalConfig::default());
        assert_eq!(merged.guidance, config.guidance);
        assert!(!Config::default().to_toml().unwrap().contains("guidance"));
        assert!(REPO_ONLY_KEYS.contains(&"guidance.documents"));
    }

    #[test]
    fn guidance_documents_set_repo_wide_and_per_project() {
        let mut config = Config::default();
        set_key(&mut config, "guidance.documents", " rules/*.md ", None).unwrap();
        set_key(&mut config, "guidance.documents", "a/", Some("a")).unwrap();
        assert_eq!(
            repo_value(&config, "guidance.documents").as_deref(),
            Some("rules/*.md")
        );
        assert_eq!(
            config.projects["a"].value("guidance.documents").as_deref(),
            Some("a/")
        );
    }

    #[test]
    fn guidance_documents_that_match_nothing_are_refused() {
        for bad in [
            "",
            "  ",
            "/",
            "/docs/*.md",
            "!docs/*.md",
            "docs//*.md",
            "docs/*.md//",
            "./docs/*.md",
            "docs/../*.md",
        ] {
            let err = check_guidance_documents(bad).unwrap_err();
            assert!(
                matches!(&err, Error::InvalidConfigValue { key, value, .. }
                    if key == "guidance.documents" && value == bad),
                "{bad:?}: {err:?}"
            );
            for project in [None, Some("a")] {
                let mut config = Config::default();
                assert!(set_key(&mut config, "guidance.documents", bad, project).is_err());
            }
        }
    }

    #[test]
    fn resolve_guidance_documents_precedence_and_default() {
        let config = layered_config();
        let global = GlobalConfig::default();
        let resolve = |project, config: &Config, env: &dyn Fn(&str) -> Option<String>| {
            let resolved = resolve_guidance_documents(project, config, &global, env).unwrap();
            (resolved.value, resolved.source)
        };
        let env = env_of(&[("RDM_GUIDANCE_DOCUMENTS", "env/*.md")]);
        assert_eq!(
            resolve(Some("a"), &config, &env),
            ("env/*.md".to_string(), ConfigSource::Env)
        );
        assert_eq!(
            resolve(Some("a"), &config, &no_env),
            ("a/*.md".to_string(), ConfigSource::Project)
        );
        assert_eq!(
            resolve(Some("b"), &config, &no_env),
            ("repo/*.md".to_string(), ConfigSource::Repo)
        );
        let default = (
            DEFAULT_GUIDANCE_DOCUMENTS.to_string(),
            ConfigSource::Default,
        );
        assert_eq!(resolve(None, &Config::default(), &no_env), default);

        // Blank is unset, at every layer.
        let blank = Config::from_toml(
            "[guidance]\ndocuments = \"\"\n[projects.a.guidance]\ndocuments = \"  \"\n",
        )
        .unwrap();
        let blank_env = env_of(&[("RDM_GUIDANCE_DOCUMENTS", " ")]);
        assert_eq!(resolve(Some("a"), &blank, &blank_env), default);

        // A value written into the file by hand is checked too.
        let absolute = Config::from_toml("[guidance]\ndocuments = \"/x\"\n").unwrap();
        assert!(resolve_guidance_documents(None, &absolute, &global, no_env).is_err());
    }

    #[test]
    fn dispatch_verify_set_then_get_roundtrip() {
        let mut config = Config::default();
        set_key(
            &mut config,
            "dispatch.verify",
            "  bash scripts/ci.sh  ",
            None,
        )
        .unwrap();
        assert_eq!(
            repo_value(&config, "dispatch.verify"),
            Some("bash scripts/ci.sh".to_string()),
            "the value is trimmed on write and readable back"
        );
    }

    #[test]
    fn dispatch_verify_rejects_an_empty_command() {
        for empty in ["", "   ", "\t\n"] {
            let mut config = Config::default();
            let err = set_key(&mut config, "dispatch.verify", empty, None)
                .expect_err("an empty verify command must be rejected");
            let msg = err.to_string();
            assert!(
                msg.contains("dispatch.verify"),
                "the rejection must name the key: {msg}"
            );
            assert!(
                msg.contains("rdm.toml"),
                "the rejection must say how to remove the setting: {msg}"
            );
        }
    }

    // -----------------------------------------------------------------------
    // Extensions: trusted executables (global) and required extensions
    // (repo).
    // -----------------------------------------------------------------------

    #[test]
    fn required_extensions_round_trip_through_repo_config() {
        let toml = "[extensions.required]\nacme = \"^1.2\"\nlint = \">=0.3, <0.5\"\n";
        let config = Config::from_toml(toml).unwrap();
        let required = &config.extensions.as_ref().unwrap().required;
        assert_eq!(required["acme"], "^1.2");
        assert_eq!(required["lint"], ">=0.3, <0.5");
        let again = Config::from_toml(&config.to_toml().unwrap()).unwrap();
        assert_eq!(again, config);
        let merged = config.with_global_defaults(&GlobalConfig::default());
        assert_eq!(merged.extensions, config.extensions);
    }

    #[test]
    fn repo_config_validates_required_extensions() {
        for toml in [
            "[extensions.required]\nacme = \"latest\"\n",
            "[extensions.required]\nAcme = \"^1\"\n",
        ] {
            assert!(
                matches!(
                    Config::from_toml(toml),
                    Err(Error::InvalidConfigValue { .. })
                ),
                "{toml}"
            );
        }
        assert!(Config::from_toml("[extensions.trusted.acme]\npath = \"/x\"\n").is_err());
    }

    #[test]
    fn trusted_extensions_round_trip_through_global_config() {
        let toml = "[extensions.trusted.acme]\npath = \"/opt/acme/bin/rdm-ext-acme\"\n";
        let global = GlobalConfig::from_toml(toml).unwrap();
        let trusted: Vec<_> = global.trusted_extensions().collect();
        assert_eq!(
            trusted,
            vec![("acme", Path::new("/opt/acme/bin/rdm-ext-acme"))]
        );
        let again = GlobalConfig::from_toml(&global.to_toml().unwrap()).unwrap();
        assert_eq!(again, global);
    }

    #[test]
    fn global_config_refuses_a_relative_or_misnamed_trust_entry() {
        for (toml, key) in [
            (
                "[extensions.trusted.acme]\npath = \"rdm-ext-acme\"\n",
                "extensions.trusted.acme.path",
            ),
            (
                "[extensions.trusted.Acme]\npath = \"/opt/acme\"\n",
                "extensions.trusted.Acme",
            ),
        ] {
            match GlobalConfig::from_toml(toml) {
                Err(Error::InvalidConfigValue { key: got, .. }) => assert_eq!(got, key),
                other => panic!("{toml}: {other:?}"),
            }
        }
        assert!(
            GlobalConfig::from_toml("[extensions.trusted.acme]\npath = \"/x\"\nenabled = 1\n")
                .is_err()
        );
        assert!(GlobalConfig::from_toml("[extensions]\nrequired = {}\n").is_err());
    }

    #[test]
    fn trust_replaces_an_entry_and_returns_the_old_path() {
        let mut global = GlobalConfig::default();
        assert_eq!(global.trust("acme", Path::new("/a/acme")).unwrap(), None);
        assert_eq!(
            global.trust("acme", Path::new("/b/acme")).unwrap(),
            Some(PathBuf::from("/a/acme"))
        );
        assert_eq!(
            global.trusted_extensions().collect::<Vec<_>>(),
            vec![("acme", Path::new("/b/acme"))]
        );
        assert!(matches!(
            global.trust("acme", Path::new("acme")),
            Err(Error::InvalidConfigValue { .. })
        ));
        assert!(matches!(
            global.trust("not kebab", Path::new("/a")),
            Err(Error::InvalidConfigValue { .. })
        ));
    }

    #[test]
    fn untrust_removes_an_entry_and_refuses_an_unknown_one() {
        let mut global = GlobalConfig::default();
        global.trust("acme", Path::new("/a/acme")).unwrap();
        assert_eq!(global.untrust("acme").unwrap(), PathBuf::from("/a/acme"));
        assert_eq!(global.extensions, None, "an empty table is dropped");
        match global.untrust("acme") {
            Err(err @ Error::ExtensionNotTrusted { .. }) => {
                assert!(err.to_string().contains("acme"), "{err}");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn implied_requirements_follow_the_repo_wide_key() {
        let none = |_: &str| None;
        let implied = implied_requirements("[gates]\nreviewed = true\n", none);
        assert_eq!(
            implied.get(GATES_EXTENSION),
            Some(&semver::VersionReq::STAR),
            "{implied:?}"
        );
        assert!(implied_requirements("[gates]\nreviewed = false\n", none).is_empty());
        assert!(implied_requirements("default_format = \"json\"\n", none).is_empty());
    }

    #[test]
    fn implied_requirements_follow_a_project_scoped_key() {
        let none = |_: &str| None;
        let implied = implied_requirements("[projects.x.gates]\nreviewed = true\n", none);
        assert!(implied.contains_key(GATES_EXTENSION), "{implied:?}");
        assert!(implied_requirements("[projects.x.gates]\nreviewed = false\n", none).is_empty());
    }

    #[test]
    fn implied_requirements_follow_the_env_override_both_ways() {
        let on = |k: &str| (k == "RDM_REVIEWED_GATE").then(|| "true".to_string());
        let off = |k: &str| (k == "RDM_REVIEWED_GATE").then(|| "false".to_string());
        assert!(
            implied_requirements("[gates]\nreviewed = false\n", on).contains_key(GATES_EXTENSION),
            "env true over config false requires the extension"
        );
        assert!(
            implied_requirements("[gates]\nreviewed = true\n", off).is_empty(),
            "env false over config true requires nothing"
        );
    }

    #[test]
    fn an_invalid_gate_env_value_still_requires_gates() {
        for key in ["RDM_REVIEWED_GATE", "RDM_GATES_REVIEWED"] {
            let typo = |k: &str| (k == key).then(|| "ture".to_string());
            assert!(
                implied_requirements("", typo).contains_key(GATES_EXTENSION),
                "{key}: an unreadable override must not drop the requirement"
            );
        }
    }

    #[test]
    fn a_malformed_rdm_toml_implies_nothing() {
        let none = |_: &str| None;
        assert!(implied_requirements("[gates\nreviewed = true\n", none).is_empty());
        assert!(implied_requirements("default_format = \"bogus\"\n", none).is_empty());
    }

    #[test]
    fn required_extensions_reads_the_ranges() {
        let required = required_extensions(
            "default_format = \"json\"\n[extensions.required]\nacme = \"^1.2\"\nlint = \"=0.3.0\"\n",
        )
        .unwrap();
        assert_eq!(required.len(), 2);
        assert!(required["acme"].matches(&v("1.9.0")));
        assert!(!required["acme"].matches(&v("2.0.0")));
        assert!(required["lint"].matches(&v("0.3.0")));
        assert!(required_extensions("[extensions]\n").unwrap().is_empty());
    }

    #[test]
    fn required_extensions_is_empty_when_absent_or_unparseable() {
        for toml in ["", "default_format = \"json\"\n", "this is [not toml"] {
            assert!(required_extensions(toml).unwrap().is_empty(), "{toml}");
        }
    }

    #[test]
    fn required_extensions_refuses_every_other_key_and_shape() {
        match required_extensions("[extensions.trusted.acme]\npath = \"/opt/acme\"\n") {
            Err(err @ Error::RepoExtensionKeyNotAllowed { .. }) => {
                let message = err.to_string();
                assert!(message.contains("extensions.trusted"), "{message}");
                assert!(message.contains("rdm ext trust"), "{message}");
            }
            other => panic!("{other:?}"),
        }
        let invalid = |toml: &str| match required_extensions(toml) {
            Err(err @ Error::InvalidConfigValue { .. }) => err,
            other => panic!("{toml}: {other:?}"),
        };
        let err = invalid("[extensions.required]\nacme = { path = \"/opt/acme\" }\n");
        assert!(
            err.to_string().contains("extensions.required.acme"),
            "{err}"
        );
        assert!(err.to_string().contains("cannot name"), "{err}");
        let err = invalid("[extensions.required]\nacme = \"latest\"\n");
        assert!(
            err.to_string().contains("extensions.required.acme"),
            "{err}"
        );
        let err = invalid("[extensions.required]\nAcme = \"^1\"\n");
        assert!(
            err.to_string().contains("extensions.required.Acme"),
            "{err}"
        );
        let err = invalid("[extensions]\nrequired = \"acme\"\n");
        assert!(err.to_string().contains("'extensions.required'"), "{err}");
        let err = invalid("extensions = 3\n");
        assert!(err.to_string().contains("'extensions'"), "{err}");
    }

    #[test]
    fn status_reports_sync_against_the_repo_s_own_remote_and_the_rest_default_to_the_global() {
        let named = |name: &str| {
            Some(RemoteConfig {
                default: Some(name.to_string()),
            })
        };
        let global = GlobalConfig {
            remote: named("global"),
            ..Default::default()
        };
        let repo = Config {
            remote: named("repo"),
            ..Default::default()
        };
        assert_eq!(
            ConfiguredRemotes::new(&repo, &global),
            ConfiguredRemotes {
                status: Some("repo".to_string()),
                default: Some("repo".to_string()),
            }
        );
        assert_eq!(
            ConfiguredRemotes::new(&Config::default(), &global),
            ConfiguredRemotes {
                status: None,
                default: Some("global".to_string()),
            }
        );
    }

    #[test]
    fn the_configured_remotes_at_a_root_are_its_rdm_toml_s() {
        let dir = tempfile::TempDir::new().unwrap();
        std::fs::write(
            dir.path().join(REPO_CONFIG_FILE),
            "[remote]\ndefault = \"origin\"\n",
        )
        .unwrap();
        let remotes = ConfiguredRemotes::at(dir.path());
        assert_eq!(remotes.status.as_deref(), Some("origin"));
        assert_eq!(remotes.default.as_deref(), Some("origin"));

        std::fs::write(dir.path().join(REPO_CONFIG_FILE), "not = = toml [[[").unwrap();
        assert_eq!(ConfiguredRemotes::at(dir.path()).status, None);
    }
}
