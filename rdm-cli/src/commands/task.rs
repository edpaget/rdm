use anyhow::{Context, Result, bail};
use rdm_core::config::{Config, GlobalConfig};
use rdm_core::display;
use rdm_core::json;
use rdm_core::ops::{BodyUpdate, ReasonUpdate, TagsUpdate, TitleUpdate};

use super::{commit_mutation, map_body_clobber, maybe_print_uncommitted_hint, resolve_body};
use crate::commands;
use crate::paths;
use crate::table;
use crate::{AppStore, OutputFormat, TaskCommand};

pub fn run(
    command: TaskCommand,
    store: &mut AppStore,
    root: &std::path::Path,
    repo_config: &Config,
    raw_repo_config: &Config,
    global_config: &GlobalConfig,
    format: OutputFormat,
) -> Result<()> {
    match command {
        TaskCommand::Create {
            slug,
            title,
            project,
            priority,
            tags,
            body,
            no_edit,
            // Deprecated and ignored: kept so callers that still pass it run.
            no_plan_review: _,
        } => {
            let project = paths::resolve_project(project, repo_config)?;
            let title = title.as_deref().unwrap_or(&slug);
            let body = resolve_body(body, no_edit)?;
            let doc = commit_mutation(store, "failed to create task", |s| {
                rdm_core::ops::task::create_task(
                    s,
                    rdm_core::ops::task::CreateTask {
                        project: &project,
                        slug: &slug,
                        title,
                        priority,
                        tags,
                        body: body.as_deref(),
                    },
                )
            })?;
            match format {
                OutputFormat::Json => {
                    let j = json::task_to_json(&slug, &doc, None);
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&j).context("failed to serialize task")?
                    );
                }
                _ => println!("Created task '{slug}' in project '{project}'"),
            }
        }
        TaskCommand::History { slug, project } => {
            let project = paths::resolve_project(project, repo_config)?;
            let history = rdm_core::ops::history::history::<rdm_core::model::Task>(
                rdm_core::builtin_kinds::builtin(),
                store,
                &project,
                &rdm_core::item_ref::ItemRef::Task { slug: slug.clone() }.doc_ref(),
            )
            .with_context(|| format!("failed to read the history of task '{slug}'"))?;
            if history.is_empty() {
                // No committed revision: either the task is staged-only (an
                // honest empty history) or the slug names no task at all.
                match rdm_core::io::load_task(store, &project, &slug) {
                    Err(e @ rdm_core::error::Error::TaskNotFound(_)) => {
                        anyhow::bail!("{e} — list task slugs with `rdm task list --status all`")
                    }
                    other => {
                        other.context("failed to load task")?;
                    }
                }
            }
            match format {
                OutputFormat::Json => {
                    let entries: Vec<_> = history
                        .iter()
                        .map(rdm_core::json::history_entry_to_json)
                        .collect();
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&entries)
                            .context("failed to serialize task history")?
                    );
                }
                _ => {
                    for entry in &history {
                        let fields = entry
                            .document()
                            .map(|d| (d.frontmatter.status.to_string(), "-".to_string()));
                        println!("{}", commands::history_line(entry, fields));
                    }
                }
            }
        }
        TaskCommand::Show {
            slug,
            project,
            no_body,
            at,
            numbered,
        } => {
            let project = paths::resolve_project(project, repo_config)?;
            let mut doc = match at.as_deref() {
                Some(sha) => rdm_core::io::load_task_at(store, &project, &slug, sha)
                    .with_context(|| format!("failed to load task '{slug}' at revision '{sha}'"))?,
                None => rdm_core::io::load_task(store, &project, &slug)
                    .context("failed to load task")?,
            };
            if numbered {
                print!("{}", display::render_numbered_body(&doc.body));
                return Ok(());
            }
            if no_body {
                doc.body = String::new();
            }
            // Implementation plans implementing this task. Under `--at <sha>`
            // only the *body* is historical — the plan list always reflects
            // current state, matching `Revision:` semantics.
            let plans = rdm_core::io::plans_implementing(
                store,
                &project,
                &rdm_core::item_ref::ItemRef::Task { slug: slug.clone() },
            )
            .context("failed to list plans implementing this task")?;

            let revision = at.as_deref();
            match format {
                OutputFormat::Human => print!(
                    "{}",
                    display::format_task_detail_with_plans(&slug, &doc, revision, &plans)
                ),
                OutputFormat::Markdown => print!(
                    "{}",
                    display::format_task_detail_md_with_plans(&slug, &doc, revision, &plans)
                ),
                OutputFormat::Json => {
                    let j = json::task_to_json(&slug, &doc, revision).with_plans(
                        plans
                            .iter()
                            .map(|(s, d)| json::plan_ref_to_json(s, d))
                            .collect(),
                    );
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&j).context("failed to serialize task")?
                    );
                }
                OutputFormat::Table => bail!(
                    "--format table is not supported for 'task show'; use --format human, --format json, --format markdown, or omit --format"
                ),
            }
            maybe_print_uncommitted_hint(store);
        }
        TaskCommand::Update {
            slug,
            project,
            title,
            status,
            priority,
            tags,
            add_tag,
            remove_tag,
            body,
            clear_body,
            commit,
            reason,
            clear_reason,
            override_gate,
            start_commit,
            source,
            no_edit: _,
        } => {
            // Reject an override on a transition the gate never guards, rather
            // than silently ignoring it.
            if override_gate.is_some() && status != Some(rdm_core::model::TaskStatus::Reviewed) {
                anyhow::bail!(
                    "--override-gate can only be used with --status reviewed — it bypasses the \
                     `reviewed` transition gate, and no other transition is gated"
                );
            }
            let project = paths::resolve_project(project, repo_config)?;
            let title = TitleUpdate::from_args(title);
            // `update` consults the body only when the user is explicit:
            // `--body` sets it, `--clear-body` clears it, otherwise it is left
            // untouched. Unlike `create`, this never reads stdin or opens the
            // editor, so a tags-only/status-only update can't hang on an open
            // pipe or clobber the body from stray stdin bytes. A status-only
            // `task update --status done --no-edit` run as a subprocess with an
            // inherited pipe therefore can't hang.
            let body = BodyUpdate::from_args(body, clear_body)?;
            let tags = TagsUpdate::from_parts(tags, add_tag, remove_tag)?;
            let reason_update = ReasonUpdate::from_args(reason, clear_reason)?;
            let has_reason = !matches!(reason_update, ReasonUpdate::Keep);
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
            let (default_branch, _) = (String::new(), global_config);
            let item = rdm_core::item_ref::ItemRef::Task { slug: slug.clone() };
            // Its error is reported where it always was, after the worktree
            // side and the stamp; until then an unreadable setting observes,
            // as an enabled gate would.
            let gate_enabled =
                rdm_core::config::resolve_reviewed_gate(Some(&project), raw_repo_config, |k| {
                    std::env::var(k).ok()
                });
            let reviewed = status == Some(rdm_core::model::TaskStatus::Reviewed);
            let workspace = crate::workspace::WorkspaceOwner::discover(store, root, Some(&project));
            let worktree = commands::worktree_status(
                store,
                &project,
                &workspace,
                &item,
                &binding,
                &default_branch,
                start_commit,
                reviewed && !matches!(gate_enabled, Ok(false)),
            )?;
            let prepared = commands::prepare_status_write(
                store,
                &project,
                &workspace,
                &rdm_core::ops::status_write::StatusWriteRequest {
                    item: item.clone(),
                    status_given: status.is_some(),
                    needs_review: status == Some(rdm_core::model::TaskStatus::NeedsReview),
                    source: binding,
                    default_branch: &default_branch,
                },
                &worktree,
            )?;
            let review_sha = prepared.review_sha;
            let review_branch = prepared.review_branch;
            let started_head = prepared.started_head;
            let needs_review_warning = prepared.warning;
            let gate_enabled = gate_enabled.map_err(|e| anyhow::anyhow!("{e}"))?;
            let gate_actor = if override_gate.is_some() {
                Some(paths::resolve_review_author(None)?)
            } else {
                None
            };
            // The gate decides before the single write, so a refusal leaves
            // the file untouched and reads as the write's own failure.
            let gate_override = commands::reviewed_gate_update(
                store,
                &project,
                &item,
                reviewed,
                gate_enabled,
                worktree.observed,
                override_gate.as_deref(),
                gate_actor.as_deref(),
            )
            .context("failed to update task")?;
            let doc = commit_mutation(store, "failed to update task", |s| {
                let mut doc = rdm_core::ops::task::update_task_with_gate_override(
                    s,
                    &project,
                    &slug,
                    status,
                    priority,
                    tags,
                    body,
                    commit,
                    review_sha,
                    review_branch,
                    started_head,
                    title,
                    gate_override,
                )?;
                if has_reason {
                    doc = rdm_core::ops::task::set_task_close_reason(
                        s,
                        &project,
                        &slug,
                        reason_update,
                    )?;
                }
                Ok::<_, rdm_core::error::Error>(doc)
            })
            .map_err(map_body_clobber)?;
            println!(
                "Updated task '{slug}' → status: {}, priority: {}",
                doc.frontmatter.status, doc.frontmatter.priority
            );
            if let Some(warning) = needs_review_warning {
                eprintln!("{warning}");
            }
        }
        TaskCommand::Merge {
            survivor,
            from,
            project,
            no_edit: _,
        } => {
            let project = paths::resolve_project(project, repo_config)?;
            let (_survivor_doc, closed) = commit_mutation(store, "failed to merge tasks", |s| {
                rdm_core::ops::task::merge_tasks(s, &project, &survivor, &from)
            })?;
            // Report the count actually folded this call (deduped, minus any
            // already-superseded sources skipped as a no-op), not the raw input.
            let folded = closed.len();
            if folded == 0 {
                println!(
                    "No tasks merged into '{survivor}' — all specified sources were already folded."
                );
            } else {
                println!("Merged {folded} task(s) into '{survivor}'.");
            }
        }
        TaskCommand::List {
            project,
            status,
            active,
            priority,
            tags,
        } => {
            let project = paths::resolve_project(project, repo_config)?;
            let all_tasks =
                rdm_core::ops::task::list_tasks(store, &project).context("failed to list tasks")?;

            let filtered = rdm_core::ops::task::filter_tasks(
                all_tasks,
                &rdm_core::ops::task::TaskFilter {
                    status,
                    priority,
                    tags,
                    active,
                },
            );

            match format {
                OutputFormat::Human => print!("{}", display::format_task_list(&filtered)),
                OutputFormat::Table => print!("{}", table::format_task_table(&filtered)),
                OutputFormat::Markdown => {
                    print!("{}", display::format_task_list_md(&filtered))
                }
                OutputFormat::Json => {
                    let summaries: Vec<_> = filtered
                        .iter()
                        .map(|(slug, doc)| json::task_summary_to_json(slug, doc))
                        .collect();
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&summaries)
                            .context("failed to serialize tasks")?
                    );
                }
            }
            maybe_print_uncommitted_hint(store);
        }
    }
    Ok(())
}
