/// Plan repo configuration (`rdm.toml`) and global configuration.
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::model::{Effort, ModelTier};
use crate::model_policy::{DispatchStep, Host};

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
    "min_rdm_version",
];

/// Keys that may only be set in the global config (not in a repo `rdm.toml`).
pub const GLOBAL_ONLY_KEYS: &[&str] = &["root"];

/// Keys that may only be set in the repo config (not in the global config).
pub const REPO_ONLY_KEYS: &[&str] = &[
    "server.quick_filters",
    "dispatch.verify",
    "gates.reviewed",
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
        _ => None,
    }
}

/// Per-step model tier overrides within `[models.steps]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct StepTiersConfig {
    /// Model tier for the planning step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<ModelTier>,
    /// Model tier for the implementation step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub implement: Option<ModelTier>,
    /// Model tier for the review-find step.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "review-find"
    )]
    pub review_find: Option<ModelTier>,
    /// Model tier for the review-verify step.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "review-verify"
    )]
    pub review_verify: Option<ModelTier>,
    /// Model tier for the review-consolidate step (clustering duplicate
    /// findings before refutation).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "review-consolidate"
    )]
    pub review_consolidate: Option<ModelTier>,
    /// Model tier for mechanical (non-LLM-judgment) steps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mechanical: Option<ModelTier>,
    /// Model tier for plan-revise rounds; unset falls back to `plan`.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "plan-revise"
    )]
    pub plan_revise: Option<ModelTier>,
    /// Model tier for implement-rework rounds; unset falls back to
    /// `implement`.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "implement-rework"
    )]
    pub implement_rework: Option<ModelTier>,
}

/// The `[models.escalation]` table: how far the escalating steps
/// (`plan-revise`, `implement-rework`) may climb.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct EscalationConfig {
    /// The highest effort an escalated profile may reach (default
    /// [`crate::model_policy::DEFAULT_ESCALATION_CAP`], `xhigh`). Clamped per
    /// host at resolve time to the host's highest accepted effort, so `max`
    /// is a `claude`-only opt-in and is `xhigh` on `codex`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cap: Option<Effort>,
}

/// Configuration for the `[models]` table: model-tier sizing policy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ModelsConfig {
    /// Model id bound to the small tier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub small: Option<String>,
    /// Model id bound to the medium tier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub medium: Option<String>,
    /// Model id bound to the large tier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub large: Option<String>,
    /// Minimum tier that review steps may run on, regardless of a lower
    /// per-step override.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review_floor: Option<ModelTier>,
    /// Minimum tier the `plan` and `plan-revise` steps may run on (default
    /// [`crate::model_policy::DEFAULT_PLAN_FLOOR`], `medium`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_floor: Option<ModelTier>,
    /// The escalation ladder's settings (`[models.escalation]`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub escalation: Option<EscalationConfig>,
    /// The preset selected when neither `--preset` / `--no-preset` nor a
    /// non-blank `RDM_MODEL_PRESET` says otherwise (`[models] preset`; see
    /// [`crate::model_policy::select_preset`]).
    ///
    /// Not validated at load: an unknown name is reported only when a model
    /// command selects it, so a bad selector never breaks unrelated commands.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    /// Per-step tier overrides.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steps: Option<StepTiersConfig>,
    /// Per-host, per-tier model + effort profiles
    /// (`[models.profiles.<host>.<tier>]`).
    ///
    /// A profile's `model` takes precedence over the legacy
    /// `small`/`medium`/`large` keys (which only ever set the `claude`
    /// host's model); an unset field falls back to the built-in table in
    /// [`crate::model_policy`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profiles: Option<ProfilesConfig>,
    /// Named model presets (`[models.presets.<name>]`): sparse per-host
    /// overlays of per-tier and per-role model + effort overrides layered
    /// over the profile table when a policy is built for that preset (see
    /// [`crate::model_policy::ModelPolicy::for_preset`]).
    ///
    /// A configured preset with the name of a built-in preset
    /// ([`crate::model_policy::BUILTIN_PRESETS`]) replaces it entirely.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub presets: BTreeMap<String, PresetConfig>,
    /// The cross-provider finder's model and optional effort
    /// (`[models.cross_find]`), host-agnostic.
    ///
    /// Setting `model` turns on the `review-find-cross` dispatch step (see
    /// [`crate::model_policy::DispatchStep::ReviewFindCross`]); it runs at
    /// `review-find`'s resolved tier. An `effort` here must be accepted by
    /// every host, since the table applies on all of them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cross_find: Option<ProfileConfig>,
    /// Model-id prefix → provider label (`[models.providers]`).
    ///
    /// A resolved profile's provider is the label of the longest prefix its
    /// model id starts with, else the full model id (see
    /// [`crate::model_policy::ModelPolicy::provider`]). Labels must be
    /// non-empty. Keys containing `/` are quoted in TOML
    /// (`"openai/" = "openai"`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub providers: BTreeMap<String, String>,
}

