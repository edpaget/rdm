//! `rdm link check` / `rdm link list` / `rdm link resolve`.
//!
//! Thin dispatch over `rdm_core::ops::links`: parse the `--on`/positional
//! reference the same way `rdm review --on` does (via
//! `model::parse_review_target_ref`), call the core op, and format
//! via `rdm_core::display`/`rdm_core::json`. The one piece that lives here
//! rather than in core is the environmental half of `check`'s code-link
//! verification (behind the `git` feature): choosing which source
//! repository to read and building a `GitSourceRepo` on the invoking CWD.
//! The verification itself is `rdm_core::ops::links::verify_source_links`,
//! which reads that repository only through the read-only source port.

use std::process;

use anyhow::{Context, Result};
use rdm_core::config::Config;
use rdm_core::link::Link;
use rdm_core::ops::links::LinkCheckReport;
use rdm_core::{display, json};

use crate::extensions::kinds;
use crate::paths;
use crate::{AppStore, LinkCommand, OutputFormat};

/// Runs `rdm link` subcommands.
///
/// # Errors
///
/// Returns an error if the project or `--on` target cannot be resolved, the
/// underlying check/list/resolve operation fails, or serialization fails.
pub fn run(
    command: LinkCommand,
    store: &mut AppStore,
    repo_config: &Config,
    format: OutputFormat,
) -> Result<()> {
    match command {
        LinkCommand::Check { on, project } => check(store, repo_config, format, on, project),
        LinkCommand::List { on, project } => list(store, repo_config, format, on, project),
        LinkCommand::Resolve { uri, project } => resolve(store, repo_config, format, uri, project),
    }
}

fn check(
    store: &mut AppStore,
    repo_config: &Config,
    format: OutputFormat,
    on: Option<String>,
    project: Option<String>,
) -> Result<()> {
    let project = paths::resolve_project(project, repo_config)?;
    let target = match &on {
        Some(reference) => Some(
            rdm_core::model::parse_review_target_ref(
                crate::extensions::kinds(),
                store,
                &project,
                reference,
            )
            .context("failed to resolve --on target")?,
        ),
        None => None,
    };

    let mut report = match &target {
        Some(t) => t
            .document()
            .and_then(|item| {
                rdm_core::ops::links::check_document(kinds(), store, &project, &item.doc_ref())
            })
            .context("failed to check document links")?,
        None => rdm_core::ops::links::check_project(kinds(), store, &project)
            .context("failed to check project links")?,
    };

    verify_paths_at_pinned_rev(store, &project, &mut report);

    let on_label = target.as_ref().map(rdm_core::model::ReviewTarget::label);
    let report_json = json::link_check_report_to_json(&report, on_label.as_deref());
    // `unresolved_commits` is deliberately absent: an unresolvable commit
    // link is reported but fails open (roadmap Intent decision, 2026-09-25).
    let broken = !report.dangling.is_empty()
        || !report.diagnostics.is_empty()
        || !report.missing_at_rev.is_empty();

    match format {
        OutputFormat::Json => println!(
            "{}",
            serde_json::to_string_pretty(&report_json)
                .context("failed to serialize link check report")?
        ),
        OutputFormat::Human | OutputFormat::Table | OutputFormat::Markdown => {
            print!("{}", display::format_link_check_report(&report_json));
        }
    }

    if broken {
        process::exit(1);
    }
    Ok(())
}

