pub use rdm_kernel::error::FrontmatterError;

/// Errors that can occur in rdm-core operations.
#[derive(Debug)]
pub enum Error {
    /// An I/O error occurred.
    Io(std::io::Error),
    /// A persisted change identity is not exactly 40 lowercase ASCII hex characters.
    InvalidStoredChangeRevision {
        /// The invalid identity field: "head" or "base".
        field: &'static str,
        /// The rejected value, preserved without normalization.
        value: String,
    },
    /// A source revision operand starts with a dash and could be a Git option.
    InvalidChangeRevisionInput(String),
    /// A document's YAML frontmatter could not be read, or could not be
    /// written. The payload names the document when one is known, the
    /// problem, and where in the file it was found.
    FrontmatterParse(FrontmatterError),
    /// The document is missing a frontmatter block.
    FrontmatterMissing,
    /// Failed to parse the config file.
    ConfigParse(toml::de::Error),
    /// The config file was not found.
    ConfigNotFound,
    /// The plan repo is already initialized.
    AlreadyInitialized,
    /// The specified project was not found.
    ProjectNotFound(String),
    /// The specified roadmap was not found.
    RoadmapNotFound(String),
    /// The specified phase was not found.
    PhaseNotFound(String),
    /// The specified task was not found.
    TaskNotFound(String),
    /// The task is already in a terminal status ([`TaskStatus::Done`] or
    /// [`TaskStatus::WontFix`](crate::model::TaskStatus::WontFix)) and cannot
    /// be consolidated into a roadmap — a task can only be folded once.
    ///
    /// [`TaskStatus::Done`]: crate::model::TaskStatus::Done
    TaskAlreadyConsolidated(String),
    /// A task merge named the survivor as one of its own sources — a task
    /// cannot be merged into itself. Carries the offending slug.
    TaskMergeIntoSelf(String),
    /// A task merge was requested with no source tasks to fold in.
    TaskMergeNoSources,
    /// The specified implementation plan was not found.
    PlanNotFound(String),
    /// The document a reference names was not found, for a kind with no
    /// not-found error of its own (see [`crate::kind_links::missing`]).
    /// Carries the reference's label, `<kind>/<id>`.
    DocumentNotFound(String),
    /// A plan with the requested slug already exists.
    PlanExists(String),
    /// The phase or task a plan would implement does not exist.
    PlanImplementsMissing(String),
    /// A plan's `implements` named a reference kind that cannot be
    /// implemented (only a phase or a task can be).
    PlanImplementsInvalidKind(String),
    /// A review's `--implements` named a reference kind other than
    /// `plan/<slug>`.
    ReviewImplementsInvalidKind(String),
    /// A review's `--implements` was given on a target kind that cannot
    /// implement a plan (everything but `change/<sha>`).
    ReviewImplementsNotApplicable(String),
    /// A review's `--implements` was left to inference, but the item it
    /// would have been inferred from has no `approved` plan.
    ReviewImplementsNoApprovedPlan(String),
    /// A review's `--implements` was left to inference, but the item it
    /// would have been inferred from has more than one `approved` plan.
    ReviewImplementsAmbiguous {
        /// Label of the item the inference ran against.
        item: String,
        /// Every approved plan, as a `rdm:plan/<slug>` reference.
        candidates: Vec<String>,
    },
    /// A [`crate::worktree::WorktreeProbe`] bound to one item (via a review
    /// source selection) was asked about a different item. A caller bug, not
    /// a repository failure — deliberately distinct from [`Error::Git`], so
    /// a caller can tell a mismatch from "the repository cannot be queried".
    ReviewSourceItemMismatch {
        /// Label of the item the probe is bound to.
        expected: String,
        /// Label of the item it was asked about.
        found: String,
    },
    /// A registered source checkout has been switched off the branch it was
    /// registered on, so it no longer holds the work the probe was asked
    /// about. Distinct from [`Error::Git`] for the same reason as
    /// [`Error::ReviewSourceItemMismatch`].
    ReviewSourceBranchChanged {
        /// Absolute path of the registered checkout.
        path: String,
        /// The branch it was registered on.
        expected: String,
        /// The branch it is on now, as observed.
        found: String,
    },
    /// A registered source checkout is in detached-HEAD state, so it is on
    /// no branch and cannot be matched to the branch it was registered on.
    /// Operator-fixable, and distinct from [`Error::Git`] for the same
    /// reason as [`Error::ReviewSourceBranchChanged`].
    ReviewSourceDetached {
        /// Absolute path of the registered checkout.
        path: String,
        /// The branch it was registered on.
        expected: String,
    },
    /// The plan a new plan would supersede does not exist.
    PlanSupersedesMissing(String),
    /// A plan's `supersedes` named a reference kind that is not a plan
    /// (only `plan/<slug>` can be superseded).
    PlanSupersedesInvalidKind(String),
    /// A plan named itself in its own `supersedes` field.
    PlanSupersedesSelf(String),
    /// The specified review was not found.
    ReviewNotFound(String),
    /// A review target reference did not match `roadmap/<slug>`,
    /// `phase/<roadmap-slug>/<stem-or-number>`, `task/<slug>`,
    /// `plan/<slug>`, or `change/<head-sha>`.
    InvalidReviewTargetRef(String),
    /// An `rdm backlinks` reference named the source repository
    /// (`rdm:src…`/`src…`) in a form that is not a backlinks target: a file
    /// or line-range code link, or an unparseable commit link.
    InvalidBacklinkTarget {
        /// The reference as given.
        reference: String,
        /// Why it is not a backlinks target, and what to write instead.
        reason: String,
    },
    /// An operation that needs a plan-repo document was handed a
    /// `change/<sha>` target, which names commits in the project's source
    /// repository and has no document in the plan repo.
    ChangeTargetHasNoDocument(String),
    /// A document reference names a kind the builtin kind registry does not
    /// know, so rdm cannot locate it. Only reachable from a reference parsed
    /// against another registry.
    UnregisteredKind(String),
    /// A `--path` named a file that does not exist at the revision it was
    /// looked up in (it was added later, or deleted by the change).
    ChangePathNotInRevision {
        /// Repo-relative path that was looked up.
        path: String,
        /// The revision it was looked up at.
        rev: String,
    },
    /// A `--path` contained a character the `rdm:src/<path>@<rev>#L<n>`
    /// permalink grammar reserves (`@` or `#`), so the permalink derived
    /// from the resulting anchor would not parse back to the same path.
    ChangePathNotLinkable {
        /// The normalized repo-relative path that was rejected.
        path: String,
        /// The first reserved character found in it.
        delimiter: char,
    },
    /// A source-side lookup (a reverse lookup from a code location) named a
    /// revision that does not resolve to a commit in the source repository.
    ///
    /// Distinct from `rdm_ext_reviews::Error::ChangeRevisionNotFound`, whose message
    /// prescribes a `--on change/…` remedy.
    SourceRevisionNotFound {
        /// The revision as given (or `HEAD`, for an unborn one).
        rev: String,
        /// Where the repository was read from, when the implementation can
        /// name it (see [`crate::source::SourceRepo::location`]).
        location: Option<String>,
    },
    /// A source-side lookup named a path that does not exist at the
    /// revision it was checked at.
    ///
    /// Distinct from [`Self::ChangePathNotInRevision`], whose message
    /// prescribes a `--path`/`--quote` remedy.
    SourcePathNotFound {
        /// Repo-relative path that was looked up.
        path: String,
        /// The revision it was checked at.
        rev: String,
    },
    /// A source-side lookup named a directory or a submodule rather than a
    /// file.
    SourcePathNotAFile {
        /// Repo-relative path that was looked up.
        path: String,
        /// The revision it was checked at.
        rev: String,
        /// The object kind it actually named.
        found: crate::source::SourceObjectKind,
    },
    /// A slug already exists.
    DuplicateSlug(String),
    /// A roadmap slug collided with a reserved prefix (see
    /// [`crate::ops::roadmap::is_reserved_roadmap_slug`]).
    ReservedRoadmapSlug(String),
    /// Adding a dependency would create a cycle.
    CyclicDependency(String),
    /// No project was specified and no default project is configured.
    ProjectNotSpecified,
    /// Failed to serialize the config file.
    ConfigSerialize(toml::ser::Error),
    /// A relative path is invalid.
    InvalidPath(String),
    /// A specified phase stem is not part of the source roadmap.
    InvalidPhaseSelection(String),
    /// The roadmap has incomplete phases and cannot be archived without force.
    RoadmapHasIncompletePhases(String),
    /// A config value is not valid for the given key.
    InvalidConfigValue {
        /// The configuration key.
        key: String,
        /// The invalid value that was provided.
        value: String,
        /// A description of the valid values.
        valid: String,
    },
    /// A roadmap write was refused because the plan repo's `rdm.toml` is
    /// not valid TOML. rdm writes a roadmap's `phases` and `dependencies` as
    /// `rdm:` links, which need `min_rdm_version` raised in `rdm.toml` so an
    /// older rdm refuses the repo instead of misreading them; with the file
    /// unparseable that floor cannot be raised, so nothing is written.
    LinksFloorConfigParse {
        /// The config file's path, relative to the plan repo root.
        path: String,
        /// Why the file failed to parse.
        source: toml::de::Error,
    },
    /// The plan repo's `rdm.toml` declares a `min_rdm_version` newer than
    /// the running rdm, so this binary refuses to read or write it.
    RepoRequiresNewerRdm {
        /// The minimum version, as spelled in `rdm.toml`.
        required: String,
        /// The running rdm's version.
        running: String,
    },
    /// A key was used with a project scope (`[projects.<name>]`,
    /// `rdm config ... --project`) but is not one of
    /// [`crate::config::PROJECT_SCOPABLE_KEYS`].
    KeyNotProjectScopable {
        /// The configuration key.
        key: String,
    },
    /// A configuration key is not one of [`crate::config::KNOWN_KEYS`].
    UnknownConfigKey {
        /// The key that was given.
        key: String,
    },
    /// A configuration key is one rdm once read and no longer does (see
    /// [`crate::config::RETIRED_KEYS`]), so there is nothing to get or set.
    RetiredConfigKey {
        /// The retired key.
        key: String,
    },
    /// A configuration key that only the global config may hold
    /// ([`crate::config::GLOBAL_ONLY_KEYS`]) was set in the repo config or a
    /// project's overrides.
    ConfigKeyGlobalOnly {
        /// The global-only key.
        key: String,
    },
    /// A boolean configuration value is not the literal `true` or `false`.
    InvalidConfigBool {
        /// The value that was given.
        value: String,
    },
    /// `dispatch.verify` was set to an empty (or whitespace-only) command,
    /// which would silently disable verification.
    EmptyVerifyCommand,
    /// A `server.quick_filters` value is not in the `Label:tag,...` form.
    InvalidQuickFilters {
        /// The value that was given.
        value: String,
    },
    /// A `min_rdm_version` newer than the running rdm was refused: the
    /// write would make this rdm refuse every later command on the repo,
    /// including the one that undoes it.
    MinRdmVersionTooNew {
        /// The value that was given.
        value: String,
        /// The running rdm's version.
        running: String,
    },
    /// `rdm ext untrust` named an extension the global config does not
    /// trust.
    ExtensionNotTrusted {
        /// The extension's name.
        name: String,
    },
    /// A plan repo's `rdm.toml` declares a key under `[extensions]` other
    /// than `required`: a repo may require an extension, but never name the
    /// path or command that runs one.
    RepoExtensionKeyNotAllowed {
        /// The key, spelled `extensions.<key>`.
        key: String,
    },
    /// A git operation failed.
    Git(String),
    /// The revision exists, but the requested path is not present in that
    /// revision (e.g. the file was added later or deleted at that point).
    BodyAtRevisionMissing {
        /// The relative path that was requested.
        path: String,
        /// The revision (commit SHA) that was searched.
        sha: String,
    },
    /// The requested revision does not exist in the backing store.
    RevisionUnknown {
        /// The revision (commit SHA) that could not be resolved.
        sha: String,
    },
    /// The storage backend has no notion of history (e.g. an unborn HEAD or a
    /// backend that opted out of revision-scoped reads).
    HistoryUnavailable,
    /// An update tried to replace a non-empty body with an empty string
    /// without an explicit opt-in. Callers must use [`BodyUpdate::Clear`] to
    /// confirm the clobber (the CLI exposes this as `--clear-body`, the
    /// HTTP surface as `clear_body: true`).
    ///
    /// [`BodyUpdate::Clear`]: crate::ops::BodyUpdate::Clear
    BodyClobberRefused,
    /// A title update carried an empty or whitespace-only value. Titles are
    /// required and cannot be cleared; callers must pass a non-empty title (or
    /// omit the update to leave the existing title unchanged). The CLI exposes
    /// this as `--title`.
    EmptyTitle,
    /// A tag that trims to nothing was given where a tag is required, such
    /// as the new name of a [`tags::rename`](crate::tags::rename). Holds the
    /// tag as given.
    InvalidTag(String),
    /// A `phase update --start-commit`/`task update --start-commit` targeted
    /// an item that already has a recorded `started_head`. The field is
    /// write-once: the new value is rejected and the existing one — what
    /// `review source` uses — is left untouched.
    StartHeadAlreadyRecorded {
        /// The already-recorded value.
        existing: String,
    },
    /// An update request set both a value and its `clear_*` flag for the same
    /// field — for example `--body` together with `--clear-body`. The two are
    /// contradictory; pass exactly one.
    ConflictingUpdate {
        /// The field name (`"body"`, `"priority"`, `"tags"`, or `"source"`).
        field: String,
    },
    /// A project source update named no change to make: neither a repository
    /// locator, nor a default branch, nor a request to clear the source.
    ProjectSourceUpdateEmpty(String),
    /// A project source update supplied only a default branch, and the project
    /// has no configured source repository for that branch to belong to.
    ProjectSourceRepoMissing(String),
    /// A conditional estimate targeted a changed phase or an already-set estimate.
    PhaseEstimateConflict(String),
    /// A staged write was derived from content another process has since
    /// changed, so flushing it would silently drop that other work.
    ///
    /// Raised by the filesystem store's flush precondition *before* anything
    /// is written: the whole flush is refused, all-or-nothing, and the staged
    /// changes stay staged. The fix is always to re-run the command so it
    /// re-reads the current content.
    StaleWrite {
        /// The item, in the `task/<slug>` vocabulary users already know.
        item: String,
        /// The store-relative path, for the case where the item name alone is
        /// not enough to locate it.
        path: String,
    },
    /// A path this changeset journaled has since been overwritten by another
    /// session, so committing it would land the other session's bytes under
    /// this changeset's message.
    ///
    /// The commit-time half of the same content check: the flush precondition
    /// covers a write derived from a stale read; this covers the window
    /// between a successful flush and the scoped commit that lands it.
    ChangesetPathOverwritten {
        /// The item, in the `task/<slug>` vocabulary users already know.
        item: String,
        /// The store-relative path.
        path: String,
    },
    /// A path this changeset journaled a *deletion* of is present on disk
    /// again at commit time, so another session recreated it and applying the
    /// delete would destroy their content.
    ///
    /// The delete-side half of the same commit-time content check that raises
    /// [`Error::ChangesetPathOverwritten`] for writes. It is a distinct
    /// variant because "overwritten" describes the wrong side of a delete:
    /// nothing this changeset wrote was overwritten — the path this changeset
    /// left *absent* was refilled by someone else.
    ///
    /// The reference point is the **working tree at commit time**, never HEAD.
    /// A session that deletes a path leaves it absent, so absent means "still
    /// as I left it" and present means "someone else has been here". A HEAD
    /// basis would instead refuse a session's own multi-command uncommitted
    /// batch, which is the batching workflow rdm prescribes.
    ChangesetDeletePathRecreated {
        /// The item, in the `task/<slug>` vocabulary users already know.
        item: String,
        /// The store-relative path.
        path: String,
    },
    /// A write was refused before it was staged, by a rule it is subject to
    /// (an extension subscribed to `pre-write`). Nothing was staged.
    WriteRefused {
        /// The store-relative path that was to be written or deleted.
        path: String,
        /// Why it was refused.
        reason: String,
    },
    /// The plan repo root could not be determined from any source in the
    /// priority chain (explicit override, global config `root`, XDG data dir).
    RootNotDetermined,
    /// `~` was used in a path but `$HOME` is not set.
    HomeNotSet {
        /// The underlying error from reading the `HOME` environment variable.
        source: std::env::VarError,
    },
    /// Failed to resolve a path to an absolute, normalized form.
    PathResolutionFailed {
        /// The path that could not be resolved.
        path: std::path::PathBuf,
        /// The underlying I/O error from [`std::path::absolute`].
        source: std::io::Error,
    },
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Io(e) => write!(f, "I/O error: {e}"),
            Error::InvalidStoredChangeRevision { field, value } => write!(
                f,
                "invalid stored change {field} {value:?}: restore a full resolved commit SHA (40 lowercase ASCII hexadecimal characters)"
            ),
            Error::InvalidChangeRevisionInput(value) => write!(
                f,
                "invalid change revision {value:?}: a revision must not start with '-'"
            ),
            Error::FrontmatterParse(e) => {
                if e.document().is_some() {
                    write!(f, "failed to parse frontmatter in {e}")
                } else {
                    write!(f, "failed to parse frontmatter: {e}")
                }
            }
            Error::FrontmatterMissing => {
                write!(f, "document is missing frontmatter delimiters (---)")
            }
            Error::ConfigParse(e) => write!(f, "failed to parse config: {e}"),
            Error::ConfigNotFound => write!(f, "rdm.toml not found — run `rdm init` first"),
            Error::AlreadyInitialized => {
                write!(f, "plan repo is already initialized (rdm.toml exists)")
            }
            Error::ProjectNotFound(name) => {
                write!(
                    f,
                    "project not found: {name} — create it with `rdm project create`"
                )
            }
            Error::RoadmapNotFound(name) => {
                write!(
                    f,
                    "roadmap not found: {name} — create it with `rdm roadmap create`"
                )
            }
            Error::PhaseNotFound(name) => {
                write!(f, "phase not found: {name}")
            }
            Error::TaskNotFound(name) => {
                write!(f, "task not found: {name}")
            }
            Error::TaskAlreadyConsolidated(slug) => {
                write!(
                    f,
                    "task '{slug}' is already terminal and cannot be consolidated into a roadmap"
                )
            }
            Error::TaskMergeIntoSelf(slug) => {
                write!(
                    f,
                    "cannot merge task '{slug}' into itself — remove it from --from"
                )
            }
            Error::TaskMergeNoSources => {
                write!(
                    f,
                    "no source tasks to merge — pass at least one --from <slug>"
                )
            }
            Error::PlanNotFound(slug) => {
                write!(
                    f,
                    "plan not found: {slug} — list existing plans with `rdm plan list`"
                )
            }
            Error::DocumentNotFound(label) => write!(f, "document not found: {label}"),
            Error::PlanExists(slug) => {
                write!(
                    f,
                    "plan '{slug}' already exists — choose a different slug, or supersede it with `rdm plan create <new-slug> --supersedes plan/{slug}`"
                )
            }
            Error::PlanImplementsMissing(msg) => {
                write!(
                    f,
                    "plan target not found: {msg} — pass --implements with an existing phase or task"
                )
            }
            Error::PlanImplementsInvalidKind(label) => {
                write!(
                    f,
                    "'{label}' cannot be implemented by a plan — pass --implements phase/<roadmap>/<stem-or-number> or --implements task/<slug>"
                )
            }
            Error::ReviewImplementsInvalidKind(label) => {
                write!(
                    f,
                    "'{label}' is not an implementation plan — pass --implements rdm:plan/<slug>"
                )
            }
            Error::ReviewImplementsNotApplicable(label) => {
                write!(
                    f,
                    "--implements records which plan a reviewed *change* implements, so it does not apply to a review of '{label}' — start the review with --on change/<sha> to use it"
                )
            }
            Error::ReviewImplementsNoApprovedPlan(item) => {
                write!(
                    f,
                    "no approved plan for {item} — pass --implements rdm:plan/<slug>, or approve one (`rdm plan list --implements {item}`)"
                )
            }
            Error::ReviewImplementsAmbiguous { item, candidates } => {
                write!(
                    f,
                    "{item} has {} approved plans, so the implemented plan is ambiguous — pass --implements with one of: {}",
                    candidates.len(),
                    candidates.join(", ")
                )
            }
            Error::ReviewSourceItemMismatch { expected, found } => {
                write!(
                    f,
                    "this worktree probe is bound to {expected}, but was asked about {found} — \
                     re-bind the probe to the item being inspected (one probe answers for one \
                     review source)"
                )
            }
            Error::ReviewSourceBranchChanged {
                path,
                expected,
                found,
            } => {
                write!(
                    f,
                    "the registered checkout {path} was registered on branch '{expected}' but is \
                     now on '{found}' — run `git switch {expected}` in it, or re-register the \
                     checkout with `rdm worktree add`"
                )
            }
            Error::ReviewSourceDetached { path, expected } => {
                write!(
                    f,
                    "the registered checkout {path} is in detached-HEAD state; it was \
                     registered on branch '{expected}' — run `git switch {expected}` in it, or \
                     re-register the checkout with `rdm worktree add`"
                )
            }
            Error::PlanSupersedesMissing(slug) => {
                write!(
                    f,
                    "superseded plan not found: {slug} — pass --supersedes plan/<slug> naming an existing plan"
                )
            }
            Error::PlanSupersedesInvalidKind(label) => {
                write!(
                    f,
                    "'{label}' is not a plan and cannot be superseded — pass --supersedes plan/<slug> naming an existing plan"
                )
            }
            Error::PlanSupersedesSelf(slug) => {
                write!(
                    f,
                    "plan '{slug}' cannot supersede itself — drop --supersedes, or name a different plan"
                )
            }
            Error::ReviewNotFound(id) => {
                write!(f, "review not found: {id}")
            }
            Error::InvalidReviewTargetRef(reference) => {
                write!(
                    f,
                    "invalid review target '{reference}' — expected roadmap/<slug>, phase/<roadmap-slug>/<stem-or-number>, task/<slug>, plan/<slug>, or change/<head-sha>"
                )
            }
            Error::InvalidBacklinkTarget { reference, reason } => {
                write!(f, "invalid backlinks target '{reference}': {reason}")
            }
            Error::ChangeTargetHasNoDocument(label) => {
                write!(
                    f,
                    "'{label}' names commits in the source repository, not a document in the plan repo — its comment anchors resolve through `rdm review show`, and its code is linked with rdm:src/<path>@<sha>"
                )
            }
            Error::UnregisteredKind(label) => {
                write!(f, "'{label}' names a kind of document rdm does not know")
            }
            Error::ChangePathNotInRevision { path, rev } => {
                write!(
                    f,
                    "'{path}' does not exist at {rev} — check the path (it is relative to the source repository root), or omit --path/--quote for a whole-change comment"
                )
            }
            Error::ChangePathNotLinkable { path, delimiter } => {
                write!(
                    f,
                    "source path '{path}' contains '{delimiter}', which the rdm:src/<path>@<rev>#L<n> permalink grammar reserves — the anchor could not be linked back to the file; rename the file, or omit --path/--quote for a whole-change comment"
                )
            }
            Error::SourceRevisionNotFound { rev, location } => match location {
                Some(location) => write!(
                    f,
                    "'{rev}' does not name a commit in the source repository (read from {location}) — fetch it, or name a revision this checkout has"
                ),
                None => write!(
                    f,
                    "'{rev}' does not name a commit in the source repository — fetch it, or name a revision this checkout has"
                ),
            },
            Error::SourcePathNotFound { path, rev } => {
                write!(
                    f,
                    "'{path}' does not exist at {rev} in the source repository — check the path (it is relative to the source repository root)"
                )
            }
            Error::SourcePathNotAFile { path, rev, found } => {
                let noun = match found {
                    crate::source::SourceObjectKind::Tree => "a directory",
                    crate::source::SourceObjectKind::Gitlink => "a submodule",
                    crate::source::SourceObjectKind::Blob => "not a file",
                };
                write!(f, "'{path}' is {noun} at {rev} — name a file")
            }
            Error::DuplicateSlug(slug) => {
                write!(f, "'{slug}' already exists — choose a different name")
            }
            Error::ReservedRoadmapSlug(slug) => {
                write!(
                    f,
                    "'{slug}' is a reserved prefix and cannot be used as a roadmap slug"
                )
            }
            Error::CyclicDependency(msg) => {
                write!(f, "cyclic dependency: {msg}")
            }
            Error::ProjectNotSpecified => {
                write!(
                    f,
                    "no project specified — use --project or set default_project in rdm.toml"
                )
            }
            Error::ConfigSerialize(e) => write!(f, "failed to serialize config: {e}"),
            Error::InvalidPath(msg) => write!(f, "invalid path: {msg}"),
            Error::InvalidPhaseSelection(msg) => {
                write!(f, "invalid phase selection: {msg}")
            }
            Error::RoadmapHasIncompletePhases(slug) => {
                write!(
                    f,
                    "roadmap '{slug}' has incomplete phases — pass --force to archive anyway"
                )
            }
            Error::LinksFloorConfigParse { path, source } => {
                write!(
                    f,
                    "refused to write the roadmap: rdm writes roadmap phases and dependencies as rdm: links, which need min_rdm_version raised in {path} at the plan repo root, but {path} is not valid TOML so rdm could not raise it; fix the TOML syntax in {path} and retry\n{source}"
                )
            }
            Error::RepoRequiresNewerRdm { required, running } => {
                write!(
                    f,
                    "this plan repo requires rdm {required} or newer (min_rdm_version in rdm.toml), but this is rdm {running}; upgrade rdm to use it"
                )
            }
            Error::InvalidConfigValue { key, value, valid } => {
                write!(
                    f,
                    "invalid value '{value}' for '{key}' — valid values: {valid}"
                )
            }
            Error::KeyNotProjectScopable { key } => write!(
                f,
                "'{key}' cannot be set per project — project-scopable keys: {}",
                crate::config::PROJECT_SCOPABLE_KEYS.join(", ")
            ),
            Error::UnknownConfigKey { key } => write!(
                f,
                "unknown config key: {key} — valid keys: {}",
                crate::config::KNOWN_KEYS.join(", ")
            ),
            Error::RetiredConfigKey { key } => write!(
                f,
                "config key '{key}' is retired: it no longer has any effect, so there \
                 is nothing to get or set. A config file that still sets it loads \
                 normally; the line can be deleted from rdm.toml and the global config."
            ),
            Error::ConfigKeyGlobalOnly { key } => {
                write!(f, "'{key}' can only be set in global config — use --global")
            }
            Error::InvalidConfigBool { value } => {
                write!(f, "invalid boolean value: {value} — use 'true' or 'false'")
            }
            Error::EmptyVerifyCommand => write!(
                f,
                "'dispatch.verify' requires a non-empty command — it is run once per \
                 implementation attempt and its exit code gates the phase, so an empty \
                 value would silently disable verification. Pass the single command to \
                 run (e.g. 'bash scripts/ci.sh'), or delete the 'dispatch.verify' line \
                 from rdm.toml to remove the setting."
            ),
            Error::InvalidQuickFilters { value } => write!(
                f,
                "invalid value '{value}' for 'server.quick_filters' — use the \
                 'Label:tag,Label2:tag2' form (e.g. 'Bug:bug,Refactor:refactor'); \
                 pass an empty string to clear all chips"
            ),
            Error::MinRdmVersionTooNew { value, running } => write!(
                f,
                "refusing to set min_rdm_version to {value}: it is newer than this rdm \
                 ({running}), which would then refuse every command on this repo; \
                 check the value, or run a newer rdm to set it"
            ),
            Error::ExtensionNotTrusted { name } => write!(
                f,
                "extension '{name}' is not trusted — list the trusted extensions with \
                 `rdm ext list`"
            ),
            Error::RepoExtensionKeyNotAllowed { key } => write!(
                f,
                "'{key}' is not allowed in rdm.toml: a plan repo may only declare \
                 [extensions.required] <name> = \"<version range>\", never the path or \
                 command that runs an extension; trust an executable in your own config \
                 with `rdm ext trust <name> --path <executable>`"
            ),
            Error::Git(msg) => write!(f, "git error: {msg}"),
            Error::BodyAtRevisionMissing { path, sha } => {
                write!(f, "path '{path}' is not present at revision {sha}")
            }
            Error::RevisionUnknown { sha } => {
                write!(f, "revision '{sha}' is not known to the store")
            }
            Error::HistoryUnavailable => {
                write!(
                    f,
                    "the store has no history available (unborn HEAD or backend without revision support)"
                )
            }
            Error::BodyClobberRefused => {
                write!(
                    f,
                    "refusing to overwrite non-empty body with an empty value without explicit opt-in"
                )
            }
            Error::EmptyTitle => {
                write!(
                    f,
                    "title cannot be empty or whitespace-only — pass a non-empty --title (omit --title to leave the existing title unchanged)"
                )
            }
            Error::InvalidTag(tag) => {
                write!(f, "invalid tag '{tag}': a tag cannot be empty")
            }
            Error::StartHeadAlreadyRecorded { existing } => write!(
                f,
                "started_head is already recorded as '{existing}' and is write-once — the new \
                 value was not written; that recorded value is what `review source` uses"
            ),
            Error::ConflictingUpdate { field } => {
                write!(f, "cannot set both '{field}' and 'clear_{field}'")
            }
            Error::ProjectSourceUpdateEmpty(name) => write!(
                f,
                "nothing to update for project '{name}'; pass --source-repo <locator>, --source-branch <branch>, or --clear-source"
            ),
            Error::ProjectSourceRepoMissing(name) => write!(
                f,
                "project '{name}' has no source repository configured; pass --source-repo <locator> alongside --source-branch"
            ),
            Error::PhaseEstimateConflict(stem) => write!(
                f,
                "conditional estimate refused for '{stem}': phase changed or difficulty/model is already set; read the phase again before estimating"
            ),
            Error::StaleWrite { item, path } => {
                write!(
                    f,
                    "refusing to write {item}: it changed on disk after this command read it \
                     (another session wrote it concurrently). Nothing was written — re-run the \
                     command so your change applies on top of the current content. Path: {path}"
                )
            }
            Error::ChangesetPathOverwritten { item, path } => {
                write!(
                    f,
                    "refusing to commit {item}: another session overwrote it after this changeset \
                     wrote it, so committing would land their content under your message. Nothing \
                     was committed — re-running the command that produced your change will fold in \
                     whatever content is on disk now (which may be that other session's \
                     already-landed edit) before committing under your message; re-read the item \
                     first if that is not what you want. Path: {path}"
                )
            }
            Error::ChangesetDeletePathRecreated { item, path } => {
                write!(
                    f,
                    "refusing to commit the deletion of {item}: it is present on disk again, so \
                     another session recreated it after this changeset deleted it — committing \
                     would destroy their content. Nothing was committed — re-read the item (it \
                     exists again) and re-run your delete if it is still right, then commit. \
                     Path: {path}"
                )
            }
            Error::WriteRefused { path, reason } => write!(
                f,
                "refused to write {path} before it was staged: {reason}. Nothing was staged — \
                 address the refusal and re-run the command"
            ),
            Error::RootNotDetermined => {
                write!(
                    f,
                    "cannot determine plan repo location — set RDM_ROOT, \
                     or add root to ~/.config/rdm/config.toml"
                )
            }
            Error::HomeNotSet { .. } => {
                write!(f, "~ used in path but $HOME is not set")
            }
            Error::PathResolutionFailed { path, .. } => {
                write!(f, "failed to resolve path: {}", path.display())
            }
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Io(e) => Some(e),
            // `Display` already writes the whole of a frontmatter error —
            // document, problem and position — so handing the payload on as
            // a source would make a chain print all three twice.
            Error::FrontmatterParse(_) => None,
            Error::ConfigParse(e) => Some(e),
            Error::ConfigSerialize(e) => Some(e),
            Error::PathResolutionFailed { source, .. } => Some(source),
            Error::HomeNotSet { source } => Some(source),
            _ => None,
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

impl From<toml::de::Error> for Error {
    fn from(e: toml::de::Error) -> Self {
        Error::ConfigParse(e)
    }
}

impl From<toml::ser::Error> for Error {
    fn from(e: toml::ser::Error) -> Self {
        Error::ConfigSerialize(e)
    }
}

impl From<rdm_kernel::Error> for Error {
    /// Converts a kernel error into its like-named variant, with the same
    /// payload and the same message. A view check's refusal converts back
    /// into the error the check raised.
    fn from(e: rdm_kernel::Error) -> Self {
        use rdm_kernel::Error as K;
        match e {
            K::Io(e) => Error::Io(e),
            K::InvalidPath(msg) => Error::InvalidPath(msg),
            K::Git(msg) => Error::Git(msg),
            K::BodyAtRevisionMissing { path, sha } => Error::BodyAtRevisionMissing { path, sha },
            K::RevisionUnknown { sha } => Error::RevisionUnknown { sha },
            K::HistoryUnavailable => Error::HistoryUnavailable,
            K::StaleWrite { item, path } => Error::StaleWrite { item, path },
            K::ChangesetPathOverwritten { item, path } => {
                Error::ChangesetPathOverwritten { item, path }
            }
            K::ChangesetDeletePathRecreated { item, path } => {
                Error::ChangesetDeletePathRecreated { item, path }
            }
            K::InvalidRevisionInput(value) => Error::InvalidChangeRevisionInput(value),
            K::WriteRefused { path, reason } => Error::WriteRefused { path, reason },
            K::FrontmatterParse(e) => Error::FrontmatterParse(e),
            K::FrontmatterMissing => Error::FrontmatterMissing,
            K::InvalidTag(tag) => Error::InvalidTag(tag),
            // A view check rdm-core registered raised one of rdm-core's own
            // errors: hand back exactly that error. A check registered by
            // anything else — nothing does today — has no core variant of
            // its own, so it surfaces as an I/O error carrying it.
            K::ViewRefused(refusal) => match refusal.into_inner().downcast::<Error>() {
                Ok(own) => *own,
                Err(other) => Error::Io(std::io::Error::other(other)),
            },
        }
    }
}

/// A convenient `Result` type for rdm-core.
pub type Result<T> = std::result::Result<T, Error>;

#[cfg(test)]
mod tests {
    use super::{Error, FrontmatterError};

