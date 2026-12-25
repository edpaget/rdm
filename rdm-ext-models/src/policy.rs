//! Model-tier sizing policy resolution for dispatch steps.
//!
//! This is the single source of truth for turning a dispatch step (plus an
//! optional caller tier hint) into a concrete
//! [`Profile`](crate::policy::Profile) — a model id and a reasoning
//! [`Effort`](rdm_core::model::Effort) — for a given
//! [`Host`](crate::policy::Host), applying the `[models]` policy
//! ([`crate::config::ModelsConfig`]) with the built-in
//! [`default_profile`](crate::policy::default_profile) table layered
//! underneath. CLI and skill consumers should call
//! [`ModelPolicy::resolve`](crate::policy::ModelPolicy::resolve) rather
//! than re-implementing this table.
//!
//! Resolution runs in two stages:
//! [`ModelPolicy::resolve_tier`](crate::policy::ModelPolicy::resolve_tier)
//! picks a [`ModelTier`](rdm_core::model::ModelTier) (caller hint →
//! `[models.steps]` → step default, then a per-step floor), and
//! [`ModelPolicy::profile`](crate::policy::ModelPolicy::profile) maps
//! that tier to the host's configured-or-default profile. No built-in default
//! ever resolves to [`ModelTier::Frontier`](rdm_core::model::ModelTier::Frontier).
//!
//! [`ModelPolicy::resolve_request`](crate::policy::ModelPolicy::resolve_request)
//! is the one entry point for a full request
//! ([`ResolveRequest`](crate::policy::ResolveRequest)); its result
//! carries the profile's [`provider`](crate::policy::ModelPolicy::provider)
//! label (`[models.providers]`). Two steps, [`DispatchStep::PlanRevise`] and
//! [`DispatchStep::ImplementRework`], **escalate**: the request's escalation
//! count (see [`Escalation`](crate::policy::Escalation)) climbs their
//! base step's profile — effort first, then tier once effort reaches the
//! `[models.escalation] cap`. The refuter ([`DispatchStep::ReviewVerify`])
//! takes an **item tier** that clamps its tier up to at least the
//! implementer's for that item. The cross-provider finder
//! ([`DispatchStep::ReviewFindCross`]) is unset unless a model is configured
//! for it (`[models.cross_find]` or a preset role override).
//!
//! A policy may also be built for a named **preset**
//! ([`ModelPolicy::for_preset`](crate::policy::ModelPolicy::for_preset)):
//! a sparse overlay that changes what a tier or a role *runs on*, never which
//! tier is picked. Each field (model, effort) of the profile a step resolves
//! to is layered independently: the preset's role (step) override, else the
//! preset's override for the resolved tier, else the configured-or-default
//! profile. Presets come from config (`[models.presets.<name>]`) or are built
//! in ([`BUILTIN_PRESETS`](crate::policy::BUILTIN_PRESETS)); a
//! configured preset replaces a built-in one of the same name.
//! [`select_preset`](crate::policy::select_preset) picks the preset for
//! one run: the `--preset` / `--no-preset` flag, else `RDM_MODEL_PRESET`, else
//! the `[models] preset` key, else none.

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use serde::Serialize;

use rdm_core::model::{Effort, ModelTier, ParseError};

use crate::config::{
    ModelsConfig, PresetConfig, PresetHostConfig, ProfileConfig, StepProfilesConfig,
    StepTiersConfig,
};
use crate::error::Error;

/// Built-in minimum tier review steps may run on when `[models]` does not
/// override it.
pub const DEFAULT_REVIEW_FLOOR: ModelTier = ModelTier::Medium;

/// Built-in minimum tier the [`DispatchStep::Plan`] and
/// [`DispatchStep::PlanRevise`] steps run on when `[models] plan_floor` does
/// not override it, so the planner is never sized below the medium tier
/// unless an operator opts in.
pub const DEFAULT_PLAN_FLOOR: ModelTier = ModelTier::Medium;

/// Built-in highest effort an escalating step climbs to when
/// `[models.escalation] cap` does not override it. `max` is reachable only by
/// configuring it.
pub const DEFAULT_ESCALATION_CAP: Effort = Effort::Xhigh;

/// Every tier, smallest first.
const ALL_TIERS: [ModelTier; 4] = [
    ModelTier::Small,
    ModelTier::Medium,
    ModelTier::Large,
    ModelTier::Frontier,
];

/// An agent host whose runtime runs a dispatched model.
///
/// Each host has its own model ids, its own accepted effort levels
/// ([`Host::valid_efforts`]), and its own four-tier profile table
/// ([`default_profile`]). Tiers are not aligned across hosts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Host {
    /// Claude Code (`claude --model <id> --effort <effort>`). The default.
    #[default]
    Claude,
    /// The Codex CLI (`codex -m <id> -c model_reasoning_effort=<effort>`).
    Codex,
    /// The pi coding agent (`pi --model <provider>/<id> --thinking <effort>`).
    Pi,
}

impl Host {
    /// Every host, in canonical order.
    pub const ALL: [Host; 3] = [Host::Claude, Host::Codex, Host::Pi];

    /// Returns the effort levels this host's runtime accepts.
    ///
    /// `claude` and `pi` accept all five [`Effort`] levels (pi has two lower
    /// thinking levels, `off` and `minimal`, that rdm has no effort for).
    /// `codex` accepts up to `xhigh`: the shipped Codex runtime's process
    /// guard refuses `max`, and rdm must never emit an effort its runtime
    /// will not run.
    #[must_use]
    pub fn valid_efforts(self) -> &'static [Effort] {
        match self {
            Host::Claude | Host::Pi => &[
                Effort::Low,
                Effort::Medium,
                Effort::High,
                Effort::Xhigh,
                Effort::Max,
            ],
            Host::Codex => &[Effort::Low, Effort::Medium, Effort::High, Effort::Xhigh],
        }
    }
}

impl fmt::Display for Host {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Host::Claude => write!(f, "claude"),
            Host::Codex => write!(f, "codex"),
            Host::Pi => write!(f, "pi"),
        }
    }
}

impl FromStr for Host {
    type Err = ParseError;

    /// Parses a lowercase host name.
    ///
    /// # Errors
    ///
    /// Returns [`ParseError`] if `s` is not `claude`, `codex` or `pi`.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "claude" => Ok(Host::Claude),
            "codex" => Ok(Host::Codex),
            "pi" => Ok(Host::Pi),
            other => Err(ParseError::new("host", other, "claude, codex or pi")),
        }
    }
}

/// A resolved model id plus the reasoning effort to run it at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Profile {
    /// Concrete model id passed to the host runtime.
    pub model: String,
    /// Reasoning effort, always one of the host's [`Host::valid_efforts`].
    pub effort: Effort,
}

/// Returns the built-in `(model, effort)` profile for `host` at `tier`.
///
/// | Tier | claude | codex | pi |
/// |---|---|---|---|
/// | small | opus @ low | gpt-6-sol @ medium | acp/claude/opus @ low |
/// | medium | opus @ medium | gpt-6-sol @ high | acp/claude/opus @ medium |
/// | large | opus @ high | gpt-6-astra @ medium | acp/claude/opus @ high |
/// | frontier | opus @ xhigh | gpt-6-astra @ xhigh | acp/claude/opus @ xhigh |
///
/// A `pi` model is named as pi names it, `<provider>/<id>`; the defaults are
/// Claude over ACP, at the `claude` host's efforts.
///
/// `docs/specs/lane/model-profiles.md#default-table` lists them for users.
#[must_use]
pub fn default_profile(host: Host, tier: ModelTier) -> (&'static str, Effort) {
    match (host, tier) {
        (Host::Claude, ModelTier::Small) => ("opus", Effort::Low),
        (Host::Claude, ModelTier::Medium) => ("opus", Effort::Medium),
        (Host::Claude, ModelTier::Large) => ("opus", Effort::High),
        (Host::Claude, ModelTier::Frontier) => ("opus", Effort::Xhigh),
        (Host::Codex, ModelTier::Small) => ("gpt-6-sol", Effort::Medium),
        (Host::Codex, ModelTier::Medium) => ("gpt-6-sol", Effort::High),
        (Host::Codex, ModelTier::Large) => ("gpt-6-astra", Effort::Medium),
        (Host::Codex, ModelTier::Frontier) => ("gpt-6-astra", Effort::Xhigh),
        (Host::Pi, ModelTier::Small) => ("acp/claude/opus", Effort::Low),
        (Host::Pi, ModelTier::Medium) => ("acp/claude/opus", Effort::Medium),
        (Host::Pi, ModelTier::Large) => ("acp/claude/opus", Effort::High),
        (Host::Pi, ModelTier::Frontier) => ("acp/claude/opus", Effort::Xhigh),
    }
}

/// A step in the agentic dispatch pipeline that requires a sized model.
///
/// Each variant carries its own built-in default tier (see
/// [`DispatchStep::default_tier`]) and floor (see [`DispatchStep::floor`]);
/// [`ModelPolicy`] resolves the two alongside `[models]` config and an
/// optional caller hint into a concrete [`Profile`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DispatchStep {
    /// Planning a phase or task before implementation begins.
    Plan,
    /// Implementing the planned work.
    Implement,
    /// Finding issues during code review (reasoning-heavy).
    ReviewFind,
    /// Verifying found issues are real before reporting them (reasoning-heavy).
    ReviewVerify,
    /// Clustering duplicate review findings before refutation (reasoning-heavy:
    /// a false merge drops a real defect, so precision outranks cost).
    ReviewConsolidate,
    /// Mechanical, non-judgment work (e.g. formatting, rote transforms).
    Mechanical,
    /// A plan-revise round after a plan review: the [`DispatchStep::Plan`]
    /// profile climbed by the escalation ladder
    /// ([`ModelPolicy::resolve_request`]).
    PlanRevise,
    /// A code-rework round after a code review or a failed verification gate:
    /// the [`DispatchStep::Implement`] profile climbed by the escalation
    /// ladder ([`ModelPolicy::resolve_request`]).
    ImplementRework,
    /// A cross-provider review finder, run in addition to the
    /// [`DispatchStep::ReviewFind`] finders. Its tier is always
    /// `review-find`'s resolved tier; it is **unset** (resolves to `None`)
    /// unless `[models.cross_find]` or a preset `steps.review-find-cross`
    /// override names a model.
    ReviewFindCross,
    /// Rating a phase's difficulty: a cheap classification of its text that
    /// changes no code.
    Estimate,
}

impl DispatchStep {
    /// Every dispatch step: the pipeline steps in order, then the two
    /// escalating steps, then the cross-provider finder and the difficulty
    /// rater.
    pub const ALL: [DispatchStep; 10] = [
        DispatchStep::Plan,
        DispatchStep::Implement,
        DispatchStep::ReviewFind,
        DispatchStep::ReviewVerify,
        DispatchStep::ReviewConsolidate,
        DispatchStep::Mechanical,
        DispatchStep::PlanRevise,
        DispatchStep::ImplementRework,
        DispatchStep::ReviewFindCross,
        DispatchStep::Estimate,
    ];

    /// Returns the step whose profile this step escalates from, or `None` if
    /// this step does not escalate.
    ///
    /// `PlanRevise` escalates from `Plan` and `ImplementRework` from
    /// `Implement`; every other step returns `None`.
    #[must_use]
    pub fn escalation_base(self) -> Option<DispatchStep> {
        match self {
            DispatchStep::PlanRevise => Some(DispatchStep::Plan),
            DispatchStep::ImplementRework => Some(DispatchStep::Implement),
            DispatchStep::Plan
            | DispatchStep::Implement
            | DispatchStep::ReviewFind
            | DispatchStep::ReviewVerify
            | DispatchStep::ReviewConsolidate
            | DispatchStep::Mechanical
            | DispatchStep::ReviewFindCross
            | DispatchStep::Estimate => None,
        }
    }

    /// Returns this step's built-in default tier, used when neither a caller
    /// hint nor a `[models.steps]` override is present.
    #[must_use]
    pub fn default_tier(&self) -> ModelTier {
        match self {
            DispatchStep::Plan => ModelTier::Medium,
            DispatchStep::Implement => ModelTier::Medium,
            DispatchStep::ReviewFind => ModelTier::Medium,
            DispatchStep::ReviewVerify => ModelTier::Large,
            DispatchStep::ReviewConsolidate => ModelTier::Large,
            DispatchStep::Mechanical => ModelTier::Small,
            DispatchStep::PlanRevise => ModelTier::Medium,
            DispatchStep::ImplementRework => ModelTier::Medium,
            DispatchStep::ReviewFindCross => ModelTier::Medium,
            DispatchStep::Estimate => ModelTier::Small,
        }
    }

    /// Returns the minimum tier this step's resolved tier is clamped up to,
    /// if any.
    ///
    /// `Plan` and `PlanRevise` are floored at the configured `plan_floor`
    /// (default [`DEFAULT_PLAN_FLOOR`]); `ReviewFind`, `ReviewFindCross`,
    /// `ReviewVerify` and `ReviewConsolidate` at the configured
    /// `review_floor`; `Implement` and `ImplementRework` follow the item tier
    /// and `Mechanical` is exempt so rote work can still run cheap. `Estimate`
    /// is exempt too: a floor would lift it off its small-tier default.
    #[must_use]
    pub fn floor(&self, review_floor: ModelTier, plan_floor: ModelTier) -> Option<ModelTier> {
        // Implements docs/specs/lane/model-profiles.md#steps: which floor, if any,
        // each step's tier is clamped up to.
        match self {
            DispatchStep::Plan | DispatchStep::PlanRevise => Some(plan_floor),
            DispatchStep::ReviewFind
            | DispatchStep::ReviewFindCross
            | DispatchStep::ReviewVerify
            | DispatchStep::ReviewConsolidate => Some(review_floor),
            DispatchStep::Implement
            | DispatchStep::ImplementRework
            | DispatchStep::Mechanical
            | DispatchStep::Estimate => None,
        }
    }
}

impl fmt::Display for DispatchStep {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DispatchStep::Plan => write!(f, "plan"),
            DispatchStep::Implement => write!(f, "implement"),
            DispatchStep::ReviewFind => write!(f, "review-find"),
            DispatchStep::ReviewVerify => write!(f, "review-verify"),
            DispatchStep::ReviewConsolidate => write!(f, "review-consolidate"),
            DispatchStep::Mechanical => write!(f, "mechanical"),
            DispatchStep::PlanRevise => write!(f, "plan-revise"),
            DispatchStep::ImplementRework => write!(f, "implement-rework"),
            DispatchStep::ReviewFindCross => write!(f, "review-find-cross"),
            DispatchStep::Estimate => write!(f, "estimate"),
        }
    }
}

impl FromStr for DispatchStep {
    type Err = ParseError;

    /// Parses a kebab-case dispatch step name.
    ///
    /// # Errors
    ///
    /// Returns [`ParseError`] if `s` is not one of `plan`, `implement`,
    /// `review-find`, `review-verify`, `review-consolidate`, `mechanical`,
    /// `plan-revise`, `implement-rework`, `review-find-cross`, or `estimate`.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "plan" => Ok(DispatchStep::Plan),
            "implement" => Ok(DispatchStep::Implement),
            "review-find" => Ok(DispatchStep::ReviewFind),
            "review-verify" => Ok(DispatchStep::ReviewVerify),
            "review-consolidate" => Ok(DispatchStep::ReviewConsolidate),
            "mechanical" => Ok(DispatchStep::Mechanical),
            "plan-revise" => Ok(DispatchStep::PlanRevise),
            "implement-rework" => Ok(DispatchStep::ImplementRework),
            "review-find-cross" => Ok(DispatchStep::ReviewFindCross),
            "estimate" => Ok(DispatchStep::Estimate),
            other => Err(ParseError::new(
                "dispatch step",
                other,
                "plan, implement, review-find, review-verify, review-consolidate, mechanical, \
                 plan-revise, implement-rework, review-find-cross, or estimate",
            )),
        }
    }
}

/// The Claude model id the built-in presets put roles on.
const FABLE_MODEL: &str = "fable";

/// The names of the built-in presets, sorted.
///
/// - `fable`: on the `claude` host, `plan`, `implement`, `review-find`,
///   `review-verify` and `review-consolidate` run on Fable at the effort of
///   the tier they resolve to; `mechanical` and `estimate` are left on the
///   profile table.
/// - `fable-build`: on the `claude` host, `plan` and `implement` run on
///   Fable; the review roles, `mechanical` and `estimate` are left on the
///   profile table.
///
/// Neither touches the `codex` or the `pi` host. Neither sets `plan-revise` or
/// `implement-rework` either: those steps inherit their base step's role
/// override (`plan` / `implement`), so both run on Fable under either preset.
/// Neither sets `review-find-cross`, which does not inherit `review-find`'s
/// override, so neither preset turns the cross-provider finder on.
pub const BUILTIN_PRESETS: [&str; 2] = ["fable", "fable-build"];

