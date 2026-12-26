//! The dispatcher: [`ExtensionHost::call`] runs one top-level operation as
//! one changeset, through a call scope that implements [`Host`] for the
//! extension it calls, and delivers the write-path events around it.

use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rdm_kernel::edge::{Edge, EdgeTable};
use rdm_kernel::kind::{DocRef, KindRegistry, Located};
use rdm_kernel::query::{self, DocQuery, ListedDoc};
use std::path::{Path, PathBuf};

use rdm_kernel::relocate::{RelocateError, Relocation};
use rdm_kernel::source::{
    ChangeSource, LinkedWorktree, SourceEntry, SourceHistory, SourceListing, WorktreeRepo,
};
use rdm_kernel::store::{DirEntry, RelPath, Revision};
use rdm_kernel::tags::{self, TagUse};
use rdm_kernel::{Doc, VersionedStore};
use serde_json::Value;

use crate::context::CallContext;
use crate::contributed::{self, Contributed, InvalidField};
use crate::edge_cache::EdgeCache;
use crate::error::{Error, Result, joined};
use crate::event::{
    Change, CommitInfo, Delta, Event, EventDetail, EventFailure, EventName, SubscriberFailure,
    Verdict,
};
use crate::extension::{Extension, ExtensionError, Fault, RenderRequest, ViewRequest, Warning};
use crate::history_index::{HistoryIndex, LastChanges};
use crate::host_api::{EdgeQuery, Host};
use crate::http::{Pages, RouteRequest, RouteResponse, RouteSpec};
use crate::manifest::{Manifest, RenderFormat};
use crate::registry::{CallGuard, ExtensionHost, FieldSchemas, OpEntry, Slot};
use crate::schema::Violation;
use crate::ui::{
    self, Contributor, Contributors, FailedFragment, FailureKind, Fragment, FragmentContent,
    FragmentFailure, SLOTS, SlotQuery, SlotRequest,
};
use crate::view::View;
use crate::workspace::{
    CallWorkspace, FindWorkspace, RepoFacet, RepoLocation, RepoRole, Workspace,
};

/// What a top-level call runs against: the store its writes are staged in,
/// the workspace the caller attached (the repositories the workspace
/// methods read; nothing, by default), and the call's context.
pub struct Ports<'a, S> {
    /// The store. Nothing may be staged in it when the call begins.
    pub store: &'a mut S,
    /// The repositories the workspace methods read.
    pub workspace: CallWorkspace<'a>,
    /// The call's context, which every operation and subscriber of the
    /// call reads.
    pub context: &'a CallContext,
    /// Where the edge tables of the store's projects are kept between
    /// calls; `None`, the default, when none are.
    pub edge_cache: Option<&'a EdgeCache>,
    /// The last commits of the paths of the store's plan repo, kept between
    /// calls; `None`, the default, when none are.
    pub history: Option<&'a HistoryIndex>,
    /// Why the call may not write; `None`, the default, when it may
    /// ([`without_writes`](Self::without_writes)).
    pub writes_refused: Option<String>,
}

