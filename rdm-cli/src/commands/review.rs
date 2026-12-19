use std::path::Path;

use anyhow::{Context, Result, bail};
use rdm_core::config::{Config, GlobalConfig};
use rdm_core::document::Document;
use rdm_core::model::ReviewTarget;
use rdm_core::ops::BodyUpdate;
use rdm_ext_reviews::anchor::QuoteSelector;
use rdm_ext_reviews::model::{Review, ReviewState};
use rdm_ext_reviews::ops::{
    AddComment, AnchorRequest, CreateReview, OnAnchorFailure, ReviewFilter, UpdateComment,
};
use rdm_ext_reviews::pending::{PendingReviewItem, PendingReviewKind};
use rdm_ext_reviews::{display, json};

use super::{commit_mutation, maybe_print_uncommitted_hint, resolve_terminal_body};
use crate::paths;
use crate::table;
use crate::{AppStore, OutputFormat, ReviewCommand};
use rdm_core::item_ref::ItemRef;

/// The pending items in scope of the checkout at `cwd`, through
/// [`rdm_ext_reviews::pending::filter_in_scope`]: identity by branch, else
/// reachability of the stamped SHA from `HEAD`, failing open.
fn filter_in_scope(items: Vec<PendingReviewItem>, cwd: &Path) -> Vec<PendingReviewItem> {
    let current_branch = rdm_git::current_branch_at(cwd).ok().flatten();
    rdm_ext_reviews::pending::filter_in_scope(items, current_branch.as_deref(), &|sha| {
        rdm_git::is_ancestor_of_head_at(cwd, sha).unwrap_or(true)
    })
}