/// Returns the built-in preset named `name`, or `None` if rdm ships no
/// preset of that name (see [`BUILTIN_PRESETS`]).
///
/// This ignores config: a configured `[models.presets.<name>]` table of the
/// same name takes its place in [`ModelPolicy::for_preset`].
#[must_use]
pub fn builtin_preset(name: &str) -> Option<PresetConfig> {
    let fable = || {
        Some(ProfileConfig {
            model: Some(FABLE_MODEL.to_string()),
            effort: None,
        })
    };
    // Implements docs/specs/lane/model-settings.md#presets. `estimate` stays
    // on the profile table so that moving the lane to a costlier model does not
    // raise the cost of rating difficulty.
    let steps = match name {
        "fable" => StepProfilesConfig {
            plan: fable(),
            implement: fable(),
            review_find: fable(),
            review_verify: fable(),
            review_consolidate: fable(),
            mechanical: None,
            plan_revise: None,
            implement_rework: None,
            review_find_cross: None,
            estimate: None,
        },
        "fable-build" => StepProfilesConfig {
            plan: fable(),
            implement: fable(),
            ..Default::default()
        },
        _ => return None,
    };
    Some(PresetConfig {
        claude: Some(PresetHostConfig {
            tiers: None,
            steps: Some(steps),
        }),
        codex: None,
        pi: None,
    })
}

/// Returns every preset name available under the `[models]` table
/// `models`: the built-in presets ([`BUILTIN_PRESETS`]) and the configured
/// `[models.presets.<name>]` tables, sorted and deduplicated.
#[must_use]
pub fn available_presets(models: &ModelsConfig) -> Vec<String> {
    let mut names: Vec<String> = BUILTIN_PRESETS.iter().map(ToString::to_string).collect();
    names.extend(models.presets.keys().cloned());
    names.sort();
    names.dedup();
    names
}

/// The environment variable that selects a model preset for one run when no
/// `--preset` / `--no-preset` flag is given (see [`select_preset`]).
pub const MODEL_PRESET_ENV: &str = "RDM_MODEL_PRESET";

/// Where a selected model preset name came from (see [`select_preset`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresetSource {
    /// The `--preset <name>` command-line flag.
    Flag,
    /// The [`MODEL_PRESET_ENV`] (`RDM_MODEL_PRESET`) environment variable.
    Env,
    /// The `preset` key of the `[models]` config table.
    Config,
}

impl PresetSource {
    /// Returns a one-word label for this source (`flag`, `env` or
    /// `config`), for compact text output such as `rdm model show`'s
    /// `preset:` line.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            PresetSource::Flag => "flag",
            PresetSource::Env => "env",
            PresetSource::Config => "config",
        }
    }
}

impl fmt::Display for PresetSource {
    /// Names the exact origin: `--preset flag`, `RDM_MODEL_PRESET
    /// environment variable` or `[models] preset config key`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PresetSource::Flag => write!(f, "--preset flag"),
            PresetSource::Env => write!(f, "{MODEL_PRESET_ENV} environment variable"),
            PresetSource::Config => write!(f, "[models] preset config key"),
        }
    }
}

/// The command-line layer of a preset selection: what the `--preset` /
/// `--no-preset` flags asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresetRequest<'a> {
    /// Neither flag was given: fall through to the env var, then config.
    Unspecified,
    /// `--preset <name>`: use this preset, whatever the env var or config say.
    Named(&'a str),
    /// `--no-preset`: use no preset, whatever the env var or config say.
    NoPreset,
}

/// A preset chosen by [`select_preset`], with the layer that chose it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectedPreset {
    /// The preset name, verbatim as its source gave it.
    pub name: String,
    /// The layer the name came from.
    pub source: PresetSource,
}

/// Selects the model preset for one run.
///
/// Precedence: [`PresetRequest::NoPreset`] selects no preset without reading
/// the env var or config; else a [`PresetRequest::Named`] flag; else a
/// non-blank [`MODEL_PRESET_ENV`] value, read through `env` (a set but
/// whitespace-only value counts as unset); else the `[models] preset` config
/// key; else no preset. Only the winning layer is checked, so a bad lower
/// layer never fails a run a higher layer decides.
///
/// # Errors
///
/// Returns [`Error::UnknownModelPreset`], carrying the winning layer as its
/// `source` and listing [`available_presets`], if the selected name is
/// neither a built-in nor a configured preset.
///
/// # Examples
///
/// ```
/// use rdm_ext_models::config::ModelsConfig;
/// use rdm_ext_models::policy::{PresetRequest, PresetSource, select_preset};
///
/// let env = |k: &str| (k == "RDM_MODEL_PRESET").then(|| "fable".to_string());
/// let models = ModelsConfig::default();
/// let flag = select_preset(PresetRequest::Named("fable-build"), &models, env)
///     .unwrap()
///     .unwrap();
/// assert_eq!((flag.name.as_str(), flag.source), ("fable-build", PresetSource::Flag));
///
/// let from_env = select_preset(PresetRequest::Unspecified, &models, env)
///     .unwrap()
///     .unwrap();
/// assert_eq!((from_env.name.as_str(), from_env.source), ("fable", PresetSource::Env));
/// ```
pub fn select_preset(
    request: PresetRequest<'_>,
    models: &ModelsConfig,
    env: impl Fn(&str) -> Option<String>,
) -> crate::error::Result<Option<SelectedPreset>> {
    let picked = match request {
        PresetRequest::NoPreset => return Ok(None),
        PresetRequest::Named(name) => Some((name.to_string(), PresetSource::Flag)),
        PresetRequest::Unspecified => env(MODEL_PRESET_ENV)
            .filter(|v| !v.trim().is_empty())
            .map(|v| (v, PresetSource::Env))
            .or_else(|| models.preset.clone().map(|v| (v, PresetSource::Config))),
    };
    let Some((name, source)) = picked else {
        return Ok(None);
    };
    let available = available_presets(models);
    if !available.contains(&name) {
        return Err(Error::UnknownModelPreset {
            name,
            source: Some(source),
            available,
        });
    }
    Ok(Some(SelectedPreset { name, source }))
}

/// Resolves a [`DispatchStep`] (plus an optional caller tier hint) to a
/// concrete [`Profile`] for a [`Host`].
///
/// Built from a `[models]` table ([`ModelsConfig`]) via
/// [`ModelPolicy::from_config`], filling every unset field with a built-in
/// default so callers never need to special-case an absent `[models]` table
/// (pass [`ModelsConfig::default`]), or via [`ModelPolicy::for_preset`] with
/// a named preset layered on top.
///
/// # Examples
///
/// ```
/// use rdm_ext_models::config::ModelsConfig;
/// use rdm_core::model::{Effort, ModelTier};
/// use rdm_ext_models::policy::{DispatchStep, Host, ModelPolicy};
///
/// let policy = ModelPolicy::from_config(&ModelsConfig::default());
/// let p = policy
///     .resolve(DispatchStep::Implement, Some(ModelTier::Small), Host::Claude)
///     .unwrap();
/// assert_eq!((p.model.as_str(), p.effort), ("opus", Effort::Low));
/// // The plan step is floored up to at least the medium tier.
/// let p = policy
///     .resolve(DispatchStep::Plan, Some(ModelTier::Small), Host::Codex)
///     .unwrap();
/// assert_eq!((p.model.as_str(), p.effort), ("gpt-6-sol", Effort::High));
/// // The cross-provider finder is unset until a model is configured for it.
/// assert!(policy.resolve(DispatchStep::ReviewFindCross, None, Host::Claude).is_none());
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelPolicy {
    /// Tier-layer profiles (configured or default, with the preset's tier
    /// overrides), indexed `[host][tier]` in [`Host::ALL`] / [`ALL_TIERS`]
    /// order.
    profiles: [[Profile; 4]; Host::ALL.len()],
    /// Fully layered profiles (the preset's role overrides over
    /// `profiles`), indexed `[host][step][tier]` in [`Host::ALL`] /
    /// [`DispatchStep::ALL`] / [`ALL_TIERS`] order.
    ///
    /// An escalating step's entry is its base step's entry with the preset's
    /// own role override for the escalating step layered on top: its rung-0
    /// profile. Every entry is `Some` except
    /// [`DispatchStep::ReviewFindCross`]'s when no model is configured for
    /// it.
    resolved: [[[Option<Profile>; 4]; DispatchStep::ALL.len()]; Host::ALL.len()],
    review_floor: ModelTier,
    plan_floor: ModelTier,
    escalation_cap: Effort,
    /// `[models.escalation] enabled` (default `true`).
    escalation_enabled: bool,
    steps: StepTiersConfig,
    /// `[models.providers]`: model-id prefix → provider label.
    providers: BTreeMap<String, String>,
}

/// One full resolve request for [`ModelPolicy::resolve_request`].
///
/// Build it with [`ResolveRequest::new`] and set the optional fields:
///
/// ```
/// use rdm_core::model::ModelTier;
/// use rdm_ext_models::policy::{DispatchStep, Host, ResolveRequest};
///
/// let req = ResolveRequest {
///     item_tier: Some(ModelTier::Frontier),
///     ..ResolveRequest::new(DispatchStep::ReviewVerify, Host::Claude)
/// };
/// assert_eq!(req.hint, None);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolveRequest {
    /// The dispatch step to resolve.
    pub step: DispatchStep,
    /// The caller's tier hint (`--tier`), outranking `[models.steps]`.
    pub hint: Option<ModelTier>,
    /// The host whose profile table to resolve against.
    pub host: Host,
    /// The escalation inputs; a non-zero count is accepted only for the
    /// escalating steps.
    pub escalation: Escalation,
    /// The item's tier (`--item-tier`); accepted only for
    /// [`DispatchStep::ReviewVerify`], whose tier it clamps up to at least
    /// the implementer's tier for that item.
    pub item_tier: Option<ModelTier>,
}

impl ResolveRequest {
    /// Returns a request for `step` on `host` with no hint, no escalation
    /// and no item tier.
    #[must_use]
    pub fn new(step: DispatchStep, host: Host) -> Self {
        ResolveRequest {
            step,
            hint: None,
            host,
            escalation: Escalation::default(),
            item_tier: None,
        }
    }
}

/// The inputs to the escalation count for one round of an escalating step
/// ([`DispatchStep::PlanRevise`] / [`DispatchStep::ImplementRework`]).
///
/// The count is the number of rounds so far, including this one, that carried
/// an external escalating signal: `prior` (the earlier rounds' count) plus one
/// if this round follows a surviving blocking review finding or a failed
/// verification gate. Both signals in one round count once. A round with no
/// signal therefore resolves to the same profile as the round before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Escalation {
    /// Escalating rounds before this one.
    pub prior: u32,
    /// This round follows a surviving blocking review finding.
    pub blocking_finding: bool,
    /// This round follows a failed verification gate.
    pub verify_failed: bool,
}

impl Escalation {
    /// Returns the escalation count: `prior`, plus one if this round carries
    /// either signal (saturating).
    #[must_use]
    pub fn count(&self) -> u32 {
        self.prior
            .saturating_add(u32::from(self.blocking_finding || self.verify_failed))
    }
}

/// A step's fully resolved profile, with the tier it ended on and its
/// provider label (see [`ModelPolicy::resolve_request`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ResolvedProfile {
    /// The tier the profile was taken from (the climbed tier, if the ladder
    /// moved past the step's resolved tier; the clamped tier, if the refuter
    /// clamp raised it).
    pub tier: ModelTier,
    /// The resolved (and, for an escalating step, escalated) profile.
    pub profile: Profile,
    /// The escalation count the profile was resolved for.
    pub escalations: u32,
    /// The profile model's provider label ([`ModelPolicy::provider`]).
    pub provider: String,
}

fn host_index(host: Host) -> usize {
    match host {
        Host::Claude => 0,
        Host::Codex => 1,
        Host::Pi => 2,
    }
}

fn tier_index(tier: ModelTier) -> usize {
    match tier {
        ModelTier::Small => 0,
        ModelTier::Medium => 1,
        ModelTier::Large => 2,
        ModelTier::Frontier => 3,
    }
}

fn step_index(step: DispatchStep) -> usize {
    match step {
        DispatchStep::Plan => 0,
        DispatchStep::Implement => 1,
        DispatchStep::ReviewFind => 2,
        DispatchStep::ReviewVerify => 3,
        DispatchStep::ReviewConsolidate => 4,
        DispatchStep::Mechanical => 5,
        DispatchStep::PlanRevise => 6,
        DispatchStep::ImplementRework => 7,
        DispatchStep::ReviewFindCross => 8,
        DispatchStep::Estimate => 9,
    }
}

/// Returns the tier one above `tier`, or `None` at frontier.
fn next_tier(tier: ModelTier) -> Option<ModelTier> {
    ALL_TIERS.into_iter().find(|t| *t > tier)
}

/// Returns the lowest effort `host` accepts above `effort`, if any.
fn next_effort(host: Host, effort: Effort) -> Option<Effort> {
    host.valid_efforts().iter().copied().find(|e| *e > effort)
}

/// Applies `overlay`'s set fields over `base`, field by field.
fn layer(base: &Profile, overlay: Option<&ProfileConfig>) -> Profile {
    Profile {
        model: overlay
            .and_then(|o| o.model.clone())
            .unwrap_or_else(|| base.model.clone()),
        effort: overlay.and_then(|o| o.effort).unwrap_or(base.effort),
    }
}

impl ModelPolicy {
    /// Builds a `ModelPolicy` from the `[models]` table `models`, filling
    /// every field it leaves unset with its built-in default.
    ///
    /// Per host and tier, the model is the profile `model`, else (`claude`
    /// only) the legacy `[models] small/medium/large` key, else the built-in
    /// table; the effort is the profile `effort`, else the built-in table.
    /// Efforts are validated when the table is loaded
    /// ([`ModelsConfig::from_document`]), so this never fails.
    #[must_use]
    pub fn from_config(models: &ModelsConfig) -> Self {
        Self::build(models, None)
    }

    /// Builds a `ModelPolicy` from the `[models]` table `models` with the named preset
    /// layered over the profile table, or with no preset when `preset` is
    /// `None` (identical to [`ModelPolicy::from_config`]).
    ///
    /// A configured `[models.presets.<name>]` table is used when present —
    /// replacing, not merging with, a built-in preset of the same name —
    /// else the built-in preset ([`builtin_preset`]). Tier resolution
    /// ([`ModelPolicy::resolve_tier`]) is unaffected by a preset.
    ///
    /// # Errors
    ///
    /// Returns [`Error::UnknownModelPreset`], listing
    /// [`available_presets`], if `preset` names neither a configured nor a
    /// built-in preset.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_ext_models::config::ModelsConfig;
    /// use rdm_ext_models::policy::{DispatchStep, Host, ModelPolicy};
    ///
    /// let policy = ModelPolicy::for_preset(&ModelsConfig::default(), Some("fable")).unwrap();
    /// let p = policy.resolve(DispatchStep::Implement, None, Host::Claude).unwrap();
    /// assert_eq!(p.model, "fable");
    /// ```
    pub fn for_preset(models: &ModelsConfig, preset: Option<&str>) -> crate::error::Result<Self> {
        let Some(name) = preset else {
            return Ok(Self::build(models, None));
        };
        let configured = models.presets.get(name).cloned();
        let Some(resolved) = configured.or_else(|| builtin_preset(name)) else {
            return Err(Error::UnknownModelPreset {
                name: name.to_string(),
                source: None,
                available: available_presets(models),
            });
        };
        Ok(Self::build(models, Some(&resolved)))
    }

