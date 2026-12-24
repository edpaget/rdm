//! Fuzzy search across plan repo content.
//!
//! Provides a [`search()`] function that finds the documents of every kind a
//! [`KindRegistry`] marks searchable — roadmaps, phases, tasks, reviews, and
//! any other kind registered as searchable — by fuzzy-matching their titles
//! and body content using the `nucleo-matcher` crate.

use nucleo_matcher::pattern::{AtomKind, CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};
use serde::Serialize;

use rdm_core::error::Result;
use rdm_core::item_ref::{ItemKind, ItemRef};
use rdm_core::model::ParseError;
use rdm_core::vocabulary::{PHASE, REVIEW, ROADMAP, TASK};
use rdm_extkit::items::{Calls, PlanItems, ReviewRecord, RoadmapRecord, TaskRecord, is_unoffered};
use rdm_kernel::kind::{Kind, KindRegistry};
use rdm_kernel::query::{self, DocQuery};
use rdm_kernel::store::Store;

/// Parses a comma-separated list of item kinds (e.g. `roadmap,phase,task`).
///
/// Each member is trimmed and parsed with [`ItemKind`]'s `FromStr`; a
/// repeated kind is kept once. An empty string (or one of only commas and
/// whitespace) yields an empty list, which [`SearchFilter::kinds`] reads as
/// "every kind".
///
/// # Errors
///
/// Returns the [`ParseError`] of the first member that is not a kind.
///
/// # Examples
///
/// ```
/// use rdm_core::item_ref::ItemKind;
/// use rdm_ext_search::search::parse_kinds;
///
/// assert_eq!(
///     parse_kinds("roadmap, phase").unwrap(),
///     vec![ItemKind::Roadmap, ItemKind::Phase]
/// );
/// assert!(parse_kinds("phase,bogus").is_err());
/// ```
pub fn parse_kinds(s: &str) -> std::result::Result<Vec<ItemKind>, ParseError> {
    let mut kinds = Vec::new();
    for member in s.split(',').map(str::trim).filter(|m| !m.is_empty()) {
        let kind: ItemKind = member.parse()?;
        if !kinds.contains(&kind) {
            kinds.push(kind);
        }
    }
    Ok(kinds)
}

/// Why a search status filter could not be built for a set of item kinds.
///
/// Returned by [`ItemStatus::parse_for_kinds`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StatusFilterError {
    /// The value is not a status of the requested kinds.
    Invalid(ParseError),
    /// None of the requested kinds carries a status a search can filter on:
    /// the set holds only roadmaps and/or reviews.
    NoStatus {
        /// The requested kinds (roadmaps and/or reviews only).
        kinds: Vec<ItemKind>,
    },
}

impl std::fmt::Display for StatusFilterError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StatusFilterError::Invalid(e) => write!(f, "{e}"),
            StatusFilterError::NoStatus { kinds } => {
                let roadmap = kinds.contains(&ItemKind::Roadmap);
                let review = kinds.contains(&ItemKind::Review);
                match (roadmap, review) {
                    (true, false) => write!(
                        f,
                        "roadmaps do not have a status — remove `status` or change `type`"
                    ),
                    (false, true) => write!(
                        f,
                        "reviews do not have a status a search can filter on — remove `status`, or list the reviews by `state` or `verdict` instead"
                    ),
                    _ => write!(
                        f,
                        "neither roadmaps nor reviews have a status a search can filter on — remove `status`, or add `phase` or `task` to `type`"
                    ),
                }
            }
        }
    }
}

impl std::error::Error for StatusFilterError {}

impl From<ParseError> for StatusFilterError {
    fn from(e: ParseError) -> Self {
        StatusFilterError::Invalid(e)
    }
}

/// A status filter over phases and tasks: the stored status value a hit
/// must carry, and which of the two kinds it applies to.
///
/// The values each kind takes are the ones its declaration lists
/// ([`Kind::status_values`]), so this type names no kind's own status type.
/// A value both kinds declare (`done`, `blocked`, ...) applies to both when
/// the search names neither or both of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemStatus {
    /// The status value, as a document stores it.
    pub value: String,
    /// Whether the filter applies to phases.
    pub phase: bool,
    /// Whether the filter applies to tasks.
    pub task: bool,
}

impl ItemStatus {
    /// Returns `true` if this filter matches a phase whose stored status is
    /// `status`.
    #[must_use]
    pub fn matches_phase(&self, status: &str) -> bool {
        self.phase && self.value == status
    }

    /// Returns `true` if this filter matches a task whose stored status is
    /// `status`.
    #[must_use]
    pub fn matches_task(&self, status: &str) -> bool {
        self.task && self.value == status
    }
}

impl ItemStatus {
    /// Parses a status filter for a search over `kinds` (empty = every
    /// kind), against the status values the phase and task kinds of
    /// `registry` declare.
    ///
    /// - Every kind, or a set holding both phases and tasks: the filter
    ///   applies to each of the two kinds that declares `s`.
    /// - Phases but not tasks: `s` must be a phase status.
    /// - Tasks but not phases: `s` must be a task status.
    /// - Only roadmaps and/or reviews: refused, since neither carries a
    ///   status a search filters on.
    ///
    /// # Errors
    ///
    /// Returns [`StatusFilterError::Invalid`] when `s` is not a status of the
    /// requested kinds, and [`StatusFilterError::NoStatus`] when no requested
    /// kind has a status.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_core::item_ref::ItemKind;
    /// use rdm_ext_search::search::ItemStatus;
    ///
    /// // The tasks and roadmaps extensions declare the task, roadmap and
    /// // phase kinds and their statuses.
    /// let registry = rdm_host::ExtensionHost::builder(rdm_core::vocabulary::base_registry())
    ///     .extension(Box::new(rdm_ext_tasks::TasksExtension::new()))
    ///     .extension(Box::new(rdm_ext_roadmaps::RoadmapsExtension::new()))
    ///     .build()
    ///     .into_kinds();
    /// let status =
    ///     ItemStatus::parse_for_kinds("open", &[ItemKind::Roadmap, ItemKind::Task], &registry)
    ///         .unwrap();
    /// assert_eq!((status.value.as_str(), status.phase, status.task), ("open", false, true));
    /// assert!(ItemStatus::parse_for_kinds("open", &[ItemKind::Roadmap], &registry).is_err());
    /// ```
    pub fn parse_for_kinds(
        s: &str,
        kinds: &[ItemKind],
        registry: &KindRegistry,
    ) -> std::result::Result<Self, StatusFilterError> {
        let (phases, tasks) = if kinds.is_empty() {
            (true, true)
        } else {
            (
                kinds.contains(&ItemKind::Phase),
                kinds.contains(&ItemKind::Task),
            )
        };
        if !phases && !tasks {
            return Err(StatusFilterError::NoStatus {
                kinds: kinds.to_vec(),
            });
        }
        let declares = |kind: &str| {
            registry
                .kind(kind)
                .is_some_and(|kind| kind.stage_of(s).is_some())
        };
        let status = ItemStatus {
            value: s.to_string(),
            phase: phases && declares(PHASE),
            task: tasks && declares(TASK),
        };
        if status.phase || status.task {
            return Ok(status);
        }
        let values = |kind: &str| {
            registry
                .kind(kind)
                .map(|kind| or_list(kind.status_values().iter().map(|status| status.value)))
                .unwrap_or_default()
        };
        let (what, expected) = match (phases, tasks) {
            (true, false) => ("phase status", values(PHASE)),
            (false, true) => ("task status", values(TASK)),
            _ => (
                "status",
                format!(
                    "a phase status ({}) or a task status ({})",
                    values(PHASE),
                    values(TASK)
                ),
            ),
        };
        Err(StatusFilterError::Invalid(ParseError::new(
            what, s, expected,
        )))
    }
}

/// `values` joined as `a, b, or c`.
fn or_list<'a>(values: impl Iterator<Item = &'a str>) -> String {
    let values: Vec<&str> = values.collect();
    match values.as_slice() {
        [] => String::new(),
        [only] => (*only).to_string(),
        [init @ .., last] => format!("{}, or {last}", init.join(", ")),
    }
}

/// Default minimum score ratio — results below this fraction of the top score
/// are dropped.
const DEFAULT_MIN_SCORE_RATIO: f64 = 0.25;