pub fn run(
    command: ReviewCommand,
    store: &mut AppStore,
    root: &Path,
    repo_config: &Config,
    raw_repo_config: &Config,
    global_config: &GlobalConfig,
    format: OutputFormat,
) -> Result<()> {
    match command {
        #[cfg(feature = "ext-worktrees")]
        ReviewCommand::Source {
            on,
            source,
            project,
        } => {
            // The `worktrees` extension's `review.source` operation, over the
            // workspace this invocation selects. Its output is printed as the
            // typed identity, so the keys keep their declared order.
            let project = paths::resolve_project(project, repo_config)?;
            let mut input = serde_json::json!({ "project": project, "on": on });
            let binding = super::source_binding(&source);
            for (key, value) in [
                ("source", binding.path),
                ("base", binding.base),
                ("expected_head", binding.expected_head),
                ("expected_branch", binding.expected_branch),
            ] {
                if let Some(value) = value {
                    input[key] = serde_json::Value::String(value);
                }
            }
            if binding.no_code {
                input["no_code"] = serde_json::Value::Bool(true);
            }
            let mut host = crate::extensions::host(global_config);
            let outcome = super::op::invoke(
                &mut host,
                root,
                "review.source",
                input,
                &rdm_host::CallContext::new(None),
            )?;
            let identity: rdm_ext_worktrees::source::ReviewSource =
                serde_json::from_value(outcome.output)
                    .context("review.source returned an unreadable source identity")?;
            println!("{}", serde_json::to_string_pretty(&identity)?);
        }
        ReviewCommand::Pending { project } => {
            let project = paths::resolve_project(project, repo_config)?;
            let mut host = crate::extensions::host(global_config);
            let items = rdm_ext_reviews::pending::pending_review_items(
                &mut super::hosted(store, &mut host),
                &project,
            )
            .context("failed to list pending-review items")?;

            let cwd = std::env::current_dir().context("failed to read current directory")?;
            let in_scope = filter_in_scope(items, &cwd);

            match format {
                OutputFormat::Json => {
                    let arr: Vec<_> = in_scope
                        .iter()
                        .map(rdm_ext_reviews::pending::pending_item_json)
                        .collect();
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&arr)
                            .context("failed to serialize pending-review items")?
                    );
                }
                _ => {
                    if in_scope.is_empty() {
                        println!("No items pending review.");
                    } else {
                        for item in &in_scope {
                            println!("{} {}  {}", item.kind.as_str(), item.identifier, item.title);
                        }
                    }
                }
            }
        }
        ReviewCommand::Restamp { project } => {
            // Wiring this to run fail-open immediately before every `review
            // pending` call (in the Stop hook / Pi extension) makes the *net*
            // effect equivalent to self-healing scope. It is nonetheless a
            // separate command rather than a side effect of `pending`: keeping
            // the plan-repo mutation isolated behind an explicit verb preserves
            // the architectural rule that `pending` is a pure read (no surprise
            // commits / staged diffs for anyone scripting it).
            let project = paths::resolve_project(project, repo_config)?;
            let mut host = crate::extensions::host(global_config);
            let items = rdm_ext_reviews::pending::pending_review_items(
                &mut super::hosted(store, &mut host),
                &project,
            )
            .context("failed to list pending-review items")?;

            let cwd = std::env::current_dir().context("failed to read current directory")?;
            let in_scope = filter_in_scope(items, &cwd);

            // Resolve the current source-repo HEAD/branch we will stamp toward.
            // If HEAD is unresolvable (no commit, non-repo cwd, git missing),
            // restamp is a no-op — fail open, never error the hook path.
            let sha = rdm_git::head_commit_info_at(&cwd)
                .ok()
                .flatten()
                .map(|c| c.sha);
            let branch = rdm_git::current_branch_at(&cwd).ok().flatten();

            // Each entry records the kind, identifier, and the *effective* branch
            // actually stamped (which may be the item's preserved branch, not the
            // unresolved current one) so the JSON output reports the truth.
            let restamped =
                rdm_ext_reviews::pending::restamps(in_scope, sha.as_deref(), branch.as_deref());
            for item in &restamped {
                let head = sha.as_deref().unwrap_or_default();
                let context = match item.kind {
                    PendingReviewKind::Phase => "failed to restamp phase",
                    PendingReviewKind::Task => "failed to restamp task",
                };
                commit_mutation(store, context, |s| {
                    rdm_ext_reviews::pending::restamp(
                        &mut super::hosted(s, &mut host),
                        &project,
                        item,
                        head,
                    )
                })?;
            }

            match format {
                OutputFormat::Json => {
                    let arr = rdm_ext_reviews::pending::restamps_json(
                        &project,
                        sha.as_deref(),
                        &restamped,
                    );
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&arr)
                            .context("failed to serialize restamped items")?
                    );
                }
                _ => {
                    if restamped.is_empty() {
                        println!("Nothing to restamp.");
                    } else {
                        let sha_display = sha.as_deref().unwrap_or("(unknown)");
                        for item in &restamped {
                            println!(
                                "restamped {} {} -> {}",
                                item.kind.as_str(),
                                item.identifier,
                                sha_display
                            );
                        }
                    }
                }
            }
        }
        ReviewCommand::Blocked { project } => {
            let project = paths::resolve_project(project, repo_config)?;
            let mut host = crate::extensions::host(global_config);
            let items = rdm_ext_reviews::pending::blocked_phases(
                &mut super::hosted(store, &mut host),
                &project,
            )
            .context("failed to list blocked phases")?;

            match format {
                OutputFormat::Json => {
                    let arr: Vec<_> = items
                        .iter()
                        .map(|item| {
                            serde_json::json!({
                                "identifier": item.identifier,
                                "project": item.project,
                                "title": item.title,
                                "reason": item.reason,
                            })
                        })
                        .collect();
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&arr)
                            .context("failed to serialize blocked phases")?
                    );
                }
                _ => {
                    if items.is_empty() {
                        println!("No blocked phases.");
                    } else {
                        for item in &items {
                            let reason = item.reason.as_deref().unwrap_or("(no reason recorded)");
                            println!("phase {}  {}  — {}", item.identifier, item.title, reason);
                        }
                    }
                }
            }
        }
        ReviewCommand::Start {
            on,
            base,
            implements,
            follows,
            author,
            project,
            body,
            no_edit,
        } => {
            let project = paths::resolve_project(project, repo_config)?;
            let author = paths::resolve_review_author(author)?;
            let body = resolve_terminal_body(body, no_edit)?;
            let parsed = rdm_core::model::parse_review_target_ref(
                crate::extensions::kinds(),
                store,
                &project,
                &on,
            )
            .context("failed to resolve review target")?;
            let mut start = rdm_ext_reviews::ops::start_target(
                store,
                &project,
                parsed,
                rdm_ext_reviews::ops::StartRequest {
                    base: base.as_deref(),
                    implements: implements.as_deref(),
                    follows: follows.as_deref(),
                },
                &StartEnv {
                    store,
                    project: &project,
                    raw_repo_config,
                    global_config,
                },
            )?;
            let mut host = crate::extensions::host(global_config);
            rdm_ext_reviews::ops::resolve_implements(
                &mut super::hosted(store, &mut host),
                &project,
                &mut start,
            )?;
            let rdm_ext_reviews::ops::StartTarget {
                target,
                change_branch,
                implements: implements_ref,
                ..
            } = start;
            let doc = commit_mutation(store, "failed to start review", |s| {
                rdm_ext_reviews::ops::create_review(
                    &mut super::hosted(s, &mut host),
                    CreateReview {
                        project: &project,
                        author: &author,
                        target: target.clone(),
                        body: body.as_deref(),
                        implements: implements_ref.clone().map(ReviewTarget::from),
                        change_branch: change_branch.clone(),
                        follows: follows.as_deref(),
                    },
                )
            })?;
            let id = doc.frontmatter.id.clone();
            match format {
                OutputFormat::Json => println!(
                    "{}",
                    serde_json::to_string_pretty(&json::review_to_json(&id, &doc, &[], &[], &[]))
                        .context("failed to serialize review")?
                ),
                _ => println!(
                    "Started review '{id}' on {} (draft)",
                    doc.frontmatter.target.label()
                ),
            }
        }
        ReviewCommand::Comment {
            review_id,
            quote,
            path,
            occurrence,
            near_line,
            line,
            doc,
            anchor_state,
            intended_path,
            document,
            on_anchor_failure,
            body,
            no_edit,
            project,
        } => {
            let project = paths::resolve_project(project, repo_config)?;
            let review_doc = rdm_ext_reviews::ops::get_review(store, &project, &review_id)
                .context("failed to load review")?;
            // Fail early with core's lifecycle error so a submitted review
            // rejects the comment before any quote-derivation work.
            if review_doc.frontmatter.state != ReviewState::Draft {
                return Err(anyhow::Error::new(rdm_ext_reviews::Error::ReviewNotDraft(
                    review_id.clone(),
                )));
            }
            let mut host = crate::extensions::host(global_config);
            let doc_scope = match &doc {
                None => None,
                Some(reference) => match &review_doc.frontmatter.target {
                    ReviewTarget::Item(ItemRef::Roadmap { roadmap }) => Some(
                        rdm_ext_reviews::ops::parse_comment_doc_ref(
                            &mut super::hosted(store, &mut host),
                            &project,
                            roadmap,
                            reference,
                        )
                        .context("failed to resolve --doc")?,
                    ),
                    _ => {
                        return Err(anyhow::Error::new(
                            rdm_ext_reviews::Error::CommentDocNotApplicable,
                        ));
                    }
                },
            };
            // Parsed here so a phase number is stored as its stem; where a
            // document may appear is core's to refuse.
            let document = document
                .as_deref()
                .map(|reference| {
                    rdm_core::model::parse_review_target_ref(
                        crate::extensions::kinds(),
                        store,
                        &project,
                        reference,
                    )
                    .context("failed to resolve --document")
                })
                .transpose()?;
            let Some(body) = rdm_ext_reviews::ops::nonblank(resolve_terminal_body(body, no_edit)?)
            else {
                bail!("comment body must not be empty — pass --body <text>");
            };
            // Only a change review that asks for an anchor reads the source
            // repository; discovery failing is environmental and review-wide,
            // so it stays an error even under the fall-back mode.
            let needs_source = matches!(review_doc.frontmatter.target, ReviewTarget::Change { .. })
                && (quote.is_some() || path.is_some());
            let source = discover_anchor_source(store, &project, needs_source)?;
            let mode = on_anchor_failure.unwrap_or_default();
            // Clap's `conflicts_with` guarantees at most one is set.
            let selector = occurrence
                .map(QuoteSelector::Occurrence)
                .or(near_line.map(QuoteSelector::NearLine));
            let added = commit_mutation(store, "failed to add comment", |s| {
                rdm_ext_reviews::ops::add_comment_with_anchor(
                    &mut super::hosted(s, &mut host),
                    source.as_ref(),
                    AddComment {
                        project: &project,
                        review_id: &review_id,
                        body: &body,
                        doc: doc_scope,
                        anchor: None,
                        anchor_state,
                        intended_path: intended_path.as_deref(),
                        document,
                    },
                    AnchorRequest {
                        quote: quote.as_deref(),
                        path: path.as_deref(),
                        selector,
                        lines: line,
                    },
                    mode,
                )
            })?;
            match mode {
                OnAnchorFailure::Refuse => {
                    println!("Added comment {} to review '{review_id}'", added.comment_id);
                }
                OnAnchorFailure::WholeDocument => {
                    if let Some(refusal) = &added.refusal {
                        eprintln!("warning: anchor refused ({refusal}); stored whole-document");
                    }
                    println!(
                        "{}",
                        serde_json::to_string(&json::comment_added_to_json(
                            &review_id,
                            &added.doc,
                            added.comment_id,
                        ))
                        .context("failed to serialize the added comment")?
                    );
                }
            }
        }
        ReviewCommand::Submit {
            review_id,
            verdict,
            body,
            no_edit,
            project,
        } => {
            let project = paths::resolve_project(project, repo_config)?;
            // A blank --body (empty or whitespace-only) is never persisted
            // as the summary. Against an existing non-empty summary it is
            // refused (the anti-clobber convention); otherwise it is
            // treated as "no summary given". The trim stays confined to
            // this call site (and the comment arm) instead of living in
            // `BodyUpdate::apply`, whose exact-emptiness semantics other
            // entities (task/phase/roadmap update) already depend on.
            let raw_body = resolve_terminal_body(body, no_edit)?;
            let blank_body_given = raw_body.as_deref().is_some_and(|b| b.trim().is_empty());
            if blank_body_given {
                let existing = rdm_ext_reviews::ops::get_review(store, &project, &review_id)
                    .context("failed to load review")?;
                if rdm_ext_reviews::ops::blank_summary_refused(raw_body.as_deref(), &existing.body)
                {
                    bail!(
                        "refusing to replace the review's non-empty summary with a blank --body — pass non-empty text, or omit --body to keep the existing summary"
                    );
                }
            }
            let body = rdm_ext_reviews::ops::nonblank(raw_body);
            let mut host = crate::extensions::host(global_config);
            let doc = commit_mutation(store, "failed to submit review", |s| {
                if let Some(b) = &body {
                    rdm_ext_reviews::ops::set_summary(
                        s,
                        &project,
                        &review_id,
                        BodyUpdate::Set(b.clone()),
                    )?;
                }
                rdm_ext_reviews::ops::submit_review(
                    &mut super::hosted(s, &mut host),
                    &project,
                    &review_id,
                    Some(verdict),
                )
            })
            .map_err(|e| map_blank_summary(e, blank_body_given))?;
            println!(
                "Submitted review '{review_id}' with verdict {}",
                doc.frontmatter
                    .verdict
                    .map(|v| v.to_string())
                    .unwrap_or_default()
            );
        }
        ReviewCommand::List {
            on,
            state,
            verdict,
            author,
            mine,
            open_comments,
            project,
        } => {
            let project = paths::resolve_project(project, repo_config)?;
            let author = if mine {
                Some(paths::resolve_review_author(None)?)
            } else {
                author
            };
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
            let filtered = rdm_ext_reviews::ops::query_reviews(
                store,
                &project,
                &ReviewFilter {
                    target,
                    state,
                    verdict,
                    author,
                    open_comments,
                    ..Default::default()
                },
            )
            .context("failed to list reviews")?;
            render_review_list(store, &project, &filtered, format)?;
        }
        ReviewCommand::Requests { project } => {
            let project = paths::resolve_project(project, repo_config)?;
            let filtered = rdm_ext_reviews::ops::change_requests(store, &project)
                .context("failed to list change requests")?;
            render_review_list(store, &project, &filtered, format)?;
        }
        ReviewCommand::Show {
            review_id,
            no_body,
            project,
        } => {
            let project = paths::resolve_project(project, repo_config)?;
            let mut doc = rdm_ext_reviews::ops::get_review(store, &project, &review_id)
                .context("failed to load review")?;
            let reading = resolve_all(store, &project, &doc);
            if no_body {
                doc.body = String::new();
                for comment in &mut doc.frontmatter.comments {
                    comment.body = String::new();
                }
            }
            match format {
                OutputFormat::Human => print!(
                    "{}",
                    display::format_review_detail(
                        &review_id,
                        &doc,
                        &reading.resolutions,
                        &reading.comment_notes,
                        reading.source_note.as_deref()
                    )
                ),
                OutputFormat::Markdown => print!(
                    "{}",
                    display::format_review_detail_md(
                        &review_id,
                        &doc,
                        &reading.resolutions,
                        &reading.comment_notes,
                        reading.source_note.as_deref()
                    )
                ),
                OutputFormat::Json => print_review_json(&review_id, &doc, reading)?,
                OutputFormat::Table => bail!(
                    "--format table is not supported for 'review show'; use --format human, --format json, --format markdown, or omit --format"
                ),
            }
            maybe_print_uncommitted_hint(store);
        }
        ReviewCommand::Update {
            review_id,
            state,
            comment,
            status,
            applied_commit,
            reply,
            no_edit: _,
            project,
        } => {
            if state.is_none() && comment.is_none() {
                bail!(
                    "nothing to update — pass --state <addressed|dismissed> and/or --comment <n> with --status/--applied-commit/--reply"
                );
            }
            if let Some(comment_id) = comment
                && status.is_none()
                && applied_commit.is_none()
                && reply.is_none()
            {
                bail!(
                    "pass at least one of --status, --applied-commit, or --reply with --comment {comment_id}"
                );
            }
            let project = paths::resolve_project(project, repo_config)?;
            // `--applied-commit` is resolved (format + existence, in the
            // repository the review's target kind implies, then in the other
            // one) before the mutation starts, so a SHA that fails validation
            // never reaches `update_comment`. The resolved full SHA is what
            // gets stored — not the operator's literal, possibly-abbreviated,
            // input — together with the repository it resolved in.
            let resolved_applied_commit = match applied_commit.as_deref() {
                Some(sha) => {
                    let review_doc = rdm_ext_reviews::ops::get_review(store, &project, &review_id)
                        .context("failed to load review to resolve --applied-commit")?;
                    Some(super::resolve_applied_commit(
                        store,
                        &project,
                        root,
                        &review_doc.frontmatter.target,
                        sha,
                    )?)
                }
                None => None,
            };
            let mut host = crate::extensions::host(global_config);
            let doc = commit_mutation(store, "failed to update review", |s| {
                if let Some(comment_id) = comment {
                    rdm_ext_reviews::ops::update_comment(
                        &mut super::hosted(s, &mut host),
                        UpdateComment {
                            project: &project,
                            review_id: &review_id,
                            comment_id,
                            status,
                            applied_commit: resolved_applied_commit
                                .as_ref()
                                .map(|(sha, _)| sha.as_str()),
                            applied_commit_repo: resolved_applied_commit
                                .as_ref()
                                .map(|(_, repo)| *repo),
                            reply: reply.as_deref(),
                            ..Default::default()
                        },
                    )?;
                }
                match state {
                    Some(transition) => rdm_ext_reviews::ops::update_review(
                        s,
                        &project,
                        &review_id,
                        transition.into(),
                    ),
                    None => rdm_ext_reviews::ops::get_review(s, &project, &review_id),
                }
            })?;
            match format {
                OutputFormat::Json => {
                    let reading = resolve_all(store, &project, &doc);
                    print_review_json(&review_id, &doc, reading)?;
                }
                _ => println!(
                    "Updated review '{review_id}' → state: {}",
                    doc.frontmatter.state
                ),
            }
        }
        ReviewCommand::Delete {
            review_id,
            force,
            project,
        } => {
            let project = paths::resolve_project(project, repo_config)?;
            commit_mutation(store, "failed to delete review", |s| {
                rdm_ext_reviews::ops::delete_review(s, &project, &review_id, force)
            })
            .map_err(map_delete_not_draft)?;
            println!("Deleted review '{review_id}' from project '{project}'");
        }
    }
    Ok(())
}