    /// The one builder behind [`ModelPolicy::from_config`] and
    /// [`ModelPolicy::for_preset`].
    fn build(models: &ModelsConfig, preset: Option<&PresetConfig>) -> Self {
        let models = Some(models);
        let build = |host: Host, tier: ModelTier| -> Profile {
            let (default_model, default_effort) = default_profile(host, tier);
            let configured = models
                .and_then(|m| m.profiles.as_ref())
                .and_then(|p| p.for_host(host))
                .and_then(|h| h.for_tier(tier));
            let legacy = match (host, tier) {
                (Host::Claude, ModelTier::Small) => models.and_then(|m| m.small.clone()),
                (Host::Claude, ModelTier::Medium) => models.and_then(|m| m.medium.clone()),
                (Host::Claude, ModelTier::Large) => models.and_then(|m| m.large.clone()),
                _ => None,
            };
            Profile {
                model: configured
                    .and_then(|c| c.model.clone())
                    .or(legacy)
                    .unwrap_or_else(|| default_model.to_string()),
                effort: configured.and_then(|c| c.effort).unwrap_or(default_effort),
            }
        };
        let preset_host = |host: Host| preset.and_then(|p| p.for_host(host));
        let tier_override = |host: Host, tier: ModelTier| {
            preset_host(host)
                .and_then(|h| h.tiers.as_ref())
                .and_then(|t| t.for_tier(tier))
        };
        let role_override = |host: Host, step: DispatchStep| {
            preset_host(host)
                .and_then(|h| h.steps.as_ref())
                .and_then(|s| s.for_step(step))
        };
        let profiles = Host::ALL
            .map(|host| ALL_TIERS.map(|tier| layer(&build(host, tier), tier_override(host, tier))));
        let cross_find = models.and_then(|m| m.cross_find.as_ref());
        let resolved = Host::ALL.map(|host| {
            DispatchStep::ALL.map(|step| {
                ALL_TIERS.map(|tier| {
                    let tier_profile = &profiles[host_index(host)][tier_index(tier)];
                    if step == DispatchStep::ReviewFindCross {
                        // On only when a model is configured for it; never
                        // inherits review-find's preset role override.
                        let own = role_override(host, step);
                        let configured = cross_find.and_then(|c| c.model.as_ref()).is_some()
                            || own.and_then(|o| o.model.as_ref()).is_some();
                        return configured.then(|| layer(&layer(tier_profile, cross_find), own));
                    }
                    Some(match step.escalation_base() {
                        Some(base) => layer(
                            &layer(tier_profile, role_override(host, base)),
                            role_override(host, step),
                        ),
                        None => layer(tier_profile, role_override(host, step)),
                    })
                })
            })
        });
        let review_floor = models
            .and_then(|m| m.review_floor)
            .unwrap_or(DEFAULT_REVIEW_FLOOR);
        let plan_floor = models
            .and_then(|m| m.plan_floor)
            .unwrap_or(DEFAULT_PLAN_FLOOR);
        let escalation_cap = models
            .and_then(|m| m.escalation.as_ref())
            .and_then(|e| e.cap)
            .unwrap_or(DEFAULT_ESCALATION_CAP);
        let escalation_enabled = models
            .and_then(|m| m.escalation.as_ref())
            .and_then(|e| e.enabled)
            .unwrap_or(true);
        let steps = models.and_then(|m| m.steps.clone()).unwrap_or_default();
        let providers = models.map(|m| m.providers.clone()).unwrap_or_default();
        ModelPolicy {
            profiles,
            resolved,
            review_floor,
            plan_floor,
            escalation_cap,
            escalation_enabled,
            steps,
            providers,
        }
    }

    /// Returns the provider label for `model`: the `[models.providers]` label
    /// of the **longest** configured prefix `model` starts with, else `model`
    /// itself. With no map configured (the default), every model is its own
    /// provider.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_ext_models::config::ModelsConfig;
    /// use rdm_ext_models::policy::ModelPolicy;
    ///
    /// let models = ModelsConfig::from_document("[models.providers]\n\"openai/\" = \"openai\"\n")
    ///     .unwrap()
    ///     .unwrap();
    /// let policy = ModelPolicy::from_config(&models);
    /// assert_eq!(policy.provider("openai/gpt-x"), "openai");
    /// assert_eq!(policy.provider("opus"), "opus");
    /// ```
    #[must_use]
    pub fn provider(&self, model: &str) -> String {
        self.providers
            .iter()
            .filter(|(prefix, _)| model.starts_with(prefix.as_str()))
            .max_by_key(|(prefix, _)| prefix.len())
            .map_or_else(|| model.to_string(), |(_, label)| label.clone())
    }

    /// Returns the tier-layer profile for `host` at `tier`: the configured
    /// (or default) profile with the preset's tier override, if any, applied.
    ///
    /// A preset's role (step) overrides are not visible here — they apply
    /// only through [`ModelPolicy::resolve`]. With no preset, this is the
    /// configured (or default) profile.
    #[must_use]
    pub fn profile(&self, host: Host, tier: ModelTier) -> &Profile {
        &self.profiles[host_index(host)][tier_index(tier)]
    }

    /// Returns the minimum tier that review-reasoning steps may run on.
    #[must_use]
    pub fn review_floor(&self) -> ModelTier {
        self.review_floor
    }

    /// Returns the minimum tier the plan and plan-revise steps may run on
    /// (`[models] plan_floor`, default [`DEFAULT_PLAN_FLOOR`]).
    #[must_use]
    pub fn plan_floor(&self) -> ModelTier {
        self.plan_floor
    }

    /// Returns the configured escalation cap (`[models.escalation] cap`,
    /// default [`DEFAULT_ESCALATION_CAP`]), before any per-host clamp.
    #[must_use]
    pub fn escalation_cap(&self) -> Effort {
        self.escalation_cap
    }

    /// Returns whether the escalating steps climb the ladder
    /// (`[models.escalation] enabled`, default `true`). When `false`,
    /// [`ModelPolicy::resolve_request`] returns an escalating step's rung-0
    /// profile whatever its escalation count.
    #[must_use]
    pub fn escalation_enabled(&self) -> bool {
        self.escalation_enabled
    }

    /// Returns the escalation cap in effect on `host`: the configured cap,
    /// clamped down to the highest effort `host` accepts (so `cap = "max"`
    /// is `xhigh` on `codex`).
    #[must_use]
    pub fn escalation_cap_for(&self, host: Host) -> Effort {
        let top = host
            .valid_efforts()
            .last()
            .copied()
            .unwrap_or(DEFAULT_ESCALATION_CAP);
        self.escalation_cap.min(top)
    }

    /// Returns the `[models.steps]` override for `step`, if configured.
    fn step_override(&self, step: DispatchStep) -> Option<ModelTier> {
        match step {
            DispatchStep::Plan => self.steps.plan,
            DispatchStep::Implement => self.steps.implement,
            DispatchStep::ReviewFind => self.steps.review_find,
            DispatchStep::ReviewVerify => self.steps.review_verify,
            DispatchStep::ReviewConsolidate => self.steps.review_consolidate,
            DispatchStep::Mechanical => self.steps.mechanical,
            DispatchStep::PlanRevise => self.steps.plan_revise.or(self.steps.plan),
            DispatchStep::ImplementRework => self.steps.implement_rework.or(self.steps.implement),
            // Its tier is defined as review-find's resolved tier.
            DispatchStep::ReviewFindCross => self.steps.review_find,
            DispatchStep::Estimate => self.steps.estimate,
        }
    }

    /// Resolves the [`ModelTier`] for `step` given an optional caller `hint`.
    ///
    /// Precedence: the caller `hint`, else the `[models.steps]` override for
    /// `step` (for `plan-revise` / `implement-rework`, falling back to their
    /// base step's override), else the step's built-in default tier
    /// ([`DispatchStep::default_tier`]). The result is then clamped up (never
    /// down) to the step's [`floor`](DispatchStep::floor):
    /// [`ModelPolicy::plan_floor`] for `plan` and `plan-revise`,
    /// [`ModelPolicy::review_floor`] for the review steps.
    #[must_use]
    pub fn resolve_tier(&self, step: DispatchStep, hint: Option<ModelTier>) -> ModelTier {
        let base = hint
            .or_else(|| self.step_override(step))
            .unwrap_or_else(|| step.default_tier());
        match step.floor(self.review_floor, self.plan_floor) {
            Some(floor) => base.max(floor),
            None => base,
        }
    }

    /// Resolves `step` (plus an optional caller `hint`) to the concrete
    /// profile for `host`: the tier-layer profile
    /// (`self.profile(host, self.resolve_tier(step, hint))`) with the
    /// preset's role override for `step`, if any, layered field by field on
    /// top. With no preset, the two are equal.
    ///
    /// For `plan-revise` / `implement-rework` this is the rung-0 profile (no
    /// escalation): the base step's profile with the preset's own role
    /// override for the escalating step layered on top.
    ///
    /// Returns `None` only for [`DispatchStep::ReviewFindCross`] when no
    /// model is configured for it; every other step always resolves.
    #[must_use]
    pub fn resolve(
        &self,
        step: DispatchStep,
        hint: Option<ModelTier>,
        host: Host,
    ) -> Option<&Profile> {
        let tier = self.resolve_tier(step, hint);
        self.resolved[host_index(host)][step_index(step)][tier_index(tier)].as_ref()
    }

    /// Resolves one full request: `step` (plus its optional caller `hint`)
    /// for `host`, with the refuter clamp and the escalation ladder applied,
    /// and the result's [`provider`](ModelPolicy::provider) label filled in.
    ///
    /// - **Refuter clamp.** For [`DispatchStep::ReviewVerify`] with an
    ///   `item_tier` `T`, the tier is
    ///   `max(resolve_tier(review-verify, hint), resolve_tier(implement, T))`,
    ///   so the refuter's tier is never below the implementer's for that
    ///   item. The profile is the one at the clamped tier, with the preset's
    ///   `review-verify` role override layered on afterwards: the clamp acts
    ///   on tiers only.
    /// - **Escalation.** A count of zero ([`Escalation::count`]) returns
    ///   [`ModelPolicy::resolve`]'s profile at [`ModelPolicy::resolve_tier`]'s
    ///   tier. Each rung of the count then raises the effort to the host's
    ///   next accepted level while it is below the cap
    ///   ([`ModelPolicy::escalation_cap_for`]); a rung at the cap moves to the
    ///   next tier instead, taking that tier's model and the higher of that
    ///   tier's effort and the effort reached so far (a tier climb never
    ///   lowers effort). At frontier with effort at the cap the ladder is
    ///   exhausted: further rungs return the same profile. An escalated
    ///   profile's effort never exceeds the cap. With escalation turned off
    ///   ([`ModelPolicy::escalation_enabled`] is `false`), no rung climbs:
    ///   every count returns the count-zero profile, and the result still
    ///   reports the count.
    ///
    /// Returns `Ok(None)` only for an unset [`DispatchStep::ReviewFindCross`]
    /// (see [`ModelPolicy::resolve`]).
    ///
    /// # Errors
    ///
    /// Returns [`Error::StepDoesNotEscalate`] if the escalation count is
    /// non-zero and `step` is not an escalating step
    /// ([`DispatchStep::escalation_base`]), and
    /// [`Error::ItemTierNotApplicable`] if `item_tier` is set and `step` is
    /// not [`DispatchStep::ReviewVerify`].
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_ext_models::config::ModelsConfig;
    /// use rdm_core::model::{Effort, ModelTier};
    /// use rdm_ext_models::policy::{DispatchStep, Escalation, Host, ModelPolicy, ResolveRequest};
    ///
    /// let policy = ModelPolicy::from_config(&ModelsConfig::default());
    /// let rework = ResolveRequest {
    ///     hint: Some(ModelTier::Medium),
    ///     escalation: Escalation { prior: 0, blocking_finding: true, verify_failed: false },
    ///     ..ResolveRequest::new(DispatchStep::ImplementRework, Host::Claude)
    /// };
    /// let r = policy.resolve_request(&rework).unwrap().unwrap();
    /// assert_eq!((r.profile.model.as_str(), r.profile.effort), ("opus", Effort::High));
    /// assert_eq!((r.tier, r.escalations, r.provider.as_str()), (ModelTier::Medium, 1, "opus"));
    ///
    /// // A frontier item gets a frontier refuter.
    /// let refuter = ResolveRequest {
    ///     item_tier: Some(ModelTier::Frontier),
    ///     ..ResolveRequest::new(DispatchStep::ReviewVerify, Host::Claude)
    /// };
    /// let r = policy.resolve_request(&refuter).unwrap().unwrap();
    /// assert_eq!((r.tier, r.profile.effort), (ModelTier::Frontier, Effort::Xhigh));
    /// ```
    pub fn resolve_request(
        &self,
        request: &ResolveRequest,
    ) -> crate::error::Result<Option<ResolvedProfile>> {
        let ResolveRequest {
            step,
            hint,
            host,
            escalation,
            item_tier,
        } = *request;
        let count = escalation.count();
        if count > 0 && step.escalation_base().is_none() {
            return Err(Error::StepDoesNotEscalate {
                step: step.to_string(),
            });
        }
        if item_tier.is_some() && step != DispatchStep::ReviewVerify {
            return Err(Error::ItemTierNotApplicable {
                step: step.to_string(),
            });
        }
        let rung0 = |tier: ModelTier| {
            self.resolved[host_index(host)][step_index(step)][tier_index(tier)].as_ref()
        };
        let mut tier = self.resolve_tier(step, hint);
        if let Some(item) = item_tier {
            tier = tier.max(self.resolve_tier(DispatchStep::Implement, Some(item)));
        }
        let Some(start) = rung0(tier) else {
            return Ok(None);
        };
        let mut profile = start.clone();
        if count > 0 && self.escalation_enabled {
            let cap = self.escalation_cap_for(host);
            for _ in 0..count {
                if let Some(effort) =
                    next_effort(host, profile.effort).filter(|_| profile.effort < cap)
                {
                    profile.effort = effort;
                } else if let Some((next, climbed)) =
                    next_tier(tier).and_then(|next| rung0(next).map(|p| (next, p)))
                {
                    tier = next;
                    profile = Profile {
                        model: climbed.model.clone(),
                        effort: climbed.effort.max(profile.effort).min(cap),
                    };
                } else {
                    break;
                }
            }
            profile.effort = profile.effort.min(cap);
        }
        let provider = self.provider(&profile.model);
        Ok(Some(ResolvedProfile {
            tier,
            profile,
            escalations: count,
            provider,
        }))
    }

    /// Returns every profile [`ModelPolicy::resolve_request`] can return on
    /// `host`, deduplicated, in first-seen order.
    ///
    /// The set is enumerated by sending a grid of requests through
    /// [`ModelPolicy::resolve_request`] itself, so it agrees with
    /// `rdm model resolve` by construction. The grid covers every
    /// [`DispatchStep::ALL`] step, with each caller hint (none or each tier);
    /// for [`DispatchStep::ReviewVerify`], each item tier (none or each
    /// tier); and for the escalating steps, every escalation `prior` from 0
    /// up to `host.valid_efforts().len()` plus the number of tiers. That
    /// bound is above the longest possible ladder — at most four effort
    /// raises plus three tier climbs — after which the ladder is exhausted
    /// and every further rung returns the same profile.
    ///
    /// An unset [`DispatchStep::ReviewFindCross`] contributes nothing.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_ext_models::config::ModelsConfig;
    /// use rdm_core::model::Effort;
    /// use rdm_ext_models::policy::{Host, ModelPolicy};
    ///
    /// let policy = ModelPolicy::from_config(&ModelsConfig::default());
    /// let opus: Vec<Effort> = policy
    ///     .reachable_profiles(Host::Claude)
    ///     .iter()
    ///     .filter(|p| p.model == "opus")
    ///     .map(|p| p.effort)
    ///     .collect();
    /// for effort in [Effort::Low, Effort::Medium, Effort::High, Effort::Xhigh] {
    ///     assert!(opus.contains(&effort), "{effort}");
    /// }
    /// // The default escalation cap is xhigh, so max is never reached.
    /// assert!(!opus.contains(&Effort::Max));
    /// ```
    #[must_use]
    pub fn reachable_profiles(&self, host: Host) -> Vec<Profile> {
        // Above the longest ladder: every effort raise plus every tier climb.
        let ladder_rungs = u32::try_from(host.valid_efforts().len() + ALL_TIERS.len())
            .expect("a handful of rungs fits in u32");
        let tiers_or_none = || std::iter::once(None).chain(ALL_TIERS.map(Some));
        let mut out: Vec<Profile> = Vec::new();
        for step in DispatchStep::ALL {
            let item_tiers: Vec<Option<ModelTier>> = if step == DispatchStep::ReviewVerify {
                tiers_or_none().collect()
            } else {
                vec![None]
            };
            let top_prior = if step.escalation_base().is_some() {
                ladder_rungs
            } else {
                0
            };
            for hint in tiers_or_none() {
                for &item_tier in &item_tiers {
                    for prior in 0..=top_prior {
                        let request = ResolveRequest {
                            step,
                            hint,
                            host,
                            escalation: Escalation {
                                prior,
                                ..Escalation::default()
                            },
                            item_tier,
                        };
                        // The grid builds only requests `resolve_request`
                        // accepts; `Ok(None)` is an unset cross finder.
                        if let Ok(Some(r)) = self.resolve_request(&request)
                            && !out.contains(&r.profile)
                        {
                            out.push(r.profile);
                        }
                    }
                }
            }
        }
        out
    }
}