/// Fills in `report.missing_at_rev`/`unresolved_commits`/
/// `path_verification_skipped` — the one
/// enrichment [`rdm_core::ops::links::check_project`]/`check_document`
/// leave to the caller, since only the caller knows which source repository,
/// if any, to verify against (see
/// [`rdm_core::ops::links::LinkCheckReport`]'s doc comment). This function
/// chooses that repository and hands it to
/// [`rdm_core::ops::links::verify_source_links`], which does the verifying.
///
/// Which repository to read is classified by
/// [`rdm_core::source_select::select_source`] under
/// [`SourceFallback::CwdOnly`](rdm_core::source_select::SourceFallback::CwdOnly)
/// — the same seven-environment decision table
/// [`crate::source_repo::discover_source_repo`] consumes, with the one
/// parameter that says link check never verifies against a repository the
/// operator is not standing in. See that table, and `docs/change-reviews.md`
/// § "Source discovery", for the three cells where the two consumers
/// deliberately differ.
///
/// Distinct outcomes, never conflated:
/// - Git not installed, `cwd` not inside any checkout, the project has no
///   `source` configured, or the discovered checkout doesn't match the
///   project's configured `source.repo` (see
///   [`crate::source_repo::repo_matches_source`]) — all
///   fall through to a "skipped" note explaining which of those applies,
///   rather than silently verifying against an unrelated repository. This
///   fail-open skip is deliberate and is *not* shared with change review,
///   which must name a source or refuse.
/// - Inside the *matching* checkout, a [`rdm_git::GitSourceRepo`] rooted at
///   the **cwd** (not the checkout's identity root, so a linked worktree
///   reads as itself; every revision involved is a shared ref or SHA, so
///   this is behavior-preserving — pinned by
///   `cli_link.rs::check_from_a_linked_worktree_of_the_configured_source_still_verifies`)
///   is handed to [`rdm_core::ops::links::verify_source_links`], with the
///   project's configured default branch, else `"main"`, as the revision for
///   a link that carries none — mirroring `resolve_code_link`'s own
///   `web_url` fallback. It checks each code link's path at its revision
///   and each commit link (`rdm:src@<sha>`) for existence; an inconclusive
///   answer (a spawn error, or a revision this checkout cannot resolve) is
///   fail-open, never a false "missing". An unresolved commit is reported
///   but never fails the check. Outside the matching checkout neither is
///   verified; the skipped note above covers both.
fn verify_paths_at_pinned_rev(store: &AppStore, project: &str, report: &mut LinkCheckReport) {
    #[cfg(feature = "git")]
    {
        use rdm_core::source_select::{ConfiguredSource, SourceEnvironment};

        let gathered = match crate::source_repo::gather_source_environment(store, project) {
            Ok(gathered) => gathered,
            Err(_) => {
                report.path_verification_skipped =
                    Some("could not determine the current directory".to_string());
                return;
            }
        };
        let source = gathered.source;
        let env = SourceEnvironment {
            in_checkout: gathered.in_checkout,
            checkout_matches_configured: gathered.checkout_matches_configured,
            // Classified but never acted on under `CwdOnly`: link check
            // already refuses the whole unconfigured arm, so E6a and E6b share
            // one disposition. Threaded for completeness, not for a decision.
            checkout_is_plan_repo: gathered.checkout_is_plan_repo,
            configured: source.as_ref().map(|src| ConfiguredSource {
                locator: src.repo.as_str(),
                is_local_dir: std::path::Path::new(&src.repo).is_dir(),
            }),
        };
        let cwd = rdm_git::GitSourceRepo::new(&gathered.read_root);
        rdm_core::ops::links::verify_links_in_environment(
            report,
            &env,
            Some(&cwd),
            source.as_ref(),
        );
    }
    #[cfg(not(feature = "git"))]
    {
        let _ = (store, project);
        report.path_verification_skipped = Some("built without git support".to_string());
    }
}

fn list(
    store: &mut AppStore,
    repo_config: &Config,
    format: OutputFormat,
    on: String,
    project: Option<String>,
) -> Result<()> {
    let project = paths::resolve_project(project, repo_config)?;
    let target =
        rdm_core::model::parse_review_target_ref(crate::extensions::kinds(), store, &project, &on)
            .context("failed to resolve --on target")?;
    let (_doc_ref, edges, containing_commit) = target
        .document()
        .and_then(|item| {
            rdm_core::ops::links::document_links(kinds(), store, &project, &item.doc_ref())
        })
        .context("failed to load document")?;

    let mut entries = Vec::with_capacity(edges.len());
    for edge in &edges {
        let link = &edge.target;
        let resolved = rdm_core::ops::links::resolve_link(
            kinds(),
            store,
            &project,
            containing_commit.as_deref(),
            link,
        )
        .context("failed to resolve link")?;
        let item_path = item_path_for(store, &project, link)?;
        entries.push((
            link.to_string(),
            json::resolved_to_json(&resolved, item_path.as_deref()),
        ));
    }

    match format {
        OutputFormat::Json => {
            let arr: Vec<_> = entries
                .iter()
                .map(|(uri, resolved)| json::outgoing_link_to_json(uri, resolved.clone()))
                .collect();
            println!(
                "{}",
                serde_json::to_string_pretty(&arr).context("failed to serialize outgoing links")?
            );
        }
        OutputFormat::Human | OutputFormat::Table | OutputFormat::Markdown => {
            print!(
                "{}",
                display::format_outgoing_links(&target.label(), &entries)
            );
        }
    }
    Ok(())
}

