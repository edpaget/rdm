//! The `[models]` table: its schema, its validation, and how the models
//! extension reads it from a configuration document.
//!
//! rdm-core keeps a configuration file's `[models]` table as an opaque value
//! it never reads, so `rdm config set` and `rdm ext trust` write it back as
//! it was. This module is the table's one reader: [`ModelsConfig::from_document`]
//! parses and validates it from the whole document text, [`effective`]
//! picks the table a run uses from the repo and global configs, and
//! [`load_strict`] does both over the two config files' text, reporting
//! each key in a `[models]` table that the schema does not know as an
//! [`UnknownKey`]: still ignored, never an error.

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;

use rdm_core::config::{Config, GlobalConfig};
use rdm_core::error::{Error, Result};
use rdm_core::model::{Effort, ModelTier};
use rdm_core::root::GlobalConfigText;
use serde::{Deserialize, Serialize};

use crate::policy::{DispatchStep, Host};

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
    /// Model tier for rating a phase's difficulty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub estimate: Option<ModelTier>,
}

/// The `[models.escalation]` table: how far the escalating steps
/// (`plan-revise`, `implement-rework`) may climb.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct EscalationConfig {
    /// The highest effort an escalated profile may reach (default
    /// [`crate::policy::DEFAULT_ESCALATION_CAP`], `xhigh`). Clamped per
    /// host at resolve time to the host's highest accepted effort, so `max`
    /// is an opt-in for `claude` and `pi` and is `xhigh` on `codex`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cap: Option<Effort>,
    /// Whether the escalating steps climb the ladder at all (default
    /// `true`). With `false`, `plan-revise` and `implement-rework` resolve
    /// their rung-0 profile on every round; the escalation count is still
    /// reported, and the number of rounds does not depend on it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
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
    /// [`crate::policy::DEFAULT_PLAN_FLOOR`], `medium`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_floor: Option<ModelTier>,
    /// The escalation ladder's settings (`[models.escalation]`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub escalation: Option<EscalationConfig>,
    /// The preset selected when neither `--preset` / `--no-preset` nor a
    /// non-blank `RDM_MODEL_PRESET` says otherwise (`[models] preset`; see
    /// [`crate::policy::select_preset`]).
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
    /// [`crate::policy`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profiles: Option<ProfilesConfig>,
    /// Named model presets (`[models.presets.<name>]`): sparse per-host
    /// overlays of per-tier and per-role model + effort overrides layered
    /// over the profile table when a policy is built for that preset (see
    /// [`crate::policy::ModelPolicy::for_preset`]).
    ///
    /// A configured preset with the name of a built-in preset
    /// ([`crate::policy::BUILTIN_PRESETS`]) replaces it entirely.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub presets: BTreeMap<String, PresetConfig>,
    /// The cross-provider finder's model and optional effort
    /// (`[models.cross_find]`), host-agnostic.
    ///
    /// Setting `model` turns on the `review-find-cross` dispatch step (see
    /// [`crate::policy::DispatchStep::ReviewFindCross`]); it runs at
    /// `review-find`'s resolved tier. An `effort` here must be accepted by
    /// every host, since the table applies on all of them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cross_find: Option<ProfileConfig>,
    /// Model-id prefix → provider label (`[models.providers]`).
    ///
    /// A resolved profile's provider is the label of the longest prefix its
    /// model id starts with, else the full model id (see
    /// [`crate::policy::ModelPolicy::provider`]). Labels must be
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
    /// Overrides for the pi host (`[models.presets.<name>.pi]`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pi: Option<PresetHostConfig>,
}