impl<'a, S> Ports<'a, S> {
    /// Ports over `store` and `context`, with no workspace attached.
    pub fn new(store: &'a mut S, context: &'a CallContext) -> Ports<'a, S> {
        Ports {
            store,
            workspace: CallWorkspace::default(),
            context,
            edge_cache: None,
            history: None,
            writes_refused: None,
        }
    }

    /// These ports with `workspace` attached.
    #[must_use]
    pub fn with_workspace(mut self, workspace: Workspace<'a>) -> Ports<'a, S> {
        self.workspace = CallWorkspace::Found(workspace);
        self
    }

    /// These ports with the workspace `finder` finds, each role when an
    /// operation first reads it.
    #[must_use]
    pub fn with_workspace_on_demand(mut self, finder: &'a dyn FindWorkspace) -> Ports<'a, S> {
        self.workspace = CallWorkspace::OnDemand(finder);
        self
    }

    /// These ports with `cache`, which must be kept for `store`'s plan repo
    /// alone: edges are then read through it until the call stages a write.
    #[must_use]
    pub fn with_edge_cache(mut self, cache: &'a EdgeCache) -> Ports<'a, S> {
        self.edge_cache = Some(cache);
        self
    }

    /// These ports with `index`, which must be of the commits of `store`'s
    /// plan repo: [`Host::last_changes`] answers from it.
    #[must_use]
    pub fn with_history(mut self, index: &'a HistoryIndex) -> Ports<'a, S> {
        self.history = Some(index);
        self
    }

    /// These ports for a call that may not write, for `reason`, whatever its
    /// operations declare.
    ///
    /// - An operation that declares itself mutating is refused with
    ///   [`Error::CallNotServed`] before it runs, at every depth. That
    ///   poisons nothing, so a caller may handle it.
    /// - A write another operation makes all the same is not staged, and the
    ///   top-level call fails with [`Error::CallNotServed`], naming the
    ///   operation that wrote, whether or not anyone handled the refusal.
    ///   While an event is handled or a slot is filled no write is allowed
    ///   anyway, and one fails as it always does.
    ///
    /// The host's own operations ([`ExtensionHost::call`] § Host operations)
    /// stage nothing in the store, `repo.commit` included, so they are not
    /// refused: the adapter decides which of those it serves.
    #[must_use]
    pub fn without_writes(mut self, reason: impl Into<String>) -> Ports<'a, S> {
        self.writes_refused = Some(reason.into());
        self
    }
}

/// What a successful top-level call returns.
#[derive(Debug, Clone, PartialEq)]
pub struct CallOutcome {
    /// The operation's output.
    pub output: Value,
    /// Whether the call wrote or deleted a file and those changes were
    /// committed to the store. Writing a file as it already was counts.
    /// Always `false` for an operation that does not declare that it changes
    /// something, for a route whose writes were discarded, and for a host
    /// operation, which stages nothing.
    pub wrote: bool,
    /// The `post-write` subscribers that failed. They undo nothing: the
    /// changeset was flushed before they ran.
    pub reports: Vec<EventFailure>,
    /// The warnings the call's operations returned through
    /// [`Host::warn`], nested calls included, each once, in the order the
    /// host received them. A nested call that failed contributes none,
    /// even when its caller handled the failure; warnings recorded while an
    /// event was delivered or a slot was filled are not included.
    pub warnings: Vec<Warning>,
    /// The extensions that failed to fill a slot the call asked for
    /// ([`Host::fragments`]), in order: what the page says briefly, for the
    /// operator to read in full.
    pub fragment_failures: Vec<FailedFragment>,
}

/// What serving a route returns.
#[derive(Debug, Clone, PartialEq)]
pub struct RouteOutcome {
    /// The response, which the adapter can send as it is.
    pub response: RouteResponse,
    /// Whether the call wrote anything, as [`CallOutcome::wrote`].
    pub wrote: bool,
    /// The `post-write` subscribers that failed, as
    /// [`CallOutcome::reports`].
    pub reports: Vec<EventFailure>,
    /// The warnings its operations returned, as [`CallOutcome::warnings`].
    pub warnings: Vec<Warning>,
    /// The slots of its page that extensions failed to fill, as
    /// [`CallOutcome::fragment_failures`].
    pub fragment_failures: Vec<FailedFragment>,
}

/// What becomes of the writes a call that succeeded staged.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Settle {
    /// They are validated and committed.
    Commit,
    /// They are discarded.
    Discard,
}

impl ExtensionHost<'_> {
    /// Runs operation `op` on `input` as one top-level call: one changeset.
    ///
    /// The input is validated against the operation's input schema before
    /// the extension runs, and its output against its output schema after.
    /// Every write any extension makes during the call, nested calls
    /// included, is staged in `ports.store`; before each document write is
    /// staged, it is delivered as `pre-write` to the subscribers of its
    /// kind that are not on the call stack.
    ///
    /// When the call succeeds and the operation is mutating, its changed
    /// documents are delivered once as `validate`, then the store is
    /// committed — flushed — exactly once, then they are delivered as
    /// `post-write`, whose failures are returned in
    /// [`CallOutcome::reports`]. A read-only operation is never committed.
    /// When the call fails in any way, the store is discarded and the error
    /// returned.
    ///
    /// A successful call returns the warnings its operations recorded
    /// through [`Host::warn`] in [`CallOutcome::warnings`]; a failed one
    /// returns none.
    ///
    /// A read-only operation (top-level or nested) that staged a write
    /// fails with [`Error::ReadOnlyOperationWrote`]. A nested call that
    /// fails after its subtree staged a write fails the whole call with
    /// [`Error::NestedCallFailed`], even when its caller handled the
    /// failure, because the store has no savepoints; a nested call refused
    /// before it runs (unknown operation, invalid input, re-entry, an
    /// unavailable extension) stages nothing and does not. A `pre-write`
    /// refusal likewise fails the whole call, whatever the writer does with
    /// the error, and wins over every other outcome.
    ///
    /// # Preconditions
    ///
    /// Nothing is staged in `ports.store` when the call begins: the call
    /// commits or discards everything staged in it.
    ///
    /// # Errors
    ///
    /// [`Error::UnknownOperation`], [`Error::InvalidInput`],
    /// [`Error::ExtensionUnavailable`], [`Error::InvalidOutput`],
    /// [`Error::ReadOnlyOperationWrote`], [`Error::NestedCallFailed`],
    /// [`Error::Extension`] for the operation's own failure,
    /// [`Error::DeadlineExceeded`] when an executable extension did not
    /// answer within the call deadline and was stopped,
    /// [`Error::ExtensionCrashed`] when an executable extension exited,
    /// closed its output or broke the protocol during the call — for
    /// either, every write is discarded and the extension stays
    /// unavailable for the rest of the host's life —
    /// [`Error::Refused`] when a `pre-write` or `validate` subscriber
    /// refused, [`Error::Kernel`] when the commit fails,
    /// [`Error::NoPlanRepo`] when `op` is a host operation and
    /// `ports.store` offers no plan repo, or [`Error::TopLevelOnly`],
    /// refused before it runs, when an operation or event handler of the
    /// call calls a host operation through its [`Host`]; this call fails
    /// with it, as that operation's [`Error::Extension`], only when the
    /// operation passes it on (see [Host operations](#host-operations)).
    /// [`Error::CallNotServed`] when the adapter's guard refuses `op`
    /// ([`ExtensionHostBuilder::call_guard`](crate::ExtensionHostBuilder::call_guard)),
    /// which checks nested calls too, or when `ports` allow no writes
    /// ([`Ports::without_writes`]) and `op` is mutating, or it or what it
    /// calls writes.
    ///
    /// # Host operations
    ///
    /// An operation of the host's own `repo` extension
    /// ([`ExtensionHostBuilder::repo_operations`](crate::ExtensionHostBuilder::repo_operations))
    /// is served by the host itself, without a call scope: its input is
    /// validated, it runs over the plan repo `ports.store` offers
    /// ([`VersionedStore::plan_repo`]) — failing with [`Error::NoPlanRepo`]
    /// when it offers none — and its output is validated. It stages nothing,
    /// so nothing is committed or discarded in the store. `repo.commit`
    /// then delivers `post-commit` for the commit it landed, as
    /// [`committed`](Self::committed) does, its failures in
    /// [`CallOutcome::reports`]. Called from inside another call, it is
    /// refused with [`Error::TopLevelOnly`] before it runs.
    pub fn call<S: VersionedStore>(
        &mut self,
        ports: Ports<'_, S>,
        op: &str,
        input: Value,
    ) -> Result<CallOutcome> {
        if self.ops.get(op).is_some_and(|entry| entry.host) {
            return self.serve_host_operation(ports, op, input);
        }
        self.run(ports, op, input, |_| Ok(Settle::Commit))
    }

    /// Serves `request`, which [`resolve`](Self::resolve) gave `route` for:
    /// runs the route's operation on it as one top-level call — one
    /// changeset, as [`call`](Self::call) does — and takes its output as the
    /// response.
    ///
    /// The response is checked before the writes are validated and
    /// committed, so one that cannot be sent writes nothing; and a response
    /// of status 400 or more discards them, so an error page never lands a
    /// change.
    ///
    /// # Errors
    ///
    /// As [`call`](Self::call); also [`Error::InvalidOutput`], naming each
    /// violation, when the output is no response, or one with:
    ///
    /// - a status outside 200 to 599;
    /// - a status of 301, 302, 303, 307 or 308 and no `location` header;
    /// - a header a route may not set
    ///   ([`RESPONSE_HEADERS`](crate::http::RESPONSE_HEADERS)), or one whose
    ///   value is not visible ASCII and spaces;
    /// - a cookie the route does not declare;
    /// - a body with no media type, or with a malformed one: not
    ///   `type/subtype`, or with parameters that are not visible ASCII;
    /// - a body whose content is not exactly one of text and base64, or is
    ///   base64 that does not decode.
    pub fn serve_route<S: VersionedStore>(
        &mut self,
        ports: Ports<'_, S>,
        route: &RouteSpec,
        request: &RouteRequest,
    ) -> Result<RouteOutcome> {
        let invalid = |violations| Error::InvalidOutput {
            op: route.op.clone(),
            violations,
        };
        let input = serde_json::json!(request);
        let mut response = None;
        let outcome = self.run(ports, &route.op, input, |output| {
            let answer: RouteResponse = serde_json::from_value(output.clone()).map_err(|err| {
                invalid(vec![Violation {
                    pointer: String::new(),
                    problem: format!("it is no HTTP response: {err}"),
                }])
            })?;
            let violations = answer.violations(route);
            if !violations.is_empty() {
                return Err(invalid(violations));
            }
            let settle = if answer.status < 400 {
                Settle::Commit
            } else {
                Settle::Discard
            };
            response = Some(answer);
            Ok(settle)
        })?;
        Ok(RouteOutcome {
            response: response.expect("a call that succeeds settles its output"),
            wrote: outcome.wrote,
            reports: outcome.reports,
            warnings: outcome.warnings,
            fragment_failures: outcome.fragment_failures,
        })
    }

    /// Runs `op`, which is no host operation, as [`call`](Self::call)
    /// describes.
    ///
    /// `settle` reads the output of a call that succeeded, before its writes
    /// are validated, and says what becomes of them; its error fails the
    /// call.
    fn run<S: VersionedStore>(
        &mut self,
        ports: Ports<'_, S>,
        op: &str,
        input: Value,
        settle: impl FnOnce(&Value) -> Result<Settle>,
    ) -> Result<CallOutcome> {
        let Ports {
            store,
            workspace,
            context,
            edge_cache,
            history,
            writes_refused,
        } = ports;
        let mut state = CallState::new(Some(op));
        let ExtensionHost {
            kinds,
            fields,
            manifests,
            slots,
            ops,
            event_deadline,
            call_deadline,
            call_guard,
            contributors,
            pages,
            ..
        } = self;
        let mut scope = CallScope {
            kinds,
            fields,
            manifests: manifests.as_slice(),
            ops: &*ops,
            slots: slots.as_mut_slice(),
            state: &mut state,
            store: &mut *store,
            workspace: &workspace,
            context,
            edge_cache,
            history,
            event_deadline: *event_deadline,
            call_deadline: *call_deadline,
            call_guard: call_guard.as_ref(),
            contributors: &*contributors,
            pages: &*pages,
            deadline_at: None,
            paused: Duration::ZERO,
            mode: Mode::Operation,
            writes_refused: writes_refused.as_deref(),
            op: None,
        };
        let (result, _) = scope.invoke(op, input);

        let refused = std::mem::take(&mut scope.state.refusals);
        if !refused.is_empty() {
            scope.store.discard();
            return Err(Error::Refused {
                op: op.to_string(),
                event: EventName::PreWrite,
                failures: refused,
            });
        }
        if let (Some(op), Some(reason)) = (scope.state.wrote_unserved.take(), &writes_refused) {
            scope.store.discard();
            return Err(Error::CallNotServed {
                op,
                reason: reason.clone(),
            });
        }
        let result = match (result, scope.state.poison.take()) {
            (Ok(_), Some((nested, source))) => Err(Error::NestedCallFailed {
                op: op.to_string(),
                nested,
                source,
            }),
            (result, _) => result,
        };
        let result = result.and_then(|output| {
            let settled = settle(&output)?;
            Ok((output, settled))
        });
        let (output, settled) = match result {
            Ok(settled) => settled,
            Err(err) => {
                scope.store.discard();
                return Err(err);
            }
        };
        let mutates = scope.ops.get(op).is_some_and(|entry| entry.mutates);
        if mutates && settled == Settle::Discard {
            scope.store.discard();
        }
        if !mutates || settled == Settle::Discard {
            return Ok(CallOutcome {
                output,
                wrote: false,
                reports: Vec::new(),
                warnings: std::mem::take(&mut scope.state.warnings),
                fragment_failures: std::mem::take(&mut scope.state.fragment_failures),
            });
        }

        let changes = scope.changeset();
        if !changes.is_empty() {
            let failures = scope.deliver(EventName::Validate, &changes, None);
            if !failures.is_empty() {
                scope.store.discard();
                return Err(Error::Refused {
                    op: op.to_string(),
                    event: EventName::Validate,
                    failures,
                });
            }
        }
        if let Err(err) = scope.store.commit() {
            scope.store.discard();
            return Err(Error::Kernel(err));
        }
        let reports = if changes.is_empty() {
            Vec::new()
        } else {
            scope.deliver(EventName::PostWrite, &changes, None)
        };
        Ok(CallOutcome {
            output,
            wrote: !scope.state.writes.is_empty(),
            reports,
            warnings: std::mem::take(&mut scope.state.warnings),
            fragment_failures: std::mem::take(&mut scope.state.fragment_failures),
        })
    }

    /// Serves host operation `op` (see [`call`](Self::call)).
    fn serve_host_operation<S: VersionedStore>(
        &mut self,
        ports: Ports<'_, S>,
        op: &str,
        input: Value,
    ) -> Result<CallOutcome> {
        let Ports {
            store,
            workspace,
            context,
            edge_cache,
            history,
            writes_refused,
        } = ports;
        let Some(entry) = self.ops.get(op) else {
            return Err(Error::UnknownOperation { op: op.to_string() });
        };
        let violations = entry.input.validate(&input);
        if !violations.is_empty() {
            return Err(Error::InvalidInput {
                op: op.to_string(),
                violations,
            });
        }
        let extension = self.manifests[entry.extension].name.clone();
        let Some(repo) = store.plan_repo() else {
            return Err(Error::NoPlanRepo { op: op.to_string() });
        };
        let served =
            crate::repo_ops::serve(op, input, repo, context, &self.kinds).map_err(|error| {
                Error::Extension {
                    extension,
                    op: op.to_string(),
                    error,
                }
            })?;
        let violations = entry.output.validate(&served.output);
        if !violations.is_empty() {
            return Err(Error::InvalidOutput {
                op: op.to_string(),
                violations,
            });
        }
        let reports = match &served.commit {
            Some(commit) => self.committed(
                Ports {
                    store,
                    workspace,
                    context,
                    edge_cache,
                    history,
                    writes_refused,
                },
                commit,
            ),
            None => Vec::new(),
        };
        Ok(CallOutcome {
            output: served.output,
            wrote: false,
            reports,
            warnings: served.warnings,
            fragment_failures: Vec::new(),
        })
    }

    /// Renders operation `op`'s `output` in `format` through the extension
    /// that offers it, when the operation's spec declares that format in
    /// [`renders`](crate::manifest::OperationSpec::renders); `Ok(None)`,
    /// without involving the extension, when it does not.
    ///
    /// Call it after a successful [`call`](Self::call), with its output.
    /// The extension is handed no [`Host`]: rendering reads and writes
    /// nothing. Its deadline is the call deadline from now — enforced for
    /// an executable extension, advisory for a built-in, as for a call — and
    /// a transport fault makes the extension unavailable for the rest of
    /// the host's life, as a faulted call does.
    ///
    /// # Errors
    ///
    /// [`Error::UnknownOperation`]; [`Error::ExtensionUnavailable`] when the
    /// extension crashed earlier; [`Error::Extension`] for the extension's
    /// own failure (`host.render-not-handled` when it does not implement
    /// [`Extension::render`]; for an executable that does not know the
    /// method, `host.extension-protocol-error`); [`Error::DeadlineExceeded`]
    /// or [`Error::ExtensionCrashed`] for a transport fault.
    pub fn render(
        &mut self,
        op: &str,
        format: RenderFormat,
        output: &Value,
    ) -> Result<Option<String>> {
        let declared = self
            .declared(op)?
            .is_some_and(|spec| spec.renders.contains(&format));
        if !declared {
            return Ok(None);
        }
        self.pure(op, |extension, deadline| {
            extension.render(&RenderRequest {
                op,
                format,
                output,
                deadline,
            })
        })
        .map(Some)
    }

    /// Describes operation `op`'s `output` in the shared rendering
    /// vocabulary through the extension that offers it, when the
    /// operation's spec declares
    /// [`view`](crate::manifest::OperationSpec::view); `Ok(None)`, without
    /// involving the extension, when it does not.
    ///
    /// Asked as [`render`](Self::render) is: after a successful call, with
    /// no [`Host`], within the call deadline, a transport fault making the
    /// extension unavailable.
    ///
    /// # Errors
    ///
    /// As [`render`](Self::render), the extension's own failure being
    /// `host.view-not-handled` when it does not implement
    /// [`Extension::view`].
    pub fn view(&mut self, op: &str, output: &Value) -> Result<Option<View>> {
        let declared = self.declared(op)?.is_some_and(|spec| spec.view);
        if !declared {
            return Ok(None);
        }
        self.pure(op, |extension, deadline| {
            extension.view(&ViewRequest {
                op,
                output,
                deadline,
            })
        })
        .map(Some)
    }

    /// The spec of registered operation `op`.
    fn declared(&self, op: &str) -> Result<Option<&crate::manifest::OperationSpec>> {
        let Some(entry) = self.ops.get(op) else {
            return Err(Error::UnknownOperation { op: op.to_string() });
        };
        Ok(self.manifests[entry.extension]
            .operations
            .iter()
            .find(|spec| spec.name == op))
    }

    /// Runs `ask` — a request that hands the extension no [`Host`] — on the
    /// extension offering `op`, with the call deadline from now: its slot
    /// taken and restored, and a transport fault marking it unavailable.
    fn pure<T>(
        &mut self,
        op: &str,
        ask: impl FnOnce(&mut dyn Extension, Instant) -> std::result::Result<T, ExtensionError>,
    ) -> Result<T> {
        let Some(entry) = self.ops.get(op) else {
            return Err(Error::UnknownOperation { op: op.to_string() });
        };
        let index = entry.extension;
        let name = self.manifests[index].name.clone();
        let mut extension = match std::mem::replace(&mut self.slots[index], Slot::Busy) {
            Slot::Ready(extension) => extension,
            Slot::Busy => {
                // Only a call in progress holds a slot, and a pure request
                // takes the host exclusively: unreachable, but refused, not
                // panicked on.
                return Err(Error::Reentrant {
                    op: op.to_string(),
                    extension: name,
                    stack: Vec::new(),
                });
            }
            crashed @ Slot::Crashed { .. } => {
                self.slots[index] = crashed;
                return Err(Error::ExtensionUnavailable {
                    extension: name,
                    op: op.to_string(),
                });
            }
        };
        let result = ask(extension.as_mut(), Instant::now() + self.call_deadline);
        if let Some(fault) = extension.take_fault() {
            drop(extension);
            self.slots[index] = Slot::Crashed {
                message: fault.to_string(),
            };
            return Err(match fault {
                Fault::DeadlineExceeded {
                    deadline_ms,
                    elapsed_ms,
                } => Error::DeadlineExceeded {
                    extension: name,
                    op: op.to_string(),
                    deadline_ms,
                    elapsed_ms,
                },
                Fault::Crashed { message } => Error::ExtensionCrashed {
                    extension: name,
                    op: op.to_string(),
                    message,
                },
            });
        }
        self.slots[index] = Slot::Ready(extension);
        result.map_err(|error| Error::Extension {
            extension: name,
            op: op.to_string(),
            error,
        })
    }

    /// Tells the subscribers that a commit landed: delivers `post-commit`
    /// for the documents among `commit.paths`, to the subscribers of their
    /// kinds, and returns their failures. A path that is no document is
    /// left out.
    ///
    /// `repo.commit` calls it after the commit it lands; an adapter that
    /// makes a commit itself calls it, because a commit batches many
    /// operations' changesets and happens outside any one
    /// [`call`](Self::call). The subscribers read through
    /// `ports.store` and cannot write; nothing is staged, committed or
    /// discarded.
    pub fn committed<S: VersionedStore>(
        &mut self,
        ports: Ports<'_, S>,
        commit: &CommitInfo,
    ) -> Vec<EventFailure> {
        let Ports {
            store,
            workspace,
            context,
            edge_cache,
            history,
            writes_refused,
        } = ports;
        let mut changes: Vec<Change> = commit
            .paths
            .iter()
            .filter_map(|path| {
                let path = RelPath::new(path).ok()?;
                let located = self.kinds.classify(path.as_str())?;
                Some(change(&located, &path, None))
            })
            .collect();
        changes.sort_by(|a, b| a.path.cmp(&b.path));
        changes.dedup_by(|a, b| a.path == b.path);
        if changes.is_empty() {
            return Vec::new();
        }
        let mut state = CallState::new(None);
        let ExtensionHost {
            kinds,
            fields,
            manifests,
            slots,
            ops,
            event_deadline,
            call_deadline,
            call_guard,
            contributors,
            pages,
            ..
        } = self;
        CallScope {
            kinds,
            fields,
            manifests: manifests.as_slice(),
            ops: &*ops,
            slots: slots.as_mut_slice(),
            state: &mut state,
            store,
            workspace: &workspace,
            context,
            edge_cache,
            history,
            event_deadline: *event_deadline,
            call_deadline: *call_deadline,
            call_guard: call_guard.as_ref(),
            contributors: &*contributors,
            pages: &*pages,
            deadline_at: None,
            paused: Duration::ZERO,
            mode: Mode::Event(EventName::PostCommit),
            writes_refused: writes_refused.as_deref(),
            op: None,
        }
        .deliver(EventName::PostCommit, &changes, Some(&commit.id))
    }
}

