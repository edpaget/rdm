use anyhow::{Context, Result, bail};
use rdm_core::config::{Config, GlobalConfig};
use rdm_core::ops::{
    BodyUpdate, DifficultyUpdate, ModelTierUpdate, ReasonUpdate, TagsUpdate, TitleUpdate,
};
use rdm_ext_roadmaps::display;
use rdm_ext_roadmaps::json;

use super::{commit_mutation, map_body_clobber, maybe_print_uncommitted_hint, resolve_body};
use crate::commands;
use crate::paths;
use crate::table;
use crate::{AppStore, OutputFormat, PhaseCommand};

/// Builds the prev/next navigation footer for `phase show`.
///
/// A leading blank line is always emitted, followed by `Prev:`/`Next:` lines
/// for whichever neighbors exist. With `markdown` true, the lines use a `> …`
/// backtick blockquote. This CLI vocabulary deliberately lives here rather than
/// in `rdm-core`, so server output does not inherit CLI hints.
fn phase_nav_footer(
    prev: Option<&str>,
    next: Option<&str>,
    roadmap: &str,
    project: &str,
    markdown: bool,
) -> String {
    let mut out = String::from("\n");
    if markdown {
        if let Some(prev) = prev {
            out.push_str(&format!(
                "> Prev: `rdm phase show {prev} --roadmap {roadmap} --project {project}`\n"
            ));
        }
        if let Some(next) = next {
            out.push_str(&format!(
                "> Next: `rdm phase show {next} --roadmap {roadmap} --project {project}`\n"
            ));
        }
    } else {
        if let Some(prev) = prev {
            out.push_str(&format!(
                "Prev: rdm phase show {prev} --roadmap {roadmap} --project {project}\n"
            ));
        }
        if let Some(next) = next {
            out.push_str(&format!(
                "Next: rdm phase show {next} --roadmap {roadmap} --project {project}\n"
            ));
        }
    }
    out
}

