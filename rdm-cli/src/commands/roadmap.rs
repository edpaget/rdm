use anyhow::{Context, Result, bail};
use rdm_core::config::Config;
use rdm_core::ops::{BodyUpdate, PriorityUpdate, TagsUpdate, TitleUpdate};
use rdm_ext_roadmaps::display;
use rdm_ext_roadmaps::json;

use super::{
    commit_mutation, map_body_clobber, maybe_print_uncommitted_hint, reject_non_human, resolve_body,
};
use crate::paths;
use crate::table;
use crate::{AppStore, OutputFormat, RoadmapCommand};

pub fn run(
    command: RoadmapCommand,
    store: &mut AppStore,
    repo_config: &Config,
    format: OutputFormat,
) -> Result<()> {
    match command {
        RoadmapCommand::Create {
            slug,
            title,
            project,
            priority,
            tags,
            body,
            no_edit,
        } => {
            let project = paths::resolve_project(project, repo_config)?;
            let title = title.as_deref().unwrap_or(&slug);
            let body = resolve_body(body, no_edit)?;
            let doc = commit_mutation(store, "failed to create roadmap", |s| {
                rdm_ext_roadmaps::ops::roadmap::create_roadmap(
                    s,
                    rdm_ext_roadmaps::ops::roadmap::CreateRoadmap {
                        project: &project,
                        slug: &slug,
                        title,
                        body: body.as_deref(),
                        priority,
                        tags,
                    },
                )
            })?;
            match format {
                OutputFormat::Json => {
                    let j = json::roadmap_to_json(&doc, &[], None);
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&j).context("failed to serialize roadmap")?
                    );
                }
                _ => println!("Created roadmap '{slug}' in project '{project}'"),
            }
        }
        RoadmapCommand::Show {
            slug,
            project,
            no_body,
            at,
            numbered,
        } => {
            let project = paths::resolve_project(project, repo_config)?;
            let mut roadmap_doc = match at.as_deref() {
                Some(sha) => rdm_ext_roadmaps::io::load_roadmap_at(store, &project, &slug, sha)
                    .with_context(|| {
                        format!("failed to load roadmap '{slug}' at revision '{sha}'")
                    })?,
                None => rdm_ext_roadmaps::io::load_roadmap(store, &project, &slug)
                    .context("failed to load roadmap")?,
            };
            if numbered {
                print!(
                    "{}",
                    rdm_core::display::render_numbered_body(&roadmap_doc.body)
                );
                return Ok(());
            }
            let phases = rdm_ext_roadmaps::io::list_phases(store, &project, &slug)
                .context("failed to list phases")?;
            if no_body {
                roadmap_doc.body = String::new();
            }
            let revision = at.as_deref();
            match format {
                OutputFormat::Human => {
                    let mut out = display::format_roadmap_summary(&roadmap_doc, &phases, revision);
                    if !phases.is_empty() {
                        let rm = &roadmap_doc.frontmatter;
                        out.push_str(&format!(
                            "\nHint: rdm phase show <stem> --roadmap {} --project {}\n",
                            rm.roadmap, rm.project
                        ));
                    }
                    print!("{out}");
                }
                OutputFormat::Markdown => {
                    let mut out =
                        display::format_roadmap_summary_md(&roadmap_doc, &phases, revision);
                    if !phases.is_empty() {
                        let rm = &roadmap_doc.frontmatter;
                        out.push_str(&format!(
                            "\n> Hint: `rdm phase show <stem> --roadmap {} --project {}`\n",
                            rm.roadmap, rm.project
                        ));
                    }
                    print!("{out}");
                }
                OutputFormat::Json => {
                    let j = json::roadmap_to_json(&roadmap_doc, &phases, revision);
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&j).context("failed to serialize roadmap")?
                    );
                }
                OutputFormat::Table => bail!(
                    "--format table is not supported for 'roadmap show'; use --format human, --format json, --format markdown, or omit --format"
                ),
            }
            maybe_print_uncommitted_hint(store);
        }
        RoadmapCommand::Update {
            slug,
            project,
            title,
            priority,
            clear_priority,
            tags,
            add_tag,
            remove_tag,
            body,
            clear_body,
            no_edit: _,
        } => {
            let project = paths::resolve_project(project, repo_config)?;
            let title = TitleUpdate::from_args(title);
            // `update` consults the body only when the user is explicit:
            // `--body` sets it, `--clear-body` clears it, otherwise it is left
            // untouched. Unlike `create`, this never reads stdin or opens the
            // editor, so a tags-only/status-only update can't hang on an open
            // pipe or clobber the body from stray stdin bytes. (Retires the old
            // `update --tags x < body.md` form; compose `--body` with `--tags`.)
            let body = BodyUpdate::from_args(body, clear_body)?;
            let priority = PriorityUpdate::from_args(priority, clear_priority)?;
            let tags = TagsUpdate::from_parts(tags, add_tag, remove_tag)?;
            commit_mutation(store, "failed to update roadmap", |s| {
                rdm_ext_roadmaps::ops::roadmap::update_roadmap(
                    s, &project, &slug, body, priority, tags, title,
                )
            })
            .map_err(map_body_clobber)?;
            println!("Updated '{slug}'");
        }
        RoadmapCommand::List {
            project,
            archived,
            sort,
            priority,
            tags,
        } => {
            let project = paths::resolve_project(project, repo_config)?;
            if archived && (sort.is_some() || priority.is_some()) {
                bail!("--sort and --priority are not supported with --archived");
            }
            let entries = list_entries(
                store,
                &project,
                &rdm_ext_roadmaps::ops::roadmap::RoadmapQuery {
                    archived,
                    sort,
                    priority,
                    tags,
                },
            )?;
            print_entries(&entries, format)?;
            maybe_print_uncommitted_hint(store);
        }
        RoadmapCommand::Depend { slug, on, project } => {
            let project = paths::resolve_project(project, repo_config)?;
            commit_mutation(store, "failed to add dependency", |s| {
                rdm_ext_roadmaps::ops::roadmap::add_dependency(s, &project, &slug, &on)
            })?;
            println!("Added dependency: {slug} → {on}");
        }
        RoadmapCommand::Undepend { slug, on, project } => {
            let project = paths::resolve_project(project, repo_config)?;
            commit_mutation(store, "failed to remove dependency", |s| {
                rdm_ext_roadmaps::ops::roadmap::remove_dependency(s, &project, &slug, &on)
            })?;
            println!("Removed dependency: {slug} → {on}");
        }
        RoadmapCommand::Deps { project } => {
            reject_non_human(format, "roadmap deps")?;
            let project = paths::resolve_project(project, repo_config)?;
            let graph = rdm_ext_roadmaps::ops::roadmap::dependency_graph(store, &project)
                .context("failed to get dependency graph")?;
            print!("{}", display::format_dependency_graph(&graph));
            maybe_print_uncommitted_hint(store);
        }
        RoadmapCommand::Delete {
            slug,
            project,
            force,
        } => {
            if !force {
                bail!(
                    "deleting a roadmap is irreversible — pass --force to confirm deletion of '{slug}'"
                );
            }
            let project = paths::resolve_project(project, repo_config)?;
            commit_mutation(store, "failed to delete roadmap", |s| {
                rdm_ext_roadmaps::ops::roadmap::delete_roadmap(s, &project, &slug)
            })?;
            println!("Deleted roadmap '{slug}' from project '{project}'");
        }
        RoadmapCommand::Split {
            slug,
            phases,
            into,
            title,
            project,
            depends_on,
        } => {
            let project = paths::resolve_project(project, repo_config)?;
            // Resolve each phase identifier (number or stem)
            let resolved_stems: Vec<String> = phases
                .iter()
                .map(|p| rdm_ext_roadmaps::io::resolve_phase_stem(store, &project, &slug, p))
                .collect::<std::result::Result<Vec<_>, _>>()
                .context("failed to resolve phase identifiers")?;
            let dep = if depends_on {
                Some(slug.as_str())
            } else {
                None
            };
            commit_mutation(store, "failed to split roadmap", |s| {
                rdm_ext_roadmaps::ops::roadmap::split_roadmap(
                    s,
                    &project,
                    &slug,
                    &into,
                    &title,
                    &resolved_stems,
                    dep,
                )
            })?;
            println!(
                "Split {} phase(s) from '{slug}' into new roadmap '{into}'",
                resolved_stems.len()
            );
        }
        RoadmapCommand::Archive {
            slug,
            project,
            force,
        } => {
            let project = paths::resolve_project(project, repo_config)?;
            commit_mutation(store, "failed to archive roadmap", |s| {
                rdm_ext_roadmaps::ops::roadmap::archive_roadmap(
                    crate::extensions::kinds(),
                    s,
                    &project,
                    &slug,
                    force,
                )
            })?;
            println!("Archived roadmap '{slug}' from project '{project}'");
        }
        RoadmapCommand::Unarchive { slug, project } => {
            let project = paths::resolve_project(project, repo_config)?;
            commit_mutation(store, "failed to unarchive roadmap", |s| {
                rdm_ext_roadmaps::ops::roadmap::unarchive_roadmap(
                    crate::extensions::kinds(),
                    s,
                    &project,
                    &slug,
                )
            })?;
            println!("Restored roadmap '{slug}' to project '{project}'");
        }
    }
    Ok(())
}