/// Changed document `path`, where `located` places it.
fn change(located: &Located, path: &RelPath, delta: Option<Delta>) -> Change {
    Change {
        kind: located.kind().to_string(),
        id: located.id().to_string(),
        project: located.var("project").map(str::to_string),
        layout: located.layout().to_string(),
        path: path.as_str().to_string(),
        delta,
    }
}

/// The text of a caught panic's payload.
fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(text) = payload.downcast_ref::<&str>() {
        (*text).to_string()
    } else if let Some(text) = payload.downcast_ref::<String>() {
        text.clone()
    } else {
        "it panicked with a payload that is not text".to_string()
    }
}

/// What one top-level call tracks across its nested calls.
struct CallState {
    /// The top-level operation; `None` while `post-commit` is delivered.
    op: Option<String>,
    /// The extensions on the call stack, outermost first.
    stack: Vec<String>,
    /// Every path written or deleted, in order.
    writes: Vec<String>,
    /// The first nested call that failed after its subtree wrote.
    poison: Option<(String, ExtensionError)>,
    /// Each path written or deleted, with its content when first touched:
    /// nothing is staged when the call begins, so this is its content
    /// before the call.
    originals: Vec<(RelPath, Option<String>)>,
    /// The `pre-write` refusals. One dooms the call.
    refusals: Vec<EventFailure>,
    /// The first operation that wrote in a call that may not. One dooms the
    /// call.
    wrote_unserved: Option<String>,
    /// The warnings the call's operations recorded, in the order the host
    /// received them; an operation that fails truncates it back to where
    /// it stood when that operation began.
    warnings: Vec<Warning>,
    /// How long filling slots has taken so far.
    filling: Duration,
    /// The slots extensions failed to fill.
    fragment_failures: Vec<FailedFragment>,
}

