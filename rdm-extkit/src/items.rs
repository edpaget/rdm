//! How an extension reaches plan items it does not own: only through the
//! host's item operations, never by reading the store, so whichever
//! extensions serve roadmaps, phases and tasks answer for them.
//!
//! [`Calls`] is one way to make an operation call: from inside an
//! operation, through its [`HostStore`]; from outside one, as a top-level
//! call ([`TopLevel`]), or — for a direct caller that also writes, such as
//! an `rdm` command — joined to the caller's open mutation ([`Hosted`]).
//! [`PlanItems`] answers the questions an extension asks of an item — does
//! it exist (resolving a phase number to its stem), is it done, what
//! `started_head` did it record, what does a task say — each with one item
//! operation.
//!
//! Each question reads the item alone — `phase.get`, `task.get`,
//! `roadmap.get` — so a document elsewhere in the project that does not
//! parse (a sibling phase, a plan) cannot fail it. Only a roadmap's
//! done-ness and progress read more: its own phases, through
//! `roadmap.show`. A phase number is resolved against its roadmap's phases.
//! A project's tasks are read in one call: `task.records` (every task with
//! its body and stamps) or `task.list` (the filtered summaries); its
//! roadmaps, each with its computed status and its phases, likewise:
//! `roadmap.records`; its reviews, each as recorded, likewise:
//! `review.records`; the change reviews that approve an item likewise:
//! `gate.approvals`. The plans implementing an item are read through
//! `plan.list`, and a submitted review's verdict is applied to its plan
//! through `plan.apply-verdict`. A phase's review stamp is written through
//! `phase.stamp-review`, a task's consolidation into a phase through
//! `task.fold-into`.
//!
//! An item that does not exist is the serving extension's own `not-found`
//! error ([`is_absent`]). Every other failure — the item's document does
//! not parse, no extension offers the operation — is passed on as the
//! operation reported it, never read as the item's absence.
//!
//! A function that reads or writes an item it does not own takes
//! `store: &mut S where S: Store + Calls` (`VersionedStore + Calls` when it
//! needs history) and reads through `PlanItems::new(&mut *store)` before its
//! first write: inside an operation `S` is the operation's [`HostStore`];
//! a direct caller hands it a [`Hosted`].

use jiff::civil::Date;
use rdm_core::item_ref::ItemRef;
use rdm_core::json::PlanRefJson;
use rdm_core::model::{Difficulty, ModelTier, Priority, ReviewGuidance, ReviewTarget};
use rdm_host::{CallContext, ErrorClass, ExtensionError, ExtensionHost, HostStore, Ports};
use rdm_kernel::kind::{KindRegistry, Lifecycle};
use rdm_kernel::store::{DirEntry, RelPath, Revision, Store, VersionedStore};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// One way to call a host operation.
pub trait Calls {
    /// Runs operation `op` on `input`, returning its output.
    ///
    /// # Errors
    ///
    /// The operation's failure, as an operation reports it.
    fn call(&mut self, op: &str, input: Value) -> Result<Value, ExtensionError>;

    /// The registry of the kinds the host these calls reach assembled: how
    /// a caller that is not a kind's owner finds that kind's documents
    /// (`kinds().doc_path(&item.doc_ref(), project)`) without naming the
    /// owner's path builders.
    fn kinds(&self) -> &KindRegistry;
}

impl<T: Calls + ?Sized> Calls for &mut T {
    fn call(&mut self, op: &str, input: Value) -> Result<Value, ExtensionError> {
        (**self).call(op, input)
    }

    fn kinds(&self) -> &KindRegistry {
        (**self).kinds()
    }
}

/// A nested call, from inside an operation.
impl Calls for HostStore<'_> {
    fn call(&mut self, op: &str, input: Value) -> Result<Value, ExtensionError> {
        self.host().call(op, input).map_err(ExtensionError::from)
    }

    fn kinds(&self) -> &KindRegistry {
        self.host_ref().kinds()
    }
}

/// Top-level calls on a host over a store, each one call of its own with
/// no workspace attached: how a caller outside any operation, with nothing
/// staged, reads items.
pub struct TopLevel<'a, 'k, S> {
    host: &'a mut ExtensionHost<'k>,
    store: &'a mut S,
    context: CallContext,
}

impl<'a, 'k, S> TopLevel<'a, 'k, S> {
    /// Calls on `host` over `store`, each under `context`.
    pub fn new(
        host: &'a mut ExtensionHost<'k>,
        store: &'a mut S,
        context: CallContext,
    ) -> TopLevel<'a, 'k, S> {
        TopLevel {
            host,
            store,
            context,
        }
    }
}