/// Filters to narrow search results.
#[derive(Debug, Clone, Default)]
pub struct SearchFilter {
    /// Restrict results to these item kinds; empty keeps every searchable
    /// kind.
    ///
    /// Applied while results are collected, so a caller's limit counts only
    /// items of these kinds. A non-empty list names only plan kinds, so it
    /// also leaves out every other registered kind.
    pub kinds: Vec<ItemKind>,
    /// Restrict results to a specific project.
    pub project: Option<String>,
    /// Restrict results to items matching a specific status.
    ///
    /// A status filter speaks the phase and task vocabulary, so it leaves
    /// out roadmaps, reviews and every other registered kind.
    pub status: Option<ItemStatus>,
    /// Restrict results to items carrying every listed tag (AND semantics).
    ///
    /// An item with no tags never matches a non-empty tag filter. Tag
    /// comparison is exact and case-sensitive — tags are not part of the
    /// fuzzy score, only a hard pre-filter. `None` and `Some(empty)` apply
    /// no tag constraint.
    pub tags: Option<Vec<String>>,
    /// Minimum score as a fraction of the top result's score (0.0–1.0).
    ///
    /// Results scoring below `top_score * ratio` are dropped. Defaults to
    /// [`DEFAULT_MIN_SCORE_RATIO`] (0.25). Set to `Some(0.0)` to disable.
    pub min_score_ratio: Option<f64>,
}

impl SearchFilter {
    /// Whether this filter keeps items of `kind`.
    fn wants(&self, kind: ItemKind) -> bool {
        self.kinds.is_empty() || self.kinds.contains(&kind)
    }
}

/// A single search result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SearchResult {
    /// The name the matched item's kind is registered under (`roadmap`,
    /// `phase`, `task`, `review`, or any other searchable kind's name).
    pub kind: String,
    /// Identifier for the item: the slug of a task or roadmap,
    /// `roadmap-slug/phase-stem` for a phase, the id of a review, and the
    /// document's id for any other kind.
    pub identifier: String,
    /// The project this item belongs to.
    pub project: String,
    /// The item's title.
    pub title: String,
    /// A short text snippet showing the match context.
    pub snippet: String,
    /// Match score (higher is better).
    pub score: u32,
    /// Tags carried by the matched item, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    /// The item's status: a phase or task hit's, or the value of another
    /// kind's status role; `None` otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    /// The matched roadmap, phase, or task as a structured reference;
    /// `None` for a review hit or a hit of any other kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<ItemRef>,
}

/// Searches the plan repo for items matching `query` with optional filters.
///
/// Searches every kind `kinds` marks searchable (its
/// [`Roles::searchable`](rdm_kernel::kind::Roles::searchable)), project by
/// project, in registration order. Roadmaps, phases, tasks and reviews are
/// read as the host's records: a title and body each, a review's
/// comment bodies with its summary, and the filters described on
/// [`SearchFilter`]. Any other searchable kind is read generically: its
/// title role's value (else its `<kind>/<id>` label), its body and its
/// tags. Such a kind is skipped when [`SearchFilter::kinds`] is non-empty
/// or [`SearchFilter::status`] is set, since both speak the four plan
/// kinds' vocabulary.
///
/// Matching is fuzzy, against titles and body content. Results are sorted
/// by score in descending order (a stable sort, so ties keep the order
/// they were found in), then trimmed by a relevance cutoff: any result
/// whose score falls below [`SearchFilter::min_score_ratio`] × the top
/// result's score is dropped (default 0.25). Set the ratio to `0.0` to
/// disable the cutoff.
///
/// # Errors
///
/// Returns [`rdm_core::error::Error::InvalidStoredChangeRevision`] for malformed resolved change
/// identities (head or present base must be 40 lowercase ASCII hex characters).
///
/// Returns an error if the plan repo cannot be read (e.g., missing projects
/// directory, unreadable files, or invalid frontmatter). A roadmap, phase or
/// task listing that fails is skipped; a review, or a document of any other
/// kind, that cannot be read fails the search. Tasks are read through the
/// host's `task.records`, roadmaps and their phases through its
/// `roadmap.records`, and reviews through its `review.records`, whoever
/// serves them; a host that offers no such operations searches no tasks,
/// no roadmaps and phases, or no reviews. A review listing that fails for
/// any other reason fails the search, as [`crate::Error::Host`].
pub fn search<S: Store + Calls>(
    store: &mut S,
    kinds: &KindRegistry,
    query: &str,
    filter: &SearchFilter,
) -> std::result::Result<Vec<SearchResult>, crate::Error> {
    let projects = rdm_core::ops::project::list_projects(&*store)?;
    let searchable = |name: &str| {
        kinds
            .kinds()
            .any(|kind| kind.name() == name && kind.roles().searchable)
    };
    let mut tasks = TaskRecords::new();
    if filter.wants(ItemKind::Task) && searchable(TASK) {
        for project in in_scope(&projects, filter) {
            // A task listing that fails — the host offers no task
            // operations, or the tasks cannot be read — is skipped.
            let records = PlanItems::new(&mut *store)
                .tasks(project)
                .unwrap_or_default();
            tasks.insert(project.clone(), records);
        }
    }
    let mut roadmaps = RoadmapRecords::new();
    let searches_roadmaps =
        filter.wants(ItemKind::Roadmap) && filter.status.is_none() && searchable(ROADMAP);
    if searches_roadmaps || (filter.wants(ItemKind::Phase) && searchable(PHASE)) {
        for project in in_scope(&projects, filter) {
            // A roadmap listing that fails — the host offers no roadmap
            // operations, or a roadmap cannot be read — is skipped; a
            // roadmap whose phases cannot be read is kept without them.
            let records = PlanItems::new(&mut *store)
                .roadmaps(project, true)
                .unwrap_or_default();
            roadmaps.insert(project.clone(), records);
        }
    }
    let mut reviews = ReviewRecords::new();
    if searches_reviews(filter, filter.tags.as_deref().unwrap_or(&[])) && searchable(REVIEW) {
        for project in in_scope(&projects, filter) {
            // A review that cannot be read fails the search; a host that
            // offers no review operations has no reviews to search.
            let records = match PlanItems::new(&mut *store).reviews(project, true) {
                Ok(records) => records,
                Err(err) if is_unoffered(&err) => Vec::new(),
                Err(err) => return Err(crate::Error::Host(err)),
            };
            reviews.insert(project.clone(), records);
        }
    }
    let items = Records {
        tasks: &tasks,
        roadmaps: &roadmaps,
        reviews: &reviews,
    };
    Ok(search_with(
        &*store, kinds, query, filter, &projects, items,
    )?)
}

/// Whether `filter`, with `required_tags`, searches reviews at all. Reviews
/// carry no tags and their states are not an [`ItemStatus`], so a status
/// or tag filter skips them.
fn searches_reviews(filter: &SearchFilter, required_tags: &[String]) -> bool {
    filter.wants(ItemKind::Review) && filter.status.is_none() && required_tags.is_empty()
}

/// Each project's tasks, as the host's `task.records` answered them.
pub(crate) type TaskRecords = std::collections::HashMap<String, Vec<TaskRecord>>;

/// Each project's roadmaps with their phases, as the host's
/// `roadmap.records` answered them.
pub(crate) type RoadmapRecords = std::collections::HashMap<String, Vec<RoadmapRecord>>;

/// Each project's reviews, with their bodies, as the host's
/// `review.records` answered them.
pub(crate) type ReviewRecords = std::collections::HashMap<String, Vec<ReviewRecord>>;

/// The plan items a search reads through the host, already read.
#[derive(Clone, Copy)]
pub(crate) struct Records<'a> {
    /// Each project's tasks.
    pub(crate) tasks: &'a TaskRecords,
    /// Each project's roadmaps with their phases.
    pub(crate) roadmaps: &'a RoadmapRecords,
    /// Each project's reviews.
    pub(crate) reviews: &'a ReviewRecords,
}

/// The projects `filter` searches, of `projects`.
fn in_scope<'p>(
    projects: &'p [String],
    filter: &'p SearchFilter,
) -> impl Iterator<Item = &'p String> + 'p {
    projects
        .iter()
        .filter(move |project| filter.project.as_ref().is_none_or(|fp| fp == *project))
}