/// Every dispatch step, in the order `rdm model show` lists them.
///
/// `ReviewConsolidate`, then the escalating `PlanRevise` and
/// `ImplementRework`, then the cross-provider `ReviewFindCross`, then
/// `Estimate`, are appended last so the earlier steps keep their indices.
const SHOW_STEPS: [DispatchStep; 10] = [
    DispatchStep::Plan,
    DispatchStep::Implement,
    DispatchStep::ReviewFind,
    DispatchStep::ReviewVerify,
    DispatchStep::Mechanical,
    DispatchStep::ReviewConsolidate,
    DispatchStep::PlanRevise,
    DispatchStep::ImplementRework,
    DispatchStep::ReviewFindCross,
    DispatchStep::Estimate,
];

/// Selects the preset for one run ([`select_preset`]) and builds the policy
/// for it ([`ModelPolicy::for_preset`]): what `rdm model show` and `rdm
/// model resolve` both run on.
///
/// # Errors
///
/// Returns [`Error::UnknownModelPreset`] if the selected preset is neither a
/// built-in nor a configured one.
pub fn select_policy(
    request: PresetRequest<'_>,
    models: &ModelsConfig,
    env: impl Fn(&str) -> Option<String>,
) -> crate::error::Result<(ModelPolicy, Option<SelectedPreset>)> {
    let selected = select_preset(request, models, env)?;
    let policy = ModelPolicy::for_preset(models, selected.as_ref().map(|s| s.name.as_str()))?;
    Ok((policy, selected))
}

/// The full resolved policy for `host`, as `rdm model show` reports it.
///
/// Tier lines show the tier layer only ([`ModelPolicy::profile`]); the
/// `steps` entries are fully resolved, so they include a preset's role
/// overrides.
#[must_use]
pub fn show_view(
    policy: &ModelPolicy,
    selected: Option<&SelectedPreset>,
    presets: Vec<String>,
    host: Host,
) -> crate::json::ModelPolicyJson {
    use crate::json::{ModelPolicyJson, ModelProfilesJson, ModelStepJson};
    let profile = |tier| policy.profile(host, tier).clone();
    ModelPolicyJson {
        host: host.to_string(),
        preset: selected.map(|s| s.name.clone()),
        preset_source: selected.map(|s| s.source.label().to_string()),
        presets,
        small: profile(ModelTier::Small).model,
        medium: profile(ModelTier::Medium).model,
        large: profile(ModelTier::Large).model,
        frontier: profile(ModelTier::Frontier).model,
        review_floor: policy.review_floor().to_string(),
        plan_floor: policy.plan_floor().to_string(),
        escalation_cap: policy.escalation_cap().to_string(),
        escalation_enabled: policy.escalation_enabled(),
        profiles: ModelProfilesJson {
            small: profile(ModelTier::Small),
            medium: profile(ModelTier::Medium),
            large: profile(ModelTier::Large),
            frontier: profile(ModelTier::Frontier),
        },
        steps: SHOW_STEPS
            .iter()
            .map(|s| {
                let tier = policy.resolve_tier(*s, None);
                let p = policy.resolve(*s, None, host);
                ModelStepJson {
                    step: s.to_string(),
                    tier: tier.to_string(),
                    model: p.map(|p| p.model.clone()),
                    effort: p.map(|p| p.effort.to_string()),
                    provider: p.map(|p| policy.provider(&p.model)),
                }
            })
            .collect(),
    }
}

/// One dispatch step resolved for `request`, as `rdm model resolve` reports
/// it: through [`ModelPolicy::resolve_request`], the fully layered table, so
/// a preset's role overrides apply per step. An unset step (an unconfigured
/// review-find-cross) still reports the tier it would run at, with no model.
///
/// # Errors
///
/// Returns [`ModelPolicy::resolve_request`]'s errors:
/// [`Error::StepDoesNotEscalate`] or [`Error::ItemTierNotApplicable`].
pub fn resolve_view(
    policy: &ModelPolicy,
    selected: Option<&SelectedPreset>,
    request: &ResolveRequest,
) -> crate::error::Result<crate::json::ResolvedModelJson> {
    let resolved = policy.resolve_request(request)?;
    let step = request.step;
    let host = request.host;
    Ok(crate::json::ResolvedModelJson {
        step: step.to_string(),
        host: host.to_string(),
        preset: selected.map(|s| s.name.clone()),
        tier: resolved.as_ref().map_or_else(
            || policy.resolve_tier(step, request.hint).to_string(),
            |r| r.tier.to_string(),
        ),
        model: resolved.as_ref().map(|r| r.profile.model.clone()),
        effort: resolved.as_ref().map(|r| r.profile.effort.to_string()),
        provider: resolved.as_ref().map(|r| r.provider.clone()),
        agent: resolved
            .as_ref()
            .filter(|_| host == Host::Claude)
            .map(|r| dispatch_agent_name(&r.profile)),
        escalations: step
            .escalation_base()
            .and(resolved.as_ref().map(|r| r.escalations)),
    })
}

/// File-name (and agent-name) prefix of the static per-effort agent
/// definitions (`rdm-effort-<effort>`) that `rdm agent-config claude
/// --skills` and the plugin tree ship; a dispatch on an alias model goes
/// through one of them (see [`dispatch_agent_name`]).
pub const EFFORT_AGENT_PREFIX: &str = "rdm-effort-";

/// The model values Claude Code's `Agent` tool accepts per call, sorted.
///
/// The gateway spike (roadmap `provider-routing-and-rework-escalation` §
/// "Gateway spike findings") measured that the `Agent` tool's `model`
/// parameter refuses anything but these four aliases, client-side — even a
/// full Anthropic id such as `claude-opus-5-5`. A dispatch on any other
/// model id must be carried by a custom agent definition's `model:`
/// frontmatter instead (the generated `rdm-m-*` definitions
/// [`dispatch_agent_name`] names).
pub const CLAUDE_AGENT_MODEL_ALIASES: [&str; 4] = ["fable", "haiku", "opus", "sonnet"];