impl PresetConfig {
    /// Returns this preset's overrides for `host`, if any.
    #[must_use]
    pub fn for_host(&self, host: Host) -> Option<&PresetHostConfig> {
        match host {
            Host::Claude => self.claude.as_ref(),
            Host::Codex => self.codex.as_ref(),
            Host::Pi => self.pi.as_ref(),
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
    /// Override for the difficulty rater.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub estimate: Option<ProfileConfig>,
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
            DispatchStep::Estimate => self.estimate.as_ref(),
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
    /// Profiles for the pi host (`[models.profiles.pi]`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pi: Option<HostProfilesConfig>,
}

impl ProfilesConfig {
    /// Returns the profiles configured for `host`, if any.
    #[must_use]
    pub fn for_host(&self, host: Host) -> Option<&HostProfilesConfig> {
        match host {
            Host::Claude => self.claude.as_ref(),
            Host::Codex => self.codex.as_ref(),
            Host::Pi => self.pi.as_ref(),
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
fn validate_models(models: &ModelsConfig) -> Result<()> {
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

/// A configuration document, read for its `[models]` table only: every other
/// key is left to rdm-core's own config types.
#[derive(Deserialize)]
struct ModelsDocument {
    #[serde(default)]
    models: Option<ModelsConfig>,
}

impl ModelsConfig {
    /// Parses and validates the `[models]` table of the configuration
    /// document `text` (a repo `rdm.toml` or the global config), or `None`
    /// when the document has none.
    ///
    /// The table is parsed from the whole document, so a type error reports
    /// its line and column in the file.
    ///
    /// # Errors
    ///
    /// Returns [`Error::ConfigParse`] if `text` is not valid TOML or its
    /// `[models]` table does not match the schema, and
    /// [`Error::InvalidConfigValue`] if a profile or preset effort is not one
    /// its host accepts (see [`Host::valid_efforts`]), a
    /// `[models.cross_find]` effort is not one every host accepts, or a
    /// `[models.providers]` label is empty.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_ext_models::config::ModelsConfig;
    ///
    /// let models = ModelsConfig::from_document("default_project = \"x\"\n[models]\nsmall = \"haiku\"\n")
    ///     .unwrap()
    ///     .unwrap();
    /// assert_eq!(models.small.as_deref(), Some("haiku"));
    /// assert!(ModelsConfig::from_document("").unwrap().is_none());
    /// assert!(ModelsConfig::from_document("[models.profiles.codex.small]\neffort = \"max\"\n").is_err());
    /// ```
    pub fn from_document(text: &str) -> Result<Option<ModelsConfig>> {
        parse_document(text).map(|(models, _)| models)
    }
}

/// Parses and validates the `[models]` table of `text`, as
/// [`ModelsConfig::from_document`] does, and returns with it the dotted
/// path of each key inside the table the schema does not know
/// (`models.profiles.claude.small.modle`), in the order the deserializer
/// met them. Keys outside `[models]` are rdm-core's and not reported.
fn parse_document(text: &str) -> Result<(Option<ModelsConfig>, Vec<String>)> {
    let mut unknown = Vec::new();
    let deserializer = toml::Deserializer::parse(text).map_err(Error::from)?;
    let document: ModelsDocument = serde_ignored::deserialize(deserializer, |path| {
        let mut segments = Vec::new();
        key_segments(&path, &mut segments);
        if segments.first().map(String::as_str) == Some("models") {
            unknown.push(segments.join("."));
        }
    })
    .map_err(Error::from)?;
    if let Some(models) = &document.models {
        validate_models(models)?;
    }
    Ok((document.models, unknown))
}

/// Appends `path`'s key segments to `segments`, outermost first: each map
/// key and sequence index, skipping the `Option` and newtype layers
/// `serde_ignored` records between them (its own `Display` prints each as
/// a `?` segment).
fn key_segments(path: &serde_ignored::Path<'_>, segments: &mut Vec<String>) {
    use serde_ignored::Path;
    match path {
        Path::Root => {}
        Path::Seq { parent, index } => {
            key_segments(parent, segments);
            segments.push(index.to_string());
        }
        Path::Map { parent, key } => {
            key_segments(parent, segments);
            segments.push(key.clone());
        }
        Path::Some { parent }
        | Path::NewtypeStruct { parent }
        | Path::NewtypeVariant { parent } => key_segments(parent, segments),
    }
}

/// A key in a `[models]` table that the schema does not know: ignored, and
/// reported so a misspelling does not go unnoticed.
///
/// It prints as the `model.*` operations warn of it:
/// ``unknown key `models.smal` in rdm.toml is ignored — check its spelling``.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownKey {
    /// The file it is in: `rdm.toml` for the repo config, else the global
    /// config file's path.
    pub file: String,
    /// Its dotted path in the document, starting `models.`.
    pub key: String,
}

impl fmt::Display for UnknownKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "unknown key `{}` in {} is ignored — check its spelling",
            self.key, self.file
        )
    }
}

/// What [`load_strict`] loads: the `[models]` table a run uses, and every
/// key the repo and global tables hold that the schema does not know.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Loaded {
    /// The effective table ([`effective`]).
    pub models: ModelsConfig,
    /// The unknown keys: the repo file's, then the global file's, each in
    /// the order the deserializer met them. Both files are checked, even
    /// when the repo table shadows the global one.
    pub unknown_keys: Vec<UnknownKey>,
}

/// The `[models]` table a run uses: the repo config's, else the global
/// config's, else the default. The repo table replaces the global one
/// wholesale; the two are never merged field by field.
///
/// # Examples
///
/// ```
/// use rdm_ext_models::config::{ModelsConfig, effective};
///
/// let repo = ModelsConfig { small: Some("haiku".to_string()), ..Default::default() };
/// let global = ModelsConfig { medium: Some("sonnet".to_string()), ..Default::default() };
/// assert_eq!(effective(Some(repo.clone()), Some(global.clone())), repo);
/// assert_eq!(effective(None, Some(global.clone())), global);
/// assert_eq!(effective(None, None), ModelsConfig::default());
/// ```
#[must_use]
pub fn effective(repo: Option<ModelsConfig>, global: Option<ModelsConfig>) -> ModelsConfig {
    repo.or(global).unwrap_or_default()
}

/// Why [`load_strict`] refused the configuration: which file, and the
/// error.
///
/// It prints as the `model.*` operations report it: a repo file's error is
/// core's own, a global file's names the file. A caller that names the repo
/// file too wraps [`LoadError::Repo`] itself.
#[derive(Debug)]
pub enum LoadError {
    /// The repo `rdm.toml` does not parse or validate (any key, `[models]`
    /// included).
    Repo(Error),
    /// The global config file exists but could not be read.
    GlobalUnreadable {
        /// The global config file's path.
        path: PathBuf,
        /// Why it could not be read.
        error: std::io::Error,
    },
    /// The global config does not parse or validate (any key, `[models]`
    /// included).
    GlobalInvalid {
        /// The global config file's path.
        path: PathBuf,
        /// The parse or validation error, boxed to keep the error small.
        error: Box<Error>,
    },
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoadError::Repo(error) => fmt::Display::fmt(error, f),
            LoadError::GlobalUnreadable { path, error } => {
                write!(f, "failed to read {}: {error}", path.display())
            }
            LoadError::GlobalInvalid { path, error } => {
                write!(f, "invalid config at {}: {error}", path.display())
            }
        }
    }
}