/// [`search`] over `projects`, with each project's tasks, roadmaps and
/// phases already read.
pub(crate) fn search_with(
    store: &impl Store,
    kinds: &KindRegistry,
    query: &str,
    filter: &SearchFilter,
    projects: &[String],
    items: Records<'_>,
) -> Result<Vec<SearchResult>> {
    let mut scorer = Scorer::new(query);
    let mut results = Vec::new();
    let required_tags: &[String] = filter.tags.as_deref().unwrap_or(&[]);

    for project in in_scope(projects, filter) {
        let scope = Scope {
            store,
            project,
            filter,
            required_tags,
        };
        let roadmaps: &[RoadmapRecord] = items.roadmaps.get(project).map_or(&[], Vec::as_slice);
        for kind in kinds.kinds().filter(|kind| kind.roles().searchable) {
            match kind.name() {
                ROADMAP => search_roadmaps(&scope, roadmaps, &mut scorer, &mut results),
                PHASE => search_phases(&scope, roadmaps, &mut scorer, &mut results),
                TASK => search_tasks(
                    &scope,
                    items.tasks.get(project).map_or(&[], Vec::as_slice),
                    &mut scorer,
                    &mut results,
                ),
                REVIEW => search_reviews(
                    &scope,
                    items.reviews.get(project).map_or(&[], Vec::as_slice),
                    &mut scorer,
                    &mut results,
                ),
                _ => search_registered(&scope, kinds, kind, &mut scorer, &mut results)?,
            }
        }
    }

    results.sort_by_key(|result| std::cmp::Reverse(result.score));

    // Drop results below the relevance cutoff.
    let ratio = filter
        .min_score_ratio
        .unwrap_or(DEFAULT_MIN_SCORE_RATIO)
        .clamp(0.0, 1.0);
    if ratio > 0.0
        && let Some(top) = results.first().map(|r| r.score)
    {
        let threshold = (top as f64 * ratio) as u32;
        results.retain(|r| r.score >= threshold);
    }

    Ok(results)
}

/// What one project's search reads, and how it is filtered.
struct Scope<'a, S> {
    store: &'a S,
    project: &'a str,
    filter: &'a SearchFilter,
    required_tags: &'a [String],
}

/// Searches a project's roadmaps, read through the host's
/// `roadmap.records`. Roadmaps have no status, so a status filter skips
/// them.
fn search_roadmaps<S: Store>(
    scope: &Scope<'_, S>,
    roadmaps: &[RoadmapRecord],
    scorer: &mut Scorer,
    results: &mut Vec<SearchResult>,
) {
    let Scope {
        project,
        filter,
        required_tags,
        ..
    } = *scope;
    if !filter.wants(ItemKind::Roadmap) || filter.status.is_some() {
        return;
    }
    for rm in roadmaps {
        if !rdm_kernel::tags::matches_all_tags(rm.tags.as_deref(), required_tags) {
            continue;
        }
        if let Some(result) = scorer.score(
            ROADMAP,
            &rm.slug,
            project,
            &rm.title,
            &rm.body,
            rm.tags.as_deref(),
        ) {
            results.push(result.with_item(
                None,
                ItemRef::Roadmap {
                    roadmap: rm.slug.clone(),
                },
            ));
        }
    }
}

/// Searches the phases of a project's roadmaps, read with them through the
/// host's `roadmap.records`. A roadmap whose phases could not be read is
/// skipped.
fn search_phases<S: Store>(
    scope: &Scope<'_, S>,
    roadmaps: &[RoadmapRecord],
    scorer: &mut Scorer,
    results: &mut Vec<SearchResult>,
) {
    let Scope {
        project,
        filter,
        required_tags,
        ..
    } = *scope;
    if !filter.wants(ItemKind::Phase) {
        return;
    }
    for roadmap in roadmaps {
        let roadmap_slug = &roadmap.slug;
        let Some(phases) = &roadmap.phases else {
            continue;
        };
        for phase in phases {
            if let Some(fs) = &filter.status
                && !fs.matches_phase(&phase.status)
            {
                continue;
            }
            if !rdm_kernel::tags::matches_all_tags(phase.tags.as_deref(), required_tags) {
                continue;
            }
            let identifier = format!("{roadmap_slug}/{}", phase.stem);
            if let Some(result) = scorer.score(
                PHASE,
                &identifier,
                project,
                &phase.title,
                &phase.body,
                phase.tags.as_deref(),
            ) {
                results.push(result.with_item(
                    Some(phase.status.to_string()),
                    ItemRef::Phase {
                        roadmap: roadmap_slug.clone(),
                        stem: phase.stem.clone(),
                    },
                ));
            }
        }
    }
}

/// Searches a project's tasks, read through the host's `task.records`.
fn search_tasks<S: Store>(
    scope: &Scope<'_, S>,
    tasks: &[TaskRecord],
    scorer: &mut Scorer,
    results: &mut Vec<SearchResult>,
) {
    let Scope {
        project,
        filter,
        required_tags,
        ..
    } = *scope;
    if !filter.wants(ItemKind::Task) {
        return;
    }
    for task in tasks {
        if let Some(fs) = &filter.status
            && !fs.matches_task(&task.status)
        {
            continue;
        }
        if !rdm_kernel::tags::matches_all_tags(task.tags.as_deref(), required_tags) {
            continue;
        }
        if let Some(result) = scorer.score(
            TASK,
            &task.slug,
            project,
            &task.title,
            &task.body,
            task.tags.as_deref(),
        ) {
            results.push(result.with_item(
                Some(task.status.to_string()),
                ItemRef::Task {
                    slug: task.slug.clone(),
                },
            ));
        }
    }
}

/// Searches a project's reviews. Their searchable text is the summary body
/// plus every comment body, so a match inside a comment surfaces the
/// review. Reviews carry no tags and their lifecycle states are not part of
/// the phase/task [`ItemStatus`] vocabulary, so both a status filter and a
/// tag filter skip them (mirroring how roadmaps skip status filters);
/// narrow reviews with `rdm review list --state/--verdict` instead.
fn search_reviews<S: Store>(
    scope: &Scope<'_, S>,
    reviews: &[ReviewRecord],
    scorer: &mut Scorer,
    results: &mut Vec<SearchResult>,
) {
    let Scope {
        project,
        filter,
        required_tags,
        ..
    } = *scope;
    if !searches_reviews(filter, required_tags) {
        return;
    }
    for review in reviews {
        let title = format!("review of {}", review.target.label());
        let text: String = std::iter::once(review.body.as_str())
            .chain(review.comments.iter().map(String::as_str))
            .collect::<Vec<_>>()
            .join("\n\n");
        if let Some(result) = scorer.score(REVIEW, &review.id, project, &title, &text, None) {
            results.push(result);
        }
    }
}

/// Searches a project's documents of a searchable kind that has no typed
/// view here, read through the kernel's generic document query.
///
/// The title is the kind's title role's value, else the document's
/// `<kind>/<id>` label; the status is its status role's value. Only the
/// title, the status, the tags and the body are read: no other field and
/// no part body. The kind is skipped under a kind or status filter, whose
/// vocabulary names only the four plan kinds.
fn search_registered<S: Store>(
    scope: &Scope<'_, S>,
    kinds: &KindRegistry,
    kind: &Kind,
    scorer: &mut Scorer,
    results: &mut Vec<SearchResult>,
) -> Result<()> {
    let Scope {
        store,
        project,
        filter,
        required_tags,
    } = *scope;
    if !filter.kinds.is_empty() || filter.status.is_some() {
        return Ok(());
    }
    let listed = query::list(
        kinds,
        store,
        &DocQuery {
            project: project.to_string(),
            kinds: vec![kind.name().to_string()],
            tags: required_tags.to_vec(),
            fields: Vec::new(),
        },
    )?;
    let roles = kind.roles();
    for listed in listed {
        let title = match roles.title {
            Some(field) => query::scalar(&listed.content, field)?,
            None => None,
        }
        .unwrap_or_else(|| listed.doc.label());
        let status = match roles.status {
            Some(field) => query::scalar(&listed.content, field)?,
            None => None,
        };
        let tags = (!listed.tags.is_empty()).then_some(listed.tags.as_slice());
        if let Some(mut result) = scorer.score(
            kind.name(),
            listed.doc.id(),
            project,
            &title,
            listed.content.body(),
            tags,
        ) {
            result.status = status;
            results.push(result);
        }
    }
    Ok(())
}