impl<S: VersionedStore> Calls for TopLevel<'_, '_, S> {
    fn call(&mut self, op: &str, input: Value) -> Result<Value, ExtensionError> {
        self.host
            .call(Ports::new(&mut *self.store, &self.context), op, input)
            .map(|outcome| outcome.output)
            .map_err(ExtensionError::from)
    }

    fn kinds(&self) -> &KindRegistry {
        self.host.kinds()
    }
}

/// A store that is also a host: how a direct caller (an `rdm` command, an
/// rdm-server handler) hands a function both the store it writes and the
/// host it reads items through.
///
/// It is the store by delegation. Each operation call is a top-level call
/// over the same store, *joined* to the caller's open mutation: the call
/// never commits or discards the store itself. So a read-only call that
/// fails (an item `not-found`, on which the host discards) cannot drop
/// writes the caller already staged, and a mutating call's writes stay
/// staged with the caller's, flushed by the caller's own commit.
pub struct Hosted<'a, 'k, S> {
    store: &'a mut S,
    host: &'a mut ExtensionHost<'k>,
    context: CallContext,
}

impl<'a, 'k, S: VersionedStore> Hosted<'a, 'k, S> {
    /// `store`, with item operations called on `host` under `context`.
    pub fn new(
        store: &'a mut S,
        host: &'a mut ExtensionHost<'k>,
        context: CallContext,
    ) -> Hosted<'a, 'k, S> {
        Hosted {
            store,
            host,
            context,
        }
    }
}

impl<S: VersionedStore> Calls for Hosted<'_, '_, S> {
    fn call(&mut self, op: &str, input: Value) -> Result<Value, ExtensionError> {
        let mut joined = Joined(&mut *self.store);
        self.host
            .call(Ports::new(&mut joined, &self.context), op, input)
            .map(|outcome| outcome.output)
            .map_err(ExtensionError::from)
    }

    fn kinds(&self) -> &KindRegistry {
        self.host.kinds()
    }
}

impl<S: Store> Store for Hosted<'_, '_, S> {
    fn read(&self, path: &RelPath) -> rdm_kernel::Result<String> {
        self.store.read(path)
    }

    fn exists(&self, path: &RelPath) -> bool {
        self.store.exists(path)
    }

    fn list(&self, path: &RelPath) -> rdm_kernel::Result<Vec<DirEntry>> {
        self.store.list(path)
    }

    fn write(&mut self, path: &RelPath, content: String) -> rdm_kernel::Result<()> {
        self.store.write(path, content)
    }

    fn delete(&mut self, path: &RelPath) -> rdm_kernel::Result<()> {
        self.store.delete(path)
    }

    fn commit(&mut self) -> rdm_kernel::Result<()> {
        self.store.commit()
    }

    fn discard(&mut self) {
        self.store.discard();
    }

    fn modified(&self, path: &RelPath) -> rdm_kernel::Result<Option<std::time::SystemTime>> {
        self.store.modified(path)
    }
}

impl<S: VersionedStore> VersionedStore for Hosted<'_, '_, S> {
    fn head_sha(&self) -> rdm_kernel::Result<String> {
        self.store.head_sha()
    }

    fn fetch_body_at(&self, path: &RelPath, sha: &str) -> rdm_kernel::Result<String> {
        self.store.fetch_body_at(path, sha)
    }

    fn revisions_of(&self, path: &RelPath) -> rdm_kernel::Result<Vec<Revision>> {
        self.store.revisions_of(path)
    }

    fn resolve_revision(&self, rev: &str) -> rdm_kernel::Result<Option<String>> {
        self.store.resolve_revision(rev)
    }
}

/// The caller's store as a [`Hosted`] call sees it: everything delegated
/// but `commit` and `discard`, which the caller owns.
struct Joined<'s, S>(&'s mut S);

impl<S: Store> Store for Joined<'_, S> {
    fn read(&self, path: &RelPath) -> rdm_kernel::Result<String> {
        self.0.read(path)
    }

    fn exists(&self, path: &RelPath) -> bool {
        self.0.exists(path)
    }

    fn list(&self, path: &RelPath) -> rdm_kernel::Result<Vec<DirEntry>> {
        self.0.list(path)
    }

    fn write(&mut self, path: &RelPath, content: String) -> rdm_kernel::Result<()> {
        self.0.write(path, content)
    }

    fn delete(&mut self, path: &RelPath) -> rdm_kernel::Result<()> {
        self.0.delete(path)
    }

    /// The caller commits its whole mutation itself.
    fn commit(&mut self) -> rdm_kernel::Result<()> {
        Ok(())
    }

    /// The caller decides what becomes of its staged writes.
    fn discard(&mut self) {}

    fn modified(&self, path: &RelPath) -> rdm_kernel::Result<Option<std::time::SystemTime>> {
        self.0.modified(path)
    }
}

