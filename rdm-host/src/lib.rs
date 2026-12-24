#![warn(missing_docs)]
//! rdm-host: the extension host rdm is built on.
//!
//! An extension contributes operations — named, schema-described units of
//! behaviour — and reaches documents, the source repository and other
//! extensions only through the [`Host`] it is handed. This crate holds the
//! extension API ([`Manifest`], [`OperationSpec`], [`AdapterHints`], the
//! [`Extension`] and [`Host`] traits), the operation registry and
//! dispatcher ([`ExtensionHost`]), the JSON Schema subset operations are
//! described in ([`schema`]), the store-port bridge ([`HostStore`]) and
//! the built-in `kernel` extension that offers the kernel's own queries
//! ([`KernelExtension`]).
//!
//! A built-in extension is a crate implementing [`Extension`], compiled
//! into the binary behind a cargo feature and handed to
//! [`ExtensionHost::builder`]. An executable extension is a separate
//! program, registered as an [`ExecutableExtension`]: the host runs it as a
//! child process and speaks the executable [`protocol`] to it over its
//! stdin and stdout, starting it only when one of its operations or events
//! is involved (its manifest is kept in a [`ManifestCache`]). Both are the
//! same [`Extension`] to the registry and the dispatcher, and the child
//! side, [`protocol::serve`], runs any [`Extension`], so an extension
//! written in Rust runs either way unchanged. One top-level [`ExtensionHost::call`] is one
//! changeset: every write any extension makes while it runs is staged
//! together, committed once on success, and discarded on any failure.
//!
//! Around those writes the host delivers the write-path [`event`]s an
//! extension's manifest subscribes to: `pre-write` per document and
//! `validate` per changeset, either of which can refuse, then
//! `post-write` and `post-commit`, which cannot. Every call carries a
//! [`CallContext`]: the actor and keyed entries its caller set.
//!
//! An adapter — rdm's CLI, say — turns an operation into a command of its
//! own through [`adapter`]: the operation as a [`CommandShape`] built from
//! its spec, schema and hints, its arguments' text converted to input and
//! checked with [`ExtensionHost::check_input`] before anything runs, and
//! its output described in the shared rendering vocabulary ([`view`]) —
//! by the extension ([`ExtensionHost::view`]) or [`Generic`]ally — and
//! rendered as text or markdown.
//!
//! The crate depends on `rdm-kernel` only, never on `rdm-core`, so it
//! cannot see a domain kind: a built-in extension is written against
//! exactly the API an executable extension has.

/// An operation as an adapter-neutral command, its arguments as input, and
/// its output rendered generically.
pub mod adapter;
/// The operation context map.
pub mod context;
mod contributed;
/// The dispatcher: one top-level call, one changeset.
pub mod dispatch;
mod doc_history;
/// Each project's edge table, kept between calls.
pub mod edge_cache;
/// The host's error type.
pub mod error;
/// Write-path events, subscriptions and verdicts.
pub mod event;
/// Executable extensions: a child process over the executable protocol,
/// and the manifest cache.
pub mod executable;
/// The [`Extension`] trait and its error.
pub mod extension;
/// The last commit of every path, kept between calls.
pub mod history_index;
/// The [`Host`] trait.
pub mod host_api;
/// HTTP contributions: the routes and assets a manifest declares.
pub mod http;
/// The built-in `kernel` extension.
pub mod kernel_ops;
/// Manifests, operation specs and adapter hints.
pub mod manifest;
/// The executable extension protocol: its JSON-RPC messages, method
/// names, params and results, and the wire forms of the kernel types.
pub mod protocol;
/// The operation registry.
pub mod registry;
/// The host's own `repo` extension: the plan repo's version control as host
/// operations.
pub mod repo_ops;
/// The JSON Schema subset.
pub mod schema;
/// A `Store` over a [`Host`].
pub mod store_port;
mod text_diff;
/// UI contributions: the slots of the server's pages an extension fills.
pub mod ui;
/// The rendering vocabulary an operation's output is described in.
pub mod view;
/// The repositories an adapter attaches to a call, by role.
pub mod workspace;
/// The kernel's source and worktree traits over a [`Host`]'s workspace.
pub mod workspace_port;

/// The `semver` crate a [`Manifest`] names its versions in, so an
/// extension crate need not depend on it separately.
pub use semver;

pub use adapter::{
    CommandShape, Conflicting, Generic, InputError, Param, ParamKind, ParamSource, Raw, ShapeError,
};
pub use context::{CallContext, ContextError};
pub use contributed::Contributed;
pub use dispatch::{CallOutcome, Ports, RouteOutcome};
pub use edge_cache::EdgeCache;
pub use error::{Error, Result};
pub use event::{
    Change, ChangeAction, CommitInfo, DEFAULT_CALL_DEADLINE, DEFAULT_EVENT_DEADLINE, Delta, Event,
    EventDetail, EventFailure, EventName, Reason, SubscriberFailure, Subscription, Verdict,
};
pub use executable::{ExecutableExtension, ManifestCache, SharedExecutable};
pub use extension::{
    ErrorClass, Extension, ExtensionError, Fault, RenderRequest, ViewRequest, Warning,
};
pub use history_index::{HistoryIndex, LastChange, LastChanges};
pub use host_api::{EdgeQuery, Host};
pub use http::{
    AssetSpec, HttpBody, HttpMounts, NavEntry, NavLink, PageOf, Pages, Resolved, RouteMethod,
    RoutePattern, RouteRequest, RouteResponse, RouteSpec, SetCookie,
};
pub use kernel_ops::KernelExtension;
pub use manifest::{
    API_VERSION, AdapterAction, AdapterFlag, AdapterHints, BodyInput, CommandHint, FieldReference,
    FieldSpec, FlagHint, Manifest, ManifestError, OperationSpec, RenderFormat,
};
pub use registry::{
    ExtensionHost, ExtensionHostBuilder, FieldOwner, Refusal, RefusalReason, Unmet,
    UnmetRequirement,
};
pub use repo_ops::RepoExtension;
pub use schema::{Schema, SchemaError, Violation};
pub use store_port::HostStore;
pub use ui::{
    DEFAULT_FRAGMENT_BUDGET, DEFAULT_FRAGMENT_DEADLINE, FailedFragment, FailureKind, Fragment,
    FragmentContent, FragmentFailure, SLOTS, SlotAnswer, SlotQuery, SlotRequest, SlotSpec,
};
pub use view::{Block, Field, NextStep, NoSpell, Spell, TreeItem, View};
pub use workspace::{
    CallWorkspace, FindWorkspace, RepoFacet, RepoLocation, RepoPorts, RepoRole, Workspace,
};
pub use workspace_port::{HostChangeSource, HostWorktreeRepo};
