//! `rdm link check` / `rdm link list` / `rdm link resolve`.
//!
//! Thin dispatch over `rdm_core::ops::links`: parse the `--on`/positional
//! reference the same way `rdm review --on` does (via
//! `ops::reviews::parse_review_target_ref`), call the core op, and format
//! via `rdm_core::display`/`rdm_core::json`. The one piece that lives here
//! rather than in core is `check`'s checkout-aware code-link path
//! verification (behind the `git` feature), mirroring `phase.rs`'s
//! `needs_review_warning` pattern of a feature-gated block calling
//! `rdm_git`/`rdm_git::worktree::discover_project_repo` from the invoking
//! CWD.

use std::process;

use anyhow::{Context, Result};
use rdm_core::config::Config;
use rdm_core::link::Link;
use rdm_core::ops::links::LinkCheckReport;
use rdm_core::{display, json};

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
            rdm_core::ops::reviews::parse_review_target_ref(store, &project, reference)
                .context("failed to resolve --on target")?,
        ),
        None => None,
    };

    let mut report = match &target {
        Some(t) => t
            .document()
            .and_then(|item| rdm_core::ops::links::check_document(store, &project, item))
            .context("failed to check document links")?,
        None => rdm_core::ops::links::check_project(store, &project)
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
/// deliberately leave to the caller, since core has no source-repo checkout
/// to verify a code link's path against (see
/// [`rdm_core::ops::links::LinkCheckReport`]'s doc comment).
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
/// - Inside the *matching* checkout, each code link's path is checked at its
///   pinned revision (falling back to the project's configured default
///   branch, then `"main"`, when the link itself carries no resolved rev —
///   mirroring `resolve_code_link`'s own `web_url` fallback). The read is
///   rooted at the **cwd**, not the checkout's identity root, so a linked
///   worktree reads as itself; every revision involved is a shared ref or
///   SHA, so this is behavior-preserving (pinned by
///   `cli_link.rs::check_from_a_linked_worktree_of_the_configured_source_still_verifies`).
/// - A single failed lookup — a spawn error, or a pinned revision this
///   checkout cannot resolve (e.g. a shallow clone missing the commit) — is
///   treated as inconclusive and fail-open, never a false "missing", and
///   never aborts the rest of the report.
/// - Inside the matching checkout, each commit link (`rdm:src@<sha>`) is
///   checked with [`rdm_git::commit_exists_at`]; a rev that does not resolve
///   (dangling, or absent from a shallow clone — the same observation) is
///   recorded in `report.unresolved_commits`, which is reported but never
///   fails the check. A spawn failure is skipped, fail-open. Outside the
///   matching checkout commit links are not verified; the skipped note
///   above covers them too.
fn verify_paths_at_pinned_rev(store: &AppStore, project: &str, report: &mut LinkCheckReport) {
    #[cfg(feature = "git")]
    {
        use rdm_core::source_select::{
            ConfiguredSource, SourceEnvironment, SourceFallback, SourceSelection,
            SourceUnavailable, select_source,
        };

        let gathered = match crate::source_repo::gather_source_environment(store, project) {
            Ok(gathered) => gathered,
            Err(_) => {
                report.path_verification_skipped =
                    Some("could not determine the current directory".to_string());
                return;
            }
        };
        let cwd = gathered.read_root;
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
        match select_source(&env, SourceFallback::CwdOnly) {
            // The only cell link check verifies in: the cwd checkout is
            // provably the project's configured source.
            SourceSelection::ReadCwdCheckout => {}
            SourceSelection::Unavailable(SourceUnavailable::NoSourceConfigured) => {
                report.path_verification_skipped = Some(
                    "project has no configured source repo — skipping path verification"
                        .to_string(),
                );
                return;
            }
            SourceSelection::Unavailable(SourceUnavailable::CheckoutIsNotConfiguredSource {
                locator,
            }) => {
                report.path_verification_skipped = Some(format!(
                    "cwd is inside a git checkout, but not the project's configured source ({locator}) — skipping path verification"
                ));
                return;
            }
            // `NotInCheckout` and `NoCheckoutAndNoSource` are distinct
            // causes that share one message: there is no checkout to
            // verify against either way. `ReadConfiguredLocal` and
            // `ConfiguredSourceNotLocal` are `ConfiguredLocal`-only
            // outcomes and never reach here.
            SourceSelection::ReadConfiguredLocal | SourceSelection::Unavailable(_) => {
                report.path_verification_skipped =
                    Some("not inside a source-repo checkout".to_string());
                return;
            }
        }
        // `ReadCwdCheckout` is only reachable with a configured source.
        let source = source.expect("a matching checkout implies a configured source");
        let default_rev = source.default_branch.unwrap_or_else(|| "main".to_string());
        for link in report.code_links.clone() {
            let rev = link.rev.clone().unwrap_or_else(|| default_rev.clone());
            // `Ok(None)` (the pinned rev doesn't resolve in this checkout —
            // e.g. a shallow clone) and `Err` (a spawn failure) are both
            // inconclusive: fail open rather than report a false "missing".
            let exists = rdm_git::path_exists_at_rev(&cwd, &rev, &link.path)
                .unwrap_or(Some(true))
                .unwrap_or(true);
            if !exists {
                report
                    .missing_at_rev
                    .push(rdm_core::ops::links::MissingAtRevFinding {
                        document: link.document,
                        byte_range: link.byte_range,
                        path: link.path,
                        rev,
                    });
            }
        }
        for link in report.commit_links.clone() {
            // `Err` (a spawn failure) is inconclusive: skip, fail open.
            if let Ok(false) = rdm_git::commit_exists_at(&cwd, &link.rev) {
                report.unresolved_commits.push(link);
            }
        }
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
    let target = rdm_core::ops::reviews::parse_review_target_ref(store, &project, &on)
        .context("failed to resolve --on target")?;
    let (_doc_ref, body, containing_commit) = target
        .document()
        .and_then(|item| rdm_core::ops::links::load_document_body(store, &project, item))
        .context("failed to load document")?;
    let (links, _diagnostics) = rdm_core::link::extract_links(&body);

    let mut entries = Vec::with_capacity(links.len());
    for (_range, link) in &links {
        let resolved =
            rdm_core::ops::links::resolve_link(store, &project, containing_commit.as_deref(), link)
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
    let link =
        rdm_core::link::parse(&uri).with_context(|| format!("'{uri}' is not a valid rdm: link"))?;
    // A bare CLI-supplied URI has no containing document, so there is no
    // stamped phase/task commit to thread as `containing_commit` — a code
    // link's rev resolves only as far as an explicit `@rev` on the URI
    // itself. A link found inside a real document body (`link list`) can
    // resolve further, via that document's stamped commit.
    let resolved = rdm_core::ops::links::resolve_link(store, &project, None, &link)
        .context("failed to resolve link")?;
    let item_path = item_path_for(store, &project, &link)?;
    let resolved_json = json::resolved_to_json(&resolved, item_path.as_deref());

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

/// For an item link, computes the plan-repo-relative path to the target
/// document — [`rdm_core::link::Resolved::Item`] doesn't carry one (see its
/// doc comment) — via [`rdm_core::ops::links::item_ref_path`], the single
/// authoritative implementation numeric-phase-stem resolution also backs
/// for [`rdm_core::ops::links::resolve_item_link`]'s own existence check.
/// `None` for a code or commit link (neither names a plan-repo document).
fn item_path_for(store: &AppStore, project: &str, link: &Link) -> Result<Option<String>> {
    let target = match link {
        Link::Doc(target) => target,
        Link::Code { .. } | Link::Commit { .. } => return Ok(None),
    };
    let path = rdm_core::ops::links::item_ref_path(store, project, target)
        .context("failed to resolve item link path")?;
    Ok(Some(path.as_str().to_string()))
}