impl<S: VersionedStore> VersionedStore for Joined<'_, S> {
    fn head_sha(&self) -> rdm_kernel::Result<String> {
        self.0.head_sha()
    }

    fn fetch_body_at(&self, path: &RelPath, sha: &str) -> rdm_kernel::Result<String> {
        self.0.fetch_body_at(path, sha)
    }

    fn revisions_of(&self, path: &RelPath) -> rdm_kernel::Result<Vec<Revision>> {
        self.0.revisions_of(path)
    }

    fn resolve_revision(&self, rev: &str) -> rdm_kernel::Result<Option<String>> {
        self.0.resolve_revision(rev)
    }
}

/// Whether `identifier` is in the form of any of the `phase` kind's `stem`
/// aliases — a phase number, or a legacy `phase-<n>-<slug>` stem — so it
/// must be resolved through `phase.get` before it names a file.
#[must_use]
pub fn is_stem_alias(identifier: &str) -> bool {
    rdm_core::vocabulary::phase_stem_alias_form(identifier).is_some()
}

/// Whether `identifier` is a phase number: the `phase` kind's numeric
/// `stem` alias, standing for the phase whose `phase:` field holds it. A
/// number is never a stem.
#[must_use]
pub fn is_phase_number(identifier: &str) -> bool {
    matches!(
        rdm_core::vocabulary::phase_stem_alias_form(identifier),
        Some(rdm_kernel::kind::AliasForm::U32 { .. })
    )
}

/// Whether `err` is the serving extension's report that the item it was
/// asked for does not exist: class `not-found`, raised by the extension
/// (`roadmaps.phase-not-found`, `tasks.task-not-found`, …) rather than by
/// the host. The host's own `not-found` — no registered extension offers
/// the operation (`host.unknown-operation`) — says nothing about the item,
/// so it is a failure like any other.
#[must_use]
pub fn is_absent(err: &ExtensionError) -> bool {
    err.class == ErrorClass::NotFound && !err.code.starts_with("host.")
}

/// Whether `err` is the host's report that no registered extension offers
/// the operation (`host.unknown-operation`): a build or host without the
/// extension serving the item.
#[must_use]
pub fn is_unoffered(err: &ExtensionError) -> bool {
    err.code == "host.unknown-operation"
}

/// One task as `task.get` and `task.records` report it: what the task's
/// document says, stamps included.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct TaskRecord {
    /// The task's slug.
    pub slug: String,
    /// Its title.
    pub title: String,
    /// Its status, as the task's document stores it (`open`, `done`, ...).
    pub status: String,
    /// The stage its status stands for, as the task kind declares it.
    pub lifecycle: Lifecycle,
    /// Its priority.
    pub priority: Priority,
    /// When it was created.
    pub created: Date,
    /// Its tags, if any.
    #[serde(default)]
    pub tags: Option<Vec<String>>,
    /// Its body.
    #[serde(default)]
    pub body: String,
    /// The commit its worktree was at when its own work began, if recorded.
    #[serde(default)]
    pub started_head: Option<String>,
    /// The source HEAD stamped when it entered `needs-review`.
    #[serde(default)]
    pub review_sha: Option<String>,
    /// The branch stamped when it entered `needs-review`.
    #[serde(default)]
    pub review_branch: Option<String>,
    /// Why it was closed, if recorded.
    #[serde(default)]
    pub close_reason: Option<String>,
    /// When it was completed.
    #[serde(default)]
    pub completed: Option<Date>,
    /// The commit that completed it.
    #[serde(default)]
    pub commit: Option<String>,
}

/// One task leaf of a project's tree: a task's slug and status, as
/// `task.list` lists it ([`PlanItems::task_leaves`]).
///
/// The tree does not read tasks itself — the task kind's list filter is the
/// tasks extension's — so its caller hands it the leaves, already narrowed.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct TaskLeaf {
    /// The task's slug.
    pub slug: String,
    /// The task's status, as it prints (`in-progress`, `done`, ...).
    pub status: String,
}

/// One roadmap as `roadmap.records` reports it: what its document says,
/// its status computed from its phases, and its phases.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct RoadmapRecord {
    /// The roadmap's slug.
    pub slug: String,
    /// Its title.
    pub title: String,
    /// Its priority, if any.
    #[serde(default)]
    pub priority: Option<Priority>,
    /// Its tags, if any.
    #[serde(default)]
    pub tags: Option<Vec<String>>,
    /// Its body.
    #[serde(default)]
    pub body: String,
    /// The roadmaps it depends on, if any.
    #[serde(default)]
    pub dependencies: Option<Vec<String>>,
    /// Its status, computed from its phases: `not-started`, `in-progress`
    /// or `done`.
    pub status: String,
    /// Its phases in phase order; `None` when they could not be read and
    /// the listing was lenient.
    #[serde(default)]
    pub phases: Option<Vec<PhaseRecord>>,
}