/// The compiled query and the matcher's scratch space, shared by every
/// item a search scores.
struct Scorer {
    pattern: Pattern,
    matcher: Matcher,
    buf: Vec<char>,
}

impl Scorer {
    fn new(query: &str) -> Scorer {
        Scorer {
            pattern: Pattern::new(
                query,
                CaseMatching::Ignore,
                Normalization::Smart,
                AtomKind::Fuzzy,
            ),
            matcher: Matcher::new(Config::DEFAULT),
            buf: Vec::new(),
        }
    }

    /// Scores a single item against the pattern and returns a `SearchResult`
    /// if it matches.
    ///
    /// `tags` are passed through to the result for display/JSON output but
    /// are not part of the score — tag filtering is handled before this call
    /// as a hard pre-filter.
    fn score(
        &mut self,
        kind: &str,
        identifier: &str,
        project: &str,
        title: &str,
        body: &str,
        tags: Option<&[String]>,
    ) -> Option<SearchResult> {
        let title_score = self
            .pattern
            .score(Utf32Str::new(title, &mut self.buf), &mut self.matcher);
        let body_score = self
            .pattern
            .score(Utf32Str::new(body, &mut self.buf), &mut self.matcher);

        let best_score = match (title_score, body_score) {
            (Some(ts), Some(bs)) => Some(ts.max(bs)),
            (Some(ts), None) => Some(ts),
            (None, Some(bs)) => Some(bs),
            (None, None) => None,
        }?;

        let snippet = if title_score >= body_score {
            title.to_string()
        } else {
            crate::display::truncate_snippet(body, 80)
        };

        Some(SearchResult {
            kind: kind.to_string(),
            identifier: identifier.to_string(),
            project: project.to_string(),
            title: title.to_string(),
            snippet,
            score: best_score,
            tags: tags.map(<[String]>::to_vec),
            status: None,
            item: None,
        })
    }
}

impl SearchResult {
    /// Attaches the hit's status and structured item reference.
    fn with_item(mut self, status: Option<String>, item: ItemRef) -> Self {
        self.status = status;
        self.item = Some(item);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_kinds;
    use rdm_core::model::Priority;
    use rdm_extkit::test_support::seed::{
        SeedPhase, SeedRoadmap, seed_phase, seed_roadmap, set_phase_status,
    };
    use rdm_extkit::test_support::seed::{SeedTask, seed_task, set_task_status};
    use rdm_kernel::store::MemoryStore;

    fn status(value: &str, phase: bool, task: bool) -> ItemStatus {
        ItemStatus {
            value: value.to_string(),
            phase,
            task,
        }
    }

    fn either(value: &str) -> ItemStatus {
        status(value, true, true)
    }

    fn phase_only(value: &str) -> ItemStatus {
        status(value, true, false)
    }

    fn task_only(value: &str) -> ItemStatus {
        status(value, false, true)
    }

    #[test]
    fn item_status_from_str_resolves_kind() {
        // "done" is valid for both phases and tasks → kind-agnostic.
        assert_eq!(
            ItemStatus::parse_for_kinds("done", &[], test_kinds()).unwrap(),
            either("done")
        );
        // "blocked" is valid for both phases and tasks → kind-agnostic.
        assert_eq!(
            ItemStatus::parse_for_kinds("blocked", &[], test_kinds()).unwrap(),
            either("blocked")
        );
        // "not-started" is phase-only; "open" is task-only.
        assert_eq!(
            ItemStatus::parse_for_kinds("not-started", &[], test_kinds()).unwrap(),
            phase_only("not-started")
        );
        assert_eq!(
            ItemStatus::parse_for_kinds("open", &[], test_kinds()).unwrap(),
            task_only("open")
        );
        assert!(ItemStatus::parse_for_kinds("nonsense", &[], test_kinds()).is_err());
    }

    /// Sets up a store with sample data for testing.
    fn setup_test_store() -> MemoryStore {
        let mut store = MemoryStore::new();
        rdm_core::ops::init::init(&mut store).unwrap();

        // Create a project
        rdm_core::ops::project::create_project(&mut store, "acme", "Acme Corp").unwrap();

        // Create a roadmap with body
        seed_roadmap(
            &mut store,
            SeedRoadmap {
                project: "acme",
                slug: "widget-launch",
                title: "Widget Launch",
                body: Some("Launch the new widget product line."),
                ..Default::default()
            },
        )
        .unwrap();

        // Create phases
        seed_phase(
            &mut store,
            SeedPhase {
                project: "acme",
                roadmap: "widget-launch",
                slug: "design",
                title: "Design the Widget",
                number: Some(1),
                body: Some("Create mockups and wireframes for the widget."),
                ..Default::default()
            },
        )
        .unwrap();
        seed_phase(
            &mut store,
            SeedPhase {
                project: "acme",
                roadmap: "widget-launch",
                slug: "implementation",
                title: "Implement the Widget",
                number: Some(2),
                body: Some("Build the widget according to the design specifications."),
                ..Default::default()
            },
        )
        .unwrap();

        // Mark phase 1 as done
        set_phase_status(
            &mut store,
            crate::test_kinds(),
            "acme",
            "widget-launch",
            "phase-1-design",
            "done",
        )
        .unwrap();

        // Create tasks
        seed_task(
            &mut store,
            SeedTask {
                project: "acme",
                slug: "fix-login-bug",
                title: "Fix Login Bug",
                priority: Priority::Medium,
                tags: None,
                body: Some("Users cannot log in when password contains special characters."),
                close_reason: None,
            },
        )
        .unwrap();
        seed_task(
            &mut store,
            SeedTask {
                project: "acme",
                slug: "add-search",
                title: "Add Search Feature",
                priority: Priority::Medium,
                tags: None,
                body: Some("Implement full-text search across all content."),
                close_reason: None,
            },
        )
        .unwrap();

        // Mark one task as done
        set_task_status(&mut store, test_kinds(), "acme", "fix-login-bug", "done").unwrap();

        store
    }

    #[test]
    fn exact_title_match() {
        let mut store = setup_test_store();
        let filter = SearchFilter::default();
        let results = search(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, test_kinds()),
            test_kinds(),
            "Fix Login Bug",
            &filter,
        )
        .unwrap();
        assert!(!results.is_empty());
        assert_eq!(results[0].title, "Fix Login Bug");
    }