/// One named model preset (`[models.presets.<name>]`), keyed by host.
///
/// Every field a preset leaves unset falls through to the configured or
/// built-in profile table, so a preset only states what it changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct PresetConfig {
    /// Overrides for the Claude Code host (`[models.presets.<name>.claude]`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claude: Option<PresetHostConfig>,
    /// Overrides for the Codex host (`[models.presets.<name>.codex]`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codex: Option<PresetHostConfig>,
}

impl PresetConfig {
    /// Returns this preset's overrides for `host`, if any.
    #[must_use]
    pub fn for_host(&self, host: Host) -> Option<&PresetHostConfig> {
        match host {
            Host::Claude => self.claude.as_ref(),
            Host::Codex => self.codex.as_ref(),
        }
    }
}

/// One host's overrides within a preset
/// (`[models.presets.<name>.<host>]`).
///
/// A role (`steps`) override takes precedence over a tier (`tiers`)
/// override field by field; both fall through to the profile table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct PresetHostConfig {
    /// Per-tier overrides (`[models.presets.<name>.<host>.tiers.<tier>]`),
    /// applied to every step that resolves to that tier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tiers: Option<HostProfilesConfig>,
    /// Per-role overrides (`[models.presets.<name>.<host>.steps.<step>]`),
    /// applied to that step at whatever tier it resolves to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steps: Option<StepProfilesConfig>,
}

/// Per-step model + effort overrides within a preset host
/// (`[models.presets.<name>.<host>.steps]`), keyed by the kebab-case
/// dispatch step name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct StepProfilesConfig {
    /// Override for the planning step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<ProfileConfig>,
    /// Override for the implementation step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub implement: Option<ProfileConfig>,
    /// Override for the review-find step.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "review-find"
    )]
    pub review_find: Option<ProfileConfig>,
    /// Override for the review-verify step.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "review-verify"
    )]
    pub review_verify: Option<ProfileConfig>,
    /// Override for the review-consolidate step.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "review-consolidate"
    )]
    pub review_consolidate: Option<ProfileConfig>,
    /// Override for mechanical (non-judgment) steps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mechanical: Option<ProfileConfig>,
    /// Override for plan-revise rounds, layered over the `plan` override.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "plan-revise"
    )]
    pub plan_revise: Option<ProfileConfig>,
    /// Override for implement-rework rounds, layered over the `implement`
    /// override.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "implement-rework"
    )]
    pub implement_rework: Option<ProfileConfig>,
    /// Override for the cross-provider finder, layered over
    /// `[models.cross_find]`. Its `model` alone turns the step on; it does
    /// not inherit the `review-find` override.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "review-find-cross"
    )]
    pub review_find_cross: Option<ProfileConfig>,
}

impl StepProfilesConfig {
    /// Returns the override configured for `step`, if any.
    #[must_use]
    pub fn for_step(&self, step: DispatchStep) -> Option<&ProfileConfig> {
        match step {
            DispatchStep::Plan => self.plan.as_ref(),
            DispatchStep::Implement => self.implement.as_ref(),
            DispatchStep::ReviewFind => self.review_find.as_ref(),
            DispatchStep::ReviewVerify => self.review_verify.as_ref(),
            DispatchStep::ReviewConsolidate => self.review_consolidate.as_ref(),
            DispatchStep::Mechanical => self.mechanical.as_ref(),
            DispatchStep::PlanRevise => self.plan_revise.as_ref(),
            DispatchStep::ImplementRework => self.implement_rework.as_ref(),
            DispatchStep::ReviewFindCross => self.review_find_cross.as_ref(),
        }
    }
}

/// The `[models.profiles]` table: model + effort profiles keyed by host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ProfilesConfig {
    /// Profiles for the Claude Code host (`[models.profiles.claude]`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claude: Option<HostProfilesConfig>,
    /// Profiles for the Codex host (`[models.profiles.codex]`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codex: Option<HostProfilesConfig>,
}

impl ProfilesConfig {
    /// Returns the profiles configured for `host`, if any.
    #[must_use]
    pub fn for_host(&self, host: Host) -> Option<&HostProfilesConfig> {
        match host {
            Host::Claude => self.claude.as_ref(),
            Host::Codex => self.codex.as_ref(),
        }
    }
}

/// One host's profiles, keyed by model tier (`[models.profiles.<host>]`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct HostProfilesConfig {
    /// Profile for the small tier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub small: Option<ProfileConfig>,
    /// Profile for the medium tier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub medium: Option<ProfileConfig>,
    /// Profile for the large tier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub large: Option<ProfileConfig>,
    /// Profile for the opt-in frontier tier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frontier: Option<ProfileConfig>,
}