/// Builds a review's JSON from its resolution pass: every comment's
/// resolution, note and target, plus the source note. The one shape
/// `review show`, `review update` and `review list` emit, and `link
/// resolve` reads a review link's target from.
pub(super) fn review_json(
    review_id: &str,
    doc: &Document<Review>,
    reading: rdm_ext_reviews::ops::ReviewResolution,
) -> json::ReviewJson {
    json::review_reading_to_json(review_id, doc, reading)
}

/// Prints one review as [`review_json`] builds it.
fn print_review_json(
    review_id: &str,
    doc: &Document<Review>,
    reading: rdm_ext_reviews::ops::ReviewResolution,
) -> Result<()> {
    println!(
        "{}",
        serde_json::to_string_pretty(&review_json(review_id, doc, reading))
            .context("failed to serialize review")?
    );
    Ok(())
}

/// Runs the shared per-review read — resolutions, per-comment notes, the
/// source note, and every comment's target — through
/// [`rdm_ext_reviews::ops::resolve_review`].
///
/// Core owns the whole read, including the dispatch on the review's target
/// kind and the fail-open targets when there is no source. What stays in the
/// CLI is the one thing core cannot do: asking the invoking environment
/// *which* checkout to read, and saying why there is none when discovery
/// fails.
///
/// The read path **degrades, never fails**: with no source repo reachable at
/// all every change comment comes back unresolved with an empty notes slice,
/// still carries a target (its intended file, unverified, or the commit), and
/// the returned source note says why — the same policy `rdm link check`'s
/// `path_verification_skipped` established. (The write path — `review
/// comment --path` — fails loudly instead; a new anchor derived against
/// nothing would be a lie.)
pub(super) fn resolve_all(
    store: &AppStore,
    project: &str,
    doc: &Document<Review>,
) -> rdm_ext_reviews::ops::ReviewResolution {
    use rdm_core::source::MemorySourceRepo;
    use rdm_ext_reviews::ops::read_review;

    let review = &doc.frontmatter;
    // `MemorySourceRepo` only names the type of `None`; it is never built.
    let no_source: std::result::Result<Option<&MemorySourceRepo>, String> = Ok(None);
    if !matches!(review.target, ReviewTarget::Change { .. }) {
        return read_review(
            crate::extensions::kinds(),
            store,
            project,
            review,
            no_source,
        );
    }
    #[cfg(feature = "git")]
    {
        match crate::source_repo::discover_source_repo(store, project) {
            Ok(source) => read_review(
                crate::extensions::kinds(),
                store,
                project,
                review,
                Ok(Some(&source)),
            ),
            Err(e) => read_review(
                crate::extensions::kinds(),
                store,
                project,
                review,
                Err::<Option<&MemorySourceRepo>, _>(e.to_string()),
            ),
        }
    }
    #[cfg(not(feature = "git"))]
    {
        read_review(
            crate::extensions::kinds(),
            store,
            project,
            review,
            Err::<Option<&MemorySourceRepo>, _>(
                "this build has no git support — anchor resolution skipped".to_string(),
            ),
        )
    }
}