/// One phase as `roadmap.records` reports it: what its document says,
/// stamps included.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PhaseRecord {
    /// The phase's stem.
    pub stem: String,
    /// Its number.
    pub number: u32,
    /// Its title.
    pub title: String,
    /// Its status, as the phase's document stores it (`not-started`,
    /// `done`, ...).
    pub status: String,
    /// The stage its status stands for, as the phase kind declares it.
    pub lifecycle: Lifecycle,
    /// Its tags, if any.
    #[serde(default)]
    pub tags: Option<Vec<String>>,
    /// Its body.
    #[serde(default)]
    pub body: String,
    /// The source HEAD stamped when it entered `needs-review`.
    #[serde(default)]
    pub review_sha: Option<String>,
    /// The branch stamped when it entered `needs-review`.
    #[serde(default)]
    pub review_branch: Option<String>,
    /// The commit that completed it.
    #[serde(default)]
    pub commit: Option<String>,
    /// When it was completed.
    #[serde(default)]
    pub completed: Option<Date>,
    /// The commit its worktree was at when its own work began, if recorded.
    #[serde(default)]
    pub started_head: Option<String>,
    /// Why it is blocked, if recorded.
    #[serde(default)]
    pub blocked_reason: Option<String>,
    /// Its difficulty estimate, if any.
    #[serde(default)]
    pub difficulty: Option<Difficulty>,
    /// Its model-tier estimate, if any.
    #[serde(default)]
    pub model: Option<ModelTier>,
}

/// One review as `review.records` reports it: what its document records,
/// without anchor resolution; `body` empty and `comments` none when read
/// without bodies.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ReviewRecord {
    /// The review's id.
    pub id: String,
    /// Who authored it.
    pub author: String,
    /// What it reviews.
    pub target: ReviewTarget,
    /// Its state, as the review's document stores it (`draft`,
    /// `submitted`, `addressed`, `dismissed`).
    pub state: String,
    /// Its verdict, once submitted, as stored (`approve`,
    /// `request-changes`, `comment`).
    #[serde(default)]
    pub verdict: Option<String>,
    /// When it was submitted.
    #[serde(default)]
    pub submitted: Option<rdm_kernel::Timestamp>,
    /// The plan a `change/` review's change implements, or the roadmap whose
    /// rebased commits it reviews.
    #[serde(default)]
    pub implements: Option<ItemRef>,
    /// The id of the change review this one follows.
    #[serde(default)]
    pub follows: Option<String>,
    /// The ids of its gating comments: those that hold the change back until
    /// a later review checks them again. Read without bodies too.
    #[serde(default)]
    pub gating: Vec<u32>,
    /// The gating comments of earlier reviews it checked again, each as
    /// `rdm:review/<id>#c<n>`.
    #[serde(default)]
    pub rechecked: Vec<String>,
    /// The project guidance it was judged by, if recorded.
    #[serde(default)]
    pub guidance: Option<ReviewGuidance>,
    /// Its summary body.
    #[serde(default)]
    pub body: String,
    /// Each comment's body, in comment order.
    #[serde(default)]
    pub comments: Vec<String>,
}

impl ReviewRecord {
    /// Whether this is a `change/` review of the code written against plan
    /// `slug`: its target is a change and its `implements` names
    /// `plan/<slug>`.
    ///
    /// This is the one rule for which change reviews implement a plan. The
    /// plans extension's `plan show` lists every review it holds for; the
    /// `reviewed` gate counts the approving ones among them. A review *on*
    /// the plan document (targeting `plan/<slug>`) is not one, whatever its
    /// `implements` says.
    #[must_use]
    pub fn is_change_review_of_plan(&self, slug: &str) -> bool {
        matches!(self.target, ReviewTarget::Change { .. })
            && matches!(&self.implements, Some(ItemRef::Plan { slug: plan }) if plan == slug)
    }
}

/// One change review that approves an item, as `gate.approvals` reports it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Approval {
    /// The review's id.
    pub review: String,
    /// When it was submitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub submitted: Option<rdm_kernel::Timestamp>,
    /// The commit it approves up to.
    pub head: String,
    /// The base of the full review its chain ends at, which is its own when
    /// it follows none: the approval covers `base..head`. `None` when that
    /// review records no base, or the chain is broken.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    /// Why the approval does not count: its chain back to a full review is
    /// broken. `None` when it holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub broken: Option<String>,
}

/// An item operation's output that is not the shape its caller reads.
fn malformed(op: &str, err: &serde_json::Error) -> ExtensionError {
    ExtensionError::new(
        "host.invalid-output",
        format!("`{op}` answered in a shape this caller cannot read: {err}"),
        ErrorClass::Internal,
    )
}