impl CallState {
    fn new(op: Option<&str>) -> CallState {
        CallState {
            op: op.map(str::to_string),
            stack: Vec::new(),
            writes: Vec::new(),
            poison: None,
            originals: Vec::new(),
            refusals: Vec::new(),
            wrote_unserved: None,
            warnings: Vec::new(),
            filling: Duration::ZERO,
            fragment_failures: Vec::new(),
        }
    }
}

/// Whether a scope runs an operation, handles an event or fills a slot.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// An operation, which may write.
    Operation,
    /// An event subscriber, or an operation it called: read-only.
    Event(EventName),
    /// The operation that fills a slot of a page, or one it called:
    /// read-only, and due at an instant that does not move.
    Fragment,
}

/// Why a write was not admitted.
enum Blocked {
    /// An event is being delivered.
    InEvent(EventName),
    /// A slot is being filled.
    InFragment,
    /// The call may not write
    /// ([`without_writes`](Ports::without_writes)).
    NotServed {
        /// The operation that wrote.
        op: String,
        /// Why not.
        reason: String,
    },
    /// A `pre-write` subscriber refused this write or an earlier one.
    Refused,
    /// It would give a contributed field a value the field may not hold.
    InvalidField(InvalidField),
}

/// The [`Host`] an extension is handed while one of its operations, or its
/// handler for an event, runs.
struct CallScope<'a, S> {
    kinds: &'a KindRegistry,
    /// The schemas of the fields contributed to `kinds`.
    fields: &'a FieldSchemas,
    manifests: &'a [Manifest],
    ops: &'a BTreeMap<String, OpEntry>,
    slots: &'a mut [Slot],
    state: &'a mut CallState,
    store: &'a mut S,
    workspace: &'a CallWorkspace<'a>,
    context: &'a CallContext,
    /// Read through while nothing is staged.
    edge_cache: Option<&'a EdgeCache>,
    history: Option<&'a HistoryIndex>,
    /// How long a subscriber may take to answer one event.
    event_deadline: Duration,
    /// How long an operation call may take.
    call_deadline: Duration,
    /// What the adapter does not serve.
    call_guard: Option<&'a CallGuard>,
    /// Who fills the slots of the adapter's pages.
    contributors: &'a Contributors,
    /// The adapter's pages, which a contributor links to.
    pages: &'a Pages,
    /// When the request this scope serves must be answered by, before
    /// [`paused`](Self::paused) moves it back.
    deadline_at: Option<Instant>,
    /// How long the nested calls this scope's extension made took: time
    /// that is not its own, so its deadline moves back by it.
    paused: Duration,
    mode: Mode,
    /// Why the call may not write, when it may not.
    writes_refused: Option<&'a str>,
    /// The operation whose extension holds this scope, or called what does;
    /// `None` before one runs.
    op: Option<&'a str>,
}