/// `review start`'s environment, as [`rdm_ext_reviews::ops::start_target`]
/// asks it: the source checkout this process selects (the cwd's, or the
/// project's configured `source.repo`), the default branch the project's
/// configuration names, and the plan item the cwd's checkout is a worktree
/// for. Every rule about what to do with them lives in core.
struct StartEnv<'a> {
    store: &'a AppStore,
    project: &'a str,
    raw_repo_config: &'a Config,
    global_config: &'a GlobalConfig,
}

impl rdm_ext_reviews::ops::StartEnv for StartEnv<'_> {
    type Error = anyhow::Error;
    #[cfg(feature = "git")]
    type Source = rdm_git::GitSourceRepo;
    #[cfg(not(feature = "git"))]
    type Source = rdm_ext_reviews::change::MemoryChangeSource;

    fn core(&self, err: rdm_ext_reviews::Error) -> anyhow::Error {
        anyhow::Error::new(err)
    }

    fn source(&self) -> Result<Self::Source> {
        #[cfg(feature = "git")]
        {
            crate::source_repo::discover_source_repo(self.store, self.project)
        }
        #[cfg(not(feature = "git"))]
        {
            let _ = (self.store, self.project);
            bail!("this build has no git support — `change/` reviews require the `git` feature");
        }
    }

    fn default_branch(&self) -> Result<String> {
        project_default_branch(self.project, self.raw_repo_config, self.global_config)
    }

    fn checkout_item(&self) -> std::result::Result<Option<ItemRef>, String> {
        #[cfg(feature = "git")]
        {
            let cwd = std::env::current_dir()
                .map_err(|e| format!("failed to read the current directory: {e}"))?;
            crate::workspace::checkout_item(&cwd)
        }
        // Unreached: without git, `source` refuses every `change/` target
        // before a plan is inferred.
        #[cfg(not(feature = "git"))]
        {
            Ok(None)
        }
    }
}

