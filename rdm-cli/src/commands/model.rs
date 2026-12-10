//! `rdm model` — thin CLI porcelain over `rdm_core::model_policy::ModelPolicy`.
use anyhow::{Result, bail};
use rdm_core::agent_config::dispatch_agent_name;
use rdm_core::config::Config;
use rdm_core::model::ModelTier;
use rdm_core::model_policy::{
    DispatchStep, Escalation, Host, ModelPolicy, PresetRequest, Profile, ResolveRequest,
    SelectedPreset, available_presets, select_preset,
};
use serde::Serialize;

use crate::{ModelCommand, OutputFormat};

/// Every dispatch step, in canonical display order for `rdm model show`.
///
/// `ReviewConsolidate`, then the escalating `PlanRevise` and
/// `ImplementRework`, then the cross-provider `ReviewFindCross`, are appended
/// last so the earlier steps keep their indices.
const ALL_STEPS: [DispatchStep; 9] = [
    DispatchStep::Plan,
    DispatchStep::Implement,
    DispatchStep::ReviewFind,
    DispatchStep::ReviewVerify,
    DispatchStep::Mechanical,
    DispatchStep::ReviewConsolidate,
    DispatchStep::PlanRevise,
    DispatchStep::ImplementRework,
    DispatchStep::ReviewFindCross,
];

/// Runs the `rdm model` command family: resolving a dispatch step to a
/// concrete model id (or, with `--format json`, a model + effort profile),
/// or showing the full resolved policy for a host.
///
/// The preset is selected by core's [`select_preset`]: `--preset` /
/// `--no-preset`, else `RDM_MODEL_PRESET`, else the `[models] preset` key.
///
/// # Errors
///
/// Returns an error if the selected preset is unknown (core's message, naming
/// the source and the available presets), if `step`, `--tier`, `--item-tier`,
/// or `--host` fail to parse, if an escalation signal is given for a step that
/// does not escalate (core's `StepDoesNotEscalate`), if `--item-tier` is given
/// for a step other than review-verify (core's `ItemTierNotApplicable`), or if
/// `--format table` is requested for `model show`
/// (unsupported), or if the resolved policy cannot be serialized as JSON.
pub fn run(command: ModelCommand, repo_config: &Config, format: OutputFormat) -> Result<()> {
    let (preset, no_preset) = match &command {
        ModelCommand::Resolve {
            preset, no_preset, ..
        }
        | ModelCommand::Show {
            preset, no_preset, ..
        } => (preset.as_deref(), *no_preset),
    };
    let request = match (preset, no_preset) {
        (_, true) => PresetRequest::NoPreset,
        (Some(name), false) => PresetRequest::Named(name),
        (None, false) => PresetRequest::Unspecified,
    };
    let selected = select_preset(request, repo_config, |k| std::env::var(k).ok())?;
    let policy = ModelPolicy::for_preset(repo_config, selected.as_ref().map(|s| s.name.as_str()))?;
    match command {
        ModelCommand::Resolve {
            step,
            tier,
            item_tier,
            host,
            prior_escalations,
            blocking_finding,
            verify_failed,
            ..
        } => run_resolve(
            &policy,
            selected.as_ref(),
            ResolveArgs {
                step,
                tier,
                item_tier,
                host,
                escalation: Escalation {
                    prior: prior_escalations,
                    blocking_finding,
                    verify_failed,
                },
            },
            format,
        ),
        ModelCommand::Show { host, .. } => run_show(
            &policy,
            selected.as_ref(),
            available_presets(repo_config),
            parse_host(host)?,
            format,
        ),
    }
}

/// Parses `--host`, defaulting to [`Host::Claude`]; a bad value surfaces the
/// core `ParseError` verbatim.
fn parse_host(host: Option<String>) -> Result<Host> {
    Ok(match host {
        Some(h) => h.parse::<Host>()?,
        None => Host::default(),
    })
}

/// The raw `rdm model resolve` arguments.
struct ResolveArgs {
    step: String,
    tier: Option<String>,
    item_tier: Option<String>,
    host: Option<String>,
    escalation: Escalation,
}