    const TASK_FILE: &str = "projects/demo/tasks/fix-login.md";

    #[test]
    fn a_frontmatter_error_displays_its_document_problem_and_position() {
        let problem = FrontmatterError::new("unknown variant `nearly`", Some((4, 9)));
        assert_eq!(
            problem.to_string(),
            "unknown variant `nearly` at line 4, column 9"
        );
        assert_eq!(
            problem.in_document(TASK_FILE).to_string(),
            format!("{TASK_FILE}: unknown variant `nearly` at line 4, column 9")
        );
        // A problem the reader gave no position for.
        assert_eq!(
            FrontmatterError::new("could not be written", None)
                .in_document(TASK_FILE)
                .to_string(),
            format!("{TASK_FILE}: could not be written")
        );
    }

    /// A caller that prints an error with its sources, as the CLI does, must
    /// not see the document, the problem and the position a second time.
    #[test]
    fn a_frontmatter_parse_error_and_its_sources_say_everything_once() {
        let err = Error::FrontmatterParse(
            FrontmatterError::new("unknown variant `nearly`", Some((4, 9))).in_document(TASK_FILE),
        );

        let mut chain = err.to_string();
        let mut source = std::error::Error::source(&err);
        while let Some(cause) = source {
            chain.push_str(": ");
            chain.push_str(&cause.to_string());
            source = cause.source();
        }

        assert_eq!(
            chain,
            format!(
                "failed to parse frontmatter in {TASK_FILE}: unknown variant `nearly` at line 4, \
                 column 9"
            )
        );
    }