impl<'a, S: VersionedStore> CallScope<'a, S> {
    /// A scope over the same call, in `mode`, serving a request due at
    /// `deadline_at`.
    fn nested(&mut self, mode: Mode, deadline_at: Option<Instant>) -> CallScope<'_, S> {
        CallScope {
            kinds: self.kinds,
            fields: self.fields,
            manifests: self.manifests,
            ops: self.ops,
            slots: &mut *self.slots,
            state: &mut *self.state,
            store: &mut *self.store,
            workspace: self.workspace,
            context: self.context,
            edge_cache: self.edge_cache,
            history: self.history,
            event_deadline: self.event_deadline,
            call_deadline: self.call_deadline,
            call_guard: self.call_guard,
            contributors: self.contributors,
            pages: self.pages,
            deadline_at,
            paused: Duration::ZERO,
            mode,
            writes_refused: self.writes_refused,
            op: self.op,
        }
    }

    /// Looks up, validates and runs `op`, and reports whether its subtree
    /// staged a write.
    fn invoke(&mut self, op: &str, input: Value) -> (Result<Value>, bool) {
        let ops: &'a BTreeMap<String, OpEntry> = self.ops;
        let Some((name_of_op, entry)) = ops.get_key_value(op) else {
            return (Err(Error::UnknownOperation { op: op.to_string() }), false);
        };
        // A host operation runs only at top level, where the dispatcher
        // serves it; refused here, before anything runs, the call is not
        // poisoned.
        if entry.host {
            return (Err(Error::TopLevelOnly { op: op.to_string() }), false);
        }
        let violations = entry.input.validate(&input);
        if !violations.is_empty() {
            return (
                Err(Error::InvalidInput {
                    op: op.to_string(),
                    violations,
                }),
                false,
            );
        }
        if let Mode::Event(event) = self.mode
            && entry.mutates
        {
            return (Err(Error::WriteInEvent { event }), false);
        }
        if self.mode == Mode::Fragment && entry.mutates {
            return (Err(Error::WriteInFragment), false);
        }
        let index = entry.extension;
        // This and the guard are checked for every call, whatever its depth,
        // and before it runs: a refusal poisons nothing.
        if let Some(reason) = self.writes_refused
            && entry.mutates
        {
            let (op, reason) = (op.to_string(), reason.to_string());
            return (Err(Error::CallNotServed { op, reason }), false);
        }
        if let Some(guard) = self.call_guard
            && let Some(spec) = self.manifests[index]
                .operations
                .iter()
                .find(|spec| spec.name == op)
            && let Err(reason) = guard(spec, &input)
        {
            let op = op.to_string();
            return (Err(Error::CallNotServed { op, reason }), false);
        }
        // A fragment is waited for no longer than its own deadline, so what
        // it calls is due by then too.
        let now = Instant::now();
        let mut due = now + self.call_deadline;
        if self.mode == Mode::Fragment
            && let Some(end) = self.deadline_at
        {
            if now >= end {
                let op = op.to_string();
                let reason = "the time to fill the slot it is called for is spent".to_string();
                return (Err(Error::CallNotServed { op, reason }), false);
            }
            due = due.min(end);
        }
        let name = self.manifests[index].name.clone();
        let mut extension = match std::mem::replace(&mut self.slots[index], Slot::Busy) {
            Slot::Ready(extension) => extension,
            Slot::Busy => {
                return (
                    Err(Error::Reentrant {
                        op: op.to_string(),
                        extension: name,
                        stack: self.state.stack.clone(),
                    }),
                    false,
                );
            }
            crashed @ Slot::Crashed { .. } => {
                self.slots[index] = crashed;
                return (
                    Err(Error::ExtensionUnavailable {
                        extension: name,
                        op: op.to_string(),
                    }),
                    false,
                );
            }
        };
        self.state.stack.push(name.clone());
        let start = self.state.writes.len();
        let mode = self.mode;
        let mark = self.state.warnings.len();
        let result = {
            let mut inner = self.nested(mode, Some(due));
            inner.op = Some(name_of_op);
            extension.call(op, input, &mut inner)
        };
        self.state.stack.pop();
        let fault = extension.take_fault();
        let written = &self.state.writes[start..];
        let wrote = !written.is_empty();
        if let Some(fault) = fault {
            drop(extension);
            self.slots[index] = Slot::Crashed {
                message: fault.to_string(),
            };
            let error = match fault {
                Fault::DeadlineExceeded {
                    deadline_ms,
                    elapsed_ms,
                } => Error::DeadlineExceeded {
                    extension: name,
                    op: op.to_string(),
                    deadline_ms,
                    elapsed_ms,
                },
                Fault::Crashed { message } => Error::ExtensionCrashed {
                    extension: name,
                    op: op.to_string(),
                    message,
                },
            };
            self.state.warnings.truncate(mark);
            return (Err(error), wrote);
        }
        self.slots[index] = Slot::Ready(extension);
        let result = match result {
            Err(error) => Err(Error::Extension {
                extension: name,
                op: op.to_string(),
                error,
            }),
            Ok(value) => {
                let violations = entry.output.validate(&value);
                if !violations.is_empty() {
                    Err(Error::InvalidOutput {
                        op: op.to_string(),
                        violations,
                    })
                } else if !entry.mutates && wrote {
                    let mut paths = written.to_vec();
                    paths.sort();
                    paths.dedup();
                    Err(Error::ReadOnlyOperationWrote {
                        op: op.to_string(),
                        paths,
                    })
                } else {
                    Ok(value)
                }
            }
        };
        if result.is_err() {
            self.state.warnings.truncate(mark);
        }
        (result, wrote)
    }

    /// Delivers `event` over `changes` to each subscriber of it, in
    /// registration order, and returns their failures.
    ///
    /// A subscriber is sent only the changes of the kinds it subscribed to,
    /// and is skipped when there are none. One on the call stack is skipped:
    /// the write is its own, or made on its behalf. One that crashed earlier
    /// fails as unavailable. Every other one runs, read-only, under a panic
    /// guard, and its answer is timed against the deadline.
    fn deliver(
        &mut self,
        event: EventName,
        changes: &[Change],
        commit: Option<&str>,
    ) -> Vec<EventFailure> {
        let manifests: &'a [Manifest] = self.manifests;
        let mut failures = Vec::new();
        for (index, manifest) in manifests.iter().enumerate() {
            let Some(subscription) = manifest
                .subscriptions
                .iter()
                .find(|subscription| subscription.event == event)
            else {
                continue;
            };
            let sent: Vec<Change> = changes
                .iter()
                .filter(|change| subscription.kinds.contains(&change.kind))
                .cloned()
                .map(|mut change| {
                    if subscription.detail == EventDetail::Refs
                        && let Some(delta) = &mut change.delta
                    {
                        delta.old = None;
                        delta.new = None;
                    }
                    change
                })
                .collect();
            if sent.is_empty() {
                continue;
            }
            let failure = match std::mem::replace(&mut self.slots[index], Slot::Busy) {
                Slot::Busy => continue,
                Slot::Crashed { message } => {
                    let reason = format!("it crashed earlier ({message})");
                    self.slots[index] = Slot::Crashed { message };
                    Some(SubscriberFailure::Unavailable { reason })
                }
                Slot::Ready(extension) => {
                    let payload = Event {
                        event,
                        operation: self.state.op.clone(),
                        context: self.context.clone(),
                        changes: sent,
                        commit: commit.map(str::to_string),
                    };
                    self.run_subscriber(index, extension, &payload)
                }
            };
            if let Some(failure) = failure {
                failures.push(EventFailure {
                    extension: manifest.name.clone(),
                    event,
                    failure,
                });
            }
        }
        failures
    }

    /// Runs `extension`, the subscriber in slot `index`, on `payload`, and
    /// puts it back in its slot, or marks the slot crashed when it panics.
    fn run_subscriber(
        &mut self,
        index: usize,
        mut extension: Box<dyn Extension>,
        payload: &Event,
    ) -> Option<SubscriberFailure> {
        let name = self.manifests[index].name.clone();
        let depth = self.state.stack.len();
        self.state.stack.push(name.clone());
        let started = Instant::now();
        let (answer, paused) = {
            let mut inner = self.nested(
                Mode::Event(payload.event),
                Some(started + self.event_deadline),
            );
            let answer = catch_unwind(AssertUnwindSafe(|| extension.event(payload, &mut inner)));
            (answer, inner.paused)
        };
        // The nested calls it made are not its own time, nor is what it
        // waited for its turn with a shared process.
        let elapsed = started
            .elapsed()
            .saturating_sub(paused)
            .saturating_sub(extension.take_wait());
        self.state.stack.truncate(depth);
        let answer = match answer {
            Ok(answer) => {
                if let Some(fault) = extension.take_fault() {
                    drop(extension);
                    self.slots[index] = Slot::Crashed {
                        message: fault.to_string(),
                    };
                    return Some(match fault {
                        Fault::DeadlineExceeded {
                            deadline_ms,
                            elapsed_ms,
                        } => SubscriberFailure::DeadlineExceeded {
                            deadline_ms,
                            elapsed_ms,
                        },
                        Fault::Crashed { message } => SubscriberFailure::Crashed { message },
                    });
                }
                self.slots[index] = Slot::Ready(extension);
                answer
            }
            Err(panic) => {
                drop(extension);
                let message = panic_message(&*panic);
                self.slots[index] = Slot::Crashed {
                    message: message.clone(),
                };
                self.abandon_busy(&name, &message);
                return Some(SubscriberFailure::Crashed { message });
            }
        };
        if elapsed > self.event_deadline {
            return Some(SubscriberFailure::DeadlineExceeded {
                deadline_ms: u64::try_from(self.event_deadline.as_millis()).unwrap_or(u64::MAX),
                elapsed_ms: u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX),
            });
        }
        match answer {
            Ok(Verdict::Accept) => None,
            Ok(Verdict::Refuse(reasons)) => Some(SubscriberFailure::Refused { reasons }),
            Err(error) => Some(SubscriberFailure::Failed(error)),
        }
    }

    /// Has `contributor` fill the slot `query` names: what it puts there or
    /// why it failed, or `None` when it has nothing to show or is not asked,
    /// being on the call stack.
    ///
    /// Its operation is called read-only and under a panic guard, with the
    /// lesser of the fragment deadline and what is left of the budget; not
    /// at all when that is less than half a deadline, since a child given a
    /// sliver of time would be stopped for it. One that crashed earlier is
    /// not asked either, and fails as unavailable.
    fn fill(&mut self, contributor: &Contributor, query: &SlotQuery) -> Option<FragmentContent> {
        let Contributor {
            extension: index,
            op,
            mount,
        } = contributor;
        let left = self.contributors.budget.saturating_sub(self.state.filling);
        let time = self.contributors.deadline.min(left);
        let name = self.manifests[*index].name.clone();
        match &self.slots[*index] {
            Slot::Busy => return None,
            // Whether or not time is left: that is not why it is not asked.
            Slot::Crashed { .. } => {
                let err = Error::ExtensionUnavailable {
                    extension: name,
                    op: op.clone(),
                };
                return Some(FragmentContent::Failed(FragmentFailure::from(&err)));
            }
            Slot::Ready(_) if time.is_zero() || time < self.contributors.deadline / 2 => {
                let why = format!(
                    "extension `{name}` was not asked: this page's other fragments took {} ms of \
                     the {} ms they may",
                    self.state.filling.as_millis(),
                    self.contributors.budget.as_millis(),
                );
                let failure = FragmentFailure::new(FailureKind::TimeSpent, why);
                return Some(FragmentContent::Failed(failure));
            }
            Slot::Ready(_) => {}
        }
        let request = SlotRequest {
            query: query.clone(),
            mount: mount.clone(),
            pages: self.pages.clone(),
        };
        let depth = self.state.stack.len();
        let started = Instant::now();
        let answer = {
            let mut inner = self.nested(Mode::Fragment, Some(started + time));
            let input = serde_json::json!(request);
            catch_unwind(AssertUnwindSafe(|| inner.invoke(op, input).0))
        };
        self.state.filling += started.elapsed();
        let answer = answer.unwrap_or_else(|panic| {
            self.state.stack.truncate(depth);
            let message = panic_message(&*panic);
            self.slots[*index] = Slot::Crashed {
                message: message.clone(),
            };
            self.abandon_busy(&name, &message);
            Err(Error::ExtensionCrashed {
                extension: name,
                op: op.clone(),
                message,
            })
        });
        match answer {
            Ok(output) => ui::content(query, op, output),
            Err(err) => Some(FragmentContent::Failed(FragmentFailure::from(&err))),
        }
    }

    /// After extension `crashed` panicked: every extension a nested call
    /// left mid-call during the unwind — busy, but no longer on the call
    /// stack — is marked crashed too, since its state can no longer be
    /// trusted.
    fn abandon_busy(&mut self, crashed: &str, message: &str) {
        for (slot, manifest) in self.slots.iter_mut().zip(self.manifests) {
            if matches!(slot, Slot::Busy) && !self.state.stack.contains(&manifest.name) {
                *slot = Slot::Crashed {
                    message: format!("left mid-call when extension `{crashed}` crashed: {message}"),
                };
            }
        }
    }

    /// What the store holds at `path` now, staged content first.
    fn current(&self, path: &RelPath) -> Option<String> {
        if self.store.exists(path) {
            self.store.read(path).ok()
        } else {
            None
        }
    }

    /// The call's changed documents so far: each document path written or
    /// deleted whose content now differs from before the call, in path
    /// order.
    fn changeset(&self) -> Vec<Change> {
        let mut changes: Vec<Change> = self
            .state
            .originals
            .iter()
            .filter_map(|(path, original)| {
                let located = self.kinds.classify(path.as_str())?;
                let delta = Delta::between(original.as_deref(), self.current(path).as_deref())?;
                Some(change(&located, path, Some(delta)))
            })
            .collect();
        changes.sort_by(|a, b| a.path.cmp(&b.path));
        changes
    }

    /// Decides whether a write of `new` to `path` (`None`: its deletion)
    /// may be staged: never while an event is delivered or a slot is filled,
    /// in a call that may not write, which it dooms, or once the call holds a
    /// refusal; otherwise, when `path` is a document whose content would
    /// change, only when each contributed field the write changes
    /// holds a valid value, and then when every `pre-write` subscriber of
    /// its kind not on the call stack accepts it. Records `path`'s content
    /// on first touch.
    fn admit(&mut self, path: &RelPath, new: Option<&str>) -> std::result::Result<(), Blocked> {
        if let Mode::Event(event) = self.mode {
            return Err(Blocked::InEvent(event));
        }
        if self.mode == Mode::Fragment {
            return Err(Blocked::InFragment);
        }
        if let Some(reason) = self.writes_refused {
            let op = self.op.unwrap_or_default().to_string();
            self.state.wrote_unserved.get_or_insert_with(|| op.clone());
            let reason = reason.to_string();
            return Err(Blocked::NotServed { op, reason });
        }
        if !self.state.refusals.is_empty() {
            return Err(Blocked::Refused);
        }
        let current = self.current(path);
        if !self.state.originals.iter().any(|(seen, _)| seen == path) {
            self.state.originals.push((path.clone(), current.clone()));
        }
        let Some(located) = self.kinds.classify(path.as_str()) else {
            return Ok(());
        };
        let Some(delta) = Delta::between(current.as_deref(), new) else {
            return Ok(());
        };
        if let Some(new) = new
            && let Some(invalid) = self.invalid_field(&located, current.as_deref(), new)
        {
            return Err(Blocked::InvalidField(invalid));
        }
        let changes = [change(&located, path, Some(delta))];
        let failures = self.deliver(EventName::PreWrite, &changes, None);
        if failures.is_empty() {
            Ok(())
        } else {
            self.state.refusals.extend(failures);
            Err(Blocked::Refused)
        }
    }

    /// The first contributed field that writing `new` as the document
    /// `located` places, which now holds `current`, would give an invalid
    /// value. A text that is no document is not checked.
    fn invalid_field(
        &self,
        located: &Located,
        current: Option<&str>,
        new: &str,
    ) -> Option<InvalidField> {
        let kind = self.kinds.kind(located.kind())?;
        if kind.contributed().is_empty() {
            return None;
        }
        let new = Doc::parse(new).ok()?;
        contributed::invalid_change(self.kinds, self.fields, kind, &new, || {
            self.before(located, current)
        })
    }

    /// What a value written to the document `located` places is compared
    /// with, to tell whether the write changes it: the document as it is,
    /// at its path (`current`) or, when there is none there, in another of
    /// its layouts. For a document that does not exist it is every document
    /// of its kind this call removed, since one of them may be moving to a
    /// new ID.
    fn before(&self, located: &Located, current: Option<&str>) -> Vec<Doc> {
        let elsewhere = || {
            let project = located.var("project")?;
            let path = self
                .kinds
                .locate(&*self.store, &located.doc_ref(), project)?;
            self.current(&path)
        };
        if let Some(text) = current.map(str::to_string).or_else(elsewhere) {
            return Doc::parse(&text).into_iter().collect();
        }
        self.state
            .originals
            .iter()
            .filter(|(path, _)| {
                let at = self.kinds.classify(path.as_str());
                at.is_some_and(|at| at.kind() == located.kind()) && !self.store.exists(path)
            })
            .filter_map(|(_, original)| Doc::parse(original.as_deref()?).ok())
            .collect()
    }

    /// `blocked` as the document methods report it.
    fn blocked(&self, blocked: Blocked, path: &RelPath) -> Error {
        match blocked {
            Blocked::InEvent(event) => Error::WriteInEvent { event },
            Blocked::InFragment => Error::WriteInFragment,
            Blocked::NotServed { op, reason } => Error::CallNotServed { op, reason },
            Blocked::Refused => Error::WriteRefused {
                path: path.as_str().to_string(),
                doc: self.kinds.classify(path.as_str()).map(|at| at.label()),
            },
            Blocked::InvalidField(InvalidField {
                field,
                extension,
                violations,
            }) => Error::InvalidField {
                doc: self
                    .kinds
                    .classify(path.as_str())
                    .map_or_else(|| path.as_str().to_string(), |at| at.label()),
                field,
                extension,
                violations,
            },
        }
    }

    /// `blocked` as the store port reports it.
    fn blocked_kernel(&self, blocked: Blocked, path: &RelPath) -> rdm_kernel::Error {
        let reason = match blocked {
            Blocked::InEvent(event) => {
                format!(
                    "extensions cannot write while handling `{event}`: events read and never write"
                )
            }
            Blocked::InFragment => Error::WriteInFragment.to_string(),
            Blocked::NotServed { reason, .. } => reason,
            Blocked::Refused => self
                .state
                .refusals
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("; "),
            Blocked::InvalidField(InvalidField {
                field,
                extension,
                violations,
            }) => format!(
                "its field `{field}`, which extension `{extension}` adds, is invalid — {}",
                joined(&violations)
            ),
        };
        rdm_kernel::Error::WriteRefused {
            path: path.as_str().to_string(),
            reason,
        }
    }

    /// Where document `doc` of project `project` lives in each of its
    /// kind's layouts, in declaration order
    /// ([`rdm_kernel::KindRegistry::layout_paths`]).
    fn layouts(&self, project: &str, doc: &DocRef) -> Result<Vec<(&'static str, RelPath)>> {
        self.kinds
            .layout_paths(doc, project)
            .ok_or_else(|| Error::InvalidDocRef { doc: doc.label() })
    }

    /// The path document `doc` is stored at now, if it exists
    /// ([`rdm_kernel::KindRegistry::locate`]).
    fn located(&self, project: &str, doc: &DocRef) -> Result<Option<RelPath>> {
        self.layouts(project, doc)?;
        Ok(self.kinds.locate(&*self.store, doc, project))
    }

    /// Stages a write and records it.
    fn stage_write(&mut self, path: &RelPath, content: String) -> rdm_kernel::Result<()> {
        self.store.write(path, content)?;
        self.state.writes.push(path.as_str().to_string());
        Ok(())
    }

    /// Stages a deletion and records it.
    fn stage_delete(&mut self, path: &RelPath) -> rdm_kernel::Result<()> {
        self.store.delete(path)?;
        self.state.writes.push(path.as_str().to_string());
        Ok(())
    }

    /// Role `role`'s `changes` facet.
    fn changes(&self, role: RepoRole) -> Result<&'a dyn ChangeSource> {
        self.workspace
            .role(role)
            .changes
            .ok_or(Error::NoRepository {
                role,
                facet: RepoFacet::Changes,
            })
    }

    /// Role `role`'s `worktrees` facet.
    fn worktrees(&self, role: RepoRole) -> Result<&'a dyn WorktreeRepo> {
        self.workspace
            .role(role)
            .worktrees
            .ok_or(Error::NoRepository {
                role,
                facet: RepoFacet::Worktrees,
            })
    }
}