/// Returns `true` when `model` is one of [`CLAUDE_AGENT_MODEL_ALIASES`]
/// (exact match), i.e. when the `Agent` tool can take it as a per-call
/// `model`.
///
/// # Examples
///
/// ```
/// use rdm_ext_models::policy::is_claude_agent_alias;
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
/// definitions, which `rdm agent-config claude --skills` renders from the
/// `[models]` policy.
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
/// use rdm_ext_models::policy::dispatch_agent_name;
/// use rdm_core::model::Effort;
/// use rdm_ext_models::policy::Profile;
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
pub fn dispatch_agent_name(profile: &Profile) -> String {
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

/// Returns every model-specific agent the `[models]` policy `models` can
/// dispatch through on the Claude host, keyed by its
/// [`dispatch_agent_name`] and sorted by it.
///
/// The set covers the policy with no preset and with every preset in
/// [`available_presets`] — every preset a run can select — and, under each,
/// every profile [`ModelPolicy::reachable_profiles`] reports: every step,
/// tier hint, item tier and escalation rung up to the cap. Profiles on an
/// alias model ([`is_claude_agent_alias`]) go through the static
/// `rdm-effort-*` definitions and are skipped.
///
/// # Errors
///
/// Returns [`Error::UnknownModelPreset`] if a listed preset cannot be
/// built, which cannot happen for the names [`available_presets`] returns.
///
/// # Examples
///
/// ```
/// use rdm_ext_models::config::ModelsConfig;
/// use rdm_ext_models::policy::model_agents;
///
/// // The default policy resolves only to Claude aliases.
/// assert!(model_agents(&ModelsConfig::default()).unwrap().is_empty());
/// ```
pub fn model_agents(models: &ModelsConfig) -> crate::error::Result<Vec<(String, Profile)>> {
    let mut policies = vec![ModelPolicy::for_preset(models, None)?];
    for name in available_presets(models) {
        policies.push(ModelPolicy::for_preset(models, Some(&name))?);
    }
    let mut by_name: BTreeMap<String, Profile> = BTreeMap::new();
    for policy in &policies {
        for profile in policy.reachable_profiles(Host::Claude) {
            if !is_claude_agent_alias(&profile.model) {
                by_name.insert(dispatch_agent_name(&profile), profile);
            }
        }
    }
    Ok(by_name.into_iter().collect())
}

/// Computes the lowercase hex-encoded SHA-256 digest of `bytes`.
fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use crate::config::{
        HostProfilesConfig, ModelsConfig, PresetConfig, PresetHostConfig, ProfileConfig,
        ProfilesConfig, StepProfilesConfig, StepTiersConfig,
    };
    use crate::error::Error;
    use crate::policy::{
        BUILTIN_PRESETS, DEFAULT_ESCALATION_CAP, DEFAULT_PLAN_FLOOR, DispatchStep, Escalation,
        Host, MODEL_PRESET_ENV, ModelPolicy, PresetRequest, PresetSource, Profile, ResolveRequest,
        ResolvedProfile, SelectedPreset, available_presets, builtin_preset, default_profile,
        select_preset, show_view,
    };
    use crate::policy::{CLAUDE_AGENT_MODEL_ALIASES, MODEL_AGENT_PREFIX, dispatch_agent_name};
    use rdm_core::model::{Effort, ModelTier};

    /// Every step that always resolves: [`DispatchStep::ALL`] minus the
    /// cross-provider finder, which is unset unless configured.
    const TABLE_STEPS: [DispatchStep; 9] = [
        DispatchStep::Plan,
        DispatchStep::Implement,
        DispatchStep::ReviewFind,
        DispatchStep::ReviewVerify,
        DispatchStep::ReviewConsolidate,
        DispatchStep::Mechanical,
        DispatchStep::PlanRevise,
        DispatchStep::ImplementRework,
        DispatchStep::Estimate,
    ];
    const ALL_TIERS: [ModelTier; 4] = [
        ModelTier::Small,
        ModelTier::Medium,
        ModelTier::Large,
        ModelTier::Frontier,
    ];

    fn default_policy() -> ModelPolicy {
        ModelPolicy::from_config(&ModelsConfig::default())
    }

    fn pair(policy: &ModelPolicy, host: Host, tier: ModelTier) -> (String, Effort) {
        let p = policy.profile(host, tier);
        (p.model.clone(), p.effort)
    }

    fn resolved(
        policy: &ModelPolicy,
        step: DispatchStep,
        hint: Option<ModelTier>,
        host: Host,
    ) -> (String, Effort) {
        let p = policy.resolve(step, hint, host).unwrap();
        (p.model.clone(), p.effort)
    }

    fn o(model: &str, effort: Effort) -> (String, Effort) {
        (model.to_string(), effort)
    }

    fn models(m: ModelsConfig) -> ModelsConfig {
        m
    }

    #[test]
    fn default_table_claude() {
        let policy = default_policy();
        let expected = [
            (ModelTier::Small, o("opus", Effort::Low)),
            (ModelTier::Medium, o("opus", Effort::Medium)),
            (ModelTier::Large, o("opus", Effort::High)),
            (ModelTier::Frontier, o("opus", Effort::Xhigh)),
        ];
        for (tier, want) in expected {
            assert_eq!(pair(&policy, Host::Claude, tier), want, "claude {tier}");
            let (m, e) = default_profile(Host::Claude, tier);
            assert_eq!((m.to_string(), e), want);
        }
        assert_eq!(policy.review_floor(), ModelTier::Medium);
    }

    #[test]
    fn default_table_codex() {
        let policy = default_policy();
        let expected = [
            (ModelTier::Small, o("gpt-6-sol", Effort::Medium)),
            (ModelTier::Medium, o("gpt-6-sol", Effort::High)),
            (ModelTier::Large, o("gpt-6-astra", Effort::Medium)),
            (ModelTier::Frontier, o("gpt-6-astra", Effort::Xhigh)),
        ];
        for (tier, want) in expected {
            assert_eq!(pair(&policy, Host::Codex, tier), want, "codex {tier}");
            let (m, e) = default_profile(Host::Codex, tier);
            assert_eq!((m.to_string(), e), want);
        }
    }

    #[test]
    fn default_table_pi() {
        let policy = default_policy();
        let expected = [
            (ModelTier::Small, o("acp/claude/opus", Effort::Low)),
            (ModelTier::Medium, o("acp/claude/opus", Effort::Medium)),
            (ModelTier::Large, o("acp/claude/opus", Effort::High)),
            (ModelTier::Frontier, o("acp/claude/opus", Effort::Xhigh)),
        ];
        for (tier, want) in expected {
            assert_eq!(pair(&policy, Host::Pi, tier), want, "pi {tier}");
            let (m, e) = default_profile(Host::Pi, tier);
            assert_eq!((m.to_string(), e), want);
        }
    }

    #[test]
    fn default_table_efforts_are_valid_for_their_host() {
        for host in Host::ALL {
            for tier in ALL_TIERS {
                let (_, effort) = default_profile(host, tier);
                assert!(
                    host.valid_efforts().contains(&effort),
                    "{host} {tier} default effort {effort} invalid for host"
                );
            }
        }
    }

    #[test]
    fn plan_is_floored_to_medium() {
        assert_eq!(DEFAULT_PLAN_FLOOR, ModelTier::Medium);
        let policy = default_policy();
        assert_eq!(
            policy.resolve_tier(DispatchStep::Plan, Some(ModelTier::Small)),
            ModelTier::Medium
        );
        assert_eq!(
            policy.resolve_tier(DispatchStep::Plan, Some(ModelTier::Large)),
            ModelTier::Large
        );
        assert_eq!(
            policy.resolve_tier(DispatchStep::Plan, Some(ModelTier::Frontier)),
            ModelTier::Frontier
        );
        let configured = ModelPolicy::from_config(&models(ModelsConfig {
            steps: Some(StepTiersConfig {
                plan: Some(ModelTier::Small),
                ..Default::default()
            }),
            ..Default::default()
        }));
        assert_eq!(
            configured.resolve_tier(DispatchStep::Plan, None),
            ModelTier::Medium
        );
        assert_eq!(
            resolved(
                &policy,
                DispatchStep::Plan,
                Some(ModelTier::Small),
                Host::Claude
            ),
            o("opus", Effort::Medium)
        );
    }

    #[test]
    fn implement_follows_item_tier() {
        let policy = default_policy();
        assert_eq!(
            policy.resolve_tier(DispatchStep::Implement, Some(ModelTier::Small)),
            ModelTier::Small
        );
        assert_eq!(
            resolved(
                &policy,
                DispatchStep::Implement,
                Some(ModelTier::Small),
                Host::Claude
            ),
            o("opus", Effort::Low)
        );
        assert_eq!(
            resolved(
                &policy,
                DispatchStep::Implement,
                Some(ModelTier::Small),
                Host::Codex
            ),
            o("gpt-6-sol", Effort::Medium)
        );
    }

    #[test]
    fn no_default_resolves_to_frontier() {
        let policy = default_policy();
        let hints = [
            None,
            Some(ModelTier::Small),
            Some(ModelTier::Medium),
            Some(ModelTier::Large),
        ];
        for step in TABLE_STEPS {
            for hint in hints {
                let tier = policy.resolve_tier(step, hint);
                assert_ne!(tier, ModelTier::Frontier, "{step} with hint {hint:?}");
                for host in Host::ALL {
                    assert_ne!(
                        policy.resolve(step, hint, host).unwrap(),
                        policy.profile(host, ModelTier::Frontier),
                        "{step} {hint:?} on {host} resolved to the frontier profile"
                    );
                }
            }
        }
    }

    #[test]
    fn explicit_frontier_hint_resolves_frontier_profile() {
        let policy = default_policy();
        for step in TABLE_STEPS {
            assert_eq!(
                policy.resolve_tier(step, Some(ModelTier::Frontier)),
                ModelTier::Frontier
            );
            assert_eq!(
                resolved(&policy, step, Some(ModelTier::Frontier), Host::Claude),
                o("opus", Effort::Xhigh)
            );
            assert_eq!(
                resolved(&policy, step, Some(ModelTier::Frontier), Host::Codex),
                o("gpt-6-astra", Effort::Xhigh)
            );
            assert_eq!(
                resolved(&policy, step, Some(ModelTier::Frontier), Host::Pi),
                o("acp/claude/opus", Effort::Xhigh)
            );
        }
    }

    #[test]
    fn no_default_profile_is_excluded_model() {
        let excluded = ["haiku", "sonnet", "fable", "gpt-6-luna"];
        let policy = default_policy();
        for host in Host::ALL {
            for tier in ALL_TIERS {
                let model = &policy.profile(host, tier).model;
                assert!(
                    !excluded.contains(&model.as_str()),
                    "{host} {tier} defaults to excluded model {model}"
                );
            }
            for step in TABLE_STEPS {
                for hint in [None, Some(ModelTier::Small)] {
                    let model = &policy.resolve(step, hint, host).unwrap().model;
                    assert!(!excluded.contains(&model.as_str()));
                }
            }
        }
    }

    #[test]
    fn review_find_hint_small_is_floored_to_medium() {
        let policy = default_policy();
        assert_eq!(
            resolved(
                &policy,
                DispatchStep::ReviewFind,
                Some(ModelTier::Small),
                Host::Claude
            ),
            o("opus", Effort::Medium)
        );
    }

    #[test]
    fn review_find_hint_large_escalates_above_floor() {
        let policy = default_policy();
        assert_eq!(
            resolved(
                &policy,
                DispatchStep::ReviewFind,
                Some(ModelTier::Large),
                Host::Claude
            ),
            o("opus", Effort::High)
        );
    }

    #[test]
    fn mechanical_hint_small_is_exempt_from_floor() {
        let policy = default_policy();
        assert_eq!(
            resolved(
                &policy,
                DispatchStep::Mechanical,
                Some(ModelTier::Small),
                Host::Claude
            ),
            o("opus", Effort::Low)
        );
    }

    #[test]
    fn estimate_defaults_to_the_small_tier_profile() {
        let policy = default_policy();
        for (host, want) in [
            (Host::Claude, o("opus", Effort::Low)),
            (Host::Codex, o("gpt-6-sol", Effort::Medium)),
            (Host::Pi, o("acp/claude/opus", Effort::Low)),
        ] {
            assert_eq!(
                resolved(&policy, DispatchStep::Estimate, None, host),
                want,
                "{host}"
            );
            assert_eq!(pair(&policy, host, ModelTier::Small), want, "{host}");
        }

        // No configured floor lifts it.
        let floored = ModelPolicy::from_config(&ModelsConfig {
            review_floor: Some(ModelTier::Large),
            plan_floor: Some(ModelTier::Large),
            ..Default::default()
        });
        assert_eq!(
            floored.resolve_tier(DispatchStep::Estimate, None),
            ModelTier::Small
        );
    }

    #[test]
    fn estimate_preset_override_changes_its_profile() {
        let preset = |estimate| {
            with_preset(
                ModelsConfig::default(),
                "p",
                claude_preset(PresetHostConfig {
                    tiers: None,
                    steps: Some(StepProfilesConfig {
                        estimate,
                        ..Default::default()
                    }),
                }),
            )
        };
        let base = default_policy();

        let cfg = preset(pc(Some("rater"), Some(Effort::High)));
        let policy = ModelPolicy::for_preset(&cfg, Some("p")).unwrap();
        assert_eq!(
            resolved(&policy, DispatchStep::Estimate, None, Host::Claude),
            o("rater", Effort::High)
        );
        for step in TABLE_STEPS {
            for host in Host::ALL {
                if step == DispatchStep::Estimate && host == Host::Claude {
                    continue;
                }
                assert_eq!(
                    resolved(&policy, step, None, host),
                    resolved(&base, step, None, host),
                    "{step} {host}"
                );
            }
        }

        // A model-only override keeps the resolved tier's effort.
        let cfg = preset(pc(Some("rater"), None));
        let policy = ModelPolicy::for_preset(&cfg, Some("p")).unwrap();
        assert_eq!(
            resolved(&policy, DispatchStep::Estimate, None, Host::Claude),
            o("rater", Effort::Low)
        );
    }

    #[test]
    fn review_verify_default_tier_is_large() {
        let policy = default_policy();
        assert_eq!(
            resolved(&policy, DispatchStep::ReviewVerify, None, Host::Claude),
            o("opus", Effort::High)
        );
        assert_eq!(
            resolved(&policy, DispatchStep::ReviewVerify, None, Host::Codex),
            o("gpt-6-astra", Effort::Medium)
        );
    }

    #[test]
    fn review_consolidate_default_tier_is_large() {
        let policy = default_policy();
        assert_eq!(
            DispatchStep::ReviewConsolidate.default_tier(),
            ModelTier::Large
        );
        assert_eq!(
            resolved(&policy, DispatchStep::ReviewConsolidate, None, Host::Claude),
            o("opus", Effort::High)
        );
    }

    #[test]
    fn review_consolidate_is_lifted_by_the_review_floor() {
        let policy = ModelPolicy::from_config(&models(ModelsConfig {
            review_floor: Some(ModelTier::Frontier),
            ..Default::default()
        }));
        assert_eq!(
            policy.resolve_tier(DispatchStep::ReviewConsolidate, None),
            ModelTier::Frontier
        );
    }

    #[test]
    fn review_consolidate_step_override_is_floored_to_review_floor() {
        let policy = ModelPolicy::from_config(&models(ModelsConfig {
            steps: Some(StepTiersConfig {
                review_consolidate: Some(ModelTier::Small),
                ..Default::default()
            }),
            ..Default::default()
        }));
        // Default review floor is Medium; a `small` override is lifted to it.
        assert_eq!(
            policy.resolve_tier(DispatchStep::ReviewConsolidate, None),
            ModelTier::Medium
        );
    }

    #[test]
    fn review_consolidate_step_override_is_honoured() {
        let policy = ModelPolicy::from_config(&models(ModelsConfig {
            steps: Some(StepTiersConfig {
                review_consolidate: Some(ModelTier::Frontier),
                ..Default::default()
            }),
            ..Default::default()
        }));
        assert_eq!(
            policy.resolve_tier(DispatchStep::ReviewConsolidate, None),
            ModelTier::Frontier
        );
    }

    #[test]
    fn caller_hint_overrides_configured_step_tier_upward() {
        let policy = ModelPolicy::from_config(&models(ModelsConfig {
            steps: Some(StepTiersConfig {
                implement: Some(ModelTier::Small),
                ..Default::default()
            }),
            ..Default::default()
        }));
        assert_eq!(
            policy.resolve_tier(DispatchStep::Implement, Some(ModelTier::Large)),
            ModelTier::Large
        );
    }

    #[test]
    fn per_step_config_used_when_no_hint() {
        let policy = ModelPolicy::from_config(&models(ModelsConfig {
            steps: Some(StepTiersConfig {
                implement: Some(ModelTier::Small),
                ..Default::default()
            }),
            ..Default::default()
        }));
        assert_eq!(
            policy.resolve_tier(DispatchStep::Implement, None),
            ModelTier::Small
        );
    }

    #[test]
    fn custom_tier_bindings_and_raised_floor_honored_end_to_end() {
        let policy = ModelPolicy::from_config(&models(ModelsConfig {
            small: Some("custom-small".to_string()),
            medium: Some("custom-medium".to_string()),
            large: Some("custom-large".to_string()),
            review_floor: Some(ModelTier::Large),
            ..Default::default()
        }));
        assert_eq!(
            pair(&policy, Host::Claude, ModelTier::Small),
            o("custom-small", Effort::Low)
        );
        // Default review-find tier is Medium; floored up to Large.
        assert_eq!(
            resolved(&policy, DispatchStep::ReviewFind, None, Host::Claude),
            o("custom-large", Effort::High)
        );
        // Mechanical is exempt from the floor, so its default Small tier stands.
        assert_eq!(
            resolved(&policy, DispatchStep::Mechanical, None, Host::Claude),
            o("custom-small", Effort::Low)
        );
    }

    #[test]
    fn legacy_tier_keys_set_claude_model_keep_default_effort() {
        let policy = ModelPolicy::from_config(&models(ModelsConfig {
            small: Some("custom".to_string()),
            ..Default::default()
        }));
        assert_eq!(
            pair(&policy, Host::Claude, ModelTier::Small),
            o("custom", Effort::Low)
        );
        assert_eq!(
            pair(&policy, Host::Codex, ModelTier::Small),
            o("gpt-6-sol", Effort::Medium)
        );
    }

    #[test]
    fn profile_overrides_per_host_and_tier() {
        let policy = ModelPolicy::from_config(&models(ModelsConfig {
            small: Some("legacy-small".to_string()),
            profiles: Some(ProfilesConfig {
                claude: Some(HostProfilesConfig {
                    small: Some(ProfileConfig {
                        model: Some("profile-small".to_string()),
                        effort: None,
                    }),
                    large: Some(ProfileConfig {
                        model: None,
                        effort: Some(Effort::Max),
                    }),
                    ..Default::default()
                }),
                codex: Some(HostProfilesConfig {
                    frontier: Some(ProfileConfig {
                        model: Some("gpt-6-sol".to_string()),
                        effort: Some(Effort::High),
                    }),
                    ..Default::default()
                }),
                pi: Some(HostProfilesConfig {
                    medium: Some(ProfileConfig {
                        model: Some("openai/gpt-x".to_string()),
                        effort: Some(Effort::Max),
                    }),
                    ..Default::default()
                }),
            }),
            ..Default::default()
        }));
        // A profile `model` beats the legacy key; effort keeps its default.
        assert_eq!(
            pair(&policy, Host::Claude, ModelTier::Small),
            o("profile-small", Effort::Low)
        );
        // An effort-only override keeps the default model.
        assert_eq!(
            pair(&policy, Host::Claude, ModelTier::Large),
            o("opus", Effort::Max)
        );
        assert_eq!(
            pair(&policy, Host::Codex, ModelTier::Frontier),
            o("gpt-6-sol", Effort::High)
        );
        assert_eq!(
            pair(&policy, Host::Pi, ModelTier::Medium),
            o("openai/gpt-x", Effort::Max)
        );
        // Untouched entries keep the built-in table. The legacy keys, which
        // hold Claude names, do not reach pi.
        assert_eq!(
            pair(&policy, Host::Pi, ModelTier::Small),
            o("acp/claude/opus", Effort::Low)
        );
        assert_eq!(
            pair(&policy, Host::Codex, ModelTier::Large),
            o("gpt-6-astra", Effort::Medium)
        );
        assert_eq!(
            pair(&policy, Host::Claude, ModelTier::Frontier),
            o("opus", Effort::Xhigh)
        );
    }

    #[test]
    fn host_display_and_fromstr_round_trip() {
        for (host, name) in [
            (Host::Claude, "claude"),
            (Host::Codex, "codex"),
            (Host::Pi, "pi"),
        ] {
            assert_eq!(host.to_string(), name);
            assert_eq!(name.parse::<Host>().unwrap(), host);
        }
        assert_eq!(Host::default(), Host::Claude);
    }

    #[test]
    fn host_fromstr_rejects_unknown_value() {
        let err = "gemini".parse::<Host>().unwrap_err();
        assert_eq!(
            err.to_string(),
            "invalid host: 'gemini' (expected claude, codex or pi)"
        );
    }

    #[test]
    fn host_valid_efforts() {
        for host in [Host::Claude, Host::Pi] {
            assert_eq!(
                host.valid_efforts(),
                &[
                    Effort::Low,
                    Effort::Medium,
                    Effort::High,
                    Effort::Xhigh,
                    Effort::Max
                ],
                "{host}"
            );
        }
        assert_eq!(
            Host::Codex.valid_efforts(),
            &[Effort::Low, Effort::Medium, Effort::High, Effort::Xhigh]
        );
    }

    #[test]
    fn dispatch_step_display_and_fromstr_round_trip() {
        let variants = [
            (DispatchStep::Plan, "plan"),
            (DispatchStep::Implement, "implement"),
            (DispatchStep::ReviewFind, "review-find"),
            (DispatchStep::ReviewVerify, "review-verify"),
            (DispatchStep::ReviewConsolidate, "review-consolidate"),
            (DispatchStep::Mechanical, "mechanical"),
            (DispatchStep::PlanRevise, "plan-revise"),
            (DispatchStep::ImplementRework, "implement-rework"),
            (DispatchStep::ReviewFindCross, "review-find-cross"),
            (DispatchStep::Estimate, "estimate"),
        ];
        assert_eq!(variants.len(), DispatchStep::ALL.len());
        for (variant, expected) in variants {
            assert_eq!(variant.to_string(), expected);
            let parsed: DispatchStep = expected.parse().unwrap();
            assert_eq!(parsed, variant);
        }
    }

    // --- presets ---

    const HINTS: [Option<ModelTier>; 5] = [
        None,
        Some(ModelTier::Small),
        Some(ModelTier::Medium),
        Some(ModelTier::Large),
        Some(ModelTier::Frontier),
    ];

    const JUDGMENT_STEPS: [DispatchStep; 5] = [
        DispatchStep::Plan,
        DispatchStep::Implement,
        DispatchStep::ReviewFind,
        DispatchStep::ReviewVerify,
        DispatchStep::ReviewConsolidate,
    ];

    fn pc(model: Option<&str>, effort: Option<Effort>) -> Option<ProfileConfig> {
        Some(ProfileConfig {
            model: model.map(ToString::to_string),
            effort,
        })
    }

    /// A `[models]` table exercising profiles, legacy keys, step tiers and
    /// the review floor at once.
    fn nontrivial_models() -> ModelsConfig {
        ModelsConfig {
            small: Some("legacy-small".to_string()),
            large: Some("legacy-large".to_string()),
            review_floor: Some(ModelTier::Large),
            steps: Some(StepTiersConfig {
                implement: Some(ModelTier::Large),
                mechanical: Some(ModelTier::Medium),
                ..Default::default()
            }),
            profiles: Some(ProfilesConfig {
                claude: Some(HostProfilesConfig {
                    medium: pc(Some("profile-medium"), Some(Effort::Xhigh)),
                    large: pc(None, Some(Effort::Max)),
                    ..Default::default()
                }),
                codex: Some(HostProfilesConfig {
                    small: pc(None, Some(Effort::Low)),
                    ..Default::default()
                }),
                pi: None,
            }),
            ..Default::default()
        }
    }

    fn with_preset(mut m: ModelsConfig, name: &str, preset: PresetConfig) -> ModelsConfig {
        m.presets.insert(name.to_string(), preset);
        models(m)
    }

    fn claude_preset(host: PresetHostConfig) -> PresetConfig {
        PresetConfig {
            claude: Some(host),
            codex: None,
            pi: None,
        }
    }

    #[test]
    fn no_preset_resolves_as_before_the_phase() {
        for cfg in [ModelsConfig::default(), models(nontrivial_models())] {
            let policy = ModelPolicy::for_preset(&cfg, None).unwrap();
            for step in TABLE_STEPS {
                for hint in HINTS {
                    for host in Host::ALL {
                        // The pre-phase definition of `resolve`.
                        assert_eq!(
                            policy.resolve(step, hint, host).unwrap(),
                            policy.profile(host, policy.resolve_tier(step, hint)),
                            "{step} {hint:?} {host}"
                        );
                    }
                }
            }
            assert_eq!(policy, ModelPolicy::from_config(&cfg));
        }
        // The configured table itself is unchanged by the preset machinery.
        let policy = ModelPolicy::for_preset(&models(nontrivial_models()), None).unwrap();
        assert_eq!(
            pair(&policy, Host::Claude, ModelTier::Small),
            o("legacy-small", Effort::Low)
        );
        assert_eq!(
            pair(&policy, Host::Claude, ModelTier::Medium),
            o("profile-medium", Effort::Xhigh)
        );
        assert_eq!(
            pair(&policy, Host::Claude, ModelTier::Large),
            o("legacy-large", Effort::Max)
        );
        assert_eq!(
            pair(&policy, Host::Codex, ModelTier::Small),
            o("gpt-6-sol", Effort::Low)
        );
    }

    #[test]
    fn tier_override_applies_to_every_step_at_that_tier_only() {
        let base_models = nontrivial_models();
        let base = ModelPolicy::from_config(&models(base_models.clone()));
        let cfg = with_preset(
            base_models,
            "p",
            claude_preset(PresetHostConfig {
                tiers: Some(HostProfilesConfig {
                    large: pc(Some("x"), None),
                    ..Default::default()
                }),
                steps: None,
            }),
        );
        let policy = ModelPolicy::for_preset(&cfg, Some("p")).unwrap();
        let mut hit_large = 0;
        for step in TABLE_STEPS {
            for hint in HINTS {
                for host in Host::ALL {
                    let tier = base.resolve_tier(step, hint);
                    assert_eq!(policy.resolve_tier(step, hint), tier);
                    let got = resolved(&policy, step, hint, host);
                    if host == Host::Claude && tier == ModelTier::Large {
                        hit_large += 1;
                        // Large's configured effort (`max`) is kept.
                        assert_eq!(got, o("x", Effort::Max), "{step} {hint:?}");
                    } else {
                        assert_eq!(
                            got,
                            resolved(&base, step, hint, host),
                            "{step} {hint:?} {host}"
                        );
                    }
                }
            }
        }
        assert!(hit_large > 0);
    }

    #[test]
    fn role_override_applies_at_every_tier_with_the_tier_effort() {
        let base_models = nontrivial_models();
        let base = ModelPolicy::from_config(&models(base_models.clone()));
        let cfg = with_preset(
            base_models,
            "p",
            claude_preset(PresetHostConfig {
                tiers: None,
                steps: Some(StepProfilesConfig {
                    implement: pc(Some("x"), None),
                    ..Default::default()
                }),
            }),
        );
        let policy = ModelPolicy::for_preset(&cfg, Some("p")).unwrap();
        for tier in ALL_TIERS {
            let want_effort = base.profile(Host::Claude, tier).effort;
            assert_eq!(
                resolved(&policy, DispatchStep::Implement, Some(tier), Host::Claude),
                o("x", want_effort),
                "{tier}"
            );
        }
        // Medium's effort comes from the configured table, not the defaults.
        assert_eq!(
            resolved(
                &policy,
                DispatchStep::Implement,
                Some(ModelTier::Medium),
                Host::Claude
            ),
            o("x", Effort::Xhigh)
        );
        for step in TABLE_STEPS {
            for hint in HINTS {
                for host in Host::ALL {
                    // `implement-rework` inherits the `implement` override.
                    if step.escalation_base().unwrap_or(step) == DispatchStep::Implement
                        && host == Host::Claude
                    {
                        assert_eq!(resolved(&policy, step, hint, host).0, "x", "{step}");
                        continue;
                    }
                    assert_eq!(
                        resolved(&policy, step, hint, host),
                        resolved(&base, step, hint, host),
                        "{step} {hint:?} {host}"
                    );
                }
            }
        }
        // The role layer is not visible through the tier table.
        for tier in ALL_TIERS {
            assert_eq!(
                policy.profile(Host::Claude, tier),
                base.profile(Host::Claude, tier)
            );
        }
    }

    #[test]
    fn role_override_beats_tier_override_field_by_field() {
        let cfg = with_preset(
            ModelsConfig::default(),
            "p",
            claude_preset(PresetHostConfig {
                tiers: Some(HostProfilesConfig {
                    medium: pc(Some("t"), None),
                    ..Default::default()
                }),
                steps: Some(StepProfilesConfig {
                    implement: pc(Some("r"), None),
                    ..Default::default()
                }),
            }),
        );
        let policy = ModelPolicy::for_preset(&cfg, Some("p")).unwrap();
        let medium = Some(ModelTier::Medium);
        assert_eq!(
            resolved(&policy, DispatchStep::Implement, medium, Host::Claude),
            o("r", Effort::Medium)
        );
        assert_eq!(
            resolved(&policy, DispatchStep::Plan, medium, Host::Claude),
            o("t", Effort::Medium)
        );

        // The role sets only the model; the tier override's effort still
        // applies under it.
        let cfg = with_preset(
            ModelsConfig::default(),
            "p",
            claude_preset(PresetHostConfig {
                tiers: Some(HostProfilesConfig {
                    medium: pc(Some("t"), Some(Effort::Max)),
                    ..Default::default()
                }),
                steps: Some(StepProfilesConfig {
                    implement: pc(Some("r"), None),
                    ..Default::default()
                }),
            }),
        );
        let policy = ModelPolicy::for_preset(&cfg, Some("p")).unwrap();
        assert_eq!(
            resolved(&policy, DispatchStep::Implement, medium, Host::Claude),
            o("r", Effort::Max)
        );
        assert_eq!(
            resolved(&policy, DispatchStep::Plan, medium, Host::Claude),
            o("t", Effort::Max)
        );
    }

    #[test]
    fn builtin_fable_puts_every_judgment_role_on_fable() {
        let cfg = ModelsConfig::default();
        let base = ModelPolicy::from_config(&cfg);
        let policy = ModelPolicy::for_preset(&cfg, Some("fable")).unwrap();
        for step in TABLE_STEPS {
            for hint in HINTS {
                // An escalating step inherits its base step's role override.
                let role = step.escalation_base().unwrap_or(step);
                let want_claude = if JUDGMENT_STEPS.contains(&role) {
                    let effort = base.resolve(step, hint, Host::Claude).unwrap().effort;
                    o("fable", effort)
                } else {
                    resolved(&base, step, hint, Host::Claude)
                };
                assert_eq!(
                    resolved(&policy, step, hint, Host::Claude),
                    want_claude,
                    "{step} {hint:?}"
                );
                assert_eq!(
                    resolved(&policy, step, hint, Host::Codex),
                    resolved(&base, step, hint, Host::Codex),
                    "codex {step} {hint:?}"
                );
            }
        }
    }

    #[test]
    fn builtin_fable_build_puts_only_plan_and_implement_on_fable() {
        let cfg = ModelsConfig::default();
        let base = ModelPolicy::from_config(&cfg);
        let policy = ModelPolicy::for_preset(&cfg, Some("fable-build")).unwrap();
        for hint in HINTS {
            for step in [
                DispatchStep::Plan,
                DispatchStep::Implement,
                DispatchStep::PlanRevise,
                DispatchStep::ImplementRework,
            ] {
                assert_eq!(
                    resolved(&policy, step, hint, Host::Claude).0,
                    "fable",
                    "{step} {hint:?}"
                );
            }
            for step in [
                DispatchStep::ReviewFind,
                DispatchStep::ReviewVerify,
                DispatchStep::ReviewConsolidate,
                DispatchStep::Mechanical,
                DispatchStep::Estimate,
            ] {
                assert_eq!(
                    resolved(&policy, step, hint, Host::Claude),
                    resolved(&base, step, hint, Host::Claude),
                    "{step} {hint:?}"
                );
            }
            for step in TABLE_STEPS {
                assert_eq!(
                    resolved(&policy, step, hint, Host::Codex),
                    resolved(&base, step, hint, Host::Codex)
                );
            }
        }
    }

    #[test]
    fn configured_preset_replaces_builtin_of_the_same_name() {
        let cfg =
            models_from_document("[models.presets.fable.claude.steps.mechanical]\nmodel = \"y\"\n")
                .unwrap();
        let base = ModelPolicy::from_config(&cfg);
        let policy = ModelPolicy::for_preset(&cfg, Some("fable")).unwrap();
        for hint in HINTS {
            assert_eq!(
                resolved(&policy, DispatchStep::Mechanical, hint, Host::Claude).0,
                "y"
            );
            // Not merged with the built-in: every judgment role is unchanged.
            for step in JUDGMENT_STEPS {
                assert_eq!(
                    resolved(&policy, step, hint, Host::Claude),
                    resolved(&base, step, hint, Host::Claude),
                    "{step} {hint:?}"
                );
            }
        }
    }

    #[test]
    fn unknown_preset_errors_listing_available_names() {
        let cfg = with_preset(ModelsConfig::default(), "mine", PresetConfig::default());
        match ModelPolicy::for_preset(&cfg, Some("nope")) {
            Err(Error::UnknownModelPreset {
                name,
                source,
                available,
            }) => {
                assert_eq!(name, "nope");
                assert_eq!(source, None);
                assert_eq!(available, ["fable", "fable-build", "mine"]);
            }
            other => panic!("expected UnknownModelPreset, got {other:?}"),
        }
        let msg = ModelPolicy::for_preset(&cfg, Some("nope"))
            .unwrap_err()
            .to_string();
        assert_eq!(
            msg,
            "unknown model preset 'nope' — available presets: fable, fable-build, mine"
        );
        // An empty configured preset is still a known name.
        assert!(ModelPolicy::for_preset(&cfg, Some("mine")).is_ok());
    }

    #[test]
    fn available_presets_dedups_configured_builtin_names() {
        let mut m = ModelsConfig::default();
        m.presets
            .insert("zeta".to_string(), PresetConfig::default());
        m.presets
            .insert("fable".to_string(), PresetConfig::default());
        assert_eq!(
            available_presets(&models(m)),
            ["fable", "fable-build", "zeta"]
        );
        assert_eq!(
            available_presets(&ModelsConfig::default()),
            ["fable", "fable-build"]
        );
        for name in BUILTIN_PRESETS {
            assert!(builtin_preset(name).is_some(), "{name}");
        }
        assert!(builtin_preset("nope").is_none());
    }

    /// An injected env holding only `RDM_MODEL_PRESET = value`, if any.
    fn preset_env(value: Option<&str>) -> impl Fn(&str) -> Option<String> {
        let value = value.map(ToString::to_string);
        move |k: &str| {
            assert_eq!(k, MODEL_PRESET_ENV, "only the preset env var is read");
            value.clone()
        }
    }

    /// Config with presets `a`, `b`, `c` and `[models] preset = config_preset`.
    fn abc_config(config_preset: Option<&str>) -> ModelsConfig {
        let mut m = ModelsConfig {
            preset: config_preset.map(ToString::to_string),
            ..Default::default()
        };
        for name in ["a", "b", "c"] {
            m.presets.insert(name.to_string(), PresetConfig::default());
        }
        models(m)
    }

    fn selected(name: &str, source: PresetSource) -> Option<SelectedPreset> {
        Some(SelectedPreset {
            name: name.to_string(),
            source,
        })
    }

    #[test]
    fn select_preset_precedence_is_flag_then_env_then_config() {
        let cfg = abc_config(Some("c"));
        let flag = PresetRequest::Named("a");
        let none = PresetRequest::Unspecified;
        assert_eq!(
            select_preset(flag, &cfg, preset_env(Some("b"))).unwrap(),
            selected("a", PresetSource::Flag)
        );
        assert_eq!(
            select_preset(none, &cfg, preset_env(Some("b"))).unwrap(),
            selected("b", PresetSource::Env)
        );
        assert_eq!(
            select_preset(none, &cfg, preset_env(None)).unwrap(),
            selected("c", PresetSource::Config)
        );
        assert_eq!(
            select_preset(none, &abc_config(None), preset_env(None)).unwrap(),
            None
        );
        assert_eq!(
            select_preset(none, &ModelsConfig::default(), preset_env(None)).unwrap(),
            None
        );
    }

    #[test]
    fn select_no_preset_ignores_env_and_config() {
        // A bad env var and config key are never read under `NoPreset`.
        let cfg = abc_config(Some("bad-config"));
        let env = |_: &str| -> Option<String> { panic!("env must not be read") };
        assert_eq!(
            select_preset(PresetRequest::NoPreset, &cfg, env).unwrap(),
            None
        );
    }

    #[test]
    fn select_preset_blank_env_falls_through_to_config() {
        let cfg = abc_config(Some("c"));
        for blank in ["", "  ", "\t"] {
            assert_eq!(
                select_preset(PresetRequest::Unspecified, &cfg, preset_env(Some(blank))).unwrap(),
                selected("c", PresetSource::Config),
                "{blank:?}"
            );
        }
    }

    #[test]
    fn select_preset_unknown_name_carries_its_source() {
        for (request, env, config, source) in [
            (PresetRequest::Named("nope"), None, None, PresetSource::Flag),
            (
                PresetRequest::Unspecified,
                Some("nope"),
                None,
                PresetSource::Env,
            ),
            (
                PresetRequest::Unspecified,
                None,
                Some("nope"),
                PresetSource::Config,
            ),
        ] {
            let cfg = abc_config(config);
            match select_preset(request, &cfg, preset_env(env)) {
                Err(Error::UnknownModelPreset {
                    name,
                    source: got,
                    available,
                }) => {
                    assert_eq!(name, "nope");
                    assert_eq!(got, Some(source));
                    assert_eq!(available, ["a", "b", "c", "fable", "fable-build"]);
                }
                other => panic!("{source}: expected UnknownModelPreset, got {other:?}"),
            }
        }
        // An empty flag value is an unknown name, not "no preset".
        assert!(matches!(
            select_preset(
                PresetRequest::Named(""),
                &ModelsConfig::default(),
                preset_env(None)
            ),
            Err(Error::UnknownModelPreset {
                source: Some(PresetSource::Flag),
                ..
            })
        ));
    }

    #[test]
    fn select_preset_higher_layer_shadows_a_bad_lower_one() {
        let cfg = abc_config(Some("bad-config"));
        assert_eq!(
            select_preset(
                PresetRequest::Named("fable"),
                &cfg,
                preset_env(Some("bad-env"))
            )
            .unwrap(),
            selected("fable", PresetSource::Flag)
        );
        assert_eq!(
            select_preset(PresetRequest::Unspecified, &cfg, preset_env(Some("b"))).unwrap(),
            selected("b", PresetSource::Env)
        );
    }

    #[test]
    fn unknown_preset_display_with_and_without_source() {
        let available = vec!["fable".to_string(), "fable-build".to_string()];
        let err = |source| Error::UnknownModelPreset {
            name: "nope".to_string(),
            source,
            available: available.clone(),
        };
        assert_eq!(
            err(None).to_string(),
            "unknown model preset 'nope' — available presets: fable, fable-build"
        );
        for (source, spelled) in [
            (PresetSource::Flag, "--preset flag"),
            (PresetSource::Env, "RDM_MODEL_PRESET environment variable"),
            (PresetSource::Config, "[models] preset config key"),
        ] {
            assert_eq!(
                err(Some(source)).to_string(),
                format!(
                    "unknown model preset 'nope' (from the {spelled}) — available presets: fable, fable-build"
                )
            );
        }
        assert_eq!(PresetSource::Flag.label(), "flag");
        assert_eq!(PresetSource::Env.label(), "env");
        assert_eq!(PresetSource::Config.label(), "config");
    }

    #[test]
    fn dispatch_step_fromstr_rejects_unknown_value() {
        let err = "bogus".parse::<DispatchStep>().unwrap_err();
        assert!(err.to_string().contains("bogus"));
    }

    // --- escalating steps (plan-revise, implement-rework) ---

    const ESCALATING: [(DispatchStep, DispatchStep); 2] = [
        (DispatchStep::PlanRevise, DispatchStep::Plan),
        (DispatchStep::ImplementRework, DispatchStep::Implement),
    ];

    fn esc(prior: u32, blocking_finding: bool, verify_failed: bool) -> Escalation {
        Escalation {
            prior,
            blocking_finding,
            verify_failed,
        }
    }

    fn toml(s: &str) -> ModelsConfig {
        models_from_document(s).unwrap()
    }

    /// The `[models]` table of the TOML document `s`, the default when it
    /// has none.
    fn models_from_document(s: &str) -> rdm_core::error::Result<ModelsConfig> {
        Ok(ModelsConfig::from_document(s)?.unwrap_or_default())
    }

    fn escalated(
        policy: &ModelPolicy,
        step: DispatchStep,
        hint: Option<ModelTier>,
        host: Host,
        e: Escalation,
    ) -> ResolvedProfile {
        policy
            .resolve_request(&ResolveRequest {
                hint,
                escalation: e,
                ..ResolveRequest::new(step, host)
            })
            .unwrap()
            .unwrap()
    }

    /// The base step's profile with its effort raised one host-valid rung.
    fn one_rung_up(policy: &ModelPolicy, base: DispatchStep, host: Host) -> Profile {
        let mut p = policy
            .resolve(base, Some(ModelTier::Medium), host)
            .unwrap()
            .clone();
        let i = host
            .valid_efforts()
            .iter()
            .position(|e| *e == p.effort)
            .unwrap();
        p.effort = host.valid_efforts()[i + 1];
        p
    }

    fn assert_one_rung_up(step: DispatchStep, base: DispatchStep, e: Escalation) {
        let policy = default_policy();
        for host in Host::ALL {
            let r = escalated(&policy, step, Some(ModelTier::Medium), host, e);
            assert_eq!(r.tier, ModelTier::Medium, "{step} {host}");
            assert_eq!(r.profile, one_rung_up(&policy, base, host), "{step} {host}");
            assert_eq!(r.escalations, 1);
        }
        let claude = escalated(&policy, step, Some(ModelTier::Medium), Host::Claude, e);
        assert_eq!(claude.profile.effort, Effort::High);
        let codex = escalated(&policy, step, Some(ModelTier::Medium), Host::Codex, e);
        assert_eq!(codex.profile.effort, Effort::Xhigh);
    }

    #[test]
    fn implement_rework_blocking_finding_raises_effort_one_rung() {
        assert_one_rung_up(
            DispatchStep::ImplementRework,
            DispatchStep::Implement,
            esc(0, true, false),
        );
    }

    #[test]
    fn implement_rework_verify_failed_alone_raises_effort_one_rung() {
        assert_one_rung_up(
            DispatchStep::ImplementRework,
            DispatchStep::Implement,
            esc(0, false, true),
        );
    }

    #[test]
    fn plan_revise_blocking_finding_raises_effort_one_rung() {
        assert_one_rung_up(
            DispatchStep::PlanRevise,
            DispatchStep::Plan,
            esc(0, true, false),
        );
    }

    #[test]
    fn prior_escalation_without_signal_equals_prior_zero_with_signal() {
        let policy = default_policy();
        for (step, _) in ESCALATING {
            for host in Host::ALL {
                for hint in HINTS {
                    for (b, v) in [(true, false), (false, true), (true, true)] {
                        for k in 0..6 {
                            assert_eq!(
                                escalated(&policy, step, hint, host, esc(k + 1, false, false)),
                                escalated(&policy, step, hint, host, esc(k, b, v)),
                                "{step} {host} {hint:?} k={k} b={b} v={v}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn implement_rework_past_cap_climbs_to_next_tier_within_cap() {
        let policy = ModelPolicy::from_config(&toml(
            "[models.profiles.claude.large]\nmodel = \"gw/large\"\n",
        ));
        let at = |n| {
            escalated(
                &policy,
                DispatchStep::ImplementRework,
                Some(ModelTier::Medium),
                Host::Claude,
                esc(n, false, false),
            )
        };
        assert_eq!(
            (at(1).tier, at(1).profile.effort),
            (ModelTier::Medium, Effort::High)
        );
        assert_eq!(
            (at(2).tier, at(2).profile.effort),
            (ModelTier::Medium, Effort::Xhigh)
        );
        let climbed = at(3);
        assert_eq!(climbed.tier, ModelTier::Large);
        assert_eq!(climbed.profile.model, "gw/large");
        assert!(climbed.profile.effort <= Effort::Xhigh);

        let capped = ModelPolicy::from_config(&toml(
            "[models.profiles.claude.large]\nmodel = \"gw/large\"\n\
             [models.escalation]\ncap = \"high\"\n",
        ));
        let r = escalated(
            &capped,
            DispatchStep::ImplementRework,
            Some(ModelTier::Medium),
            Host::Claude,
            esc(2, false, false),
        );
        assert_eq!(r.tier, ModelTier::Large);
        assert_eq!(r.profile.model, "gw/large");
        assert_eq!(r.profile.effort, Effort::High);
    }

    #[test]
    fn implement_rework_at_frontier_is_exhausted_at_cap() {
        let policy = default_policy();
        for host in Host::ALL {
            let frontier = policy
                .resolve(DispatchStep::Implement, Some(ModelTier::Frontier), host)
                .unwrap();
            for n in 0..=10 {
                let r = escalated(
                    &policy,
                    DispatchStep::ImplementRework,
                    Some(ModelTier::Frontier),
                    host,
                    esc(n, false, false),
                );
                assert_eq!(r.tier, ModelTier::Frontier, "{host} {n}");
                assert_eq!(r.profile.model, frontier.model, "{host} {n}");
                assert_eq!(
                    r.profile.effort,
                    policy.escalation_cap_for(host),
                    "{host} {n}"
                );
            }
        }
        let high = ModelPolicy::from_config(&toml(
            "[models.profiles.claude.frontier]\neffort = \"high\"\n",
        ));
        let at = |n| {
            escalated(
                &high,
                DispatchStep::ImplementRework,
                Some(ModelTier::Frontier),
                Host::Claude,
                esc(n, false, false),
            )
        };
        assert_eq!(at(0).profile.effort, Effort::High);
        assert_eq!(at(1).profile.effort, Effort::Xhigh);
        assert_eq!(at(10).profile, at(1).profile);
        assert_eq!(at(10).tier, ModelTier::Frontier);
    }

    fn every_escalation(
        policy: &ModelPolicy,
        counts: std::ops::RangeInclusive<u32>,
    ) -> Vec<(Host, ResolvedProfile)> {
        let mut out = Vec::new();
        for (step, _) in ESCALATING {
            for host in Host::ALL {
                for hint in HINTS {
                    for n in counts.clone() {
                        out.push((
                            host,
                            escalated(policy, step, hint, host, esc(n, false, false)),
                        ));
                    }
                }
            }
        }
        out
    }

    #[test]
    fn escalated_profiles_never_exceed_cap() {
        for (_, r) in every_escalation(&default_policy(), 0..=12) {
            assert_ne!(r.profile.effort, Effort::Max, "{r:?}");
            assert!(r.profile.effort <= Effort::Xhigh, "{r:?}");
        }
        let high = ModelPolicy::from_config(&toml(
            "[models.escalation]\ncap = \"high\"\n\
             [models.profiles.claude.medium]\neffort = \"max\"\n",
        ));
        for (_, r) in every_escalation(&high, 1..=12) {
            assert!(r.profile.effort <= Effort::High, "{r:?}");
        }
        let max = ModelPolicy::from_config(&toml("[models.escalation]\ncap = \"max\"\n"));
        let all = every_escalation(&max, 0..=12);
        assert!(
            all.iter()
                .any(|(h, r)| *h == Host::Claude && r.profile.effort == Effort::Max)
        );
        for (h, r) in &all {
            if *h == Host::Codex {
                assert!(r.profile.effort <= Effort::Xhigh, "{r:?}");
            }
        }
    }

    #[test]
    fn plan_floor_config_lets_plan_resolve_small() {
        let policy = ModelPolicy::from_config(&toml("[models]\nplan_floor = \"small\"\n"));
        assert_eq!(policy.plan_floor(), ModelTier::Small);
        for step in [DispatchStep::Plan, DispatchStep::PlanRevise] {
            assert_eq!(
                policy.resolve_tier(step, Some(ModelTier::Small)),
                ModelTier::Small
            );
            for host in Host::ALL {
                assert_eq!(
                    policy.resolve(step, Some(ModelTier::Small), host).unwrap(),
                    policy.profile(host, ModelTier::Small),
                    "{step} {host}"
                );
            }
        }
        let unset = default_policy();
        assert_eq!(unset.plan_floor(), DEFAULT_PLAN_FLOOR);
        for step in [DispatchStep::Plan, DispatchStep::PlanRevise] {
            assert_eq!(
                unset.resolve_tier(step, Some(ModelTier::Small)),
                ModelTier::Medium
            );
        }
    }

    #[test]
    fn escalation_disabled_resolves_rung_zero_for_every_count_and_signal() {
        for cfg in [
            "[models.escalation]\nenabled = false\n",
            "[models.escalation]\nenabled = false\ncap = \"high\"\n",
        ] {
            let policy = ModelPolicy::from_config(&toml(cfg));
            assert!(!policy.escalation_enabled());
            for (step, _) in ESCALATING {
                for host in Host::ALL {
                    for hint in HINTS {
                        let zero = escalated(&policy, step, hint, host, esc(0, false, false));
                        for n in 1..=6 {
                            for (prior, blocking, verify) in [
                                (n, false, false),
                                (n - 1, true, false),
                                (n - 1, false, true),
                                (n - 1, true, true),
                            ] {
                                let r = escalated(
                                    &policy,
                                    step,
                                    hint,
                                    host,
                                    esc(prior, blocking, verify),
                                );
                                let ctx = format!("{cfg} {step} {host} {hint:?} {n}");
                                assert_eq!(r.tier, zero.tier, "{ctx}");
                                assert_eq!(r.profile, zero.profile, "{ctx}");
                                assert_eq!(r.escalations, n, "{ctx}");
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn escalation_enabled_by_default_still_climbs() {
        let policy = default_policy();
        assert!(policy.escalation_enabled());
        let explicit = ModelPolicy::from_config(&toml("[models.escalation]\nenabled = true\n"));
        assert!(explicit.escalation_enabled());
        for p in [&policy, &explicit] {
            for (step, _) in ESCALATING {
                let r = escalated(p, step, None, Host::Claude, esc(3, false, false));
                assert_eq!(
                    (r.tier, r.profile.model.as_str(), r.profile.effort),
                    (ModelTier::Large, "opus", Effort::Xhigh),
                    "{step}"
                );
                assert_eq!(r.escalations, 3);
            }
        }
    }

    #[test]
    fn escalation_disabled_still_rejects_non_escalating_steps() {
        let policy = ModelPolicy::from_config(&toml("[models.escalation]\nenabled = false\n"));
        let err = policy
            .resolve_request(&ResolveRequest {
                escalation: esc(1, false, false),
                ..ResolveRequest::new(DispatchStep::Implement, Host::Claude)
            })
            .unwrap_err();
        assert!(matches!(err, Error::StepDoesNotEscalate { .. }), "{err:?}");
    }

    #[test]
    fn escalation_count_zero_is_the_base_step_profile() {
        let policy = default_policy();
        for (step, base) in ESCALATING {
            for host in Host::ALL {
                for hint in HINTS {
                    let r = escalated(&policy, step, hint, host, Escalation::default());
                    assert_eq!(Some(&r.profile), policy.resolve(base, hint, host));
                    assert_eq!(r.tier, policy.resolve_tier(base, hint));
                    assert_eq!(r.escalations, 0);
                }
            }
        }
    }

    #[test]
    fn both_signals_in_one_round_count_once() {
        assert_eq!(esc(0, true, true).count(), 1);
        assert_eq!(esc(3, true, true).count(), 4);
        assert_eq!(esc(3, false, false).count(), 3);
        assert_eq!(esc(u32::MAX, true, false).count(), u32::MAX);
        let policy = default_policy();
        assert_eq!(
            escalated(
                &policy,
                DispatchStep::ImplementRework,
                None,
                Host::Claude,
                esc(0, true, true)
            ),
            escalated(
                &policy,
                DispatchStep::ImplementRework,
                None,
                Host::Claude,
                esc(0, true, false)
            ),
        );
    }

    #[test]
    fn tier_climb_never_lowers_effort() {
        // Default claude: every tier is opus, large runs at high. Climbing at
        // xhigh must not fall back to large's high.
        let policy = default_policy();
        let ladder: Vec<_> = (0..=5)
            .map(|n| {
                let r = escalated(
                    &policy,
                    DispatchStep::ImplementRework,
                    Some(ModelTier::Medium),
                    Host::Claude,
                    esc(n, false, false),
                );
                (r.tier, r.profile.effort)
            })
            .collect();
        assert_eq!(
            ladder,
            [
                (ModelTier::Medium, Effort::Medium),
                (ModelTier::Medium, Effort::High),
                (ModelTier::Medium, Effort::Xhigh),
                (ModelTier::Large, Effort::Xhigh),
                (ModelTier::Frontier, Effort::Xhigh),
                (ModelTier::Frontier, Effort::Xhigh),
            ]
        );
        for w in ladder.windows(2) {
            assert!(w[1].1 >= w[0].1, "{ladder:?}");
        }
    }

    #[test]
    fn escalation_on_non_escalating_step_is_an_error() {
        let policy = default_policy();
        // `DispatchStep::ALL` includes the cross-provider finder, which does
        // not escalate either (and resolves to `None` when unset).
        for step in DispatchStep::ALL {
            let result = policy.resolve_request(&ResolveRequest {
                escalation: esc(0, true, false),
                ..ResolveRequest::new(step, Host::Claude)
            });
            if step.escalation_base().is_some() {
                assert!(result.is_ok(), "{step}");
            } else {
                match result {
                    Err(Error::StepDoesNotEscalate { step: s }) => assert_eq!(s, step.to_string()),
                    other => panic!("{step}: expected StepDoesNotEscalate, got {other:?}"),
                }
                let zero = policy
                    .resolve_request(&ResolveRequest::new(step, Host::Claude))
                    .unwrap();
                assert_eq!(
                    zero.map(|z| z.profile).as_ref(),
                    policy.resolve(step, None, Host::Claude)
                );
            }
        }
    }

    #[test]
    fn rework_step_inherits_base_preset_role_override_and_layers_its_own() {
        let fable = ModelPolicy::for_preset(&ModelsConfig::default(), Some("fable")).unwrap();
        for (step, _) in ESCALATING {
            assert_eq!(
                fable.resolve(step, None, Host::Claude).unwrap().model,
                "fable",
                "{step}"
            );
        }
        let cfg = with_preset(
            ModelsConfig::default(),
            "p",
            claude_preset(PresetHostConfig {
                tiers: None,
                steps: Some(StepProfilesConfig {
                    implement: pc(Some("impl-model"), Some(Effort::Low)),
                    implement_rework: pc(None, Some(Effort::High)),
                    ..Default::default()
                }),
            }),
        );
        let policy = ModelPolicy::for_preset(&cfg, Some("p")).unwrap();
        let rework = policy
            .resolve(DispatchStep::ImplementRework, None, Host::Claude)
            .unwrap();
        assert_eq!(
            (rework.model.as_str(), rework.effort),
            ("impl-model", Effort::High)
        );
        let implement = policy
            .resolve(DispatchStep::Implement, None, Host::Claude)
            .unwrap();
        assert_eq!(
            (implement.model.as_str(), implement.effort),
            ("impl-model", Effort::Low)
        );
    }

    #[test]
    fn builtin_fable_build_puts_escalating_steps_on_fable_at_rung_zero() {
        let policy =
            ModelPolicy::for_preset(&ModelsConfig::default(), Some("fable-build")).unwrap();
        for (step, _) in ESCALATING {
            for hint in HINTS {
                let zero = escalated(&policy, step, hint, Host::Claude, Escalation::default());
                assert_eq!(zero.escalations, 0, "{step} {hint:?}");
                assert_eq!(zero.profile.model, "fable", "{step} {hint:?}");
            }
        }
    }

    #[test]
    fn rework_step_tier_override_falls_back_to_base_step_override() {
        let base_only = ModelPolicy::from_config(&toml(
            "[models.steps]\nimplement = \"large\"\nplan = \"frontier\"\n",
        ));
        assert_eq!(
            base_only.resolve_tier(DispatchStep::ImplementRework, None),
            ModelTier::Large
        );
        assert_eq!(
            base_only.resolve_tier(DispatchStep::PlanRevise, None),
            ModelTier::Frontier
        );
        let own = ModelPolicy::from_config(&toml(
            "[models.steps]\nimplement = \"large\"\nimplement-rework = \"small\"\n\
             plan = \"frontier\"\nplan-revise = \"large\"\n",
        ));
        assert_eq!(
            own.resolve_tier(DispatchStep::ImplementRework, None),
            ModelTier::Small
        );
        assert_eq!(
            own.resolve_tier(DispatchStep::PlanRevise, None),
            ModelTier::Large
        );
        assert_eq!(
            default_policy().resolve_tier(DispatchStep::ImplementRework, None),
            ModelTier::Medium
        );
    }

    #[test]
    fn plan_revise_is_floored_by_plan_floor() {
        let policy = ModelPolicy::from_config(&toml(
            "[models]\nplan_floor = \"large\"\n[models.steps]\nplan-revise = \"small\"\n",
        ));
        assert_eq!(
            policy.resolve_tier(DispatchStep::PlanRevise, None),
            ModelTier::Large
        );
        assert_eq!(
            policy.resolve_tier(DispatchStep::PlanRevise, Some(ModelTier::Medium)),
            ModelTier::Large
        );
        assert_eq!(
            policy.resolve_tier(DispatchStep::ImplementRework, Some(ModelTier::Small)),
            ModelTier::Small
        );
    }

    #[test]
    fn escalation_cap_defaults_and_clamps_per_host() {
        let policy = default_policy();
        assert_eq!(policy.escalation_cap(), DEFAULT_ESCALATION_CAP);
        assert_eq!(DEFAULT_ESCALATION_CAP, Effort::Xhigh);
        let max = ModelPolicy::from_config(&toml("[models.escalation]\ncap = \"max\"\n"));
        assert_eq!(max.escalation_cap(), Effort::Max);
        assert_eq!(max.escalation_cap_for(Host::Claude), Effort::Max);
        assert_eq!(max.escalation_cap_for(Host::Codex), Effort::Xhigh);
    }

    // --- cross-provider finder, provider labels, refuter clamp ---

    fn request(
        policy: &ModelPolicy,
        step: DispatchStep,
        hint: Option<ModelTier>,
        host: Host,
        item_tier: Option<ModelTier>,
    ) -> crate::error::Result<Option<ResolvedProfile>> {
        policy.resolve_request(&ResolveRequest {
            hint,
            item_tier,
            ..ResolveRequest::new(step, host)
        })
    }

    fn refuter(policy: &ModelPolicy, host: Host, item: ModelTier) -> ResolvedProfile {
        request(policy, DispatchStep::ReviewVerify, None, host, Some(item))
            .unwrap()
            .unwrap()
    }

    #[test]
    fn review_find_cross_is_unset_without_a_configured_model() {
        let cfg = ModelsConfig::default();
        for policy in [
            ModelPolicy::from_config(&cfg),
            ModelPolicy::for_preset(&cfg, Some("fable")).unwrap(),
            ModelPolicy::for_preset(&cfg, Some("fable-build")).unwrap(),
        ] {
            for host in Host::ALL {
                for hint in HINTS {
                    let step = DispatchStep::ReviewFindCross;
                    assert_eq!(policy.resolve(step, hint, host), None, "{host} {hint:?}");
                    assert_eq!(
                        request(&policy, step, hint, host, None).unwrap(),
                        None,
                        "{host} {hint:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn review_find_cross_uses_cross_find_table_at_review_find_tier() {
        let policy = ModelPolicy::from_config(&toml(
            "[models.cross_find]\nmodel = \"openai/gpt-x\"\neffort = \"high\"\n\
             [models.steps]\nreview-find = \"large\"\n",
        ));
        for host in Host::ALL {
            let r = request(&policy, DispatchStep::ReviewFindCross, None, host, None)
                .unwrap()
                .unwrap();
            assert_eq!(r.tier, ModelTier::Large, "{host}");
            assert_eq!(
                (r.profile.model.as_str(), r.profile.effort),
                ("openai/gpt-x", Effort::High),
                "{host}"
            );
        }
        for hint in HINTS {
            assert_eq!(
                policy.resolve_tier(DispatchStep::ReviewFindCross, hint),
                policy.resolve_tier(DispatchStep::ReviewFind, hint),
                "{hint:?}"
            );
        }
        // With no effort, the effort is the tier profile's.
        let no_effort = ModelPolicy::from_config(&toml(
            "[models.cross_find]\nmodel = \"openai/gpt-x\"\n\
             [models.steps]\nreview-find = \"large\"\n",
        ));
        for host in Host::ALL {
            let p = no_effort
                .resolve(DispatchStep::ReviewFindCross, None, host)
                .unwrap();
            assert_eq!(p.model, "openai/gpt-x");
            assert_eq!(p.effort, no_effort.profile(host, ModelTier::Large).effort);
        }
        // Default config: the cross step's tier follows review-find's,
        // floored by the review floor.
        let policy = default_policy();
        for hint in HINTS {
            assert_eq!(
                policy.resolve_tier(DispatchStep::ReviewFindCross, hint),
                policy.resolve_tier(DispatchStep::ReviewFind, hint),
                "{hint:?}"
            );
        }
    }

    #[test]
    fn review_find_cross_preset_override_supplies_model_and_beats_table() {
        let preset_only = with_preset(
            ModelsConfig::default(),
            "p",
            claude_preset(PresetHostConfig {
                tiers: None,
                steps: Some(StepProfilesConfig {
                    review_find_cross: pc(Some("gw/cross"), None),
                    ..Default::default()
                }),
            }),
        );
        let policy = ModelPolicy::for_preset(&preset_only, Some("p")).unwrap();
        let p = policy
            .resolve(DispatchStep::ReviewFindCross, None, Host::Claude)
            .unwrap();
        assert_eq!(
            (p.model.as_str(), p.effort),
            (
                "gw/cross",
                policy.profile(Host::Claude, ModelTier::Medium).effort
            )
        );
        // The claude-only override leaves codex unset.
        assert_eq!(
            policy.resolve(DispatchStep::ReviewFindCross, None, Host::Codex),
            None
        );

        // With both, the preset's fields win field by field.
        let mut both = ModelsConfig {
            cross_find: pc(Some("table-model"), Some(Effort::High)),
            ..Default::default()
        };
        both.presets.insert(
            "p".to_string(),
            claude_preset(PresetHostConfig {
                tiers: None,
                steps: Some(StepProfilesConfig {
                    review_find_cross: pc(Some("preset-model"), None),
                    ..Default::default()
                }),
            }),
        );
        both.presets.insert(
            "e".to_string(),
            claude_preset(PresetHostConfig {
                tiers: None,
                steps: Some(StepProfilesConfig {
                    review_find_cross: pc(None, Some(Effort::Low)),
                    ..Default::default()
                }),
            }),
        );
        let cfg = models(both);
        let policy = ModelPolicy::for_preset(&cfg, Some("p")).unwrap();
        let p = policy
            .resolve(DispatchStep::ReviewFindCross, None, Host::Claude)
            .unwrap();
        assert_eq!((p.model.as_str(), p.effort), ("preset-model", Effort::High));
        let policy = ModelPolicy::for_preset(&cfg, Some("e")).unwrap();
        let p = policy
            .resolve(DispatchStep::ReviewFindCross, None, Host::Claude)
            .unwrap();
        assert_eq!((p.model.as_str(), p.effort), ("table-model", Effort::Low));

        // An effort-only preset override with no model leaves it unset.
        let effort_only = with_preset(
            ModelsConfig::default(),
            "p",
            claude_preset(PresetHostConfig {
                tiers: None,
                steps: Some(StepProfilesConfig {
                    review_find_cross: pc(None, Some(Effort::High)),
                    ..Default::default()
                }),
            }),
        );
        let policy = ModelPolicy::for_preset(&effort_only, Some("p")).unwrap();
        for host in Host::ALL {
            assert_eq!(
                policy.resolve(DispatchStep::ReviewFindCross, None, host),
                None
            );
        }
    }

    #[test]
    fn provider_longest_prefix_wins_and_unmapped_is_full_id() {
        let policy = ModelPolicy::from_config(&toml(
            "[models.providers]\n\"openai/\" = \"openai\"\n\"openai/o\" = \"openai-o\"\n\
             \"claude-\" = \"anthropic\"\n",
        ));
        assert_eq!(policy.provider("openai/gpt-x"), "openai");
        assert_eq!(policy.provider("openai/o3"), "openai-o");
        assert_eq!(policy.provider("claude-opus"), "anthropic");
        assert_eq!(policy.provider("opus"), "opus");
        assert_eq!(default_policy().provider("opus"), "opus");
        assert_eq!(default_policy().provider("openai/gpt-x"), "openai/gpt-x");
    }

    #[test]
    fn resolve_request_carries_provider() {
        let policy = ModelPolicy::from_config(&toml(
            "[models.providers]\n\"op\" = \"anthropic\"\n\"gpt-6-a\" = \"openai\"\n",
        ));
        for step in TABLE_STEPS {
            for host in Host::ALL {
                for hint in HINTS {
                    let r = request(&policy, step, hint, host, None).unwrap().unwrap();
                    assert_eq!(r.provider, policy.provider(&r.profile.model), "{step}");
                }
            }
        }
        let r = request(&policy, DispatchStep::Implement, None, Host::Claude, None)
            .unwrap()
            .unwrap();
        assert_eq!(r.provider, "anthropic");
        let r = request(
            &default_policy(),
            DispatchStep::Plan,
            None,
            Host::Codex,
            None,
        )
        .unwrap()
        .unwrap();
        assert_eq!(r.provider, r.profile.model);
    }

    #[test]
    fn refuter_clamp_never_below_implementer_tier() {
        for cfg in [
            ModelsConfig::default(),
            toml("[models.steps]\nreview-verify = \"small\"\n"),
            toml("[models]\nreview_floor = \"small\"\n[models.steps]\nreview-verify = \"small\"\n"),
        ] {
            let policy = ModelPolicy::from_config(&cfg);
            for item in ALL_TIERS {
                let implementer = policy.resolve_tier(DispatchStep::Implement, Some(item));
                for host in Host::ALL {
                    let r = refuter(&policy, host, item);
                    assert!(r.tier >= implementer, "{item} {host}: {r:?}");
                    assert_eq!(
                        Some(&r.profile),
                        policy.resolve(DispatchStep::ReviewVerify, Some(r.tier), host),
                        "{item} {host}"
                    );
                }
            }
        }
    }

    #[test]
    fn refuter_clamp_raises_a_small_pin_to_the_item_tier() {
        let policy = ModelPolicy::from_config(&toml(
            "[models]\nreview_floor = \"small\"\n[models.steps]\nreview-verify = \"small\"\n",
        ));
        // The pin takes effect without an item tier.
        let unclamped = request(
            &policy,
            DispatchStep::ReviewVerify,
            None,
            Host::Claude,
            None,
        )
        .unwrap()
        .unwrap();
        assert_eq!(unclamped.tier, ModelTier::Small);
        for (item, want) in [
            (ModelTier::Small, ModelTier::Small),
            (ModelTier::Large, ModelTier::Large),
            (ModelTier::Frontier, ModelTier::Frontier),
        ] {
            assert_eq!(refuter(&policy, Host::Claude, item).tier, want, "{item}");
        }
        let frontier = refuter(&policy, Host::Claude, ModelTier::Frontier);
        assert_eq!(
            (frontier.profile.model.as_str(), frontier.profile.effort),
            ("opus", Effort::Xhigh)
        );
        // A configured refuter tier above the item's is kept.
        let default = default_policy();
        assert_eq!(
            refuter(&default, Host::Claude, ModelTier::Small).tier,
            ModelTier::Large
        );
    }

    #[test]
    fn refuter_clamp_applies_preset_role_override_after_the_clamp() {
        let policy = ModelPolicy::for_preset(&ModelsConfig::default(), Some("fable")).unwrap();
        let r = refuter(&policy, Host::Claude, ModelTier::Frontier);
        assert_eq!(r.tier, ModelTier::Frontier);
        assert_eq!(
            (r.profile.model.as_str(), r.profile.effort),
            ("fable", Effort::Xhigh)
        );
        assert_eq!(r.provider, "fable");
    }

    #[test]
    fn reachable_profiles_climb_to_the_cap_and_stop() {
        let opus_efforts = |policy: &ModelPolicy| -> Vec<Effort> {
            let mut efforts: Vec<Effort> = policy
                .reachable_profiles(Host::Claude)
                .into_iter()
                .filter(|p| p.model == "opus")
                .map(|p| p.effort)
                .collect();
            efforts.sort();
            efforts
        };
        assert_eq!(
            opus_efforts(&default_policy()),
            vec![Effort::Low, Effort::Medium, Effort::High, Effort::Xhigh]
        );
        let max = ModelPolicy::from_config(&toml("[models.escalation]\ncap = \"max\"\n"));
        assert_eq!(
            opus_efforts(&max),
            vec![
                Effort::Low,
                Effort::Medium,
                Effort::High,
                Effort::Xhigh,
                Effort::Max
            ]
        );
        // Deduplicated.
        let all = default_policy().reachable_profiles(Host::Claude);
        for (i, p) in all.iter().enumerate() {
            assert!(!all[i + 1..].contains(p), "{p:?} listed twice");
        }
    }

    #[test]
    fn item_tier_on_a_non_refuter_step_is_an_error() {
        let policy = default_policy();
        for step in DispatchStep::ALL {
            let result = request(&policy, step, None, Host::Claude, Some(ModelTier::Large));
            if step == DispatchStep::ReviewVerify {
                assert!(matches!(result, Ok(Some(_))), "{result:?}");
                continue;
            }
            match result {
                Err(Error::ItemTierNotApplicable { step: s }) => assert_eq!(s, step.to_string()),
                other => panic!("{step}: expected ItemTierNotApplicable, got {other:?}"),
            }
        }
        assert_eq!(
            Error::ItemTierNotApplicable {
                step: "implement".to_string()
            }
            .to_string(),
            "--item-tier applies only to review-verify, not 'implement'"
        );
    }

    #[test]
    fn show_view_reflects_default_bindings_and_all_ten_steps() {
        let policy = ModelPolicy::from_config(&ModelsConfig::default());
        let view = show_view(
            &policy,
            None,
            available_presets(&ModelsConfig::default()),
            Host::Claude,
        );
        assert_eq!(view.host, "claude");
        assert_eq!(view.preset, None);
        assert_eq!(view.presets, ["fable", "fable-build"]);
        assert_eq!(view.small, "opus");
        assert_eq!(view.medium, "opus");
        assert_eq!(view.large, "opus");
        assert_eq!(view.frontier, "opus");
        assert_eq!(view.profiles.frontier.effort.to_string(), "xhigh");
        assert_eq!(view.review_floor, "medium");
        assert_eq!(view.plan_floor, "medium");
        assert_eq!(view.escalation_cap, "xhigh");
        assert!(view.escalation_enabled);
        assert_eq!(view.steps.len(), 10);
        assert_eq!(view.steps[0].step, "plan");
        assert_eq!(view.steps[0].effort.as_deref(), Some("medium"));
        assert_eq!(view.steps[1].step, "implement");
        assert_eq!(view.steps[2].step, "review-find");
        assert_eq!(view.steps[2].model.as_deref(), Some("opus"));
        assert_eq!(view.steps[2].effort.as_deref(), Some("medium"));
        assert_eq!(view.steps[3].step, "review-verify");
        assert_eq!(view.steps[3].model.as_deref(), Some("opus"));
        assert_eq!(view.steps[3].effort.as_deref(), Some("high"));
        assert_eq!(view.steps[4].step, "mechanical");
        assert_eq!(view.steps[4].model.as_deref(), Some("opus"));
        assert_eq!(view.steps[4].effort.as_deref(), Some("low"));
        assert_eq!(view.steps[5].step, "review-consolidate");
        assert_eq!(view.steps[5].model.as_deref(), Some("opus"));
        assert_eq!(view.steps[5].effort.as_deref(), Some("high"));
        assert_eq!(view.steps[6].step, "plan-revise");
        assert_eq!(view.steps[6].model.as_deref(), Some("opus"));
        assert_eq!(view.steps[6].effort.as_deref(), Some("medium"));
        assert_eq!(view.steps[7].step, "implement-rework");
        assert_eq!(view.steps[7].model.as_deref(), Some("opus"));
        assert_eq!(view.steps[7].effort.as_deref(), Some("medium"));
        assert_eq!(view.steps[8].step, "review-find-cross");
        assert_eq!(view.steps[8].tier, "medium");
        assert_eq!(view.steps[8].model, None);
        assert_eq!(view.steps[8].effort, None);
        assert_eq!(view.steps[8].provider, None);
        assert_eq!(view.steps[9].step, "estimate");
        assert_eq!(view.steps[9].tier, "small");
        assert_eq!(view.steps[9].model.as_deref(), Some("opus"));
        assert_eq!(view.steps[9].effort.as_deref(), Some("low"));
        for s in view.steps.iter().filter(|s| s.step != "review-find-cross") {
            assert_eq!(s.provider.as_deref(), Some("opus"), "{}", s.step);
        }
    }

    #[test]
    fn show_view_codex_host() {
        let policy = ModelPolicy::from_config(&ModelsConfig::default());
        let view = show_view(&policy, None, Vec::new(), Host::Codex);
        assert_eq!(view.host, "codex");
        assert_eq!(view.small, "gpt-6-sol");
        assert_eq!(view.large, "gpt-6-astra");
        assert_eq!(view.steps[3].model.as_deref(), Some("gpt-6-astra"));
        assert_eq!(view.steps[3].effort.as_deref(), Some("medium"));
    }

    #[test]
    fn show_view_steps_carry_preset_role_overrides_but_tiers_do_not() {
        let cfg = ModelsConfig::default();
        let policy = ModelPolicy::for_preset(&cfg, Some("fable-build")).unwrap();
        let selected = SelectedPreset {
            name: "fable-build".to_string(),
            source: PresetSource::Flag,
        };
        let view = show_view(
            &policy,
            Some(&selected),
            available_presets(&cfg),
            Host::Claude,
        );
        assert_eq!(view.preset.as_deref(), Some("fable-build"));
        assert_eq!(view.medium, "opus");
        assert_eq!(view.steps[0].model.as_deref(), Some("fable")); // plan
        assert_eq!(view.steps[1].model.as_deref(), Some("fable")); // implement
        assert_eq!(view.steps[3].model.as_deref(), Some("opus")); // review-verify
    }

    #[test]
    fn dispatch_agent_name_aliases_use_effort_agents() {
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
}