    /// Every kernel error crosses into rdm-core as the like-named variant and
    /// prints exactly what it printed as a kernel error.
    #[test]
    fn every_kernel_error_converts_to_its_like_named_variant_with_the_same_message() {
        use rdm_kernel::Error as K;
        let label = || ("task/a".to_string(), "projects/p/tasks/a.md".to_string());
        type IsLikeNamed = fn(&Error) -> bool;
        let cases: Vec<(K, IsLikeNamed)> = vec![
            (K::Io(std::io::Error::other("disk")), |e| {
                matches!(e, Error::Io(_))
            }),
            (K::InvalidPath("bad".to_string()), |e| {
                matches!(e, Error::InvalidPath(_))
            }),
            (K::Git("boom".to_string()), |e| matches!(e, Error::Git(_))),
            (
                K::BodyAtRevisionMissing {
                    path: "a.md".to_string(),
                    sha: "abc".to_string(),
                },
                |e| matches!(e, Error::BodyAtRevisionMissing { .. }),
            ),
            (
                K::RevisionUnknown {
                    sha: "abc".to_string(),
                },
                |e| matches!(e, Error::RevisionUnknown { .. }),
            ),
            (K::HistoryUnavailable, |e| {
                matches!(e, Error::HistoryUnavailable)
            }),
            (
                {
                    let (item, path) = label();
                    K::StaleWrite { item, path }
                },
                |e| matches!(e, Error::StaleWrite { .. }),
            ),
            (
                {
                    let (item, path) = label();
                    K::ChangesetPathOverwritten { item, path }
                },
                |e| matches!(e, Error::ChangesetPathOverwritten { .. }),
            ),
            (
                {
                    let (item, path) = label();
                    K::ChangesetDeletePathRecreated { item, path }
                },
                |e| matches!(e, Error::ChangesetDeletePathRecreated { .. }),
            ),
            (
                K::FrontmatterParse(
                    FrontmatterError::new("unknown variant `nearly`", Some((4, 9)))
                        .in_document(TASK_FILE),
                ),
                |e| matches!(e, Error::FrontmatterParse(_)),
            ),
            (
                K::FrontmatterParse(FrontmatterError::new("bad", None)),
                |e| matches!(e, Error::FrontmatterParse(_)),
            ),
            (K::InvalidRevisionInput("--output=x".to_string()), |e| {
                matches!(e, Error::InvalidChangeRevisionInput(_))
            }),
            (K::FrontmatterMissing, |e| {
                matches!(e, Error::FrontmatterMissing)
            }),
            (
                K::WriteRefused {
                    path: TASK_FILE.to_string(),
                    reason: "extension `guard` refused it".to_string(),
                },
                |e| matches!(e, Error::WriteRefused { .. }),
            ),
            (K::InvalidTag(" ".to_string()), |e| {
                matches!(e, Error::InvalidTag(_))
            }),
            (
                K::ViewRefused(rdm_kernel::ViewError::new(Error::TaskNotFound(
                    "fix-login".to_string(),
                ))),
                |e| matches!(e, Error::TaskNotFound(slug) if slug == "fix-login"),
            ),
        ];
        for (kernel, is_like_named) in cases {
            let kernel_text = kernel.to_string();
            let core = Error::from(kernel);
            assert!(is_like_named(&core), "{kernel_text} converted to {core:?}");
            assert_eq!(core.to_string(), kernel_text);
        }

        // A refusal from a view check rdm-core did not register carries an
        // error rdm-core has no variant for: it crosses as an I/O error
        // holding that error.
        let foreign = K::ViewRefused(rdm_kernel::ViewError::new("refused by another check"));
        let Error::Io(io) = Error::from(foreign) else {
            panic!("a foreign refusal converts to Error::Io");
        };
        assert_eq!(
            io.get_ref().map(ToString::to_string).as_deref(),
            Some("refused by another check")
        );
    }