impl HostProfilesConfig {
    /// Returns the profile configured for `tier`, if any.
    #[must_use]
    pub fn for_tier(&self, tier: ModelTier) -> Option<&ProfileConfig> {
        match tier {
            ModelTier::Small => self.small.as_ref(),
            ModelTier::Medium => self.medium.as_ref(),
            ModelTier::Large => self.large.as_ref(),
            ModelTier::Frontier => self.frontier.as_ref(),
        }
    }
}

/// A configured model + effort profile for one host and tier. Either field
/// may be omitted to keep its fallback.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ProfileConfig {
    /// Model id this tier runs on for the host.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Reasoning effort this tier runs at for the host. Must be one of the
    /// host's [`Host::valid_efforts`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<Effort>,
}

/// Global configuration stored at `~/.config/rdm/config.toml`.
///
/// Fields here act as fallback defaults for repo-level config and CLI flags.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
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

    /// Model-tier sizing policy (`[models]` table).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub models: Option<ModelsConfig>,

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
        let config: Self = toml::from_str(s)?;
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
    /// unrecognized value, or if a `[models.profiles.<host>.<tier>]` effort
    /// or a `[models.presets.<name>.<host>]` tier or step override effort is
    /// not one the host accepts (see [`Host::valid_efforts`]).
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
        validate_models(&self.models)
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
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

    /// Model-tier sizing policy (`[models]` table).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub models: Option<ModelsConfig>,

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
    /// unrecognized value, or if a `[models.profiles.<host>.<tier>]` effort
    /// or a `[models.presets.<name>.<host>]` tier or step override effort is
    /// not one the host accepts (see [`Host::valid_efforts`]), or if
    /// `min_rdm_version` is set but is not a strict semantic version (see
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
        validate_models(&self.models)
    }

    /// Returns a new `Config` where `None` fields are filled from the
    /// given [`GlobalConfig`] defaults.
    ///
    /// Fields that are already `Some` in `self` are preserved.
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
            models: self.models.clone().or_else(|| global.models.clone()),
            // A repo `Some(0)` wins: `0` is a deliberate value, not "unset".
            max_refutations: self.max_refutations.or(global.max_refutations),
            // Repo-only: no global fallback exists to fall back TO.
            dispatch: self.dispatch.clone(),
            gates: self.gates.clone(),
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
/// `dispatch.verify` is trimmed at every layer (environment, project, repo),
/// and a blank value at any layer counts as unset, so resolution falls
/// through to the next layer; blank everywhere resolves to `None`. A blank
/// `RDM_MAX_REFUTATIONS` is likewise unset. A `max_refutations` of `0` is a
/// value, not unset.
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
    // letting a verification gate pass without running anything. A blank
    // `max_refutations` (only the env layer can be blank) is unset too.
    let present = |v: String| match key {
        "dispatch.verify" => {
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

/// Every model tier, smallest first, for validation walks.
const VALIDATED_TIERS: [ModelTier; 4] = [
    ModelTier::Small,
    ModelTier::Medium,
    ModelTier::Large,
    ModelTier::Frontier,
];

/// Validates that every configured profile and preset effort is accepted by
/// its host, that a `[models.cross_find]` effort is accepted by every host,
/// and that no `[models.providers]` label is empty.
fn validate_models(models: &Option<ModelsConfig>) -> Result<()> {
    let Some(models) = models.as_ref() else {
        return Ok(());
    };
    for host in Host::ALL {
        check_effort(host, models.cross_find.as_ref(), || {
            "models.cross_find.effort".to_string()
        })?;
    }
    for (prefix, label) in &models.providers {
        if label.is_empty() {
            return Err(Error::InvalidConfigValue {
                key: format!("models.providers.\"{prefix}\""),
                value: label.clone(),
                valid: "a non-empty provider label".to_string(),
            });
        }
    }
    if let Some(profiles) = models.profiles.as_ref() {
        for host in Host::ALL {
            let Some(host_profiles) = profiles.for_host(host) else {
                continue;
            };
            for tier in VALIDATED_TIERS {
                check_effort(host, host_profiles.for_tier(tier), || {
                    format!("models.profiles.{host}.{tier}.effort")
                })?;
            }
        }
    }
    for (name, preset) in &models.presets {
        for host in Host::ALL {
            let Some(preset_host) = preset.for_host(host) else {
                continue;
            };
            if let Some(tiers) = preset_host.tiers.as_ref() {
                for tier in VALIDATED_TIERS {
                    check_effort(host, tiers.for_tier(tier), || {
                        format!("models.presets.{name}.{host}.tiers.{tier}.effort")
                    })?;
                }
            }
            if let Some(steps) = preset_host.steps.as_ref() {
                for step in DispatchStep::ALL {
                    check_effort(host, steps.for_step(step), || {
                        format!("models.presets.{name}.{host}.steps.{step}.effort")
                    })?;
                }
            }
        }
    }
    Ok(())
}

/// Rejects `profile`'s effort, if set, when `host` does not accept it,
/// naming the offending config key built by `key`.
fn check_effort(
    host: Host,
    profile: Option<&ProfileConfig>,
    key: impl FnOnce() -> String,
) -> Result<()> {
    if let Some(effort) = profile.and_then(|p| p.effort)
        && !host.valid_efforts().contains(&effort)
    {
        return Err(Error::InvalidConfigValue {
            key: key(),
            value: effort.to_string(),
            valid: host
                .valid_efforts()
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", "),
        });
    }
    Ok(())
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
        "default_branch" | "dispatch.verify" | "gates.reviewed" | "max_refutations" => {
            config.scopable_value(key)
        }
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
        _ => None,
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
            value,
            source: ConfigSource::Env,
        }));
    }
    Ok(resolve_unscoped(key, &repo(), global))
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
        "root" => {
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

    // --- [models] config tests ---

    #[test]
    fn parse_config_with_full_models_table() {
        let toml_str = r#"
[models]
small = "haiku"
medium = "sonnet"
large = "opus"
review_floor = "medium"

[models.steps]
plan = "medium"
implement = "large"
review-find = "medium"
review-verify = "large"
review-consolidate = "frontier"
mechanical = "small"
"#;
        let config = Config::from_toml(toml_str).unwrap();
        let models = config.models.expect("models section parsed");
        assert_eq!(models.small, Some("haiku".to_string()));
        assert_eq!(models.medium, Some("sonnet".to_string()));
        assert_eq!(models.large, Some("opus".to_string()));
        assert_eq!(models.review_floor, Some(ModelTier::Medium));

        let steps = models.steps.expect("steps section parsed");
        assert_eq!(steps.plan, Some(ModelTier::Medium));
        assert_eq!(steps.implement, Some(ModelTier::Large));
        assert_eq!(steps.review_find, Some(ModelTier::Medium));
        assert_eq!(steps.review_verify, Some(ModelTier::Large));
        assert_eq!(steps.review_consolidate, Some(ModelTier::Frontier));
        assert_eq!(steps.mechanical, Some(ModelTier::Small));
    }

    #[test]
    fn config_with_models_round_trip() {
        let config = Config {
            models: Some(ModelsConfig {
                small: Some("haiku".to_string()),
                medium: Some("sonnet".to_string()),
                large: Some("opus".to_string()),
                review_floor: Some(ModelTier::Medium),
                plan_floor: None,
                escalation: None,
                preset: Some("fable-build".to_string()),
                steps: Some(StepTiersConfig {
                    plan: Some(ModelTier::Medium),
                    implement: Some(ModelTier::Large),
                    review_find: Some(ModelTier::Medium),
                    review_verify: Some(ModelTier::Large),
                    review_consolidate: Some(ModelTier::Large),
                    mechanical: Some(ModelTier::Small),
                    plan_revise: None,
                    implement_rework: None,
                }),
                profiles: None,
                presets: BTreeMap::new(),
                cross_find: None,
                providers: BTreeMap::new(),
            }),
            ..Default::default()
        };
        let toml_str = config.to_toml().unwrap();
        assert!(toml_str.contains("review-find"));
        assert!(toml_str.contains("review-verify"));
        assert!(!toml_str.contains("review_find"));
        assert!(!toml_str.contains("review_verify"));
        assert!(toml_str.contains("review-consolidate"));
        assert!(!toml_str.contains("review_consolidate"));

        let parsed = Config::from_toml(&toml_str).unwrap();
        assert_eq!(parsed, config);
    }

    #[test]
    fn models_omitted_when_none() {
        let config = Config {
            default_project: Some("fbm".to_string()),
            ..Default::default()
        };
        let toml_str = config.to_toml().unwrap();
        assert!(!toml_str.contains("[models]"));
    }

    #[test]
    fn with_global_defaults_fills_models_from_global() {
        let repo_config = Config::default();
        let global_models = ModelsConfig {
            small: Some("haiku".to_string()),
            medium: Some("sonnet".to_string()),
            large: Some("opus".to_string()),
            review_floor: Some(ModelTier::Medium),
            plan_floor: None,
            escalation: None,
            preset: None,
            steps: None,
            profiles: None,
            presets: BTreeMap::new(),
            cross_find: None,
            providers: BTreeMap::new(),
        };
        let global = GlobalConfig {
            models: Some(global_models.clone()),
            ..Default::default()
        };
        let merged = repo_config.with_global_defaults(&global);
        assert_eq!(merged.models, Some(global_models));
    }

    #[test]
    fn with_global_defaults_repo_models_wins() {
        let repo_models = ModelsConfig {
            small: Some("haiku".to_string()),
            medium: None,
            large: None,
            review_floor: None,
            plan_floor: None,
            escalation: None,
            preset: None,
            steps: None,
            profiles: None,
            presets: BTreeMap::new(),
            cross_find: None,
            providers: BTreeMap::new(),
        };
        let global_models = ModelsConfig {
            small: Some("haiku".to_string()),
            medium: Some("sonnet".to_string()),
            large: Some("opus".to_string()),
            review_floor: Some(ModelTier::Large),
            plan_floor: None,
            escalation: None,
            preset: None,
            steps: None,
            profiles: None,
            presets: BTreeMap::new(),
            cross_find: None,
            providers: BTreeMap::new(),
        };
        let repo_config = Config {
            models: Some(repo_models.clone()),
            ..Default::default()
        };
        let global = GlobalConfig {
            models: Some(global_models),
            ..Default::default()
        };
        let merged = repo_config.with_global_defaults(&global);
        // Wholesale override: repo's models table wins entirely, no deep merge
        // of individual fields against the global table.
        assert_eq!(merged.models, Some(repo_models));
    }

    #[test]
    fn config_without_models_parses_to_none() {
        let toml_str = r#"default_project = "fbm""#;
        let config = Config::from_toml(toml_str).unwrap();
        assert!(config.models.is_none());
    }

    #[test]
    fn validate_config_invalid_model_tier_rejected() {
        let toml_str = "[models]\nreview_floor = \"extra-large\"";
        let err = Config::from_toml(toml_str).unwrap_err();
        assert!(
            matches!(err, Error::ConfigParse(_)),
            "expected ConfigParse, got {err:?}"
        );
    }

    #[test]
    fn validate_config_invalid_step_tier_rejected() {
        let toml_str = "[models.steps]\nplan = \"extra-large\"";
        let err = Config::from_toml(toml_str).unwrap_err();
        assert!(
            matches!(err, Error::ConfigParse(_)),
            "expected ConfigParse, got {err:?}"
        );
    }

    #[test]
    fn empty_models_steps_table_parses_to_all_none() {
        let toml_str = "[models]\n[models.steps]\n";
        let config = Config::from_toml(toml_str).unwrap();
        let models = config.models.expect("models section parsed");
        let steps = models.steps.expect("steps section parsed");
        assert_eq!(steps, StepTiersConfig::default());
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
    fn partial_models_table_parses() {
        let toml_str = "[models]\nsmall = \"haiku\"\n";
        let config = Config::from_toml(toml_str).unwrap();
        let models = config.models.expect("models section parsed");
        assert_eq!(models.small, Some("haiku".to_string()));
        assert_eq!(models.medium, None);
        assert_eq!(models.large, None);
        assert_eq!(models.review_floor, None);
        assert_eq!(models.steps, None);
    }

    // --- [models.profiles] config tests ---

    #[test]
    fn parse_config_with_model_profiles() {
        let toml_str = r#"
[models]
small = "opus"
[models.profiles.claude.large]
effort = "xhigh"
[models.profiles.claude.frontier]
model = "opus"
effort = "max"
[models.profiles.codex.small]
model = "gpt-6-sol"
[models.profiles.codex.frontier]
model = "gpt-6-astra"
effort = "xhigh"
"#;
        let config = Config::from_toml(toml_str).unwrap();
        let models = config.models.expect("models parsed");
        assert_eq!(models.small, Some("opus".to_string()));
        let profiles = models.profiles.expect("profiles parsed");
        let claude = profiles.claude.expect("claude profiles");
        assert_eq!(
            claude.large,
            Some(ProfileConfig {
                model: None,
                effort: Some(Effort::Xhigh)
            })
        );
        assert_eq!(
            claude.frontier,
            Some(ProfileConfig {
                model: Some("opus".to_string()),
                effort: Some(Effort::Max)
            })
        );
        assert_eq!(claude.small, None);
        let codex = profiles.codex.expect("codex profiles");
        assert_eq!(
            codex.small,
            Some(ProfileConfig {
                model: Some("gpt-6-sol".to_string()),
                effort: None
            })
        );
        assert_eq!(
            codex.frontier,
            Some(ProfileConfig {
                model: Some("gpt-6-astra".to_string()),
                effort: Some(Effort::Xhigh)
            })
        );
        // Round trip.
        let config = Config::from_toml(toml_str).unwrap();
        let again = Config::from_toml(&config.to_toml().unwrap()).unwrap();
        assert_eq!(again, config);
    }

    #[test]
    fn unknown_effort_rejected_at_load_naming_valid_values() {
        let toml_str = "[models.profiles.claude.small]\neffort = \"ultra\"\n";
        for err in [
            Config::from_toml(toml_str).unwrap_err(),
            GlobalConfig::from_toml(toml_str).unwrap_err(),
        ] {
            assert!(
                matches!(err, Error::ConfigParse(_)),
                "expected ConfigParse, got {err:?}"
            );
            let msg = err.to_string();
            assert!(msg.contains("ultra"), "{msg}");
            for valid in ["low", "medium", "high", "xhigh", "max"] {
                assert!(msg.contains(&format!("`{valid}`")), "{msg}");
            }
        }
    }

    #[test]
    fn codex_max_effort_rejected_naming_key_and_valid_values() {
        let toml_str = "[models.profiles.codex.small]\neffort = \"max\"\n";
        for err in [
            Config::from_toml(toml_str).unwrap_err(),
            GlobalConfig::from_toml(toml_str).unwrap_err(),
        ] {
            match err {
                Error::InvalidConfigValue { key, value, valid } => {
                    assert_eq!(key, "models.profiles.codex.small.effort");
                    assert_eq!(value, "max");
                    assert_eq!(valid, "low, medium, high, xhigh");
                }
                other => panic!("expected InvalidConfigValue, got {other:?}"),
            }
        }
    }

    #[test]
    fn models_plan_floor_and_escalation_cap_parse() {
        let toml_str = "[models]\nplan_floor = \"small\"\n[models.escalation]\ncap = \"high\"\n";
        let config = Config::from_toml(toml_str).unwrap();
        let models = config.models.as_ref().unwrap();
        assert_eq!(models.plan_floor, Some(ModelTier::Small));
        assert_eq!(
            models.escalation,
            Some(EscalationConfig {
                cap: Some(Effort::High)
            })
        );
        let out = config.to_toml().unwrap();
        assert!(out.contains("plan_floor"), "{out}");
        assert_eq!(Config::from_toml(&out).unwrap(), config);
        // `max` parses: the cap is clamped per host at resolve time.
        let max = Config::from_toml("[models.escalation]\ncap = \"max\"\n").unwrap();
        assert_eq!(
            max.models.unwrap().escalation.unwrap().cap,
            Some(Effort::Max)
        );
    }

    #[test]
    fn escalation_cap_invalid_effort_rejected() {
        let err = Config::from_toml("[models.escalation]\ncap = \"ultra\"\n").unwrap_err();
        assert!(
            matches!(err, Error::ConfigParse(_)),
            "expected ConfigParse, got {err:?}"
        );
    }

    #[test]
    fn parse_cross_find_and_providers_tables() {
        let toml_str = "[models.cross_find]\nmodel = \"openai/gpt-x\"\neffort = \"high\"\n\
                        [models.providers]\n\"openai/\" = \"openai\"\n\"claude-\" = \"anthropic\"\n\
                        [models.presets.p.claude.steps.review-find-cross]\nmodel = \"gw/cross\"\n";
        let config = Config::from_toml(toml_str).unwrap();
        let models = config.models.as_ref().unwrap();
        assert_eq!(
            models.cross_find,
            Some(ProfileConfig {
                model: Some("openai/gpt-x".to_string()),
                effort: Some(Effort::High),
            })
        );
        assert_eq!(models.providers["openai/"], "openai");
        assert_eq!(models.providers["claude-"], "anthropic");
        assert_eq!(models.providers.len(), 2);
        let preset_steps = models.presets["p"]
            .for_host(Host::Claude)
            .unwrap()
            .steps
            .as_ref()
            .unwrap();
        assert_eq!(
            preset_steps
                .for_step(DispatchStep::ReviewFindCross)
                .unwrap()
                .model
                .as_deref(),
            Some("gw/cross")
        );
        let out = config.to_toml().unwrap();
        assert_eq!(Config::from_toml(&out).unwrap(), config);
        // An absent providers map is not serialized.
        let bare = Config::from_toml("[models]\nreview_floor = \"large\"\n").unwrap();
        assert!(bare.models.as_ref().unwrap().providers.is_empty());
        assert!(!bare.to_toml().unwrap().contains("providers"));
    }

    #[test]
    fn validate_rejects_cross_find_max_effort() {
        let toml_str = "[models.cross_find]\nmodel = \"openai/gpt-x\"\neffort = \"max\"\n";
        for err in [
            Config::from_toml(toml_str).unwrap_err(),
            GlobalConfig::from_toml(toml_str).unwrap_err(),
        ] {
            match err {
                Error::InvalidConfigValue { key, value, valid } => {
                    assert_eq!(key, "models.cross_find.effort");
                    assert_eq!(value, "max");
                    assert_eq!(valid, "low, medium, high, xhigh");
                }
                other => panic!("expected InvalidConfigValue, got {other:?}"),
            }
        }
        // An effort every host accepts parses.
        assert!(Config::from_toml("[models.cross_find]\neffort = \"xhigh\"\n").is_ok());
    }

    #[test]
    fn validate_rejects_empty_provider_label() {
        let toml_str = "[models.providers]\n\"openai/\" = \"\"\n";
        match Config::from_toml(toml_str).unwrap_err() {
            Error::InvalidConfigValue { key, value, .. } => {
                assert_eq!(key, "models.providers.\"openai/\"");
                assert_eq!(value, "");
            }
            other => panic!("expected InvalidConfigValue, got {other:?}"),
        }
    }

    #[test]
    fn validate_rejects_preset_review_find_cross_bad_effort() {
        let toml_str = "[models.presets.n.codex.steps.review-find-cross]\neffort = \"max\"\n";
        match Config::from_toml(toml_str).unwrap_err() {
            Error::InvalidConfigValue { key, value, .. } => {
                assert_eq!(key, "models.presets.n.codex.steps.review-find-cross.effort");
                assert_eq!(value, "max");
            }
            other => panic!("expected InvalidConfigValue, got {other:?}"),
        }
    }

    #[test]
    fn plan_floor_invalid_tier_rejected() {
        let err = Config::from_toml("[models]\nplan_floor = \"tiny\"\n").unwrap_err();
        assert!(
            matches!(err, Error::ConfigParse(_)),
            "expected ConfigParse, got {err:?}"
        );
    }

    #[test]
    fn new_step_keys_parse_in_steps_and_presets() {
        let toml_str = "[models.steps]\nplan-revise = \"large\"\nimplement-rework = \"frontier\"\n\
                        [models.presets.p.claude.steps.implement-rework]\neffort = \"high\"\n\
                        [models.presets.p.claude.steps.plan-revise]\nmodel = \"gw/plan\"\n";
        let config = Config::from_toml(toml_str).unwrap();
        let models = config.models.as_ref().unwrap();
        let steps = models.steps.as_ref().unwrap();
        assert_eq!(steps.plan_revise, Some(ModelTier::Large));
        assert_eq!(steps.implement_rework, Some(ModelTier::Frontier));
        let preset_steps = models.presets["p"]
            .for_host(Host::Claude)
            .unwrap()
            .steps
            .as_ref()
            .unwrap();
        assert_eq!(
            preset_steps
                .for_step(DispatchStep::ImplementRework)
                .unwrap()
                .effort,
            Some(Effort::High)
        );
        assert_eq!(
            preset_steps
                .for_step(DispatchStep::PlanRevise)
                .unwrap()
                .model
                .as_deref(),
            Some("gw/plan")
        );
        let out = config.to_toml().unwrap();
        assert!(out.contains("implement-rework"), "{out}");
        assert!(!out.contains("implement_rework"), "{out}");
        assert_eq!(Config::from_toml(&out).unwrap(), config);
    }

    #[test]
    fn preset_codex_implement_rework_max_effort_rejected() {
        let toml_str = "[models.presets.n.codex.steps.implement-rework]\neffort = \"max\"\n";
        match Config::from_toml(toml_str).unwrap_err() {
            Error::InvalidConfigValue { key, value, .. } => {
                assert_eq!(key, "models.presets.n.codex.steps.implement-rework.effort");
                assert_eq!(value, "max");
            }
            other => panic!("expected InvalidConfigValue, got {other:?}"),
        }
    }

    // --- [models.presets] config tests ---

    #[test]
    fn preset_host_unsupported_effort_rejected_naming_key() {
        let cases = [
            (
                "[models.presets.p.codex.steps.review-find]\neffort = \"max\"\n",
                "models.presets.p.codex.steps.review-find.effort",
            ),
            (
                "[models.presets.p.codex.tiers.small]\neffort = \"max\"\n",
                "models.presets.p.codex.tiers.small.effort",
            ),
        ];
        for (toml_str, want_key) in cases {
            for err in [
                Config::from_toml(toml_str).unwrap_err(),
                GlobalConfig::from_toml(toml_str).unwrap_err(),
            ] {
                match err {
                    Error::InvalidConfigValue { key, value, valid } => {
                        assert_eq!(key, want_key);
                        assert_eq!(value, "max");
                        assert_eq!(valid, "low, medium, high, xhigh");
                    }
                    other => panic!("expected InvalidConfigValue, got {other:?}"),
                }
            }
        }
    }

    #[test]
    fn preset_with_host_supported_effort_parses() {
        let toml_str = r#"
[models.presets.fable-build.claude.steps.plan]
model = "fable"
[models.presets.fable-build.claude.steps.implement]
model = "fable"
effort = "max"
[models.presets.cheap.claude.tiers.large]
model = "opus"
effort = "medium"
"#;
        let config = Config::from_toml(toml_str).unwrap();
        assert!(GlobalConfig::from_toml(toml_str).is_ok());
        let presets = config.models.expect("models parsed").presets;
        let steps = presets["fable-build"]
            .for_host(Host::Claude)
            .and_then(|h| h.steps.as_ref())
            .expect("steps parsed");
        assert_eq!(
            steps.for_step(DispatchStep::Implement),
            Some(&ProfileConfig {
                model: Some("fable".to_string()),
                effort: Some(Effort::Max),
            })
        );
        assert_eq!(steps.for_step(DispatchStep::ReviewFind), None);
        let tiers = presets["cheap"]
            .for_host(Host::Claude)
            .and_then(|h| h.tiers.as_ref())
            .expect("tiers parsed");
        assert_eq!(
            tiers.for_tier(ModelTier::Large),
            Some(&ProfileConfig {
                model: Some("opus".to_string()),
                effort: Some(Effort::Medium),
            })
        );
        assert!(presets["cheap"].for_host(Host::Codex).is_none());
    }

    #[test]
    fn presets_round_trip_and_are_omitted_when_empty() {
        let without = Config {
            models: Some(ModelsConfig {
                small: Some("opus".to_string()),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert!(!without.to_toml().unwrap().contains("presets"));

        let toml_str = "[models.presets.p.claude.steps.review-consolidate]\nmodel = \"fable\"\n\
                        [models.presets.p.codex.tiers.frontier]\neffort = \"xhigh\"\n";
        let config = Config::from_toml(toml_str).unwrap();
        let out = config.to_toml().unwrap();
        assert!(out.contains("review-consolidate"), "{out}");
        assert_eq!(Config::from_toml(&out).unwrap(), config);
    }

    #[test]
    fn presets_follow_wholesale_models_precedence() {
        let global =
            GlobalConfig::from_toml("[models.presets.g.claude.steps.plan]\nmodel = \"fable\"\n")
                .unwrap();
        // A repo `[models]` table without presets hides the global presets.
        let repo = Config::from_toml("[models]\nsmall = \"opus\"\n").unwrap();
        let merged = repo.with_global_defaults(&global);
        assert!(merged.models.expect("repo models").presets.is_empty());
        // A repo with no `[models]` inherits them.
        let merged = Config::default().with_global_defaults(&global);
        assert!(
            merged
                .models
                .expect("global models")
                .presets
                .contains_key("g")
        );
    }

    #[test]
    fn claude_max_effort_accepted() {
        let toml_str = "[models.profiles.claude.frontier]\neffort = \"max\"\n";
        assert!(Config::from_toml(toml_str).is_ok());
        assert!(GlobalConfig::from_toml(toml_str).is_ok());
    }

    #[test]
    fn frontier_accepted_as_step_tier_and_review_floor() {
        let toml_str =
            "[models]\nreview_floor = \"frontier\"\n[models.steps]\nplan = \"frontier\"\n";
        let config = Config::from_toml(toml_str).unwrap();
        let models = config.models.unwrap();
        assert_eq!(models.review_floor, Some(ModelTier::Frontier));
        assert_eq!(models.steps.unwrap().plan, Some(ModelTier::Frontier));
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

[projects.a]
default_branch = "a-branch"
plan_review = true
max_refutations = 0

[projects.a.dispatch]
verify = "a-verify"

[projects.a.gates]
reviewed = true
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
    fn project_scopable_keys_are_the_four_known_keys() {
        assert_eq!(
            PROJECT_SCOPABLE_KEYS,
            &[
                "dispatch.verify",
                "gates.reviewed",
                "default_branch",
                "max_refutations"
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
        assert_eq!(config.scopable_value("remote.default"), None);
        assert_eq!(config.scopable_value("plan_review"), None);
        let a = &config.projects["a"];
        assert_eq!(a.value("dispatch.verify").as_deref(), Some("a-verify"));
        assert_eq!(a.value("gates.reviewed").as_deref(), Some("true"));
        assert_eq!(a.value("plan_review"), None);
        assert_eq!(a.value("default_branch").as_deref(), Some("a-branch"));
        assert_eq!(a.value("max_refutations").as_deref(), Some("0"));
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
        ]);
        for (key, want) in [
            ("dispatch.verify", "env-verify"),
            ("gates.reviewed", "false"),
            ("default_branch", "env-branch"),
            ("max_refutations", "7"),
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
        for key in ["dispatch.verify", "gates.reviewed"] {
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
}