/// Plan items as the host's item operations report them.
pub struct PlanItems<C> {
    calls: C,
}

impl<C: Calls> PlanItems<C> {
    /// Items read through `calls`.
    pub fn new(calls: C) -> PlanItems<C> {
        PlanItems { calls }
    }

    /// `item` in `project` read alone — `phase.get`, `task.get` or
    /// `roadmap.get` — reading no other document but, for a phase number,
    /// its roadmap's phases; `None` for a plan.
    ///
    /// # Errors
    ///
    /// The inner `Err` is the item operation's own error: the item does
    /// not exist (which [`is_absent`] recognizes), its document does not
    /// parse, or no extension offers the operation ([`is_unoffered`]).
    /// `None` means `item` is a plan and is never an error.
    pub fn get(&mut self, project: &str, item: &ItemRef) -> Option<Result<Value, ExtensionError>> {
        let (op, input) = match item {
            ItemRef::Phase { roadmap, stem } => (
                "phase.get",
                json!({ "project": project, "roadmap": roadmap, "stem": stem }),
            ),
            ItemRef::Task { slug } => ("task.get", json!({ "project": project, "slug": slug })),
            ItemRef::Roadmap { roadmap } => (
                "roadmap.get",
                json!({ "project": project, "slug": roadmap }),
            ),
            ItemRef::Plan { .. } => return None,
        };
        Some(self.calls.call(op, input))
    }

    /// What `item`'s state is read from: a phase or task alone (as
    /// [`get`](Self::get) reads it), a roadmap with its own phases
    /// (`roadmap.show`, without its body), whose statuses its done-ness and
    /// progress are; `None` for a plan.
    ///
    /// # Errors
    ///
    /// The inner `Err` is the item operation's own error: the item does
    /// not exist (which [`is_absent`] recognizes), its document does not
    /// parse, or no extension offers the operation ([`is_unoffered`]).
    /// `None` means `item` is a plan and is never an error.
    pub fn with_state(
        &mut self,
        project: &str,
        item: &ItemRef,
    ) -> Option<Result<Value, ExtensionError>> {
        match item {
            ItemRef::Roadmap { roadmap } => Some(self.calls.call(
                "roadmap.show",
                json!({ "project": project, "slug": roadmap, "no_body": true }),
            )),
            other => self.get(project, other),
        }
    }

    /// Whether `item` is already `done`: a phase or task whose status is
    /// `done`, a roadmap with phases every one of which is terminal. A
    /// phase or task is read alone; a roadmap with its own phases, so one
    /// of them that does not parse leaves it not done. An item that does
    /// not exist or cannot be read, and a plan, is not done.
    pub fn is_done(&mut self, project: &str, item: &ItemRef) -> bool {
        let Some(Ok(read)) = self.with_state(project, item) else {
            return false;
        };
        match item {
            ItemRef::Phase { .. } | ItemRef::Task { .. } => read["status"] == "done",
            ItemRef::Roadmap { .. } => {
                let total = read["total_phases"].as_u64().unwrap_or(0);
                total > 0 && read["done_phases"].as_u64() == Some(total)
            }
            ItemRef::Plan { .. } => false,
        }
    }

    /// The `started_head` the phase or task `item` recorded, read from the
    /// item alone: `None` when it recorded none, when it does not exist (it
    /// records nothing), and for any other kind of item.
    ///
    /// # Errors
    ///
    /// The item operation's error when the item cannot be read for any
    /// other reason — its document does not parse, no extension offers the
    /// operation — so a failed read never passes for "no `started_head`".
    pub fn started_head(
        &mut self,
        project: &str,
        item: &ItemRef,
    ) -> Result<Option<String>, ExtensionError> {
        if !matches!(item, ItemRef::Phase { .. } | ItemRef::Task { .. }) {
            return Ok(None);
        }
        match self.get(project, item) {
            Some(Ok(read)) => Ok(read["started_head"].as_str().map(str::to_string)),
            Some(Err(err)) if !is_absent(&err) => Err(err),
            Some(Err(_)) | None => Ok(None),
        }
    }

    /// The stem of the phase `identifier` (a stem, a number or a legacy
    /// `phase-<n>-<slug>` stem) names in `roadmap`, which must exist. To
    /// resolve an identifier the way a reference is, without requiring the
    /// phase, see [`resolve_phase_stem`](Self::resolve_phase_stem).
    ///
    /// # Errors
    ///
    /// `phase.get`'s error when it does not, or cannot be read.
    pub fn phase_stem(
        &mut self,
        project: &str,
        roadmap: &str,
        identifier: &str,
    ) -> Result<String, ExtensionError> {
        let item = ItemRef::Phase {
            roadmap: roadmap.to_string(),
            stem: identifier.to_string(),
        };
        let read = self.get(project, &item).expect("a phase is read")?;
        Ok(read["stem"].as_str().unwrap_or(identifier).to_string())
    }