/// `err` naming document `path`, when it is a frontmatter error.
pub(crate) fn in_document(path: &RelPath) -> impl Fn(rdm_kernel::Error) -> Error + '_ {
    move |err| match err {
        rdm_kernel::Error::FrontmatterParse(problem) => Error::Kernel(
            rdm_kernel::Error::FrontmatterParse(problem.in_document(path.as_str())),
        ),
        other => Error::Kernel(other),
    }
}

impl<S: VersionedStore> Host for CallScope<'_, S> {
    fn kinds(&self) -> &KindRegistry {
        self.kinds
    }

    fn context(&self) -> &CallContext {
        self.context
    }

    fn deadline(&self) -> Option<Instant> {
        let paused = if self.deadline_is_fixed() {
            Duration::ZERO
        } else {
            self.paused
        };
        self.deadline_at.map(|at| at + paused)
    }

    fn deadline_is_fixed(&self) -> bool {
        self.mode == Mode::Fragment
    }

    fn list(&self, query: &DocQuery) -> Result<Vec<ListedDoc>> {
        Ok(query::list(self.kinds, &*self.store, query)?)
    }

    fn get(&self, project: &str, doc: &DocRef, at: Option<&str>) -> Result<Option<Doc>> {
        for (_, path) in self.layouts(project, doc)? {
            let text = match at {
                None if !self.store.exists(&path) => continue,
                None => self.store.read(&path)?,
                Some(rev) => match self.store.fetch_body_at(&path, rev) {
                    Ok(text) => text,
                    Err(rdm_kernel::Error::BodyAtRevisionMissing { .. }) => continue,
                    Err(err) => return Err(Error::Kernel(err)),
                },
            };
            return Doc::parse(&text).map(Some).map_err(in_document(&path));
        }
        Ok(None)
    }

    fn put(&mut self, project: &str, doc: &DocRef, content: &Doc) -> Result<()> {
        let path = match self.located(project, doc)? {
            Some(path) => path,
            None => self.layouts(project, doc)?.swap_remove(0).1,
        };
        let text = content.render().map_err(in_document(&path))?;
        self.admit(&path, Some(&text))
            .map_err(|blocked| self.blocked(blocked, &path))?;
        Ok(self.stage_write(&path, text)?)
    }

    fn delete(&mut self, project: &str, doc: &DocRef) -> Result<()> {
        let path = self
            .located(project, doc)?
            .ok_or_else(|| Error::DocumentNotFound { doc: doc.label() })?;
        self.admit(&path, None)
            .map_err(|blocked| self.blocked(blocked, &path))?;
        Ok(self.stage_delete(&path)?)
    }

    fn relocate(&mut self, project: &str, doc: &DocRef, to_layout: &str) -> Result<()> {
        let planned = rdm_kernel::relocate::plan(self.kinds, &*self.store, project, doc, to_layout)
            .map_err(|err| match err {
                RelocateError::InvalidDocRef { doc } => Error::InvalidDocRef { doc },
                RelocateError::UnknownLayout { kind, layout } => {
                    Error::UnknownLayout { kind, layout }
                }
                RelocateError::NotFound { doc } => Error::DocumentNotFound { doc },
                RelocateError::Store(err) => Error::Kernel(err),
            })?;
        let Some(Relocation { from, to }) = planned else {
            return Ok(());
        };
        let text = self.store.read(&from)?;
        self.admit(&to, Some(&text))
            .map_err(|blocked| self.blocked(blocked, &to))?;
        self.stage_write(&to, text)?;
        self.admit(&from, None)
            .map_err(|blocked| self.blocked(blocked, &from))?;
        Ok(self.stage_delete(&from)?)
    }

    fn edges(&self, project: &str, query: &EdgeQuery) -> Result<Vec<Edge>> {
        let table = match self.edge_cache {
            // Every write and delete the call staged is in the list, whoever
            // staged it, so what the cache is read and kept from is only
            // what is committed.
            Some(cache) if self.state.writes.is_empty() => {
                cache.read(self.kinds, &*self.store, project)?
            }
            _ => Arc::new(EdgeTable::build(self.kinds, &*self.store, project)?),
        };
        Ok(table
            .edges()
            .iter()
            .filter(|edge| query.matches(edge))
            .cloned()
            .collect())
    }

    fn tag_counts(&self, project: &str, kinds: &[String]) -> Result<Vec<TagUse>> {
        let kinds: Vec<&str> = kinds.iter().map(String::as_str).collect();
        Ok(tags::tag_counts(self.kinds, &*self.store, project, &kinds)?)
    }

    fn last_changes(&self, project: &str, docs: &[DocRef]) -> Result<LastChanges> {
        let documents = docs
            .iter()
            .map(|doc| {
                let layouts = self.layouts(project, doc)?;
                Ok(layouts.into_iter().map(|(_, path)| path).collect())
            })
            .collect::<Result<Vec<Vec<RelPath>>>>()?;
        match self.history {
            Some(index) => Ok(index.read(&*self.store, &documents)?),
            None => Ok(LastChanges::NotIndexed),
        }
    }

    fn contributed(&self, kind: &str, content: &Doc) -> Result<Vec<Contributed>> {
        let kind = self.kinds.kind(kind);
        Ok(kind.map_or_else(Vec::new, |kind| {
            contributed::present(self.kinds, self.fields, kind, content)
        }))
    }

    fn fragments(&mut self, query: &SlotQuery) -> Result<Vec<Fragment>> {
        if !SLOTS.contains(&query.slot.as_str()) {
            let slot = query.slot.clone();
            return Err(Error::UnknownSlot { slot });
        }
        let contributors = self.contributors;
        let Some(contributors) = contributors.by_slot.get(&query.slot) else {
            return Ok(Vec::new());
        };
        // Fragments never nest, and an event has no page.
        if self.mode != Mode::Operation || query.is_moot() {
            return Ok(Vec::new());
        }
        let asked = Instant::now();
        let mut fragments = Vec::new();
        for contributor in contributors {
            let Some(content) = self.fill(contributor, query) else {
                continue;
            };
            let extension = self.manifests[contributor.extension].name.clone();
            if let FragmentContent::Failed(failure) = &content {
                self.state.fragment_failures.push(FailedFragment {
                    extension: extension.clone(),
                    slot: query.slot.clone(),
                    failure: failure.clone(),
                });
            }
            fragments.push(Fragment { extension, content });
        }
        self.paused += asked.elapsed();
        Ok(fragments)
    }

    fn repo_attached(&self, role: RepoRole, facet: RepoFacet) -> bool {
        let ports = self.workspace.role(role);
        match facet {
            RepoFacet::Changes => ports.changes.is_some(),
            RepoFacet::Worktrees => ports.worktrees.is_some(),
        }
    }

    fn repo_location(&self, role: RepoRole) -> Option<std::result::Result<RepoLocation, String>> {
        self.workspace.role(role).location.cloned()
    }

    fn repo_distinct_error(&self, role: RepoRole) -> Option<String> {
        self.workspace.role(role).distinct_error.map(str::to_string)
    }

    fn repo_item(&self, role: RepoRole) -> Option<std::result::Result<DocRef, String>> {
        self.workspace.role(role).item.cloned()
    }

    fn plan_location(&self) -> Option<RepoLocation> {
        self.workspace.plan().cloned()
    }

    fn repo_rev_parse(&self, role: RepoRole, rev: &str) -> Result<Option<String>> {
        Ok(self.changes(role)?.rev_parse(rev)?)
    }

    fn repo_read(&self, role: RepoRole, rev: &str, path: &str) -> Result<SourceEntry> {
        Ok(self.changes(role)?.read_at(rev, path)?)
    }

    fn repo_list(&self, role: RepoRole, rev: &str, dir: &str) -> Result<SourceListing> {
        Ok(self.changes(role)?.list_at(rev, dir)?)
    }

    fn repo_read_object(&self, role: RepoRole, id: &str) -> Result<Option<Vec<u8>>> {
        Ok(self.changes(role)?.read_object(id)?)
    }

    fn repo_diff(
        &self,
        role: RepoRole,
        base: &str,
        head: &str,
        path: &str,
    ) -> Result<Option<String>> {
        Ok(self.changes(role)?.unified_diff(base, head, path)?)
    }

    fn repo_history(&self, role: RepoRole, rev: &str, days: u32) -> Result<SourceHistory> {
        Ok(self.changes(role)?.history_at(rev, days)?)
    }

    fn repo_merge_base(&self, role: RepoRole, a: &str, b: &str) -> Result<Option<String>> {
        Ok(self.changes(role)?.merge_base(a, b)?)
    }

    fn repo_current_branch(&self, role: RepoRole) -> Result<Option<String>> {
        Ok(self.changes(role)?.current_branch()?)
    }

    fn repo_reachable(&self, role: RepoRole, commit: &str) -> Result<bool> {
        Ok(self.changes(role)?.is_reachable(commit)?)
    }

    fn worktree_list(&self, role: RepoRole) -> Result<Vec<LinkedWorktree>> {
        Ok(self.worktrees(role)?.linked_worktrees()?)
    }

    fn worktree_status(&self, role: RepoRole, checkout: &Path) -> Result<String> {
        Ok(self.worktrees(role)?.status_porcelain(checkout)?)
    }

    fn worktree_branch(&self, role: RepoRole, checkout: &Path) -> Result<Option<String>> {
        Ok(self.worktrees(role)?.current_branch(checkout)?)
    }

    fn worktree_head(&self, role: RepoRole, checkout: &Path) -> Result<String> {
        Ok(self.worktrees(role)?.head(checkout)?)
    }

    fn worktree_resolve_commit(
        &self,
        role: RepoRole,
        checkout: &Path,
        rev: &str,
    ) -> Result<String> {
        Ok(self.worktrees(role)?.resolve_commit(checkout, rev)?)
    }

    fn worktree_is_ancestor(
        &self,
        role: RepoRole,
        checkout: &Path,
        ancestor: &str,
        descendant: &str,
    ) -> Result<bool> {
        Ok(self
            .worktrees(role)?
            .is_ancestor(checkout, ancestor, descendant)?)
    }

    fn worktree_merge_base(
        &self,
        role: RepoRole,
        checkout: &Path,
        a: &str,
        b: &str,
    ) -> Result<String> {
        Ok(self.worktrees(role)?.merge_base(checkout, a, b)?)
    }

    fn worktree_changed_paths(
        &self,
        role: RepoRole,
        checkout: &Path,
        base: &str,
        head: &str,
    ) -> Result<Vec<String>> {
        Ok(self.worktrees(role)?.changed_paths(checkout, base, head)?)
    }

    fn worktree_diff(
        &self,
        role: RepoRole,
        checkout: &Path,
        base: &str,
        head: &str,
    ) -> Result<String> {
        Ok(self.worktrees(role)?.diff(checkout, base, head)?)
    }

    fn worktree_common_dir(&self, role: RepoRole, checkout: &Path) -> Result<PathBuf> {
        Ok(self.worktrees(role)?.common_dir(checkout)?)
    }

    fn worktree_canonical_path(&self, role: RepoRole, path: &Path) -> Result<PathBuf> {
        self.worktrees(role)?
            .canonical_path(path)
            .map_err(|err| Error::Kernel(rdm_kernel::Error::Io(err)))
    }

    fn read_path(&self, path: &RelPath) -> rdm_kernel::Result<String> {
        self.store.read(path)
    }

    fn path_exists(&self, path: &RelPath) -> bool {
        self.store.exists(path)
    }

    fn list_dir(&self, path: &RelPath) -> rdm_kernel::Result<Vec<DirEntry>> {
        self.store.list(path)
    }

    fn write_path(&mut self, path: &RelPath, content: String) -> rdm_kernel::Result<()> {
        self.admit(path, Some(&content))
            .map_err(|blocked| self.blocked_kernel(blocked, path))?;
        self.stage_write(path, content)
    }

    fn delete_path(&mut self, path: &RelPath) -> rdm_kernel::Result<()> {
        self.admit(path, None)
            .map_err(|blocked| self.blocked_kernel(blocked, path))?;
        self.stage_delete(path)
    }

    fn head(&self) -> rdm_kernel::Result<String> {
        self.store.head_sha()
    }

    fn read_path_at(&self, path: &RelPath, rev: &str) -> rdm_kernel::Result<String> {
        self.store.fetch_body_at(path, rev)
    }

    fn path_revisions(&self, path: &RelPath) -> rdm_kernel::Result<Vec<Revision>> {
        self.store.revisions_of(path)
    }

    fn resolve_revision(&self, rev: &str) -> rdm_kernel::Result<Option<String>> {
        self.store.resolve_revision(rev)
    }

    fn call(&mut self, op: &str, input: Value) -> Result<Value> {
        let called = Instant::now();
        let (result, wrote) = self.invoke(op, input);
        self.paused += called.elapsed();
        if let Err(err) = &result
            && wrote
            && self.state.poison.is_none()
        {
            self.state.poison = Some((op.to_string(), ExtensionError::from(err)));
        }
        result
    }

    fn warn(&mut self, warning: Warning) {
        if self.mode == Mode::Operation {
            self.state.warnings.push(warning);
        }
    }
}