pub fn run(
    command: PhaseCommand,
    store: &mut AppStore,
    root: &std::path::Path,
    repo_config: &Config,
    raw_repo_config: &Config,
    global_config: &GlobalConfig,
    format: OutputFormat,
) -> Result<()> {
    match command {
        PhaseCommand::Create {
            slug,
            title,
            roadmap,
            project,
            number,
            tags,
            difficulty,
            model,
            body,
            no_edit,
        } => {
            let project = paths::resolve_project(project, repo_config)?;
            let title = title.as_deref().unwrap_or(&slug);
            let body = resolve_body(body, no_edit)?;
            let difficulty_update = DifficultyUpdate::from_args(difficulty, false)?;
            let model_update = ModelTierUpdate::from_args(model, false)?;
            let doc = commit_mutation(store, "failed to create phase", |s| {
                rdm_ext_roadmaps::ops::phase::create_phase(
                    crate::extensions::kinds(),
                    s,
                    rdm_ext_roadmaps::ops::phase::CreatePhase {
                        project: &project,
                        roadmap: &roadmap,
                        slug: &slug,
                        title,
                        number,
                        body: body.as_deref(),
                        tags,
                        difficulty: difficulty_update,
                        model: model_update,
                    },
                )
            })?;
            let stem = rdm_ext_roadmaps::ops::phase::phase_stem(&slug);
            match format {
                OutputFormat::Json => {
                    let j = json::phase_to_json(&project, &stem, &doc, &roadmap, None, None, None);
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&j).context("failed to serialize phase")?
                    );
                }
                _ => println!("Created phase '{stem}' in roadmap '{roadmap}'"),
            }
        }
        PhaseCommand::List {
            roadmap,
            project,
            active,
        } => {
            let project = paths::resolve_project(project, repo_config)?;
            let phases = rdm_ext_roadmaps::ops::phase::filter_phases(
                rdm_ext_roadmaps::io::list_phases(store, &project, &roadmap)
                    .context("failed to list phases")?,
                &rdm_ext_roadmaps::ops::phase::PhaseFilter { active },
            );
            print_phase_list(&phases, &roadmap, format)?;
            maybe_print_uncommitted_hint(store);
        }
        PhaseCommand::History {
            stem,
            roadmap,
            project,
        } => {
            let project = paths::resolve_project(project, repo_config)?;
            // The history joins an archived roadmap's phases, so a phase
            // number resolves against the archive when the roadmap is no
            // longer live.
            let stem = rdm_ext_roadmaps::ops::phase::resolve_phase_stem_or_archived(
                store, &project, &roadmap, &stem,
            )
            .context("failed to resolve phase")?;
            let history = rdm_core::ops::history::history::<rdm_ext_roadmaps::model::Phase>(
                crate::extensions::kinds(),
                store,
                &project,
                &rdm_core::item_ref::ItemRef::Phase {
                    roadmap: roadmap.clone(),
                    stem: stem.clone(),
                }
                .doc_ref(),
            )
            .with_context(|| format!("failed to read the history of phase '{stem}'"))?;
            match format {
                OutputFormat::Json => {
                    let entries: Vec<_> = history
                        .iter()
                        .map(rdm_core::json::history_entry_to_json)
                        .collect();
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&entries)
                            .context("failed to serialize phase history")?
                    );
                }
                _ => {
                    for entry in &history {
                        let fields = entry.document().map(|d| {
                            (
                                d.frontmatter.status.to_string(),
                                d.frontmatter
                                    .difficulty
                                    .map_or_else(|| "-".to_string(), |x| x.to_string()),
                            )
                        });
                        println!("{}", super::history_line(entry, fields));
                    }
                }
            }
        }
        PhaseCommand::Show {
            stem,
            roadmap,
            project,
            no_body,
            at,
            numbered,
        } => {
            let project = paths::resolve_project(project, repo_config)?;
            let stem = rdm_ext_roadmaps::io::resolve_phase_stem(store, &project, &roadmap, &stem)
                .context("failed to resolve phase")?;
            let mut doc = match at.as_deref() {
                Some(sha) => {
                    rdm_ext_roadmaps::io::load_phase_at(store, &project, &roadmap, &stem, sha)
                        .with_context(|| {
                            format!("failed to load phase '{stem}' at revision '{sha}'")
                        })?
                }
                None => rdm_ext_roadmaps::io::load_phase(store, &project, &roadmap, &stem)
                    .context("failed to load phase")?,
            };
            if numbered {
                print!("{}", rdm_core::display::render_numbered_body(&doc.body));
                return Ok(());
            }
            if no_body {
                doc.body = String::new();
            }

            // Compute prev/next phase stems for navigation
            let phases = rdm_ext_roadmaps::io::list_phases(store, &project, &roadmap)
                .context("failed to list phases")?;
            let (prev_stem, next_stem) = rdm_ext_roadmaps::ops::phase::neighbours(&phases, &stem);

            // Implementation plans implementing this phase. Note that under
            // `--at <sha>` only the *body* is historical — the plan list
            // always reflects current state, matching `Revision:` semantics.
            // Read through `plan.list`, on a host of the built-ins alone, so
            // the command starts no trusted executable.
            let mut host = crate::extensions::builtin_host();
            let plans = rdm_ext_roadmaps::ops::phase::phase_plans(
                &mut commands::hosted(store, &mut host),
                &project,
                &roadmap,
                &stem,
            )
            .context("failed to list plans implementing this phase")?;

            let revision = at.as_deref();
            match format {
                OutputFormat::Human => {
                    let mut out =
                        display::format_phase_detail_with_plans(&stem, &doc, revision, &plans);
                    out.push_str(&phase_nav_footer(
                        prev_stem, next_stem, &roadmap, &project, false,
                    ));
                    print!("{out}");
                }
                OutputFormat::Markdown => {
                    let mut out =
                        display::format_phase_detail_md_with_plans(&stem, &doc, revision, &plans);
                    out.push_str(&phase_nav_footer(
                        prev_stem, next_stem, &roadmap, &project, true,
                    ));
                    print!("{out}");
                }
                OutputFormat::Json => {
                    let j = rdm_ext_roadmaps::ops::phase::phase_detail_json(
                        &project,
                        &stem,
                        &doc,
                        &roadmap,
                        (prev_stem, next_stem),
                        revision,
                        no_body,
                        &plans,
                    )?;
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&j).context("failed to serialize phase")?
                    );
                }
                OutputFormat::Table => bail!(
                    "--format table is not supported for 'phase show'; use --format human, --format json, --format markdown, or omit --format"
                ),
            }
            maybe_print_uncommitted_hint(store);
        }
        PhaseCommand::Update {
            stem,
            expected_estimate_snapshot,
            status,
            title,
            roadmap,
            project,
            tags,
            add_tag,
            remove_tag,
            difficulty,
            clear_difficulty,
            model,
            clear_model,
            body,
            clear_body,
            reason,
            clear_reason,
            commit,
            override_gate,
            start_commit,
            source,
            no_edit: _,
        } => {
            if commit.is_some() && !matches!(status, Some(s) if s.is_terminal()) {
                anyhow::bail!("--commit can only be used with --status done or --status wont-fix");
            }
            // Reject an override on a transition the gate never guards, rather
            // than silently ignoring it — otherwise an operator records a
            // bypass on an item that was never gated.
            if override_gate.is_some()
                && status != Some(rdm_ext_roadmaps::model::PhaseStatus::Reviewed)
            {
                anyhow::bail!(
                    "--override-gate can only be used with --status reviewed — it bypasses the \
                     `reviewed` transition gate, and no other transition is gated"
                );
            }
            let project = paths::resolve_project(project, repo_config)?;
            let stem = rdm_ext_roadmaps::io::resolve_phase_stem(store, &project, &roadmap, &stem)
                .context("failed to resolve phase")?;
            if let Some(snapshot) = expected_estimate_snapshot {
                let difficulty =
                    difficulty.context("conditional estimate requires --difficulty")?;
                let body = BodyUpdate::from_args(body, false)?;
                let doc = commit_mutation(store, "failed to conditionally estimate phase", |s| {
                    rdm_ext_roadmaps::ops::phase::apply_unset_phase_estimate(
                        s, &project, &roadmap, &stem, &snapshot, difficulty, body,
                    )
                })
                .map_err(map_body_clobber)?;
                println!("Updated '{stem}' → {}", doc.frontmatter.status);
                return Ok(());
            }
            // `update` consults the body only when the user is explicit:
            // `--body` sets it, `--clear-body` clears it, otherwise it is left
            // untouched. Unlike `create`, this never reads stdin or opens the
            // editor, so a tags-only/status-only update can't hang on an open
            // pipe or clobber the body from stray stdin bytes. (Retires the old
            // `update --tags x < body.md` form; compose `--body` with `--tags`.)
            let body = BodyUpdate::from_args(body, clear_body)?;
            let tags = TagsUpdate::from_parts(tags, add_tag, remove_tag)?;
            let binding = commands::source_binding(&source);
            let explicit_source = binding.is_explicit();
            if explicit_source && status.is_none() {
                anyhow::bail!("source binding requires an explicit --status");
            }
            #[cfg(feature = "git")]
            let default_branch = rdm_core::config::resolve_default_branch(
                Some(&project),
                raw_repo_config,
                global_config,
                |k| std::env::var(k).ok(),
            )
            .map_err(|e| anyhow::anyhow!("{e}"))?
            .value;
            #[cfg(not(feature = "git"))]
            let default_branch = String::new();
            let item = rdm_core::item_ref::ItemRef::Phase {
                roadmap: roadmap.clone(),
                stem: stem.clone(),
            };
            let reviewed = status == Some(rdm_ext_roadmaps::model::PhaseStatus::Reviewed);
            let recorded_started_head = rdm_ext_roadmaps::ops::phase::recorded_started_head(
                store, &project, &roadmap, &stem,
            );
            let siblings =
                rdm_ext_roadmaps::ops::phase::sibling_stamps(store, &project, &roadmap, &stem);
            let rdm_extkit::status::PreparedWrite {
                prepared,
                gate_enabled,
                observed,
            } = commands::prepare_status_write(
                rdm_extkit::Kit::new("roadmaps"),
                commands::CommandSite::new(store, root, &project, global_config),
                &project,
                &rdm_core::ops::status_write::StatusWriteRequest {
                    item: item.clone(),
                    status_given: status.is_some(),
                    needs_review: status == Some(rdm_ext_roadmaps::model::PhaseStatus::NeedsReview),
                    source: binding,
                    default_branch: &default_branch,
                    siblings,
                },
                recorded_started_head,
                start_commit,
                reviewed,
                rdm_core::config::resolve_reviewed_gate(Some(&project), raw_repo_config, |k| {
                    std::env::var(k).ok()
                }),
            )?;
            let review_sha = prepared.review_sha;
            let review_branch = prepared.review_branch;
            let started_head = prepared.started_head;
            let needs_review_warning = prepared.warning;
            let gate_actor = if override_gate.is_some() {
                Some(paths::resolve_review_author(None)?)
            } else {
                None
            };
            let title_update = TitleUpdate::from_args(title);
            let difficulty_update = DifficultyUpdate::from_args(difficulty, clear_difficulty)?;
            let model_update = ModelTierUpdate::from_args(model, clear_model)?;
            let reason_update = ReasonUpdate::from_args(reason, clear_reason)?;
            let has_reason = !matches!(reason_update, ReasonUpdate::Keep);
            // The gate decides before the single write, so a refusal leaves
            // the file untouched and reads as the write's own failure.
            let gate_override = commands::reviewed_gate_update(
                store,
                global_config,
                &project,
                &item,
                reviewed,
                gate_enabled,
                observed,
                override_gate.as_deref(),
                gate_actor.as_deref(),
            )
            .context("failed to update phase")?;
            let doc = commit_mutation(store, "failed to update phase", |s| {
                let mut doc =
                    rdm_ext_roadmaps::ops::phase::update_phase_with_estimate_and_gate_override(
                        s,
                        &project,
                        &roadmap,
                        &stem,
                        status,
                        tags,
                        body,
                        commit,
                        review_sha,
                        review_branch,
                        started_head,
                        difficulty_update,
                        model_update,
                        title_update,
                        gate_override,
                    )?;
                if has_reason {
                    doc = rdm_ext_roadmaps::ops::phase::set_phase_blocked_reason(
                        s,
                        &project,
                        &roadmap,
                        &stem,
                        reason_update,
                    )?;
                }
                Ok::<_, rdm_ext_roadmaps::Error>(doc)
            })
            .map_err(map_body_clobber)?;
            println!("Updated '{stem}' → {}", doc.frontmatter.status);
            if let Some(warning) = needs_review_warning {
                eprintln!("{warning}");
            }
        }
        PhaseCommand::Remove {
            stem,
            roadmap,
            project,
        } => {
            let project = paths::resolve_project(project, repo_config)?;
            let stem = rdm_ext_roadmaps::io::resolve_phase_stem(store, &project, &roadmap, &stem)
                .context("failed to resolve phase")?;
            commit_mutation(store, "failed to remove phase", |s| {
                rdm_ext_roadmaps::ops::phase::remove_phase(s, &project, &roadmap, &stem)
            })?;
            println!("Removed phase '{stem}' from roadmap '{roadmap}'");
        }
        PhaseCommand::Renumber {
            stem,
            to,
            order,
            roadmap,
            project,
        } => {
            use rdm_ext_roadmaps::ops::reorder::{Renumber, renumber_phases};
            let project = paths::resolve_project(project, repo_config)?;
            // Every identifier names the phase holding it now, before any
            // number changes.
            let resolve = |store: &AppStore, id: &str| {
                rdm_ext_roadmaps::io::resolve_phase_stem(store, &project, &roadmap, id)
                    .context("failed to resolve phase")
            };
            let phases = match (stem, to, order) {
                (Some(stem), Some(to), None) => {
                    let stem = resolve(store, &stem)?;
                    commit_mutation(store, "failed to renumber phases", |s| {
                        renumber_phases(s, &project, &roadmap, Renumber::To { stem: &stem, to })
                    })?
                }
                (None, None, Some(order)) => {
                    let order = order
                        .iter()
                        .map(|id| resolve(store, id))
                        .collect::<Result<Vec<_>>>()?;
                    commit_mutation(store, "failed to renumber phases", |s| {
                        renumber_phases(s, &project, &roadmap, Renumber::Order(&order))
                    })?
                }
                _ => bail!("pass a phase with --to, or --order"),
            };
            print_phase_list(&phases, &roadmap, format)?;
        }
        PhaseCommand::Split {
            stem,
            slug,
            title,
            body,
            source_body,
            before,
            roadmap,
            project,
            no_edit,
        } => {
            let project = paths::resolve_project(project, repo_config)?;
            let source = rdm_ext_roadmaps::io::resolve_phase_stem(store, &project, &roadmap, &stem)
                .context("failed to resolve phase")?;
            let body = resolve_body(body, no_edit)?;
            let source_body = BodyUpdate::from_args(source_body, false)?;
            let doc = commit_mutation(store, "failed to split phase", |s| {
                rdm_ext_roadmaps::ops::reorder::split_phase(
                    crate::extensions::kinds(),
                    s,
                    rdm_ext_roadmaps::ops::reorder::SplitPhase {
                        project: &project,
                        roadmap: &roadmap,
                        source: &source,
                        slug: &slug,
                        title: &title,
                        body: body.as_deref(),
                        source_body,
                        before,
                    },
                )
            })
            .map_err(|err| {
                // `split` has no `--clear-body`, so it names its own remedy.
                if matches!(
                    err.downcast_ref::<rdm_ext_roadmaps::Error>(),
                    Some(rdm_ext_roadmaps::Error::Core(
                        rdm_core::error::Error::BodyClobberRefused
                    ))
                ) {
                    anyhow::anyhow!(
                        "refusing to clear the source phase's existing body; omit \
                         `--source-body` to keep it or pass `--source-body <text>` to replace it"
                    )
                } else {
                    err
                }
            })?;
            let new = rdm_ext_roadmaps::ops::phase::phase_stem(&slug);
            match format {
                OutputFormat::Json => {
                    let j = json::phase_to_json(&project, &new, &doc, &roadmap, None, None, None);
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&j).context("failed to serialize phase")?
                    );
                }
                _ => println!(
                    "Split phase '{source}' in roadmap '{roadmap}': created phase '{new}' at {}",
                    doc.frontmatter.phase
                ),
            }
        }
    }
    Ok(())
}

/// Prints `phases` as `phase list` prints them in `format`.
fn print_phase_list(
    phases: &[(
        String,
        rdm_core::document::Document<rdm_ext_roadmaps::model::Phase>,
    )],
    roadmap: &str,
    format: OutputFormat,
) -> Result<()> {
    match format {
        OutputFormat::Human => print!("{}", display::format_phase_list(phases)),
        OutputFormat::Table => print!("{}", table::format_phase_table(phases)),
        OutputFormat::Markdown => print!("{}", display::format_phase_list_md(phases)),
        OutputFormat::Json => {
            let summaries: Vec<_> = phases
                .iter()
                .map(|(stem, doc)| json::phase_summary_to_json(roadmap, stem, doc))
                .collect();
            println!(
                "{}",
                serde_json::to_string_pretty(&summaries).context("failed to serialize phases")?
            );
        }
    }
    Ok(())
}