    /// The stem the phase identifier `identifier` stands for in `roadmap`,
    /// resolved as the roadmaps extension resolves it: an
    /// identifier in no form of the phase kind's `stem` alias
    /// ([`is_stem_alias`]) is returned as written, with no call; a phase
    /// number or a legacy `phase-<n>-<slug>` stem is resolved through
    /// `phase.get` ([`phase_stem`](Self::phase_stem)), and a legacy stem
    /// naming no phase — on a roadmap that does not exist too — is returned
    /// as written, for whatever reads it next to refuse.
    ///
    /// # Errors
    ///
    /// `phase.get`'s error when a phase number names no phase of `roadmap`
    /// or `roadmap` does not exist (both [`is_absent`]), or when the phase
    /// cannot be read.
    pub fn resolve_phase_stem(
        &mut self,
        project: &str,
        roadmap: &str,
        identifier: &str,
    ) -> Result<String, ExtensionError> {
        if !is_stem_alias(identifier) {
            return Ok(identifier.to_string());
        }
        match self.phase_stem(project, roadmap, identifier) {
            Err(err) if is_absent(&err) && !is_phase_number(identifier) => {
                Ok(identifier.to_string())
            }
            resolved => resolved,
        }
    }

    /// Whether the roadmap `slug` exists in `project`, reading its own
    /// document alone.
    ///
    /// # Errors
    ///
    /// `roadmap.get`'s error when it fails for any reason but the
    /// roadmap's absence.
    pub fn roadmap_exists(&mut self, project: &str, slug: &str) -> Result<bool, ExtensionError> {
        let item = ItemRef::Roadmap {
            roadmap: slug.to_string(),
        };
        match self.get(project, &item).expect("a roadmap is read") {
            Ok(_) => Ok(true),
            Err(err) if is_absent(&err) => Ok(false),
            Err(err) => Err(err),
        }
    }

    /// Whether the phase `identifier` (a stem or a number) names exists in
    /// `roadmap`, reading the phase alone (`phase.get`): a missing phase
    /// and a missing roadmap are both absent.
    ///
    /// # Errors
    ///
    /// `phase.get`'s error when it fails for any reason but the phase's or
    /// roadmap's absence.
    pub fn phase_exists(
        &mut self,
        project: &str,
        roadmap: &str,
        identifier: &str,
    ) -> Result<bool, ExtensionError> {
        let item = ItemRef::Phase {
            roadmap: roadmap.to_string(),
            stem: identifier.to_string(),
        };
        match self.get(project, &item).expect("a phase is read") {
            Ok(_) => Ok(true),
            Err(err) if is_absent(&err) => Ok(false),
            Err(err) => Err(err),
        }
    }

    /// Every active roadmap in `project`, sorted by slug, each with its
    /// computed status and its phases (`roadmap.records`). With `lenient`,
    /// a roadmap whose phases cannot be read is kept with `phases: None`
    /// rather than failing the listing.
    ///
    /// # Errors
    ///
    /// `roadmap.records`' error.
    pub fn roadmaps(
        &mut self,
        project: &str,
        lenient: bool,
    ) -> Result<Vec<RoadmapRecord>, ExtensionError> {
        let mut input = json!({ "project": project });
        if lenient {
            input["lenient"] = json!(true);
        }
        let read = self.calls.call("roadmap.records", input)?;
        serde_json::from_value(read).map_err(|err| malformed("roadmap.records", &err))
    }

    /// Sets phase `stem` of `roadmap` in `project` to `needs-review`,
    /// stamped with `sha` and `branch` (`phase.stamp-review`).
    ///
    /// # Errors
    ///
    /// `phase.stamp-review`'s error.
    pub fn stamp_phase_review(
        &mut self,
        project: &str,
        roadmap: &str,
        stem: &str,
        sha: &str,
        branch: Option<&str>,
    ) -> Result<(), ExtensionError> {
        let mut input = json!({ "project": project, "roadmap": roadmap, "stem": stem, "sha": sha });
        if let Some(branch) = branch {
            input["branch"] = json!(branch);
        }
        self.calls.call("phase.stamp-review", input).map(|_| ())
    }