/// Parses an optional tier argument; a bad value surfaces the core
/// `ParseError` verbatim.
fn parse_tier(tier: Option<String>) -> Result<Option<ModelTier>> {
    Ok(match tier {
        Some(t) => Some(t.parse::<ModelTier>()?),
        None => None,
    })
}

/// Note: `step` is parsed before `tier`, `tier` before `item_tier`, and
/// `item_tier` before `host`, so if several are invalid the earliest error is
/// the one surfaced.
fn run_resolve(
    policy: &ModelPolicy,
    selected: Option<&SelectedPreset>,
    args: ResolveArgs,
    format: OutputFormat,
) -> Result<()> {
    let step: DispatchStep = args.step.parse()?; // ParseError -> anyhow, verbatim, no .context
    let hint = parse_tier(args.tier)?;
    let item_tier = parse_tier(args.item_tier)?;
    let host = parse_host(args.host)?;
    // `resolve_request` goes through the fully layered table, not `profile`,
    // so a preset's role overrides apply per step; the policy checks (an
    // escalation on a step that does not escalate, an item tier on a step
    // other than review-verify) are core's errors, verbatim.
    let resolved = policy.resolve_request(&ResolveRequest {
        step,
        hint,
        host,
        escalation: args.escalation,
        item_tier,
    })?;
    match format {
        OutputFormat::Json => {
            let view = ResolvedModelView {
                step: step.to_string(),
                host: host.to_string(),
                preset: selected.map(|s| s.name.clone()),
                // An unset step still reports the tier it would run at.
                tier: resolved.as_ref().map_or_else(
                    || policy.resolve_tier(step, hint).to_string(),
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
            };
            println!("{}", serde_json::to_string_pretty(&view)?);
        }
        // Preserve the existing bare-model-id output for all non-JSON formats:
        // skills read it verbatim via `model=$(rdm model resolve …)`. An
        // unset step prints nothing on stdout, so that capture is empty.
        OutputFormat::Human | OutputFormat::Markdown | OutputFormat::Table => match &resolved {
            Some(r) => println!("{}", r.profile.model),
            None => eprintln!(
                "note: {step} is unset — configure a model in [models.cross_find] \
                 or a preset's steps.{step} to turn it on"
            ),
        },
    }
    Ok(())
}

#[derive(Serialize)]
struct ResolvedModelView {
    step: String,
    host: String,
    /// The active preset's name; always serialized, `null` when none.
    preset: Option<String>,
    tier: String,
    /// `null` only for an unset review-find-cross.
    model: Option<String>,
    /// `null` only for an unset review-find-cross.
    effort: Option<String>,
    /// The model's provider label (`[models.providers]`, else the model id);
    /// `null` only for an unset review-find-cross.
    provider: Option<String>,
    /// The agent definition a Claude dispatch on this profile goes through
    /// ([`dispatch_agent_name`]): `rdm-effort-<effort>` for an alias model,
    /// else the generated `rdm-m-*` definition. Present only on the claude
    /// host for a resolved step, so the codex JSON is unchanged.
    #[serde(skip_serializing_if = "Option::is_none")]
    agent: Option<String>,
    /// The escalation count; present (including 0) only for the escalating
    /// steps, so the other steps' JSON is unchanged.
    #[serde(skip_serializing_if = "Option::is_none")]
    escalations: Option<u32>,
}

#[derive(Serialize)]
struct ModelPolicyView {
    host: String,
    /// The active preset's name; always serialized, `null` when none.
    preset: Option<String>,
    /// Every selectable preset name, built-in and configured, sorted.
    presets: Vec<String>,
    small: String,
    medium: String,
    large: String,
    frontier: String,
    review_floor: String,
    plan_floor: String,
    /// The configured escalation cap, before any per-host clamp.
    escalation_cap: String,
    profiles: ProfilesView,
    steps: Vec<StepView>,
}

#[derive(Serialize)]
struct ProfilesView {
    small: Profile,
    medium: Profile,
    large: Profile,
    frontier: Profile,
}

#[derive(Serialize)]
struct StepView {
    step: String,
    tier: String,
    /// `null` only for an unset review-find-cross.
    model: Option<String>,
    /// `null` only for an unset review-find-cross.
    effort: Option<String>,
    /// The model's provider label; `null` only for an unset
    /// review-find-cross.
    provider: Option<String>,
}

/// Tier lines show the tier layer only ([`ModelPolicy::profile`]); the
/// `steps` entries are fully resolved, so they include a preset's role
/// overrides.
fn build_view(
    policy: &ModelPolicy,
    selected: Option<&SelectedPreset>,
    presets: Vec<String>,
    host: Host,
) -> ModelPolicyView {
    let profile = |tier| policy.profile(host, tier).clone();
    ModelPolicyView {
        host: host.to_string(),
        preset: selected.map(|s| s.name.clone()),
        presets,
        small: profile(ModelTier::Small).model,
        medium: profile(ModelTier::Medium).model,
        large: profile(ModelTier::Large).model,
        frontier: profile(ModelTier::Frontier).model,
        review_floor: policy.review_floor().to_string(),
        plan_floor: policy.plan_floor().to_string(),
        escalation_cap: policy.escalation_cap().to_string(),
        profiles: ProfilesView {
            small: profile(ModelTier::Small),
            medium: profile(ModelTier::Medium),
            large: profile(ModelTier::Large),
            frontier: profile(ModelTier::Frontier),
        },
        steps: ALL_STEPS
            .iter()
            .map(|s| {
                let tier = policy.resolve_tier(*s, None);
                let p = policy.resolve(*s, None, host);
                StepView {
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

fn run_show(
    policy: &ModelPolicy,
    selected: Option<&SelectedPreset>,
    presets: Vec<String>,
    host: Host,
    format: OutputFormat,
) -> Result<()> {
    let view = build_view(policy, selected, presets, host);
    match format {
        // Markdown renders identically to Human — settled precedent (next.rs:38, phase.rs, roadmap.rs).
        OutputFormat::Human | OutputFormat::Markdown => {
            match selected {
                Some(s) => println!("preset: {} (from {})", s.name, s.source.label()),
                None => println!("preset: none"),
            }
            println!("presets: {}", view.presets.join(", "));
            println!("host: {}", view.host);
            let p = &view.profiles;
            for (name, profile) in [
                ("small", &p.small),
                ("medium", &p.medium),
                ("large", &p.large),
                ("frontier", &p.frontier),
            ] {
                println!("{name}: {} @ {}", profile.model, profile.effort);
            }
            println!("review_floor: {}", view.review_floor);
            println!("plan_floor: {}", view.plan_floor);
            println!("escalation_cap: {}", view.escalation_cap);
            println!();
            for s in &view.steps {
                match (&s.model, &s.effort) {
                    (Some(model), Some(effort)) => println!("{}: {model} @ {effort}", s.step),
                    _ => println!("{}: unset", s.step),
                }
            }
        }
        OutputFormat::Json => println!("{}", serde_json::to_string_pretty(&view)?),
        OutputFormat::Table => bail!(
            "--format table is not supported for 'model show'; use --format human, --format json, --format markdown, or omit --format"
        ),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_view_reflects_default_bindings_and_all_nine_steps() {
        let policy = ModelPolicy::from_config(&Config::default());
        let view = build_view(
            &policy,
            None,
            available_presets(&Config::default()),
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
        assert_eq!(view.steps.len(), 9);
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
        for s in &view.steps[..8] {
            assert_eq!(s.provider.as_deref(), Some("opus"), "{}", s.step);
        }
    }

    #[test]
    fn build_view_codex_host() {
        let policy = ModelPolicy::from_config(&Config::default());
        let view = build_view(&policy, None, Vec::new(), Host::Codex);
        assert_eq!(view.host, "codex");
        assert_eq!(view.small, "gpt-6-sol");
        assert_eq!(view.large, "gpt-6-astra");
        assert_eq!(view.steps[3].model.as_deref(), Some("gpt-6-astra"));
        assert_eq!(view.steps[3].effort.as_deref(), Some("medium"));
    }

    #[test]
    fn build_view_steps_carry_preset_role_overrides_but_tiers_do_not() {
        let cfg = Config::default();
        let policy = ModelPolicy::for_preset(&cfg, Some("fable-build")).unwrap();
        let selected = SelectedPreset {
            name: "fable-build".to_string(),
            source: rdm_core::model_policy::PresetSource::Flag,
        };
        let view = build_view(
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
}