    #[test]
    fn fuzzy_title_match() {
        let mut store = setup_test_store();
        let filter = SearchFilter::default();
        let results = search(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, test_kinds()),
            test_kinds(),
            "fx logn bg",
            &filter,
        )
        .unwrap();
        assert!(
            results.iter().any(|r| r.title == "Fix Login Bug"),
            "Expected fuzzy match for 'Fix Login Bug', got: {results:?}"
        );
    }

    #[test]
    fn body_content_match() {
        let mut store = setup_test_store();
        let filter = SearchFilter::default();
        let results = search(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, test_kinds()),
            test_kinds(),
            "special characters",
            &filter,
        )
        .unwrap();
        assert!(
            results.iter().any(|r| r.identifier == "fix-login-bug"),
            "Expected body match for task with 'special characters', got: {results:?}"
        );
    }

    #[test]
    fn no_results() {
        let mut store = setup_test_store();
        let filter = SearchFilter::default();
        let results = search(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, test_kinds()),
            test_kinds(),
            "xyzzy-nonexistent-qqq",
            &filter,
        )
        .unwrap();
        assert!(results.is_empty(), "Expected no results, got: {results:?}");
    }

    #[test]
    fn filter_by_kind_task() {
        let mut store = setup_test_store();
        let filter = SearchFilter {
            kinds: vec![ItemKind::Task],
            ..Default::default()
        };
        let results = search(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, test_kinds()),
            test_kinds(),
            "widget",
            &filter,
        )
        .unwrap();
        for r in &results {
            assert_eq!(r.kind, "task", "Expected only tasks, got: {r:?}");
        }
    }

    #[test]
    fn filter_by_kind_phase() {
        let mut store = setup_test_store();
        let filter = SearchFilter {
            kinds: vec![ItemKind::Phase],
            ..Default::default()
        };
        let results = search(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, test_kinds()),
            test_kinds(),
            "widget",
            &filter,
        )
        .unwrap();
        assert!(!results.is_empty(), "Expected phase results for 'widget'");
        for r in &results {
            assert_eq!(r.kind, "phase", "Expected only phases, got: {r:?}");
        }
    }

    #[test]
    fn filter_by_status() {
        let mut store = setup_test_store();
        let filter = SearchFilter {
            status: Some(task_only("done")),
            ..Default::default()
        };
        let results = search(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, test_kinds()),
            test_kinds(),
            "bug",
            &filter,
        )
        .unwrap();
        assert!(
            results.iter().any(|r| r.identifier == "fix-login-bug"),
            "Expected done task 'fix-login-bug', got: {results:?}"
        );
        // "add-search" is open, should not appear
        assert!(
            !results.iter().any(|r| r.identifier == "add-search"),
            "Open task should be excluded by done filter"
        );
    }

    #[test]
    fn filter_by_needs_review_status() {
        let mut store = setup_test_store();

        // Move the implementation phase to needs-review.
        set_phase_status(
            &mut store,
            crate::test_kinds(),
            "acme",
            "widget-launch",
            "phase-2-implementation",
            "needs-review",
        )
        .unwrap();

        let filter = SearchFilter {
            status: Some(phase_only("needs-review")),
            ..Default::default()
        };
        let results = search(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, test_kinds()),
            test_kinds(),
            "widget",
            &filter,
        )
        .unwrap();
        assert!(
            results
                .iter()
                .any(|r| r.identifier == "widget-launch/phase-2-implementation"),
            "Expected needs-review phase, got: {results:?}"
        );
    }

    #[test]
    fn filter_by_reviewed_status_task() {
        let mut store = setup_test_store();

        // Move the add-search task to reviewed.
        set_task_status(&mut store, test_kinds(), "acme", "add-search", "reviewed").unwrap();

        let filter = SearchFilter {
            status: Some(task_only("reviewed")),
            ..Default::default()
        };
        let results = search(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, test_kinds()),
            test_kinds(),
            "search",
            &filter,
        )
        .unwrap();
        assert!(
            results.iter().any(|r| r.identifier == "add-search"),
            "Expected reviewed task, got: {results:?}"
        );
    }

    #[test]
    fn filter_by_ambiguous_status_matches_both_kinds() {
        let mut store = setup_test_store();

        // Move a phase and a task both to needs-review.
        set_phase_status(
            &mut store,
            crate::test_kinds(),
            "acme",
            "widget-launch",
            "phase-2-implementation",
            "needs-review",
        )
        .unwrap();
        set_task_status(
            &mut store,
            test_kinds(),
            "acme",
            "add-search",
            "needs-review",
        )
        .unwrap();

        let filter = SearchFilter {
            status: Some(either("needs-review")),
            ..Default::default()
        };
        let results = search(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, test_kinds()),
            test_kinds(),
            "",
            &filter,
        )
        .unwrap();
        assert!(
            results
                .iter()
                .any(|r| r.identifier == "widget-launch/phase-2-implementation"),
            "Expected needs-review phase, got: {results:?}"
        );
        assert!(
            results.iter().any(|r| r.identifier == "add-search"),
            "Expected needs-review task, got: {results:?}"
        );
    }

    #[test]
    fn filter_by_either_excludes_other_status() {
        let mut store = setup_test_store();

        // fix-login-bug is done; an Either(_, NeedsReview) filter must exclude it.
        let filter = SearchFilter {
            status: Some(either("needs-review")),
            ..Default::default()
        };
        let results = search(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, test_kinds()),
            test_kinds(),
            "",
            &filter,
        )
        .unwrap();
        assert!(
            !results.iter().any(|r| r.identifier == "fix-login-bug"),
            "Done task should be excluded by needs-review Either filter, got: {results:?}"
        );
    }

    #[test]
    fn filter_by_project() {
        let mut store = setup_test_store();

        // Create a second project
        rdm_core::ops::project::create_project(&mut store, "other", "Other Project").unwrap();
        seed_task(
            &mut store,
            SeedTask {
                project: "other",
                slug: "other-task",
                title: "Other Task",
                priority: Priority::Medium,
                tags: None,
                body: Some("Something else."),
                close_reason: None,
            },
        )
        .unwrap();

        let filter = SearchFilter {
            project: Some("acme".to_string()),
            ..Default::default()
        };
        let results = search(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, test_kinds()),
            test_kinds(),
            "task",
            &filter,
        )
        .unwrap();
        for r in &results {
            assert_eq!(r.project, "acme", "Expected only acme results, got: {r:?}");
        }
    }

    #[test]
    fn results_ranked_by_score() {
        let mut store = setup_test_store();
        let filter = SearchFilter::default();
        // "search" appears in the title of "Add Search Feature" and in the body
        // The title match should score higher.
        let results = search(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, test_kinds()),
            test_kinds(),
            "search",
            &filter,
        )
        .unwrap();
        assert!(!results.is_empty(), "Expected at least one result");

        // Verify descending score order
        for window in results.windows(2) {
            assert!(
                window[0].score >= window[1].score,
                "Results should be sorted by score descending: {} >= {}",
                window[0].score,
                window[1].score
            );
        }
    }

    #[test]
    fn searches_roadmaps() {
        let mut store = setup_test_store();
        let filter = SearchFilter::default();
        let results = search(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, test_kinds()),
            test_kinds(),
            "Widget Launch",
            &filter,
        )
        .unwrap();
        assert!(
            results
                .iter()
                .any(|r| r.kind == "roadmap" && r.identifier == "widget-launch"),
            "Expected roadmap result for 'Widget Launch', got: {results:?}"
        );
    }

    #[test]
    fn relevance_cutoff_drops_low_scoring_results() {
        let mut store = MemoryStore::new();
        rdm_core::ops::init::init(&mut store).unwrap();
        rdm_core::ops::project::create_project(&mut store, "p", "P").unwrap();

        // One task with a title that exactly matches the query
        seed_task(
            &mut store,
            SeedTask {
                project: "p",
                slug: "exact-match",
                title: "authentication",
                priority: Priority::Medium,
                ..Default::default()
            },
        )
        .unwrap();
        // Another task whose body vaguely matches (low score)
        seed_task(
            &mut store,
            SeedTask {
                project: "p",
                slug: "vague-match",
                title: "Unrelated Topic",
                priority: Priority::Medium,
                tags: None,
                body: Some("This has nothing to do with anything but mentions auth once."),
                close_reason: None,
            },
        )
        .unwrap();

        // With default cutoff (0.25), the vague result may be dropped
        let filter_default = SearchFilter {
            project: Some("p".to_string()),
            ..Default::default()
        };
        let results_default = search(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, test_kinds()),
            test_kinds(),
            "authentication",
            &filter_default,
        )
        .unwrap();

        // With cutoff disabled, all matching results are kept
        let filter_no_cutoff = SearchFilter {
            project: Some("p".to_string()),
            min_score_ratio: Some(0.0),
            ..Default::default()
        };
        let results_all = search(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, test_kinds()),
            test_kinds(),
            "authentication",
            &filter_no_cutoff,
        )
        .unwrap();

        // Disabling cutoff should keep at least as many results
        assert!(
            results_all.len() >= results_default.len(),
            "Disabling cutoff should keep at least as many results: all={}, default={}",
            results_all.len(),
            results_default.len()
        );
    }

    #[test]
    fn relevance_cutoff_zero_keeps_all() {
        let mut store = setup_test_store();
        let filter = SearchFilter {
            min_score_ratio: Some(0.0),
            ..Default::default()
        };
        // A vague query that matches many items with varying scores
        let results = search(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, test_kinds()),
            test_kinds(),
            "w",
            &filter,
        )
        .unwrap();
        // With 0.0 ratio, nothing is cut — every scored item remains
        assert!(!results.is_empty(), "Expected results with cutoff disabled");
        // Compare with strict cutoff
        let strict_filter = SearchFilter {
            min_score_ratio: Some(0.9),
            ..Default::default()
        };
        let strict_results = search(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, test_kinds()),
            test_kinds(),
            "w",
            &strict_filter,
        )
        .unwrap();
        assert!(
            results.len() >= strict_results.len(),
            "Zero cutoff should keep at least as many results as strict cutoff"
        );
    }

    #[test]
    fn relevance_cutoff_clamps_out_of_range() {
        let mut store = setup_test_store();

        // Ratio > 1.0 is clamped to 1.0 (only the top scorer survives)
        let filter_high = SearchFilter {
            min_score_ratio: Some(5.0),
            ..Default::default()
        };
        let results = search(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, test_kinds()),
            test_kinds(),
            "Widget",
            &filter_high,
        )
        .unwrap();
        // Should not be empty — top result always survives at ratio 1.0
        assert!(
            !results.is_empty(),
            "Ratio > 1.0 should clamp to 1.0, not drop everything"
        );

        // Negative ratio is clamped to 0.0 (cutoff disabled)
        let filter_neg = SearchFilter {
            min_score_ratio: Some(-1.0),
            ..Default::default()
        };
        let results_neg = search(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, test_kinds()),
            test_kinds(),
            "Widget",
            &filter_neg,
        )
        .unwrap();
        let filter_zero = SearchFilter {
            min_score_ratio: Some(0.0),
            ..Default::default()
        };
        let results_zero = search(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, test_kinds()),
            test_kinds(),
            "Widget",
            &filter_zero,
        )
        .unwrap();
        assert_eq!(
            results_neg.len(),
            results_zero.len(),
            "Negative ratio should behave like 0.0"
        );
    }

    #[test]
    fn relevance_cutoff_keeps_close_scores() {
        let mut store = setup_test_store();
        // "Widget" appears in multiple titles — scores should be close
        let filter = SearchFilter {
            min_score_ratio: Some(0.25),
            kinds: vec![ItemKind::Phase],
            ..Default::default()
        };
        let results = search(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, test_kinds()),
            test_kinds(),
            "Widget",
            &filter,
        )
        .unwrap();
        // Both phases have "Widget" in the title, scores should be close enough
        // that neither is dropped at 0.25 ratio
        assert!(
            results.len() >= 2,
            "Expected at least 2 phase results for 'Widget' with 0.25 cutoff, got: {results:?}"
        );
    }

    /// Builds a store seeded with tagged items spanning all three kinds.
    ///
    /// Layout:
    /// - roadmap `rust-cleanup` tagged `[refactor, rust]`
    ///   - phase 1 `rust-fmt` tagged `[refactor]`
    ///   - phase 2 `rust-clippy` tagged `[refactor, lint]`
    /// - roadmap `untagged-roadmap` (no tags)
    ///   - phase 1 `untagged-phase` (no tags)
    /// - task `bug-fix` tagged `[bug, refactor]`
    /// - task `untagged-task` (no tags)
    fn setup_tag_store() -> MemoryStore {
        let mut store = MemoryStore::new();
        rdm_core::ops::init::init(&mut store).unwrap();
        rdm_core::ops::project::create_project(&mut store, "p", "P").unwrap();

        seed_roadmap(
            &mut store,
            SeedRoadmap {
                project: "p",
                slug: "rust-cleanup",
                title: "Rust Cleanup",
                body: None,
                priority: None,
                tags: Some(vec!["refactor".to_string(), "rust".to_string()]),
            },
        )
        .unwrap();
        seed_phase(
            &mut store,
            SeedPhase {
                project: "p",
                roadmap: "rust-cleanup",
                slug: "fmt",
                title: "Rust Fmt",
                number: Some(1),
                body: None,
                tags: Some(vec!["refactor".to_string()]),
                ..Default::default()
            },
        )
        .unwrap();
        seed_phase(
            &mut store,
            SeedPhase {
                project: "p",
                roadmap: "rust-cleanup",
                slug: "clippy",
                title: "Rust Clippy",
                number: Some(2),
                body: None,
                tags: Some(vec!["refactor".to_string(), "lint".to_string()]),
                ..Default::default()
            },
        )
        .unwrap();

        seed_roadmap(
            &mut store,
            SeedRoadmap {
                project: "p",
                slug: "untagged-roadmap",
                title: "Untagged Roadmap",
                ..Default::default()
            },
        )
        .unwrap();
        seed_phase(
            &mut store,
            SeedPhase {
                project: "p",
                roadmap: "untagged-roadmap",
                slug: "phase",
                title: "Untagged Phase",
                number: Some(1),
                ..Default::default()
            },
        )
        .unwrap();

        seed_task(
            &mut store,
            SeedTask {
                project: "p",
                slug: "bug-fix",
                title: "Bug Fix Task",
                priority: Priority::Medium,
                tags: Some(vec!["bug".to_string(), "refactor".to_string()]),
                ..Default::default()
            },
        )
        .unwrap();
        seed_task(
            &mut store,
            SeedTask {
                project: "p",
                slug: "untagged-task",
                title: "Untagged Task",
                priority: Priority::Medium,
                ..Default::default()
            },
        )
        .unwrap();

        store
    }

    #[test]
    fn tag_filter_matches_tasks() {
        let mut store = setup_tag_store();
        let filter = SearchFilter {
            tags: Some(vec!["bug".to_string()]),
            min_score_ratio: Some(0.0),
            ..Default::default()
        };
        let results = search(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, test_kinds()),
            test_kinds(),
            "task",
            &filter,
        )
        .unwrap();
        assert!(
            results.iter().any(|r| r.identifier == "bug-fix"),
            "Expected tagged task 'bug-fix' to match, got: {results:?}"
        );
        assert!(
            !results.iter().any(|r| r.identifier == "untagged-task"),
            "Untagged task must not match a non-empty tag filter"
        );
    }

    #[test]
    fn tag_filter_matches_phases_and_roadmaps() {
        let mut store = setup_tag_store();
        let filter = SearchFilter {
            tags: Some(vec!["refactor".to_string()]),
            min_score_ratio: Some(0.0),
            ..Default::default()
        };
        let results = search(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, test_kinds()),
            test_kinds(),
            "rust",
            &filter,
        )
        .unwrap();

        let has = |kind: ItemKind, id: &str| {
            results
                .iter()
                .any(|r| r.kind == kind.to_string() && r.identifier == id)
        };

        assert!(
            has(ItemKind::Roadmap, "rust-cleanup"),
            "Expected roadmap rust-cleanup with tag refactor, got: {results:?}"
        );
        assert!(
            has(ItemKind::Phase, "rust-cleanup/phase-1-fmt"),
            "Expected phase fmt with tag refactor"
        );
        assert!(
            has(ItemKind::Phase, "rust-cleanup/phase-2-clippy"),
            "Expected phase clippy with tag refactor"
        );
        // Untagged roadmap and phase must be excluded.
        assert!(
            !has(ItemKind::Roadmap, "untagged-roadmap"),
            "Untagged roadmap must be excluded"
        );
    }

    #[test]
    fn tag_filter_and_semantics() {
        let mut store = setup_tag_store();
        // Both `refactor` and `lint` — only the clippy phase qualifies.
        let filter = SearchFilter {
            tags: Some(vec!["refactor".to_string(), "lint".to_string()]),
            min_score_ratio: Some(0.0),
            ..Default::default()
        };
        let results = search(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, test_kinds()),
            test_kinds(),
            "rust",
            &filter,
        )
        .unwrap();
        assert!(
            results
                .iter()
                .any(|r| r.identifier == "rust-cleanup/phase-2-clippy"),
            "Expected clippy phase to match both tags"
        );
        assert!(
            !results
                .iter()
                .any(|r| r.identifier == "rust-cleanup/phase-1-fmt"),
            "fmt phase has only `refactor`, not `lint`; must be excluded"
        );
        assert!(
            !results.iter().any(|r| r.identifier == "rust-cleanup"),
            "rust-cleanup roadmap has refactor+rust but not lint; must be excluded"
        );
    }

    #[test]
    fn tag_filter_combined_with_kind() {
        let mut store = setup_tag_store();
        let filter = SearchFilter {
            kinds: vec![ItemKind::Task],
            tags: Some(vec!["refactor".to_string()]),
            min_score_ratio: Some(0.0),
            ..Default::default()
        };
        let results = search(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, test_kinds()),
            test_kinds(),
            "task",
            &filter,
        )
        .unwrap();
        // Only the bug-fix task carries `refactor`; phases/roadmaps are excluded by kind.
        for r in &results {
            assert_eq!(r.kind, "task");
        }
        assert!(results.iter().any(|r| r.identifier == "bug-fix"));
    }

    #[test]
    fn tag_filter_empty_query_returns_all_tagged() {
        // Empty query + tag filter: every tagged item matches; relevance cutoff
        // at 0.0 ensures none are dropped. Validates the "tag-only" UX.
        let mut store = setup_tag_store();
        let filter = SearchFilter {
            tags: Some(vec!["refactor".to_string()]),
            min_score_ratio: Some(0.0),
            ..Default::default()
        };
        let results = search(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, test_kinds()),
            test_kinds(),
            "",
            &filter,
        )
        .unwrap();
        let has_id = |id: &str| results.iter().any(|r| r.identifier == id);
        assert!(has_id("rust-cleanup"), "got: {results:?}");
        assert!(has_id("rust-cleanup/phase-1-fmt"));
        assert!(has_id("rust-cleanup/phase-2-clippy"));
        assert!(has_id("bug-fix"));
        assert!(!has_id("untagged-task"));
        assert!(!has_id("untagged-roadmap"));
    }

    #[test]
    fn tag_filter_results_carry_tags() {
        let mut store = setup_tag_store();
        let filter = SearchFilter {
            tags: Some(vec!["bug".to_string()]),
            min_score_ratio: Some(0.0),
            ..Default::default()
        };
        let results = search(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, test_kinds()),
            test_kinds(),
            "task",
            &filter,
        )
        .unwrap();
        let bug = results
            .iter()
            .find(|r| r.identifier == "bug-fix")
            .expect("bug-fix should be in results");
        assert_eq!(
            bug.tags.as_ref().expect("bug-fix has tags"),
            &vec!["bug".to_string(), "refactor".to_string()]
        );
    }

    #[test]
    fn empty_tags_vec_treated_as_no_filter() {
        // `Some(vec![])` should behave like `None` — no constraint applied.
        let mut store = setup_tag_store();
        let filter = SearchFilter {
            tags: Some(vec![]),
            min_score_ratio: Some(0.0),
            ..Default::default()
        };
        let results = search(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, test_kinds()),
            test_kinds(),
            "task",
            &filter,
        )
        .unwrap();
        // Should include the untagged task too since no constraint.
        assert!(
            results.iter().any(|r| r.identifier == "untagged-task"),
            "Empty tags vec should not filter out untagged items"
        );
    }

    #[test]
    fn phase_identifier_includes_roadmap() {
        let mut store = setup_test_store();
        let filter = SearchFilter {
            kinds: vec![ItemKind::Phase],
            ..Default::default()
        };
        let results = search(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, test_kinds()),
            test_kinds(),
            "Design",
            &filter,
        )
        .unwrap();
        assert!(!results.is_empty(), "Expected phase results for 'Design'");
        let phase_result = &results[0];
        assert!(
            phase_result.identifier.starts_with("widget-launch/"),
            "Phase identifier should start with roadmap slug, got: {}",
            phase_result.identifier
        );
    }

    // -- review search --

    /// Adds a review of `fix-login-bug` with a distinctive summary and one
    /// distinctive comment body, returning its id.
    fn add_review(store: &mut MemoryStore) -> String {
        // Written as the review kind's typed view: the review operations
        // live in the reviews extension, which this crate does not link.
        let id = "2026-07-01-1100-rvw1".to_string();
        let doc = rdm_core::document::Document {
            frontmatter: rdm_ext_reviews::model::Review {
                id: id.clone(),
                author: "ed".to_string(),
                target: rdm_core::model::ReviewTarget::Item(ItemRef::Task {
                    slug: "fix-login-bug".to_string(),
                }),
                state: rdm_ext_reviews::model::ReviewState::Draft,
                verdict: None,
                created: rdm_kernel::Timestamp::now(),
                submitted: None,
                created_commit: None,
                implements: None,
                change_branch: None,
                follows: None,
                rechecked: Vec::new(),
                guidance: None,
                comments: vec![rdm_ext_reviews::model::ReviewComment {
                    anchor_state: Some(rdm_core::model::AnchorState::WholeDocument),
                    intended_path: None,
                    document: None,
                    gating: false,
                    id: 1,
                    doc: None,
                    status: rdm_ext_reviews::model::ReviewCommentStatus::Open,
                    applied_commit: None,
                    applied_commit_repo: None,
                    anchor: None,
                    body: "Comment mentions quokka explicitly.".to_string(),
                    reply: None,
                }],
            },
            body: "Summary mentions zanzibar explicitly.".to_string(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        };
        rdm_ext_reviews::io::write_review(store, "acme", &id, &doc).unwrap();
        id
    }

    /// A `change/<sha>` review with a distinctive comment body, written
    /// directly (its target needs a source repo the ops layer never sees).
    fn add_change_review(store: &mut MemoryStore) -> String {
        let id = "2026-07-01-1200-cccc".to_string();
        let doc = rdm_core::document::Document {
            frontmatter: rdm_ext_reviews::model::Review {
                id: id.clone(),
                author: "ed".to_string(),
                target: rdm_core::model::ReviewTarget::Change {
                    head: "a".repeat(40),
                    base: Some("b".repeat(40)),
                },
                state: rdm_ext_reviews::model::ReviewState::Draft,
                verdict: None,
                created: rdm_kernel::Timestamp::now(),
                submitted: None,
                created_commit: None,
                implements: None,
                change_branch: None,
                follows: None,
                rechecked: Vec::new(),
                guidance: None,
                comments: vec![rdm_ext_reviews::model::ReviewComment {
                    anchor_state: None,
                    intended_path: None,
                    document: None,
                    gating: false,
                    id: 1,
                    doc: None,
                    status: rdm_ext_reviews::model::ReviewCommentStatus::Open,
                    applied_commit: None,
                    applied_commit_repo: None,
                    anchor: None,
                    body: "Comment mentions wombat explicitly.".to_string(),
                    reply: None,
                }],
            },
            body: "Summary mentions aardvark explicitly.".to_string(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        };
        rdm_ext_reviews::io::write_review(store, "acme", &id, &doc).unwrap();
        id
    }

    #[test]
    fn a_change_reviews_summary_and_comments_are_searchable() {
        let mut store = setup_test_store();
        let id = add_change_review(&mut store);
        let filter = SearchFilter {
            kinds: vec![ItemKind::Review],
            ..Default::default()
        };
        for query in ["aardvark", "wombat"] {
            let results = search(
                &mut rdm_extkit::test_support::StoreItems::new(&mut store, test_kinds()),
                test_kinds(),
                query,
                &filter,
            )
            .unwrap();
            assert!(
                results.iter().any(|r| r.identifier == id),
                "expected the change review in results for {query:?}: {results:?}"
            );
        }
        // The title names the change target like any other kind.
        let results = search(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, test_kinds()),
            test_kinds(),
            "aardvark",
            &filter,
        )
        .unwrap();
        assert!(
            results[0].title.starts_with("review of change/"),
            "unexpected title: {}",
            results[0].title
        );
    }

    /// A stored change review with a malformed head fails the search, as it
    /// fails every other review consumer, rather than being skipped.
    #[test]
    fn a_malformed_change_identity_fails_the_search() {
        let mut store = setup_test_store();
        let id = add_change_review(&mut store);
        let mut doc = rdm_ext_reviews::io::load_review(&store, "acme", &id)
            .expect("the valid change review loads");
        doc.frontmatter.id = "bad".to_string();
        doc.frontmatter.target = rdm_core::model::ReviewTarget::Change {
            head: "abc123".to_string(),
            base: Some("b".repeat(40)),
        };
        store
            .write(
                &rdm_ext_reviews::kind::review_path("acme", "bad"),
                doc.render().unwrap(),
            )
            .unwrap();
        let err = search(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, test_kinds()),
            test_kinds(),
            "Review",
            &SearchFilter::default(),
        )
        .unwrap_err();
        // Read through `review.records`, so it is that operation's error.
        let crate::Error::Host(err) = err else {
            panic!("the review read's error fails the search: {err:?}");
        };
        assert_eq!(
            err.code, "reviews.invalid-stored-change-revision",
            "{err:?}"
        );
        assert!(err.message.contains("abc123"), "{err:?}");
    }

    #[test]
    fn search_matches_review_summary_body() {
        let mut store = setup_test_store();
        let id = add_review(&mut store);
        let filter = SearchFilter {
            kinds: vec![ItemKind::Review],
            ..Default::default()
        };
        let results = search(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, test_kinds()),
            test_kinds(),
            "zanzibar",
            &filter,
        )
        .unwrap();
        assert_eq!(results.len(), 1, "expected one review hit: {results:?}");
        assert_eq!(results[0].kind, "review");
        assert_eq!(results[0].identifier, id);
        assert_eq!(results[0].title, "review of task/fix-login-bug");
    }

    #[test]
    fn search_matches_review_comment_body() {
        let mut store = setup_test_store();
        let id = add_review(&mut store);
        let filter = SearchFilter {
            kinds: vec![ItemKind::Review],
            ..Default::default()
        };
        let results = search(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, test_kinds()),
            test_kinds(),
            "quokka",
            &filter,
        )
        .unwrap();
        assert_eq!(
            results.len(),
            1,
            "comment bodies must be searchable: {results:?}"
        );
        assert_eq!(results[0].identifier, id);
    }

    #[test]
    fn search_review_kind_filter_excludes_other_kinds() {
        let mut store = setup_test_store();
        add_review(&mut store);
        let filter = SearchFilter {
            kinds: vec![ItemKind::Review],
            min_score_ratio: Some(0.0),
            ..Default::default()
        };
        // "widget" matches roadmap/phase content but no review text.
        let results = search(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, test_kinds()),
            test_kinds(),
            "widget",
            &filter,
        )
        .unwrap();
        assert!(
            results.iter().all(|r| r.kind == "review"),
            "kind filter must keep only reviews: {results:?}"
        );
    }

    #[test]
    fn search_reviews_appear_in_unfiltered_results() {
        let mut store = setup_test_store();
        add_review(&mut store);
        let results = search(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, test_kinds()),
            test_kinds(),
            "zanzibar",
            &SearchFilter::default(),
        )
        .unwrap();
        assert!(
            results.iter().any(|r| r.kind == "review"),
            "reviews must be indexed without a kind filter too: {results:?}"
        );
    }

    #[test]
    fn search_reviews_skipped_when_status_or_tag_filter_active() {
        let mut store = setup_test_store();
        add_review(&mut store);
        // A status filter uses phase/task vocabulary — reviews are skipped.
        let filter = SearchFilter {
            status: Some(task_only("open")),
            min_score_ratio: Some(0.0),
            ..Default::default()
        };
        let results = search(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, test_kinds()),
            test_kinds(),
            "zanzibar",
            &filter,
        )
        .unwrap();
        assert!(
            results.iter().all(|r| r.kind != "review"),
            "status filter must skip reviews: {results:?}"
        );
        // Same for a tag filter — reviews carry no tags.
        let filter = SearchFilter {
            tags: Some(vec!["bug".to_string()]),
            min_score_ratio: Some(0.0),
            ..Default::default()
        };
        let results = search(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, test_kinds()),
            test_kinds(),
            "zanzibar",
            &filter,
        )
        .unwrap();
        assert!(
            results.iter().all(|r| r.kind != "review"),
            "tag filter must skip reviews: {results:?}"
        );
    }

    #[test]
    fn multi_kind_filter_drops_reviews_before_any_limit() {
        let mut store = setup_test_store();
        add_review(&mut store);
        seed_task(
            &mut store,
            SeedTask {
                project: "acme",
                slug: "quokka-habitat",
                title: "Quokka habitat",
                ..Default::default()
            },
        )
        .unwrap();
        let unfiltered = search(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, test_kinds()),
            test_kinds(),
            "quokka",
            &SearchFilter::default(),
        )
        .unwrap();
        assert!(
            unfiltered.iter().any(|r| r.kind == "review"),
            "precondition: the review matches the query: {unfiltered:?}"
        );

        let filter = SearchFilter {
            kinds: vec![ItemKind::Roadmap, ItemKind::Phase, ItemKind::Task],
            ..Default::default()
        };
        let results = search(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, test_kinds()),
            test_kinds(),
            "quokka",
            &filter,
        )
        .unwrap();
        assert!(
            results.iter().all(|r| r.kind != "review"),
            "a review is never a hit of roadmap,phase,task: {results:?}"
        );
        let first = results.first().expect("the task still matches");
        assert_eq!(first.identifier, "quokka-habitat");
    }

    #[test]
    fn parse_kinds_splits_trims_and_dedupes() {
        assert_eq!(
            parse_kinds(" roadmap ,phase,task,phase").unwrap(),
            vec![ItemKind::Roadmap, ItemKind::Phase, ItemKind::Task]
        );
        assert_eq!(parse_kinds("").unwrap(), Vec::<ItemKind>::new());
        assert!(parse_kinds("phase,bogus").is_err());
    }

    #[test]
    fn parse_for_kinds_reads_the_status_vocabulary_of_the_kind_set() {
        use ItemKind::*;
        // Every kind, or phases and tasks together: kind-agnostic.
        assert_eq!(
            ItemStatus::parse_for_kinds("done", &[], test_kinds()).unwrap(),
            either("done")
        );
        assert_eq!(
            ItemStatus::parse_for_kinds("done", &[Phase, Task, Roadmap], test_kinds()).unwrap(),
            either("done")
        );
        // One of the two: that kind's vocabulary.
        assert_eq!(
            ItemStatus::parse_for_kinds("done", &[Phase, Roadmap], test_kinds()).unwrap(),
            phase_only("done")
        );
        assert_eq!(
            ItemStatus::parse_for_kinds("done", &[Task], test_kinds()).unwrap(),
            task_only("done")
        );
        assert!(matches!(
            ItemStatus::parse_for_kinds("open", &[Phase], test_kinds()),
            Err(StatusFilterError::Invalid(_))
        ));
        // Neither: refused with the kind's own message.
        let err = ItemStatus::parse_for_kinds("done", &[Roadmap], test_kinds()).unwrap_err();
        assert_eq!(
            err.to_string(),
            "roadmaps do not have a status — remove `status` or change `type`"
        );
        let err = ItemStatus::parse_for_kinds("done", &[Review], test_kinds()).unwrap_err();
        assert_eq!(
            err.to_string(),
            "reviews do not have a status a search can filter on — remove `status`, or list the \
             reviews by `state` or `verdict` instead"
        );
        let err =
            ItemStatus::parse_for_kinds("done", &[Roadmap, Review], test_kinds()).unwrap_err();
        assert!(matches!(err, StatusFilterError::NoStatus { .. }));
        assert_eq!(
            err.to_string(),
            "neither roadmaps nor reviews have a status a search can filter on — remove \
             `status`, or add `phase` or `task` to `type`"
        );
    }

    #[test]
    fn hits_carry_status_and_structured_item() {
        let mut store = setup_test_store();
        add_review(&mut store);
        let filter = SearchFilter {
            min_score_ratio: Some(0.0),
            ..Default::default()
        };
        let results = search(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, test_kinds()),
            test_kinds(),
            "widget",
            &filter,
        )
        .unwrap();
        let phase = results
            .iter()
            .find(|r| r.identifier == "widget-launch/phase-1-design")
            .expect("phase hit");
        assert_eq!(phase.status.as_deref(), Some("done"));
        assert_eq!(
            phase.item,
            Some(ItemRef::Phase {
                roadmap: "widget-launch".to_string(),
                stem: "phase-1-design".to_string(),
            })
        );
        let roadmap = results
            .iter()
            .find(|r| r.kind == "roadmap")
            .expect("roadmap hit");
        assert_eq!(roadmap.status, None);
        assert_eq!(
            roadmap.item,
            Some(ItemRef::Roadmap {
                roadmap: "widget-launch".to_string(),
            })
        );

        let results = search(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, test_kinds()),
            test_kinds(),
            "Fix Login Bug",
            &filter,
        )
        .unwrap();
        let task = results.iter().find(|r| r.kind == "task").expect("task hit");
        assert_eq!(task.status.as_deref(), Some("done"));
        assert_eq!(
            task.item,
            Some(ItemRef::Task {
                slug: "fix-login-bug".to_string(),
            })
        );

        let results = search(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, test_kinds()),
            test_kinds(),
            "zanzibar",
            &filter,
        )
        .unwrap();
        let review = results
            .iter()
            .find(|r| r.kind == "review")
            .expect("review hit");
        assert_eq!((review.status.as_ref(), review.item.as_ref()), (None, None));
    }
}