    /// Marks the task `slug` in `project` done as consolidated into phase
    /// `stem` of `roadmap`, its body ending with a pointer there
    /// (`task.fold-into`); the task as written.
    ///
    /// # Errors
    ///
    /// `task.fold-into`'s error.
    pub fn fold_task_into(
        &mut self,
        project: &str,
        slug: &str,
        roadmap: &str,
        stem: &str,
    ) -> Result<TaskRecord, ExtensionError> {
        let read = self.calls.call(
            "task.fold-into",
            json!({ "project": project, "slug": slug, "roadmap": roadmap, "stem": stem }),
        )?;
        serde_json::from_value(read).map_err(|err| malformed("task.fold-into", &err))
    }

    /// The task `slug` in `project`, read alone through `task.get`; `None`
    /// when it does not exist.
    ///
    /// # Errors
    ///
    /// `task.get`'s error when it fails for any reason but the task's
    /// absence.
    pub fn task(
        &mut self,
        project: &str,
        slug: &str,
    ) -> Result<Option<TaskRecord>, ExtensionError> {
        let item = ItemRef::Task {
            slug: slug.to_string(),
        };
        match self.get(project, &item).expect("a task is read") {
            Ok(read) => serde_json::from_value(read)
                .map(Some)
                .map_err(|err| malformed("task.get", &err)),
            Err(err) if is_absent(&err) => Ok(None),
            Err(err) => Err(err),
        }
    }

    /// Whether the task `slug` exists in `project`, read alone.
    ///
    /// # Errors
    ///
    /// `task.get`'s error when it fails for any reason but the task's
    /// absence.
    pub fn task_exists(&mut self, project: &str, slug: &str) -> Result<bool, ExtensionError> {
        let item = ItemRef::Task {
            slug: slug.to_string(),
        };
        match self.get(project, &item).expect("a task is read") {
            Ok(_) => Ok(true),
            Err(err) if is_absent(&err) => Ok(false),
            Err(err) => Err(err),
        }
    }

    /// Every task in `project`, with its body and stamps, sorted by slug
    /// (`task.records`).
    ///
    /// # Errors
    ///
    /// `task.records`' error.
    pub fn tasks(&mut self, project: &str) -> Result<Vec<TaskRecord>, ExtensionError> {
        let read = self
            .calls
            .call("task.records", json!({ "project": project }))?;
        serde_json::from_value(read).map_err(|err| malformed("task.records", &err))
    }

    /// The task leaves of `project`'s tree, as `task.list` lists them: every
    /// task (`status: all`), or with `active` only the in-progress,
    /// needs-review and reviewed ones — each one's slug and status. A host
    /// that offers no task operations has none: the tree then lists no
    /// tasks.
    ///
    /// # Errors
    ///
    /// `task.list`'s error, unless the operation is unoffered.
    pub fn task_leaves(
        &mut self,
        project: &str,
        active: bool,
    ) -> Result<Vec<TaskLeaf>, ExtensionError> {
        let mut input = json!({ "project": project });
        if active {
            input["active"] = json!(true);
        } else {
            input["status"] = json!("all");
        }
        let read = match self.calls.call("task.list", input) {
            Ok(read) => read,
            Err(err) if is_unoffered(&err) => return Ok(Vec::new()),
            Err(err) => return Err(err),
        };
        serde_json::from_value(read).map_err(|err| malformed("task.list", &err))
    }

    /// The plans implementing `item` in `project`, sorted by slug, and with
    /// `status` (a plan status as stored: `draft`, `approved`, ...) only
    /// those of that status (`plan.list`). A phase given by
    /// its number and a plan recorded against the number name the same
    /// phase.
    ///
    /// # Errors
    ///
    /// `plan.list`'s error: a plan that does not parse, a project that does
    /// not exist, or no extension offering the operation ([`is_unoffered`]).
    pub fn plans_implementing(
        &mut self,
        project: &str,
        item: &ItemRef,
        status: Option<&str>,
    ) -> Result<Vec<PlanRefJson>, ExtensionError> {
        let mut input = json!({ "project": project, "implements": item.label() });
        if let Some(status) = status {
            input["status"] = json!(status);
        }
        let read = self.calls.call("plan.list", input)?;
        serde_json::from_value(read).map_err(|err| malformed("plan.list", &err))
    }

    /// Applies a submitted review's `verdict`, as stored, to plan `slug`'s
    /// status in `project` (`plan.apply-verdict`): `approve` approves it,
    /// `request-changes` requests changes, `comment` changes nothing, and a
    /// superseded plan is never changed.
    ///
    /// # Errors
    ///
    /// `plan.apply-verdict`'s error: the plan does not exist (which
    /// [`is_absent`] recognizes), cannot be read, or its write is refused;
    /// or no extension offers the operation ([`is_unoffered`]).
    pub fn apply_verdict(
        &mut self,
        project: &str,
        slug: &str,
        verdict: &str,
    ) -> Result<(), ExtensionError> {
        self.calls
            .call(
                "plan.apply-verdict",
                json!({ "project": project, "slug": slug, "verdict": verdict }),
            )
            .map(|_| ())
    }