    /// The refusal is a user-facing message on the `rdm commit` path, so its
    /// two obligations — name the item, say what to do — are gated here rather
    /// than left to whoever last edited the wording.
    #[test]
    fn changeset_delete_path_recreated_message_names_the_item_and_the_remedy() {
        let rendered = Error::ChangesetDeletePathRecreated {
            item: "task/fix-bug".to_string(),
            path: "projects/demo/tasks/fix-bug.md".to_string(),
        }
        .to_string();

        assert!(
            rendered.contains("task/fix-bug"),
            "the message must name the item in the vocabulary users know: {rendered}"
        );
        assert!(
            rendered.contains("recreated"),
            "the message must say another session recreated the path: {rendered}"
        );
        assert!(
            rendered.to_lowercase().contains("nothing was committed"),
            "the message must state that nothing landed: {rendered}"
        );
        assert!(
            rendered.contains("re-run your delete"),
            "the message must state the remedy: {rendered}"
        );
        assert!(
            rendered.contains("projects/demo/tasks/fix-bug.md"),
            "the raw path is the fallback locator: {rendered}"
        );
    }

    /// Wrapping a long `write!` literal across source lines without a `\`
    /// continuation bakes the source indentation into the message, so the
    /// rendered text carries a mid-sentence run of raw spaces. `cargo fmt`
    /// never touches string-literal contents and every other assertion on
    /// these messages is a `contains` over an intact substring, so nothing
    /// else in the suite notices. Every gate refusal and every review-source
    /// mismatch is operator-facing (CLI stderr, and the server's 409
    /// problem-detail body), so the rendering is gated here for all of them
    /// at once rather than per message.
    #[test]
    fn operator_facing_gate_and_review_source_messages_render_without_space_runs() {
        let rendered: Vec<(&str, String)> = vec![
            (
                "ReviewSourceItemMismatch",
                Error::ReviewSourceItemMismatch {
                    expected: "task/foo".to_string(),
                    found: "task/bar".to_string(),
                }
                .to_string(),
            ),
            (
                "ReviewSourceBranchChanged",
                Error::ReviewSourceBranchChanged {
                    path: "/wt/foo".to_string(),
                    expected: "roadmap/foo".to_string(),
                    found: "main".to_string(),
                }
                .to_string(),
            ),
            (
                "ReviewSourceDetached",
                Error::ReviewSourceDetached {
                    path: "/wt/foo".to_string(),
                    expected: "roadmap/foo".to_string(),
                }
                .to_string(),
            ),
            (
                "ChangePathNotLinkable",
                Error::ChangePathNotLinkable {
                    path: "src/a@b.rs".to_string(),
                    delimiter: '@',
                }
                .to_string(),
            ),
            (
                "SourceRevisionNotFound (named location)",
                Error::SourceRevisionNotFound {
                    rev: "main".to_string(),
                    location: Some("/srv/source".to_string()),
                }
                .to_string(),
            ),
            (
                "SourceRevisionNotFound (no location)",
                Error::SourceRevisionNotFound {
                    rev: "main".to_string(),
                    location: None,
                }
                .to_string(),
            ),
            (
                "SourcePathNotFound",
                Error::SourcePathNotFound {
                    path: "src/nope.rs".to_string(),
                    rev: "a".repeat(40),
                }
                .to_string(),
            ),
            (
                "SourcePathNotAFile",
                Error::SourcePathNotAFile {
                    path: "src".to_string(),
                    rev: "a".repeat(40),
                    found: crate::source::SourceObjectKind::Tree,
                }
                .to_string(),
            ),
        ];

        for (name, message) in &rendered {
            assert!(
                !message.contains("  "),
                "{name} renders a run of consecutive spaces — rejoin the write! literal or use a \\ \
                 line continuation: {message:?}"
            );
            assert!(
                !message.contains('\n'),
                "{name} renders an embedded newline, which breaks single-line CLI stderr and the \
                 server's problem-detail body: {message:?}"
            );
        }
    }
}
