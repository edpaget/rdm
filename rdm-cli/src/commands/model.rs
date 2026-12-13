//! `rdm model` — thin CLI porcelain over `rdm_ext_models::policy::ModelPolicy`.
use anyhow::{Result, bail};
use rdm_core::model::ModelTier;
use rdm_ext_models::config::ModelsConfig;
use rdm_ext_models::policy::{
    DispatchStep, Escalation, Host, ModelPolicy, PresetRequest, ResolveRequest, SelectedPreset,
    available_presets, resolve_view, select_policy, show_view,
};

use crate::{ModelCommand, OutputFormat};

/// Runs the `rdm model` command family: resolving a dispatch step to a
/// concrete model id (or, with `--format json`, a model + effort profile),
/// or showing the full resolved policy for a host.
///
/// The preset is selected by the models extension's [`select_policy`]: `--preset` /
/// `--no-preset`, else `RDM_MODEL_PRESET`, else the `[models] preset` key.
///
/// # Errors
///
/// Returns an error if the selected preset is unknown (the policy's message,
/// naming the source and the available presets), if `step`, `--tier`,
/// `--item-tier`, or `--host` fail to parse, if an escalation signal is given
/// for a step that does not escalate (`rdm_ext_models::Error`'s
/// `StepDoesNotEscalate`), if `--item-tier` is given for a step other than
/// review-verify (`rdm_ext_models::Error`'s `ItemTierNotApplicable`), or if
/// `--format table` is requested for `model show`
/// (unsupported), or if the resolved policy cannot be serialized as JSON.
pub fn run(command: ModelCommand, models: &ModelsConfig, format: OutputFormat) -> Result<()> {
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
    let (policy, selected) = select_policy(request, models, |k| std::env::var(k).ok())?;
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
            available_presets(models),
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
    // The policy checks (an escalation on a step that does not escalate, an
    // item tier on a step other than review-verify) are the policy's
    // errors, verbatim.
    let view = resolve_view(
        policy,
        selected,
        &ResolveRequest {
            step,
            hint,
            host,
            escalation: args.escalation,
            item_tier,
        },
    )?;
    match format {
        OutputFormat::Json => println!("{}", serde_json::to_string_pretty(&view)?),
        // Preserve the existing bare-model-id output for all non-JSON formats:
        // skills read it verbatim via `model=$(rdm model resolve …)`. An
        // unset step prints nothing on stdout, so that capture is empty.
        OutputFormat::Human | OutputFormat::Markdown | OutputFormat::Table => match &view.model {
            Some(model) => println!("{model}"),
            None => eprintln!(
                "note: {step} is unset — configure a model in [models.cross_find] \
                 or a preset's steps.{step} to turn it on"
            ),
        },
    }
    Ok(())
}

fn run_show(
    policy: &ModelPolicy,
    selected: Option<&SelectedPreset>,
    presets: Vec<String>,
    host: Host,
    format: OutputFormat,
) -> Result<()> {
    let view = show_view(policy, selected, presets, host);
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