impl std::error::Error for LoadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        // The wrapped error's own source, not the wrapped error, which the
        // message already prints, so a chain does not print it twice.
        match self {
            LoadError::Repo(error) => std::error::Error::source(error),
            LoadError::GlobalUnreadable { error, .. } => std::error::Error::source(error),
            LoadError::GlobalInvalid { error, .. } => std::error::Error::source(&**error),
        }
    }
}

/// Loads the `[models]` table a run uses, strictly: the repo config's, else
/// the global config's, else the default ([`effective`]).
///
/// `repo` is the repo `rdm.toml`'s text, `None` when there is no such file;
/// `global` is the global config file as
/// [`rdm_core::root::read_global_config_text`] read it. Each file is checked
/// whole: rdm-core's own config type ([`Config`] for the repo file,
/// [`GlobalConfig`] for the global one) checks every other key, then
/// [`ModelsConfig::from_document`] the `[models]` table. A missing file is
/// no table. The repo file is checked first, so when both are refused the
/// repo's error is returned.
///
/// A key inside either file's `[models]` table that the schema does not
/// know is ignored, as it always was, and reported in
/// [`Loaded::unknown_keys`].
///
/// This is the table's one loader: the `model.*` operations and the `rdm`
/// binary's `rdm model` and `rdm agent-config` call it, each reporting a
/// [`LoadError`] in its own words.
///
/// # Errors
///
/// - [`LoadError::Repo`] if `repo` does not parse or validate.
/// - [`LoadError::GlobalUnreadable`] if `global` is
///   [`GlobalConfigText::Unreadable`].
/// - [`LoadError::GlobalInvalid`] if the global config's text does not parse
///   or validate.
///
/// # Examples
///
/// ```
/// use rdm_core::root::GlobalConfigText;
/// use rdm_ext_models::config::{LoadError, load_strict};
///
/// let global = || GlobalConfigText::Read {
///     path: "config.toml".into(),
///     text: "[models]\nsmall = \"haiku\"\n".to_string(),
/// };
/// // With no repo table, the global table applies.
/// let loaded = load_strict(None, global()).unwrap();
/// assert_eq!(loaded.models.small.as_deref(), Some("haiku"));
/// // A repo table replaces it wholesale.
/// let loaded = load_strict(Some("[models]\nmedium = \"sonnet\"\n"), global()).unwrap();
/// assert_eq!(loaded.models.small, None);
/// // An unknown key is ignored and reported.
/// let loaded = load_strict(Some("[models]\nsmal = \"haiku\"\n"), GlobalConfigText::Missing).unwrap();
/// assert_eq!(
///     loaded.unknown_keys[0].to_string(),
///     "unknown key `models.smal` in rdm.toml is ignored — check its spelling"
/// );
/// // A refused file is named by the error's variant.
/// let bad = "[models.profiles.codex.small]\neffort = \"max\"\n";
/// assert!(matches!(
///     load_strict(Some(bad), GlobalConfigText::Missing),
///     Err(LoadError::Repo(_))
/// ));
/// let refused = load_strict(
///     None,
///     GlobalConfigText::Read { path: "config.toml".into(), text: bad.to_string() },
/// );
/// assert!(matches!(refused, Err(LoadError::GlobalInvalid { .. })));
/// ```
pub fn load_strict(
    repo: Option<&str>,
    global: GlobalConfigText,
) -> std::result::Result<Loaded, LoadError> {
    let mut unknown_keys = Vec::new();
    let unknown = |file: String, keys: Vec<String>| {
        keys.into_iter().map(move |key| UnknownKey {
            file: file.clone(),
            key,
        })
    };
    let repo = match repo {
        Some(text) => {
            Config::from_toml(text).map_err(LoadError::Repo)?;
            let (models, keys) = parse_document(text).map_err(LoadError::Repo)?;
            unknown_keys.extend(unknown("rdm.toml".to_string(), keys));
            models
        }
        None => None,
    };
    let global = match global {
        GlobalConfigText::Missing => None,
        GlobalConfigText::Unreadable { path, error } => {
            return Err(LoadError::GlobalUnreadable { path, error });
        }
        GlobalConfigText::Read { path, text } => {
            let invalid = |error: Error| LoadError::GlobalInvalid {
                path: path.clone(),
                error: Box::new(error),
            };
            GlobalConfig::from_toml(&text).map_err(invalid)?;
            let (models, keys) = parse_document(&text).map_err(invalid)?;
            unknown_keys.extend(unknown(path.display().to_string(), keys));
            models
        }
    };
    Ok(Loaded {
        models: effective(repo, global),
        unknown_keys,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A configuration document as these tests read it: its `[models]`
    /// table only.
    #[derive(Debug, Clone, PartialEq, Default, Serialize)]
    struct Doc {
        #[serde(skip_serializing_if = "Option::is_none")]
        models: Option<ModelsConfig>,
    }

    impl Doc {
        fn from_toml(s: &str) -> Result<Doc> {
            Ok(Doc {
                models: ModelsConfig::from_document(s)?,
            })
        }

        fn to_toml(&self) -> Result<String> {
            toml::to_string_pretty(self).map_err(Error::from)
        }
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
estimate = "medium"
"#;
        let config = Doc::from_toml(toml_str).unwrap();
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
        assert_eq!(steps.estimate, Some(ModelTier::Medium));
    }

    #[test]
    fn config_with_models_round_trip() {
        let config = Doc {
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
                    estimate: Some(ModelTier::Medium),
                }),
                profiles: None,
                presets: BTreeMap::new(),
                cross_find: None,
                providers: BTreeMap::new(),
            }),
        };
        let toml_str = config.to_toml().unwrap();
        assert!(toml_str.contains("review-find"));
        assert!(toml_str.contains("review-verify"));
        assert!(!toml_str.contains("review_find"));
        assert!(!toml_str.contains("review_verify"));
        assert!(toml_str.contains("review-consolidate"));
        assert!(!toml_str.contains("review_consolidate"));

        let parsed = Doc::from_toml(&toml_str).unwrap();
        assert_eq!(parsed, config);
    }

    #[test]
    fn models_omitted_when_none() {
        let toml_str = Doc::default().to_toml().unwrap();
        assert!(!toml_str.contains("[models]"));
    }

    #[test]
    fn effective_falls_back_to_the_global_table() {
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
        assert_eq!(effective(None, Some(global_models.clone())), global_models);
    }

    #[test]
    fn effective_takes_the_repo_table_wholesale() {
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
        // Wholesale override: repo's models table wins entirely, no deep merge
        // of individual fields against the global table.
        assert_eq!(
            effective(Some(repo_models.clone()), Some(global_models)),
            repo_models
        );
    }

    #[test]
    fn config_without_models_parses_to_none() {
        let toml_str = r#"default_project = "fbm""#;
        let config = Doc::from_toml(toml_str).unwrap();
        assert!(config.models.is_none());
    }

    #[test]
    fn validate_config_invalid_model_tier_rejected() {
        let toml_str = "[models]\nreview_floor = \"extra-large\"";
        let err = Doc::from_toml(toml_str).unwrap_err();
        assert!(
            matches!(err, Error::ConfigParse(_)),
            "expected ConfigParse, got {err:?}"
        );
    }

    #[test]
    fn validate_config_invalid_step_tier_rejected() {
        let toml_str = "[models.steps]\nplan = \"extra-large\"";
        let err = Doc::from_toml(toml_str).unwrap_err();
        assert!(
            matches!(err, Error::ConfigParse(_)),
            "expected ConfigParse, got {err:?}"
        );
    }

    #[test]
    fn empty_models_steps_table_parses_to_all_none() {
        let toml_str = "[models]\n[models.steps]\n";
        let config = Doc::from_toml(toml_str).unwrap();
        let models = config.models.expect("models section parsed");
        let steps = models.steps.expect("steps section parsed");
        assert_eq!(steps, StepTiersConfig::default());
    }

    #[test]
    fn partial_models_table_parses() {
        let toml_str = "[models]\nsmall = \"haiku\"\n";
        let config = Doc::from_toml(toml_str).unwrap();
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
        let config = Doc::from_toml(toml_str).unwrap();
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
        let config = Doc::from_toml(toml_str).unwrap();
        let again = Doc::from_toml(&config.to_toml().unwrap()).unwrap();
        assert_eq!(again, config);
    }

    #[test]
    fn unknown_effort_rejected_at_load_naming_valid_values() {
        let toml_str = "[models.profiles.claude.small]\neffort = \"ultra\"\n";
        for err in [
            Doc::from_toml(toml_str).unwrap_err(),
            Doc::from_toml(toml_str).unwrap_err(),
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
            Doc::from_toml(toml_str).unwrap_err(),
            Doc::from_toml(toml_str).unwrap_err(),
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
        let config = Doc::from_toml(toml_str).unwrap();
        let models = config.models.as_ref().unwrap();
        assert_eq!(models.plan_floor, Some(ModelTier::Small));
        assert_eq!(
            models.escalation,
            Some(EscalationConfig {
                cap: Some(Effort::High),
                enabled: None,
            })
        );
        let out = config.to_toml().unwrap();
        assert!(out.contains("plan_floor"), "{out}");
        assert_eq!(Doc::from_toml(&out).unwrap(), config);
        // `max` parses: the cap is clamped per host at resolve time.
        let max = Doc::from_toml("[models.escalation]\ncap = \"max\"\n").unwrap();
        assert_eq!(
            max.models.unwrap().escalation.unwrap().cap,
            Some(Effort::Max)
        );
    }

    #[test]
    fn escalation_enabled_parses_and_defaults_to_absent() {
        let off = Doc::from_toml("[models.escalation]\nenabled = false\n").unwrap();
        assert_eq!(off.models.unwrap().escalation.unwrap().enabled, Some(false));
        let on = Doc::from_toml("[models.escalation]\nenabled = true\n").unwrap();
        assert_eq!(on.models.unwrap().escalation.unwrap().enabled, Some(true));
        let absent = Doc::from_toml("[models.escalation]\ncap = \"high\"\n").unwrap();
        assert_eq!(absent.models.unwrap().escalation.unwrap().enabled, None);
    }

    #[test]
    fn escalation_enabled_non_boolean_rejected() {
        let err = Doc::from_toml("[models.escalation]\nenabled = \"no\"\n").unwrap_err();
        assert!(
            matches!(err, Error::ConfigParse(_)),
            "expected ConfigParse, got {err:?}"
        );
    }

    #[test]
    fn escalation_cap_invalid_effort_rejected() {
        let err = Doc::from_toml("[models.escalation]\ncap = \"ultra\"\n").unwrap_err();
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
        let config = Doc::from_toml(toml_str).unwrap();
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
        assert_eq!(Doc::from_toml(&out).unwrap(), config);
        // An absent providers map is not serialized.
        let bare = Doc::from_toml("[models]\nreview_floor = \"large\"\n").unwrap();
        assert!(bare.models.as_ref().unwrap().providers.is_empty());
        assert!(!bare.to_toml().unwrap().contains("providers"));
    }

    #[test]
    fn validate_rejects_cross_find_max_effort() {
        let toml_str = "[models.cross_find]\nmodel = \"openai/gpt-x\"\neffort = \"max\"\n";
        for err in [
            Doc::from_toml(toml_str).unwrap_err(),
            Doc::from_toml(toml_str).unwrap_err(),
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
        assert!(Doc::from_toml("[models.cross_find]\neffort = \"xhigh\"\n").is_ok());
    }

    #[test]
    fn validate_rejects_empty_provider_label() {
        let toml_str = "[models.providers]\n\"openai/\" = \"\"\n";
        match Doc::from_toml(toml_str).unwrap_err() {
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
        match Doc::from_toml(toml_str).unwrap_err() {
            Error::InvalidConfigValue { key, value, .. } => {
                assert_eq!(key, "models.presets.n.codex.steps.review-find-cross.effort");
                assert_eq!(value, "max");
            }
            other => panic!("expected InvalidConfigValue, got {other:?}"),
        }
    }

    #[test]
    fn plan_floor_invalid_tier_rejected() {
        let err = Doc::from_toml("[models]\nplan_floor = \"tiny\"\n").unwrap_err();
        assert!(
            matches!(err, Error::ConfigParse(_)),
            "expected ConfigParse, got {err:?}"
        );
    }

    #[test]
    fn estimate_keys_round_trip_and_resolve() {
        let toml_str = "[models.steps]\nestimate = \"medium\"\n\
                        [models.presets.p.claude.steps.estimate]\nmodel = \"gw/rater\"\n";
        let config = Doc::from_toml(toml_str).unwrap();
        assert_eq!(Doc::from_toml(&config.to_toml().unwrap()).unwrap(), config);

        let models = config.models.unwrap();
        let resolve = |preset| {
            crate::policy::ModelPolicy::for_preset(&models, preset)
                .unwrap()
                .resolve(DispatchStep::Estimate, None, Host::Claude)
                .cloned()
                .unwrap()
        };
        let configured = resolve(None);
        assert_eq!(
            (configured.model.as_str(), configured.effort),
            ("opus", Effort::Medium)
        );
        let overridden = resolve(Some("p"));
        assert_eq!(
            (overridden.model.as_str(), overridden.effort),
            ("gw/rater", Effort::Medium)
        );
    }

    #[test]
    fn new_step_keys_parse_in_steps_and_presets() {
        let toml_str = "[models.steps]\nplan-revise = \"large\"\nimplement-rework = \"frontier\"\n\
                        [models.presets.p.claude.steps.implement-rework]\neffort = \"high\"\n\
                        [models.presets.p.claude.steps.plan-revise]\nmodel = \"gw/plan\"\n";
        let config = Doc::from_toml(toml_str).unwrap();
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
        assert_eq!(Doc::from_toml(&out).unwrap(), config);
    }

    #[test]
    fn preset_codex_implement_rework_max_effort_rejected() {
        let toml_str = "[models.presets.n.codex.steps.implement-rework]\neffort = \"max\"\n";
        match Doc::from_toml(toml_str).unwrap_err() {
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
                Doc::from_toml(toml_str).unwrap_err(),
                Doc::from_toml(toml_str).unwrap_err(),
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
        let config = Doc::from_toml(toml_str).unwrap();
        assert!(Doc::from_toml(toml_str).is_ok());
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
        let without = Doc {
            models: Some(ModelsConfig {
                small: Some("opus".to_string()),
                ..Default::default()
            }),
        };
        assert!(!without.to_toml().unwrap().contains("presets"));

        let toml_str = "[models.presets.p.claude.steps.review-consolidate]\nmodel = \"fable\"\n\
                        [models.presets.p.codex.tiers.frontier]\neffort = \"xhigh\"\n";
        let config = Doc::from_toml(toml_str).unwrap();
        let out = config.to_toml().unwrap();
        assert!(out.contains("review-consolidate"), "{out}");
        assert_eq!(Doc::from_toml(&out).unwrap(), config);
    }

    #[test]
    fn presets_follow_wholesale_models_precedence() {
        let global = Doc::from_toml("[models.presets.g.claude.steps.plan]\nmodel = \"fable\"\n")
            .unwrap()
            .models;
        // A repo `[models]` table without presets hides the global presets.
        let repo = Doc::from_toml("[models]\nsmall = \"opus\"\n")
            .unwrap()
            .models;
        assert!(effective(repo, global.clone()).presets.is_empty());
        // A repo with no `[models]` inherits them.
        assert!(effective(None, global).presets.contains_key("g"));
    }

    #[test]
    fn claude_max_effort_accepted() {
        let toml_str = "[models.profiles.claude.frontier]\neffort = \"max\"\n";
        assert!(Doc::from_toml(toml_str).is_ok());
        assert!(Doc::from_toml(toml_str).is_ok());
    }

    #[test]
    fn frontier_accepted_as_step_tier_and_review_floor() {
        let toml_str =
            "[models]\nreview_floor = \"frontier\"\n[models.steps]\nplan = \"frontier\"\n";
        let config = Doc::from_toml(toml_str).unwrap();
        let models = config.models.unwrap();
        assert_eq!(models.review_floor, Some(ModelTier::Frontier));
        assert_eq!(models.steps.unwrap().plan, Some(ModelTier::Frontier));
    }

    /// A `[models]` table the validation refuses.
    const INVALID: &str = "[models.profiles.codex.small]\neffort = \"max\"\n";

    /// A global config file that exists but cannot be read.
    fn unreadable() -> GlobalConfigText {
        GlobalConfigText::Unreadable {
            path: PathBuf::from("/home/me/.config/rdm/config.toml"),
            error: std::io::Error::new(std::io::ErrorKind::PermissionDenied, "permission denied"),
        }
    }

    #[test]
    fn an_unreadable_global_config_is_global_unreadable_naming_the_file() {
        let err = load_strict(None, unreadable()).unwrap_err();
        let LoadError::GlobalUnreadable { path, error } = &err else {
            panic!("expected GlobalUnreadable, got {err:?}");
        };
        assert_eq!(path, &PathBuf::from("/home/me/.config/rdm/config.toml"));
        assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
        assert_eq!(
            err.to_string(),
            "failed to read /home/me/.config/rdm/config.toml: permission denied"
        );
    }

    #[test]
    fn an_unreadable_global_config_is_refused_even_under_a_repo_table() {
        let err = load_strict(Some("[models]\nsmall = \"haiku\"\n"), unreadable()).unwrap_err();
        assert!(matches!(err, LoadError::GlobalUnreadable { .. }), "{err:?}");
    }

    #[test]
    fn a_global_unreadable_source_does_not_repeat_the_io_error() {
        use std::error::Error as _;
        // The message already prints the io error, so the chain does not
        // carry it again: this io error has no source of its own.
        let err = load_strict(None, unreadable()).unwrap_err();
        assert!(err.source().is_none(), "{:?}", err.source());
    }

    #[test]
    fn a_global_invalid_source_does_not_repeat_the_parse_error() {
        use std::error::Error as _;
        let global = GlobalConfigText::Read {
            path: PathBuf::from("config.toml"),
            text: INVALID.to_string(),
        };
        let err = load_strict(None, global).unwrap_err();
        let LoadError::GlobalInvalid { error, .. } = &err else {
            panic!("expected GlobalInvalid, got {err:?}");
        };
        assert_eq!(
            err.to_string(),
            format!("invalid config at config.toml: {error}")
        );
        let repeated = err.source().map(ToString::to_string);
        assert_ne!(repeated, Some(error.to_string()));
    }

    #[test]
    fn an_invalid_repo_config_wins_over_an_unreadable_global_one() {
        let err = load_strict(Some(INVALID), unreadable()).unwrap_err();
        assert!(matches!(err, LoadError::Repo(_)), "{err:?}");
    }

    #[test]
    fn an_invalid_repo_config_wins_over_an_invalid_global_one() {
        let global = GlobalConfigText::Read {
            path: PathBuf::from("config.toml"),
            text: INVALID.to_string(),
        };
        let err = load_strict(Some(INVALID), global).unwrap_err();
        let LoadError::Repo(error) = &err else {
            panic!("expected Repo, got {err:?}");
        };
        // A repo error prints as core's own error, without a file name.
        assert_eq!(err.to_string(), error.to_string());
    }

    /// A `[models]` table with an unknown key at its top and one in a
    /// nested profile.
    const UNKNOWN_KEY: &str =
        "[models]\nsmal = \"haiku\"\n\n[models.profiles.claude.small]\nmodle = \"x\"\n";

    #[test]
    fn an_unknown_models_key_is_reported_not_refused() {
        let global = GlobalConfigText::Read {
            path: PathBuf::from("/home/me/.config/rdm/config.toml"),
            text: "[models.presets.fast.claude]\ntier = \"x\"\n".to_string(),
        };
        let loaded = load_strict(Some(UNKNOWN_KEY), global).unwrap();
        assert_eq!(loaded.models.small, None, "the unknown key is ignored");
        let messages: Vec<String> = loaded
            .unknown_keys
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(
            messages,
            [
                "unknown key `models.smal` in rdm.toml is ignored — check its spelling",
                "unknown key `models.profiles.claude.small.modle` in rdm.toml is ignored — \
                 check its spelling",
                "unknown key `models.presets.fast.claude.tier` in \
                 /home/me/.config/rdm/config.toml is ignored — check its spelling",
            ]
        );
    }

    #[test]
    fn keys_outside_models_are_not_reported() {
        let text = "default_project = \"x\"\nunknown_top = 1\n[models]\nsmall = \"haiku\"\n";
        let (models, unknown) = parse_document(text).unwrap();
        assert_eq!(models.unwrap().small.as_deref(), Some("haiku"));
        assert!(unknown.is_empty(), "{unknown:?}");
    }

    #[test]
    fn an_invalid_models_value_still_refuses() {
        // An effort its host does not accept.
        assert!(matches!(
            load_strict(Some(INVALID), GlobalConfigText::Missing),
            Err(LoadError::Repo(Error::InvalidConfigValue { .. }))
        ));
        // A type error, beside an unknown key.
        let typed = "[models]\nsmal = \"haiku\"\nsmall = 3\n";
        assert!(matches!(
            load_strict(Some(typed), GlobalConfigText::Missing),
            Err(LoadError::Repo(Error::ConfigParse(_)))
        ));
    }
}