/// Resolves `default_branch` for `project` from the process environment and
/// the raw repo and global configs.
fn project_default_branch(
    project: &str,
    raw_repo_config: &Config,
    global_config: &GlobalConfig,
) -> Result<String> {
    Ok(rdm_core::config::resolve_default_branch(
        Some(project),
        raw_repo_config,
        global_config,
        |k| std::env::var(k).ok(),
    )
    .map_err(|e| anyhow::anyhow!("{e}"))?
    .value)
}

/// The source repository a comment's anchor is derived against, when
/// `needed` (a `change/` review that requests an anchor); `None` otherwise.
///
/// Anchor derivation itself — and the fall-back that maps a refusal to a
/// stored reason — lives in
/// [`rdm_ext_reviews::ops::add_comment_with_anchor`]. The CLI's share is
/// the environmental part: which checkout to read.
#[cfg(feature = "git")]
fn discover_anchor_source(
    store: &AppStore,
    project: &str,
    needed: bool,
) -> Result<Option<rdm_git::GitSourceRepo>> {
    if !needed {
        return Ok(None);
    }
    Ok(Some(crate::source_repo::discover_source_repo(
        store, project,
    )?))
}

/// The no-git counterpart: there is no repository to discover, so a change
/// anchor is refused up front.
#[cfg(not(feature = "git"))]
fn discover_anchor_source(
    _store: &AppStore,
    _project: &str,
    needed: bool,
) -> Result<Option<rdm_core::source::MemorySourceRepo>> {
    if needed {
        bail!("this build has no git support — `change/` reviews require the `git` feature");
    }
    Ok(None)
}