fn resolve(
    store: &mut AppStore,
    repo_config: &Config,
    format: OutputFormat,
    uri: String,
    project: Option<String>,
) -> Result<()> {
    let project = paths::resolve_project(project, repo_config)?;
    let link = rdm_core::link::parse_in(kinds(), &uri)
        .with_context(|| format!("'{uri}' is not a valid rdm: link"))?;
    // A bare CLI-supplied URI has no containing document, so there is no
    // stamped phase/task commit to thread as `containing_commit` — a code
    // link's rev resolves only as far as an explicit `@rev` on the URI
    // itself. A link found inside a real document body (`link list`) can
    // resolve further, via that document's stamped commit.
    let resolved = rdm_core::ops::links::resolve_link(kinds(), store, &project, None, &link)
        .context("failed to resolve link")?;
    let item_path = item_path_for(store, &project, &link)?;
    let resolved_json = json::resolved_to_json(&resolved, item_path.as_deref());

    // What a link to a review points at is the review's to say, so a build
    // without reviews resolves one as any other document link.
    #[cfg(all(feature = "git", feature = "ext-links", feature = "ext-reviews"))]
    if let Some((review_id, part)) =
        rdm_ext_links::review_link::named_review(kinds(), store, &project, &link)
            .context("failed to resolve link")?
    {
        let show = review_show(store, &project, &review_id)?;
        let described = rdm_ext_links::review_link::describe(resolved_json, &show, part);
        match format {
            OutputFormat::Json => println!(
                "{}",
                serde_json::to_string_pretty(&described)
                    .context("failed to serialize resolved link")?
            ),
            OutputFormat::Human | OutputFormat::Table | OutputFormat::Markdown => print!(
                "{}",
                rdm_ext_links::review_link::format_review_link(&uri, &described)
            ),
        }
        return Ok(());
    }

    match format {
        OutputFormat::Json => println!(
            "{}",
            serde_json::to_string_pretty(&resolved_json)
                .context("failed to serialize resolved link")?
        ),
        OutputFormat::Human | OutputFormat::Table | OutputFormat::Markdown => {
            print!("{}", display::format_resolved(&uri, &resolved_json));
        }
    }
    Ok(())
}

/// The review `review_id`, as `review show --format json` reports it.
#[cfg(all(feature = "git", feature = "ext-links", feature = "ext-reviews"))]
fn review_show(store: &AppStore, project: &str, review_id: &str) -> Result<serde_json::Value> {
    let doc = rdm_ext_reviews::ops::get_review(store, project, review_id)
        .context("failed to load review")?;
    let reading = resolve_review(store, project, &doc);
    serde_json::to_value(rdm_ext_reviews::json::review_reading_to_json(
        review_id, &doc, reading,
    ))
    .context("failed to serialize review")
}

/// Runs the shared per-review read — resolutions, per-comment notes, the
/// source note, and every comment's target — through
/// [`rdm_ext_reviews::ops::read_review`], against the source repository
/// this process selects for a change review.
///
/// The read **degrades, never fails**: with no source repository
/// reachable every change comment comes back unresolved, still carries a
/// target, and the returned source note says why.
#[cfg(all(feature = "git", feature = "ext-links", feature = "ext-reviews"))]
fn resolve_review(
    store: &AppStore,
    project: &str,
    doc: &rdm_core::document::Document<rdm_ext_reviews::model::Review>,
) -> rdm_ext_reviews::ops::ReviewResolution {
    use rdm_core::model::ReviewTarget;
    use rdm_core::source::MemorySourceRepo;
    use rdm_ext_reviews::ops::read_review;

    let review = &doc.frontmatter;
    // `MemorySourceRepo` only names the type of `None`; it is never built.
    let source: std::result::Result<Option<&MemorySourceRepo>, String> = Ok(None);
    if !matches!(review.target, ReviewTarget::Change { .. }) {
        return read_review(kinds(), store, project, review, source);
    }
    match crate::source_repo::discover_source_repo(store, project) {
        Ok(found) => read_review(kinds(), store, project, review, Ok(Some(&found))),
        Err(e) => read_review(
            kinds(),
            store,
            project,
            review,
            Err::<Option<&MemorySourceRepo>, _>(e.to_string()),
        ),
    }
}

/// For an item link, the plan-repo-relative path to the target document,
/// via [`rdm_core::ops::links::item_path_for`]; `None` for a code or commit
/// link.
fn item_path_for(store: &AppStore, project: &str, link: &Link) -> Result<Option<String>> {
    rdm_core::ops::links::item_path_for(kinds(), store, project, link)
        .context("failed to resolve item link path")
}