/// The active roadmaps `project` holds, filtered by `sort`, `priority` and
/// `tags`, each with its phases ([`list_entries`] over active roadmaps).
pub(crate) fn collect_entries(
    store: &AppStore,
    project: &str,
    sort: Option<rdm_ext_roadmaps::ops::roadmap::RoadmapSort>,
    priority: Option<rdm_core::model::Priority>,
    tags: &[String],
) -> Result<Vec<rdm_ext_roadmaps::display::RoadmapWithPhases>> {
    list_entries(
        store,
        project,
        &rdm_ext_roadmaps::ops::roadmap::RoadmapQuery {
            archived: false,
            sort,
            priority,
            tags: tags.to_vec(),
        },
    )
}

/// [`rdm_ext_roadmaps::ops::roadmap::roadmaps_with_phases`], with its failure
/// described by the step it failed at.
fn list_entries(
    store: &AppStore,
    project: &str,
    query: &rdm_ext_roadmaps::ops::roadmap::RoadmapQuery,
) -> Result<Vec<rdm_ext_roadmaps::display::RoadmapWithPhases>> {
    rdm_ext_roadmaps::ops::roadmap::roadmaps_with_phases(store, project, query).map_err(|failure| {
        let context = match (failure.archived, failure.roadmap.as_deref()) {
            (true, None) => "failed to list archived roadmaps".to_string(),
            (true, Some(slug)) => format!("failed to list phases for archived roadmap '{slug}'"),
            (false, None) => "failed to list roadmaps".to_string(),
            (false, Some(slug)) => format!("failed to list phases for roadmap '{slug}'"),
        };
        anyhow::Error::new(*failure.error).context(context)
    })
}

pub(crate) fn print_entries(
    entries: &[rdm_ext_roadmaps::display::RoadmapWithPhases],
    format: OutputFormat,
) -> Result<()> {
    match format {
        OutputFormat::Human => print!("{}", display::format_roadmap_list(entries)),
        OutputFormat::Table => print!("{}", table::format_roadmap_table(entries)),
        OutputFormat::Markdown => print!("{}", display::format_roadmap_list_md(entries)),
        OutputFormat::Json => {
            let summaries: Vec<_> = entries
                .iter()
                .map(|(doc, phases)| json::roadmap_summary_to_json(doc, phases))
                .collect();
            println!(
                "{}",
                serde_json::to_string_pretty(&summaries).context("failed to serialize roadmaps")?
            );
        }
    }
    Ok(())
}
