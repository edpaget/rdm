//! The JSON `rdm model resolve` and `rdm model show` print with
//! `--format json`, and the `model.resolve` and `model.show` operations
//! return.

use serde::Serialize;

use crate::policy::Profile;

/// `rdm model resolve --format json`: one dispatch step resolved to a
/// profile on a host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ResolvedModelJson {
    /// The dispatch step.
    pub step: String,
    /// The host.
    pub host: String,
    /// The active preset's name; always serialized, `null` when none.
    pub preset: Option<String>,
    /// The tier the step resolved to (an unset step still reports the tier
    /// it would run at).
    pub tier: String,
    /// `null` only for an unset review-find-cross.
    pub model: Option<String>,
    /// `null` only for an unset review-find-cross.
    pub effort: Option<String>,
    /// The model's provider label (`[models.providers]`, else the model id);
    /// `null` only for an unset review-find-cross.
    pub provider: Option<String>,
    /// The agent definition a Claude dispatch on this profile goes through
    /// ([`crate::policy::dispatch_agent_name`]): `rdm-effort-<effort>`
    /// for an alias model, else the generated `rdm-m-*` definition. Present
    /// only on the claude host for a resolved step, so the codex JSON is
    /// unchanged.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// The escalation count; present (including 0) only for the escalating
    /// steps, so the other steps' JSON is unchanged.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub escalations: Option<u32>,
}

/// `rdm model show --format json`: the full resolved policy for a host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ModelPolicyJson {
    /// The host.
    pub host: String,
    /// The active preset's name; always serialized, `null` when none.
    pub preset: Option<String>,
    /// Where the active preset was selected (`flag`, `env` or `config`);
    /// present only with a preset.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preset_source: Option<String>,
    /// Every selectable preset name, built-in and configured, sorted.
    pub presets: Vec<String>,
    /// The small tier's model.
    pub small: String,
    /// The medium tier's model.
    pub medium: String,
    /// The large tier's model.
    pub large: String,
    /// The frontier tier's model.
    pub frontier: String,
    /// The review steps' tier floor.
    pub review_floor: String,
    /// The plan step's tier floor.
    pub plan_floor: String,
    /// The configured escalation cap, before any per-host clamp.
    pub escalation_cap: String,
    /// Whether the escalating steps climb the ladder
    /// (`[models.escalation] enabled`, default `true`).
    pub escalation_enabled: bool,
    /// Each tier's profile (the tier layer only).
    pub profiles: ModelProfilesJson,
    /// Each dispatch step, fully resolved.
    pub steps: Vec<ModelStepJson>,
}

/// Each tier's profile in a [`ModelPolicyJson`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ModelProfilesJson {
    /// The small tier's profile.
    pub small: Profile,
    /// The medium tier's profile.
    pub medium: Profile,
    /// The large tier's profile.
    pub large: Profile,
    /// The frontier tier's profile.
    pub frontier: Profile,
}

/// One dispatch step in a [`ModelPolicyJson`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ModelStepJson {
    /// The dispatch step.
    pub step: String,
    /// The tier the step resolves to.
    pub tier: String,
    /// `null` only for an unset review-find-cross.
    pub model: Option<String>,
    /// `null` only for an unset review-find-cross.
    pub effort: Option<String>,
    /// The model's provider label; `null` only for an unset
    /// review-find-cross.
    pub provider: Option<String>,
}