/// Renders a filtered review list in the requested format.
fn render_review_list(
    store: &AppStore,
    project: &str,
    reviews: &[(String, Document<Review>)],
    format: OutputFormat,
) -> Result<()> {
    match format {
        OutputFormat::Json => {
            let arr: Vec<_> = reviews
                .iter()
                .map(|(id, doc)| review_json(id, doc, resolve_all(store, project, doc)))
                .collect();
            println!(
                "{}",
                serde_json::to_string_pretty(&arr).context("failed to serialize reviews")?
            );
        }
        OutputFormat::Table => print!("{}", table::format_review_table(reviews)),
        OutputFormat::Markdown => print!("{}", display::format_review_list_md(reviews)),
        OutputFormat::Human => print!("{}", display::format_review_list(reviews)),
    }
    maybe_print_uncommitted_hint(store);
    Ok(())
}

/// Maps [`rdm_ext_reviews::Error::ReviewEmpty`] into a message that names
/// `--body` when the user *did* pass one but it was whitespace-only (and
/// therefore treated as no summary) — otherwise the core message would
/// gaslight them with "no summary".
fn map_blank_summary(err: anyhow::Error, blank_body_given: bool) -> anyhow::Error {
    if blank_body_given
        && let Some(rdm_ext_reviews::Error::ReviewEmpty(id)) =
            err.downcast_ref::<rdm_ext_reviews::Error>()
    {
        return anyhow::anyhow!(
            "review '{id}' has no comments, and the --body you passed is blank — pass non-empty summary text to --body (or add a comment first)"
        );
    }
    err
}

/// Maps [`rdm_ext_reviews::Error::ReviewNotDraft`] from a delete into a
/// message that names `--force` (the generic draft-state message doesn't).
fn map_delete_not_draft(err: anyhow::Error) -> anyhow::Error {
    if let Some(rdm_ext_reviews::Error::ReviewNotDraft(id)) =
        err.downcast_ref::<rdm_ext_reviews::Error>()
    {
        return anyhow::anyhow!(
            "review '{id}' has been submitted and is part of the record — pass --force to delete it anyway"
        );
    }
    err
}