    /// Every review of `project`, sorted by id, as recorded
    /// (`review.records`); with `with_bodies` false, without its body and
    /// comment bodies.
    ///
    /// # Errors
    ///
    /// `review.records`' error: a review that does not parse, a project
    /// that does not exist, or no extension offering the operation
    /// ([`is_unoffered`]).
    pub fn reviews(
        &mut self,
        project: &str,
        with_bodies: bool,
    ) -> Result<Vec<ReviewRecord>, ExtensionError> {
        let mut input = json!({ "project": project });
        if !with_bodies {
            input["no_body"] = json!(true);
        }
        let read = self.calls.call("review.records", input)?;
        serde_json::from_value(read).map_err(|err| malformed("review.records", &err))
    }

    /// The change reviews that approve each of `items`, in their order, each
    /// oldest first (`gate.approvals`).
    ///
    /// # Errors
    ///
    /// `gate.approvals`' error: a plan or a review that does not parse, a
    /// project that does not exist, or no extension offering the operation
    /// ([`is_unoffered`]).
    pub fn approvals(
        &mut self,
        project: &str,
        items: &[ItemRef],
    ) -> Result<Vec<Vec<Approval>>, ExtensionError> {
        let read = self.calls.call(
            "gate.approvals",
            json!({ "project": project, "items": items }),
        )?;
        serde_json::from_value(read).map_err(|err| malformed("gate.approvals", &err))
    }

    /// Sets the task `slug` in `project` to `needs-review`, stamped with
    /// `sha` and `branch` (`task.stamp-review`).
    ///
    /// # Errors
    ///
    /// `task.stamp-review`'s error.
    pub fn stamp_review(
        &mut self,
        project: &str,
        slug: &str,
        sha: &str,
        branch: Option<&str>,
    ) -> Result<(), ExtensionError> {
        let mut input = json!({ "project": project, "slug": slug, "sha": sha });
        if let Some(branch) = branch {
            input["branch"] = json!(branch);
        }
        self.calls.call("task.stamp-review", input).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_and_a_legacy_stem_are_stem_aliases_and_only_a_number_is_a_phase_number() {
        assert!(is_phase_number("2"));
        assert!(!is_phase_number("phase-2-x"));
        assert!(!is_phase_number("ship"));
        assert!(is_stem_alias("2"));
        assert!(is_stem_alias("phase-2-x"));
        assert!(!is_stem_alias("ship"));
    }

    #[test]
    fn only_the_serving_extensions_not_found_is_the_items_absence() {
        let error = |code: &str, class| ExtensionError::new(code, "message", class);
        assert!(is_absent(&error(
            "roadmaps.phase-not-found",
            ErrorClass::NotFound
        )));
        assert!(is_absent(&error(
            "tasks.task-not-found",
            ErrorClass::NotFound
        )));
        assert!(!is_absent(&error(
            "host.unknown-operation",
            ErrorClass::NotFound
        )));
        assert!(!is_absent(&error(
            "roadmaps.frontmatter-parse",
            ErrorClass::InvalidInput
        )));
        assert!(is_unoffered(&error(
            "host.unknown-operation",
            ErrorClass::NotFound
        )));
        assert!(!is_unoffered(&error(
            "tasks.task-not-found",
            ErrorClass::NotFound
        )));
    }

    #[test]
    fn a_change_review_of_a_plan_is_a_change_target_whose_implements_names_that_plan() {
        let plan = |slug: &str| ItemRef::Plan {
            slug: slug.to_string(),
        };
        let change = ReviewTarget::Change {
            head: "abc".to_string(),
            base: Some("def".to_string()),
        };
        let review = |target: ReviewTarget, implements: Option<ItemRef>| ReviewRecord {
            id: "r1".to_string(),
            author: "ed".to_string(),
            target,
            state: "submitted".to_string(),
            verdict: Some("approve".to_string()),
            submitted: None,
            implements,
            follows: None,
            gating: Vec::new(),
            rechecked: Vec::new(),
            guidance: None,
            body: String::new(),
            comments: Vec::new(),
        };

        let of_p1 = review(change.clone(), Some(plan("p1")));
        assert!(of_p1.is_change_review_of_plan("p1"));
        assert!(!of_p1.is_change_review_of_plan("p2"));
        assert!(!review(change.clone(), None).is_change_review_of_plan("p1"));
        assert!(
            !review(
                change,
                Some(ItemRef::Task {
                    slug: "p1".to_string()
                })
            )
            .is_change_review_of_plan("p1")
        );
        assert!(
            !review(ReviewTarget::Item(plan("p1")), Some(plan("p1")))
                .is_change_review_of_plan("p1")
        );
    }
}
