#![warn(missing_docs)]
//! rdm-extkit: the glue rdm's built-in extensions share.
//!
//! Every first-party extension crate (`rdm-ext-<family>`) wraps existing
//! `rdm_core` functions as host operations, and each needs the same few
//! pieces around those calls: decoding a validated input into a typed
//! struct, parsing the CLI's string values with `FromStr`, serialising the
//! output, mapping a core error to an [`ExtensionError`] with one class
//! table, building a namespaced [`Warning`] to record with
//! [`Host::warn`](rdm_host::Host::warn), and the JSON Schema fragments
//! operation specs are written in.
//! This crate holds them once. So it does the two keys that say when an item
//! last changed ([`last_changed`]), which the extensions owning items share.
//!
//! It also holds how an extension reaches plan items it does not own —
//! only through the host's item operations ([`items`]): every task read of
//! every extension but the tasks extension, and every roadmap and phase
//! read of every extension but the roadmaps extension, goes through
//! [`items::PlanItems`], and a direct caller (an `rdm` command, an
//! rdm-server handler) joins its store to a host with [`items::Hosted`].
//! Behind the `test-support` feature, a stand-in item extension proves it
//! (`test_support`).
//!
//! For the extensions that read a project's source repository, it holds the
//! path globs they are configured with ([`glob`]), how they reach that
//! repository or say why there is none, and which of its revisions they read
//! for whom ([`source`]). For all that show text of one, it holds how that
//! text is made safe to show ([`text`]).
//!
//! It is a library, not an extension: it implements no [`rdm_host::Extension`]
//! and is not named `rdm-ext-*`. Extension crates may depend on it; it never
//! depends on an extension crate, so extension crates still never depend on
//! each other.

pub mod glob;
pub mod items;
pub mod last_changed;
pub mod source;
#[cfg(feature = "test-support")]
pub mod test_support;
pub mod text;

use std::collections::BTreeMap;
use std::str::FromStr;

use rdm_core::error::Error as CoreError;
use rdm_host::semver::{Version, VersionReq};
use rdm_host::{
    AdapterHints, Contributed, ErrorClass, ExtensionError, Host, Manifest, OperationSpec,
    Subscription, Warning,
};
use rdm_kernel::kind::DocRef;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::source::RevisionError;

/// The metadata rows of a document's view: `fields`, then one for each
/// contributed field `output` carries ([`contributed_fields`]).
#[must_use]
pub fn with_contributed_fields<L: Into<String>>(
    fields: Vec<(L, String)>,
    output: &Value,
) -> Vec<(String, String)> {
    fields
        .into_iter()
        .map(|(label, value)| (label.into(), value))
        .chain(contributed_fields(output))
        .collect()
}

/// The rows showing the contributed fields that `output` carries
/// ([`Kit::with_contributed`]), each labelled with its field and extension:
/// a list's items are joined with `, `, a string is shown bare, and anything
/// else as compact JSON. What is wrong with a value follows it.
///
/// # Examples
///
/// ```
/// use rdm_extkit::contributed_fields;
/// use serde_json::json;
///
/// let rows = contributed_fields(&json!({
///     "contributed": [
///         { "extension": "acme-dag", "field": "acme_blocks",
///           "value": ["rdm:task/t2", "rdm:task/t3"] },
///         { "extension": "acme-dag", "field": "acme_weight", "value": "soon",
///           "problems": [{ "pointer": "", "problem": "expected integer" }] },
///     ]
/// }));
/// let row = |label: &str, value: &str| (label.to_string(), value.to_string());
/// assert_eq!(rows, [
///     row("acme_blocks (acme-dag)", "rdm:task/t2, rdm:task/t3"),
///     row("acme_weight (acme-dag)", "soon (invalid: expected integer)"),
/// ]);
/// ```
#[must_use]
pub fn contributed_fields(output: &Value) -> Vec<(String, String)> {
    let contributed = output.get("contributed").cloned();
    let contributed: Vec<Contributed> = contributed
        .and_then(|fields| serde_json::from_value(fields).ok())
        .unwrap_or_default();
    contributed.iter().map(Contributed::row).collect()
}

/// The helpers of one extension, which namespace every error code they
/// make with the extension's name (`tasks.invalid-input`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Kit {
    ns: &'static str,
}

impl Kit {
    /// The helpers of extension `ns`.
    #[must_use]
    pub const fn new(ns: &'static str) -> Kit {
        Kit { ns }
    }

    /// The extension's name, the namespace of its error codes.
    #[must_use]
    pub const fn ns(self) -> &'static str {
        self.ns
    }

    /// An `invalid-input` error carrying `message`.
    #[must_use]
    pub fn invalid_input(self, message: impl Into<String>) -> ExtensionError {
        ExtensionError::new(
            format!("{}.invalid-input", self.ns),
            message,
            ErrorClass::InvalidInput,
        )
    }

    /// Decodes `raw` into `T` (a `deny_unknown_fields` struct, typically).
    ///
    /// # Errors
    ///
    /// An `invalid-input` error when `raw` does not decode.
    pub fn input<T: DeserializeOwned>(self, raw: Value) -> Result<T, ExtensionError> {
        serde_json::from_value(raw).map_err(|err| self.invalid_input(err.to_string()))
    }

    /// Parses `value`, when present, with `T`'s `FromStr`.
    ///
    /// # Errors
    ///
    /// An `invalid-input` error carrying the parse error's message.
    pub fn parse<T: FromStr>(self, value: Option<String>) -> Result<Option<T>, ExtensionError>
    where
        T::Err: std::fmt::Display,
    {
        value
            .map(|value| {
                value
                    .parse::<T>()
                    .map_err(|err| self.invalid_input(err.to_string()))
            })
            .transpose()
    }

    /// `value` as a JSON value.
    ///
    /// # Errors
    ///
    /// An `internal` error when `value` does not serialise.
    pub fn output(self, value: impl Serialize) -> Result<Value, ExtensionError> {
        serde_json::to_value(value).map_err(|err| {
            ExtensionError::new(
                format!("{}.serialize", self.ns),
                err.to_string(),
                ErrorClass::Internal,
            )
        })
    }

    /// `output`, what an operation returns of document `doc` of `project`,
    /// with the fields extensions contribute to its kind under
    /// `contributed`: `[{extension, field, value, problems?}]`, as the
    /// document has them now, staged content included. `output` itself when
    /// it has none.
    ///
    /// # Errors
    ///
    /// An `internal` error when `output` is not a JSON object, whether or
    /// not the document has such a field; the host's error reading the
    /// document; or an `internal` error when a field does not serialise.
    pub fn with_contributed(
        self,
        host: &dyn Host,
        project: &str,
        doc: &DocRef,
        output: Value,
    ) -> Result<Value, ExtensionError> {
        // Refused before anything is known of the document, so an author
        // meets it without an extension that contributes a field.
        let Value::Object(mut output) = output else {
            return Err(self.internal(
                "output-not-an-object",
                format!(
                    "the output describing {doc} is not a JSON object, so it cannot carry the \
                     document's contributed fields"
                ),
            ));
        };
        let kind = host.kinds().kind(doc.kind());
        if kind.is_none_or(|kind| kind.contributed().is_empty()) {
            return Ok(Value::Object(output));
        }
        if let Some(content) = host.get(project, doc, None)? {
            let contributed = host.contributed(doc.kind(), &content)?;
            if !contributed.is_empty() {
                output.insert("contributed".to_string(), self.output(contributed)?);
            }
        }
        Ok(Value::Object(output))
    }

    /// A core error as this extension reports it: the core error's message
    /// and its cause chain (as [`ExtensionError::from_error`] renders it),
    /// the code `<ns>.<variant in kebab-case>`, and the class
    /// [`class_of`] gives it.
    #[must_use]
    pub fn core(self, err: CoreError) -> ExtensionError {
        let debug = format!("{err:?}");
        let variant: String = debug
            .chars()
            .take_while(char::is_ascii_alphanumeric)
            .collect();
        let class = class_of(&err);
        ExtensionError::from_error(format!("{}.{}", self.ns, kebab(&variant)), &err, class)
    }

    /// Why a revision of the source repository is not read, as this extension
    /// reports it: `<ns>.revision-missing` (`not-found`) or
    /// `<ns>.revision-unreachable` (`refused`), and a repository that could
    /// not be asked, or that refuses the expression, as [`core`](Self::core)
    /// reports it.
    #[must_use]
    pub fn revision(self, err: RevisionError) -> ExtensionError {
        let message = err.to_string();
        let (code, class) = match err {
            RevisionError::Source(err) => return self.core(err.into()),
            RevisionError::Missing { .. } => ("revision-missing", ErrorClass::NotFound),
            RevisionError::Unreachable { .. } => ("revision-unreachable", ErrorClass::Refused),
        };
        ExtensionError::new(format!("{}.{code}", self.ns), message, class)
    }

    /// An error for an anyhow-style failure outside the core error type
    /// (a transcript read, a config load): `<ns>.<code>`, `internal`.
    #[must_use]
    pub fn internal(self, code: &str, message: impl Into<String>) -> ExtensionError {
        ExtensionError::new(format!("{}.{code}", self.ns), message, ErrorClass::Internal)
    }

    /// A warning of code `<ns>.<code>` carrying `message`, for an
    /// operation to record with [`Host::warn`](rdm_host::Host::warn):
    /// `host.warn(KIT.warning("unknown-key", message))`.
    #[must_use]
    pub fn warning(self, code: &str, message: impl Into<String>) -> Warning {
        Warning::new(format!("{}.{code}", self.ns), message)
    }

    /// The error for an operation this extension does not offer.
    #[must_use]
    pub fn unknown_operation(self, op: &str) -> ExtensionError {
        ExtensionError::new(
            format!("{}.unknown-operation", self.ns),
            format!("the {} extension has no operation `{op}`", self.ns),
            ErrorClass::NotFound,
        )
    }

    /// The extension's manifest: named after it, at `version` (the crate's
    /// `CARGO_PKG_VERSION`), on host API `^0.1`, declaring `operations` and
    /// no subscriptions.
    ///
    /// # Errors
    ///
    /// An `internal` error when `version` is not a semver version.
    pub fn manifest(
        self,
        version: &str,
        operations: Vec<OperationSpec>,
    ) -> Result<Manifest, ExtensionError> {
        self.manifest_with(version, operations, Vec::new())
    }

    /// [`manifest`](Self::manifest), subscribing to `subscriptions`.
    ///
    /// # Errors
    ///
    /// As [`manifest`](Self::manifest).
    pub fn manifest_with(
        self,
        version: &str,
        operations: Vec<OperationSpec>,
        subscriptions: Vec<Subscription>,
    ) -> Result<Manifest, ExtensionError> {
        let internal = |err: String| self.internal("manifest", err);
        Ok(Manifest {
            name: self.ns.to_string(),
            version: Version::parse(version).map_err(|err| internal(err.to_string()))?,
            api: VersionReq::parse("^0.1").map_err(|err| internal(err.to_string()))?,
            requires: BTreeMap::new(),
            operations,
            subscriptions,
            routes: Vec::new(),
            assets: Vec::new(),
            slots: Vec::new(),
            fields: Vec::new(),
        })
    }
}

/// `CamelCase` as `kebab-case`.
#[must_use]
pub fn kebab(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 4);
    for (i, c) in name.chars().enumerate() {
        if c.is_ascii_uppercase() {
            if i > 0 {
                out.push('-');
            }
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

/// The status class of a core error, from one table: a missing thing is
/// `not-found` (a revision a store without history cannot read among
/// them); a duplicate, stale or state conflict is `conflict`; a
/// refused write or a repo this rdm cannot serve is `refused`; a parse or
/// validation failure of what the caller passed is `invalid-input`;
/// anything else `internal`.
#[must_use]
pub fn class_of(err: &CoreError) -> ErrorClass {
    use CoreError as E;
    match err {
        E::ConfigNotFound
        | E::ProjectNotFound(_)
        | E::DocumentNotFound(_)
        | E::BodyAtRevisionMissing { .. }
        | E::RevisionUnknown { .. }
        | E::HistoryUnavailable
        | E::ExtensionNotTrusted { .. } => ErrorClass::NotFound,
        E::AlreadyInitialized
        | E::DuplicateSlug(_)
        | E::StaleWrite { .. }
        | E::ChangesetPathOverwritten { .. }
        | E::ChangesetDeletePathRecreated { .. }
        | E::PlanRepoBusy { .. } => ErrorClass::Conflict,
        E::RepoRequiresNewerRdm { .. }
        | E::BodyClobberRefused
        | E::MinRdmVersionTooNew { .. }
        | E::WriteRefused { .. } => ErrorClass::Refused,
        E::Sync(err) => ErrorClass::from(err),
        E::InvalidChangeRevisionInput(_)
        | E::InvalidReviewTargetRef(_)
        | E::ChangeTargetHasNoDocument(_)
        | E::ChangePathNotInRevision { .. }
        | E::ChangePathNotLinkable { .. }
        | E::ProjectNotSpecified
        | E::InvalidPath(_)
        | E::InvalidConfigValue { .. }
        | E::RepoExtensionKeyNotAllowed { .. }
        | E::KeyNotProjectScopable { .. }
        | E::UnknownConfigKey { .. }
        | E::RetiredConfigKey { .. }
        | E::ConfigKeyGlobalOnly { .. }
        | E::InvalidConfigBool { .. }
        | E::EmptyVerifyCommand
        | E::InvalidQuickFilters { .. }
        | E::EmptyTitle
        | E::InvalidTag(_)
        | E::ConflictingUpdate { .. } => ErrorClass::InvalidInput,
        _ => ErrorClass::Internal,
    }
}

/// Adapter hints mirroring the derived CLI: `positional` names the inputs
/// the command takes positionally, `body` the one that is the document
/// body, and `project` defaults from `RDM_PROJECT`.
#[must_use]
pub fn hints(positional: &[&str], body: Option<&str>) -> AdapterHints {
    AdapterHints {
        positional: positional.iter().map(ToString::to_string).collect(),
        env: BTreeMap::from([("project".to_string(), "RDM_PROJECT".to_string())]),
        body: body.map(ToString::to_string),
        ..AdapterHints::default()
    }
}

/// The status-write environment over a host's workspace ports, the
/// configuration a status write resolves, the `gate.override` context
/// entry, the one preparation of a status write ([`prepare_write`]: its
/// worktree side reached through the host's `worktree.status` operation,
/// then its stamp), and the `reviewed` gate reached through its
/// `gate.check` operation — shared by `task.update` and `phase.update`,
/// which `rdm task update` and `rdm phase update` call.
pub mod status {
    use std::path::PathBuf;

    use rdm_core::config::{Config, GlobalConfig};
    use rdm_core::item_ref::ItemRef;
    use rdm_core::model::GateOverride;
    use rdm_core::ops::GateOverrideUpdate;
    use rdm_core::ops::status_write::{
        PreparedStatusWrite, StatusWriteEnv, StatusWriteError, StatusWriteRequest, WorktreeStatus,
    };
    use rdm_core::worktree::WorktreeObservation;
    use rdm_host::{
        CallContext, ErrorClass, ExtensionError, Host, HostChangeSource, HostStore, RepoFacet,
        RepoRole,
    };
    use rdm_kernel::store::Store;
    use serde_json::Value;

    use crate::Kit;

    /// The context entry carrying an operator's override of the `reviewed`
    /// gate: the reason, a string.
    pub const GATE_OVERRIDE: &str = "gate.override";

    /// The operation that evaluates the `reviewed` gate.
    pub const GATE_CHECK: &str = "gate.check";

    /// The extension that offers [`GATE_CHECK`].
    const GATES: &str = rdm_core::config::GATES_EXTENSION;

    /// The operation that answers the worktree side of a status write.
    pub const WORKTREE_STATUS: &str = "worktree.status";

    /// The extension that offers [`WORKTREE_STATUS`].
    const WORKTREES: &str = "worktrees";

    /// `rdm.toml` as the update commands read it: missing or unparsable is
    /// the default config.
    #[must_use]
    pub fn repo_config(store: &HostStore<'_>) -> Config {
        rdm_core::io::load_config(store).unwrap_or_default()
    }

    /// The global config as the commands read it: missing, unreadable or
    /// invalid is the default.
    #[must_use]
    pub fn global_config() -> GlobalConfig {
        rdm_core::root::read_global_config().or_default()
    }

    /// The project's default branch, as the commands resolve it.
    ///
    /// # Errors
    ///
    /// An `invalid-input` error for an invalid configured value.
    pub fn default_branch(
        kit: Kit,
        store: &HostStore<'_>,
        project: &str,
    ) -> Result<String, ExtensionError> {
        rdm_core::config::resolve_default_branch(
            Some(project),
            &repo_config(store),
            &global_config(),
            |k| std::env::var(k).ok(),
        )
        .map(|resolved| resolved.value)
        .map_err(|e| kit.core(e))
    }

    /// The default branch of `project`'s source repository: what a `change/`
    /// review's merge base is computed against.
    ///
    /// Precedence: the project's own `source.default_branch`, else the plan
    /// repo's `rdm.toml` `default_branch`, else the literal `"main"` — the same
    /// ladder `rdm_ext_links::ops::resolve_code_link` walks for `rdm:src/`
    /// resolution. Every extension that needs the source's default branch
    /// calls this, so they all pick the same one.
    ///
    /// A project that cannot be loaded degrades to `config_default`: naming the
    /// branch is not the place to fail a `review start`, and the merge-base
    /// lookup that consumes it reports its own actionable error.
    #[must_use]
    pub fn source_default_branch(
        store: &impl Store,
        project: &str,
        config_default: Option<&str>,
    ) -> String {
        rdm_core::io::load_project(store, project)
            .ok()
            .and_then(|doc| doc.frontmatter.source)
            .and_then(|source| source.default_branch)
            .or_else(|| config_default.map(str::to_string))
            .unwrap_or_else(|| "main".to_string())
    }

    /// Whether the `reviewed` gate is enabled for `project`.
    ///
    /// # Errors
    ///
    /// An `invalid-input` error for an invalid configured value.
    pub fn gate_enabled(
        kit: Kit,
        store: &HostStore<'_>,
        project: &str,
    ) -> Result<bool, ExtensionError> {
        rdm_core::config::resolve_reviewed_gate(Some(project), &repo_config(store), |k| {
            std::env::var(k).ok()
        })
        .map_err(|e| kit.core(e))
    }

    /// Refuses a `gate.override` in the call's context that the write
    /// cannot carry. `reviewed` says whether the write sets status
    /// `reviewed`, the only transition the override applies to.
    ///
    /// Checked up front, before anything else about the write, so a
    /// misplaced override is refused with the writer's own code. The gate
    /// ([`reviewed_gate`]) reads the override itself.
    ///
    /// # Errors
    ///
    /// An `invalid-input` error for an override that is not a string, an
    /// override without status `reviewed`, or an override with no actor.
    pub fn refuse_override_unless_reviewed(
        kit: Kit,
        host: &dyn Host,
        reviewed: bool,
    ) -> Result<(), ExtensionError> {
        let parsed = context_override(host.context());
        match parsed {
            Ok(None) => return Ok(()),
            Err(err @ OverrideShapeError::NotAString) => {
                return Err(kit.invalid_input(err.to_string()));
            }
            Ok(Some(_)) | Err(OverrideShapeError::NoActor) => {}
        }
        if !reviewed {
            return Err(kit.invalid_input(format!(
                "`{GATE_OVERRIDE}` can only be used with status reviewed — it bypasses the \
                 `reviewed` transition gate, and no other transition is gated"
            )));
        }
        parsed
            .map(drop)
            .map_err(|err| kit.invalid_input(err.to_string()))
    }

    /// An operator's override of the `reviewed` gate as a call context
    /// carries it: the `gate.override` reason and the context's actor.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct ContextOverride<'a> {
        /// The override's reason, the `gate.override` entry's string value.
        pub reason: &'a str,
        /// The actor the override is recorded against.
        pub actor: &'a str,
    }

    /// What makes a `gate.override` context entry one no write can carry.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum OverrideShapeError {
        /// The `gate.override` entry is not a string.
        NotAString,
        /// The `gate.override` entry is set, but the context has no actor
        /// to record the override against.
        NoActor,
    }

    impl std::fmt::Display for OverrideShapeError {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::NotAString => {
                    write!(f, "the `{GATE_OVERRIDE}` context entry must be a string")
                }
                Self::NoActor => write!(f, "`{GATE_OVERRIDE}` needs an actor in the call context"),
            }
        }
    }

    impl std::error::Error for OverrideShapeError {}

    /// The `gate.override` a call context carries, if any — the one reading
    /// of the entry every surface shares. The entry must be a string, and
    /// the context must name an actor; the string is checked first.
    ///
    /// # Errors
    ///
    /// [`OverrideShapeError::NotAString`] for an entry that is not a string,
    /// then [`OverrideShapeError::NoActor`] for a context with no actor.
    pub fn context_override(
        context: &CallContext,
    ) -> Result<Option<ContextOverride<'_>>, OverrideShapeError> {
        let Some(value) = context.get(GATE_OVERRIDE) else {
            return Ok(None);
        };
        let reason = value.as_str().ok_or(OverrideShapeError::NotAString)?;
        let actor = context.actor().ok_or(OverrideShapeError::NoActor)?;
        Ok(Some(ContextOverride { reason, actor }))
    }

    /// The `gate_override` update a `reviewed` write of `item` stamps, as
    /// the host's `gate.check` operation decides it.
    ///
    /// `observed` is the writer's one observation of the item's worktree,
    /// taken before the write; `enabled` is whether the gate is enabled for
    /// `project`. The decision maps onto the write: `not-applicable` clears
    /// an override only as the item leaves `reviewed`, `satisfied` clears
    /// it, and `overridden` stamps the override `gate.check` returns.
    ///
    /// It fails closed when no extension offers `gate.check`: an enabled
    /// gate refuses the write, and a `gate.override` in the context is
    /// refused as having nothing to bypass.
    ///
    /// # Errors
    ///
    /// The gate's own refusals (`gates.*`) and every other failure of the
    /// call, unchanged; with no `gates` extension registered, a `refused`
    /// error when `enabled`, else an `invalid-input` error for an override.
    pub fn reviewed_gate(
        kit: Kit,
        store: &mut HostStore<'_>,
        project: &str,
        item: &ItemRef,
        enabled: bool,
        observed: Option<WorktreeObservation>,
    ) -> Result<GateOverrideUpdate, ExtensionError> {
        let mut input = serde_json::json!({ "project": project, "item": item });
        if let Some(observed) = observed {
            input["observed"] = serde_json::to_value(observed)
                .map_err(|err| kit.internal("serialize", err.to_string()))?;
        }
        let output = match store.host().call(GATE_CHECK, input) {
            Ok(output) => output,
            Err(rdm_host::Error::UnknownOperation { .. }) => {
                if enabled {
                    return Err(ExtensionError::new(
                        format!("{}.gate-unenforced", kit.ns()),
                        format!(
                            "the `reviewed` gate is enabled for project `{project}` but no \
                             `{GATES}` extension is registered to enforce it — use an rdm built \
                             with the `{GATES}` extension"
                        ),
                        ErrorClass::Refused,
                    ));
                }
                if store.host_ref().context().get(GATE_OVERRIDE).is_some() {
                    return Err(kit.invalid_input(format!(
                        "`{GATE_OVERRIDE}` has nothing to bypass: no `{GATES}` extension is \
                         registered"
                    )));
                }
                return Ok(GateOverrideUpdate::ClearOnLeavingReviewed);
            }
            Err(err) => return Err(ExtensionError::from(err)),
        };
        let malformed = || kit.internal("gate-check", format!("{GATE_CHECK} returned {output}"));
        match output["decision"].as_str() {
            Some("not-applicable") => Ok(GateOverrideUpdate::ClearOnLeavingReviewed),
            Some("satisfied") => Ok(GateOverrideUpdate::Clear),
            Some("overridden") => {
                serde_json::from_value::<GateOverride>(output["override"].clone())
                    .map(GateOverrideUpdate::Set)
                    .map_err(|_| malformed())
            }
            _ => Err(malformed()),
        }
    }

    /// Where a status write is prepared: the store it reads, how it calls
    /// the host's [`WORKTREE_STATUS`] operation, and the invoking checkout
    /// it stamps from.
    ///
    /// An operation prepares its write inside its own host call, over its
    /// [`HostStore`] (which is a site), and [`prepare_write`] runs the one
    /// sequence there.
    pub trait StatusWriteSite {
        /// The store the write reads.
        type Store: Store;

        /// The store.
        fn store(&self) -> &Self::Store;

        /// Calls operation `op` with `input` through the host.
        ///
        /// # Errors
        ///
        /// The call's failure, unchanged — [`rdm_host::Error::UnknownOperation`]
        /// when no extension offers `op`.
        fn call(&mut self, op: &str, input: Value) -> Result<Value, rdm_host::Error>;

        /// Runs `f` over the store and the status-write environment of the
        /// invoking checkout.
        fn with_env<R>(&self, f: impl FnOnce(&Self::Store, &StatusWriteEnv<'_>) -> R) -> R;
    }

    /// An operation's own host call: the worktree side is a nested call,
    /// and the invoking checkout is the one the caller attached
    /// ([`StatusPorts`]).
    impl<'h> StatusWriteSite for HostStore<'h> {
        type Store = HostStore<'h>;

        fn store(&self) -> &HostStore<'h> {
            self
        }

        fn call(&mut self, op: &str, input: Value) -> Result<Value, rdm_host::Error> {
            self.host().call(op, input)
        }

        fn with_env<R>(&self, f: impl FnOnce(&HostStore<'h>, &StatusWriteEnv<'_>) -> R) -> R {
            let ports = StatusPorts::new(self.host_ref());
            f(self, &ports.env())
        }
    }

    /// A status write prepared by [`prepare_write`]: what it stamps, and
    /// what the `reviewed` gate decides it from.
    pub struct PreparedWrite {
        /// What the write stamps and checks.
        pub prepared: PreparedStatusWrite,
        /// Whether the `reviewed` gate is enabled for the project.
        pub gate_enabled: bool,
        /// The worktree observation the gate decides from: present only for
        /// a write to `reviewed` with the gate enabled, and only when an
        /// extension offering `worktree.status` took one.
        pub observed: Option<WorktreeObservation>,
    }

    /// Why [`prepare_write`] refused, in the order it checks.
    #[derive(Debug)]
    pub enum PrepareError<E> {
        /// The worktree side failed: the `worktree.status` operation's own
        /// error (`worktrees.*`) or any other failure of the call,
        /// unchanged; or, with no extension offering it, the refusal of a
        /// binding or a start commit (`<ns>.worktrees-unavailable`).
        Worktree(ExtensionError),
        /// The write itself refused, as
        /// [`rdm_core::ops::status_write::prepare_status_write`] reports it.
        Write(StatusWriteError),
        /// The `reviewed` gate's setting could not be resolved: the caller's
        /// own error, reported after the worktree side and the stamp.
        GateSetting(E),
    }

    impl PrepareError<ExtensionError> {
        /// The error as an operation reports it: the worktree side's and the
        /// gate setting's errors unchanged, the write's through
        /// [`write_refusal`].
        #[must_use]
        pub fn into_extension_error(self, kit: Kit) -> ExtensionError {
            match self {
                PrepareError::Worktree(err) | PrepareError::GateSetting(err) => err,
                PrepareError::Write(err) => write_refusal(kit, err),
            }
        }
    }

    /// A status write's refusal as an operation reports it: a core error
    /// through the kit's core mapping, a refusal as `invalid-input` with its
    /// message.
    #[must_use]
    pub fn write_refusal(kit: Kit, err: StatusWriteError) -> ExtensionError {
        match err {
            StatusWriteError::Core(err) => kit.core(err),
            StatusWriteError::Refused(message) => kit.invalid_input(message),
        }
    }

    /// Prepares a status write of `request`, the one sequence every writer
    /// runs: whether the `reviewed` gate needs an observation, the worktree
    /// side (handed `started_head`, the item's recorded one, which its
    /// caller — the item's owner — read) through the host's
    /// `worktree.status` operation, the stamp from the invoking checkout
    /// ([`rdm_core::ops::status_write::prepare_status_write`]), then the
    /// gate setting.
    ///
    /// `reviewed` says whether the write sets status `reviewed`;
    /// `gate_enabled` is the gate's setting as the caller resolved it. An
    /// unreadable setting observes, as an enabled gate would, and its error
    /// is reported only after the worktree side and the stamp. The
    /// observation is handed back only for a `reviewed` write with the gate
    /// enabled.
    ///
    /// The worktree side is called only when something is asked of it (a
    /// binding, a start commit, an observation). With no extension offering
    /// `worktree.status`, a binding or a start commit is refused with the
    /// code `<ns>.worktrees-unavailable` (class `refused`), `<ns>` being
    /// `kit`'s, and an observation is simply absent: the gate then evaluates
    /// without one, as it does for any call with no checkout attached.
    ///
    /// # Errors
    ///
    /// [`PrepareError::Worktree`], [`PrepareError::Write`], then
    /// [`PrepareError::GateSetting`], in that order.
    #[allow(clippy::too_many_arguments)]
    pub fn prepare_write<W: StatusWriteSite, E>(
        kit: Kit,
        site: &mut W,
        project: &str,
        request: &StatusWriteRequest<'_>,
        started_head: Option<String>,
        start_commit: Option<String>,
        reviewed: bool,
        gate_enabled: Result<bool, E>,
    ) -> Result<PreparedWrite, PrepareError<E>> {
        let observe = reviewed && !matches!(gate_enabled, Ok(false));
        // The worktree side reads the workspace through the host the write
        // needs too, so the gate's one observation is taken now, before the
        // write.
        let worktree = worktree_status(
            kit,
            site,
            project,
            request,
            started_head,
            start_commit,
            observe,
        )
        .map_err(PrepareError::Worktree)?;
        let prepared = site
            .with_env(|_, env| {
                rdm_core::ops::status_write::prepare_status_write(request, env, &worktree)
            })
            .map_err(PrepareError::Write)?;
        let gate_enabled = gate_enabled.map_err(PrepareError::GateSetting)?;
        let observed = (gate_enabled && reviewed)
            .then_some(worktree.observed)
            .flatten();
        Ok(PreparedWrite {
            prepared,
            gate_enabled,
            observed,
        })
    }

    /// The worktree side of a status write of `request.item`, as the host's
    /// `worktree.status` operation answers it: the explicit binding's
    /// identity, the validated `start_commit`, and — when `observe` — the
    /// `reviewed` gate's observation of the item's worktree.
    /// `started_head` is the item's recorded one, which defaults a binding's
    /// base. When nothing is asked it calls nothing.
    fn worktree_status<W: StatusWriteSite>(
        kit: Kit,
        site: &mut W,
        project: &str,
        request: &StatusWriteRequest<'_>,
        started_head: Option<String>,
        start_commit: Option<String>,
        observe: bool,
    ) -> Result<WorktreeStatus, ExtensionError> {
        let source = &request.source;
        if !source.is_explicit() && start_commit.is_none() && !observe {
            return Ok(WorktreeStatus::default());
        }
        let mut input = serde_json::json!({
            "project": project,
            "item": request.item,
            "source": source,
            "observe": observe,
        });
        if let Some(started_head) = &started_head {
            input["started_head"] = Value::String(started_head.clone());
        }
        if let Some(start_commit) = &start_commit {
            input["start_commit"] = Value::String(start_commit.clone());
        }
        let output = match site.call(WORKTREE_STATUS, input) {
            Ok(output) => output,
            Err(rdm_host::Error::UnknownOperation { .. }) => {
                let unavailable = |what: &str| {
                    ExtensionError::new(
                        format!("{}.worktrees-unavailable", kit.ns()),
                        format!(
                            "{what} needs the `{WORKTREES}` extension, which is not registered"
                        ),
                        ErrorClass::Refused,
                    )
                };
                if source.is_explicit() {
                    return Err(unavailable("explicit source binding"));
                }
                if start_commit.is_some() {
                    return Err(unavailable("--start-commit"));
                }
                return Ok(WorktreeStatus::default());
            }
            Err(err) => return Err(ExtensionError::from(err)),
        };
        serde_json::from_value(output.clone()).map_err(|_| {
            kit.internal(
                "worktree-status",
                format!("{WORKTREE_STATUS} returned {output}"),
            )
        })
    }

    /// Whether `ancestor` is an ancestor of `descendant` in the checkout:
    /// through its worktrees facet when attached, else from the merge base
    /// its changes facet reports.
    ///
    /// # Errors
    ///
    /// Why git could not say.
    pub fn is_ancestor(host: &dyn Host, ancestor: &str, descendant: &str) -> Result<bool, String> {
        let checkout_path = host
            .repo_location(RepoRole::Checkout)
            .and_then(Result::ok)
            .map(|l| PathBuf::from(l.path));
        if let Some(path) = checkout_path.as_deref()
            && host.repo_attached(RepoRole::Checkout, RepoFacet::Worktrees)
        {
            return host
                .worktree_is_ancestor(RepoRole::Checkout, path, ancestor, descendant)
                .map_err(|e| e.to_string());
        }
        let resolved = host
            .repo_rev_parse(RepoRole::Checkout, ancestor)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("'{ancestor}' does not resolve"))?;
        let base = host
            .repo_merge_base(RepoRole::Checkout, ancestor, descendant)
            .map_err(|e| e.to_string())?;
        Ok(base.as_deref() == Some(resolved.as_str()))
    }

    /// The bridges a status write reads `host`'s checkout through, owned so
    /// a [`StatusWriteEnv`] can borrow them.
    pub struct StatusPorts<'a> {
        host: &'a dyn Host,
        checkout: HostChangeSource<'a>,
    }

    impl<'a> StatusPorts<'a> {
        /// The bridges over `host`.
        #[must_use]
        pub fn new(host: &'a dyn Host) -> StatusPorts<'a> {
            StatusPorts {
                host,
                checkout: HostChangeSource::new(host, RepoRole::Checkout),
            }
        }

        /// The status-write environment: the checkout, when the caller
        /// attached one, and git's ancestry check in it.
        #[must_use]
        pub fn env(&self) -> StatusWriteEnv<'_> {
            let host = self.host;
            StatusWriteEnv {
                checkout: host
                    .repo_attached(RepoRole::Checkout, RepoFacet::Changes)
                    .then_some(&self.checkout as &dyn rdm_kernel::source::ChangeSource),
                is_ancestor: Box::new(move |a: &str, d: &str| is_ancestor(host, a, d)),
            }
        }
    }
}

/// A source repository's answers recorded once and replayed: for an
/// operation whose source reads go through the same host handle its write
/// needs, the reads are made (recorded) before the write and answered
/// again (replayed) during it.
pub mod replay {
    use std::cell::RefCell;
    use std::collections::HashMap;

    use rdm_kernel::source::{SourceEntry, SourceHistory, SourceListing, SourceRepo};

    #[derive(Debug, Clone, PartialEq, Eq, Hash)]
    enum Read {
        RevParse(String),
        Blob(String, String),
        List(String, String),
        Diff(String, String, String),
        History(String, u32),
    }

    #[derive(Debug, Clone)]
    enum Answer {
        Rev(Result<Option<String>, String>),
        Entry(Result<SourceEntry, String>),
        List(Result<SourceListing, String>),
        Diff(Result<Option<String>, String>),
        History(Result<SourceHistory, String>),
    }

    /// A [`SourceRepo`] that answers through another and records each
    /// answer.
    pub struct Recording<'a, S: SourceRepo> {
        inner: &'a S,
        log: RefCell<HashMap<Read, Answer>>,
    }

    impl<'a, S: SourceRepo> Recording<'a, S> {
        /// Records `inner`'s answers.
        pub fn new(inner: &'a S) -> Recording<'a, S> {
            Recording {
                inner,
                log: RefCell::new(HashMap::new()),
            }
        }

        /// What was recorded, to replay.
        #[must_use]
        pub fn replay(self) -> Replay {
            Replay {
                log: self.log.into_inner(),
            }
        }
    }

    fn kernel(message: &str) -> rdm_kernel::Error {
        rdm_kernel::Error::Git(message.to_string())
    }

    impl<S: SourceRepo> SourceRepo for Recording<'_, S> {
        fn rev_parse(&self, rev: &str) -> rdm_kernel::Result<Option<String>> {
            let answer = self.inner.rev_parse(rev);
            let kept = answer
                .as_ref()
                .map(Clone::clone)
                .map_err(ToString::to_string);
            self.log
                .borrow_mut()
                .insert(Read::RevParse(rev.to_string()), Answer::Rev(kept));
            answer
        }

        fn read_at(&self, rev: &str, path: &str) -> rdm_kernel::Result<SourceEntry> {
            let answer = self.inner.read_at(rev, path);
            let kept = answer
                .as_ref()
                .map(Clone::clone)
                .map_err(ToString::to_string);
            self.log.borrow_mut().insert(
                Read::Blob(rev.to_string(), path.to_string()),
                Answer::Entry(kept),
            );
            answer
        }

        fn list_at(&self, rev: &str, dir: &str) -> rdm_kernel::Result<SourceListing> {
            let answer = self.inner.list_at(rev, dir);
            let kept = answer
                .as_ref()
                .map(Clone::clone)
                .map_err(ToString::to_string);
            self.log.borrow_mut().insert(
                Read::List(rev.to_string(), dir.to_string()),
                Answer::List(kept),
            );
            answer
        }

        fn unified_diff(
            &self,
            base: &str,
            head: &str,
            path: &str,
        ) -> rdm_kernel::Result<Option<String>> {
            let answer = self.inner.unified_diff(base, head, path);
            let kept = answer
                .as_ref()
                .map(Clone::clone)
                .map_err(ToString::to_string);
            self.log.borrow_mut().insert(
                Read::Diff(base.to_string(), head.to_string(), path.to_string()),
                Answer::Diff(kept),
            );
            answer
        }

        fn history_at(&self, rev: &str, days: u32) -> rdm_kernel::Result<SourceHistory> {
            let answer = self.inner.history_at(rev, days);
            let kept = answer
                .as_ref()
                .map(Clone::clone)
                .map_err(ToString::to_string);
            self.log
                .borrow_mut()
                .insert(Read::History(rev.to_string(), days), Answer::History(kept));
            answer
        }

        fn location(&self) -> Option<String> {
            self.inner.location()
        }
    }

    /// A [`SourceRepo`] answering only what a [`Recording`] recorded; any
    /// other read fails.
    pub struct Replay {
        log: HashMap<Read, Answer>,
    }

    impl Replay {
        fn answer(&self, read: &Read) -> rdm_kernel::Result<Answer> {
            self.log
                .get(read)
                .cloned()
                .ok_or_else(|| kernel(&format!("the source read {read:?} was not recorded")))
        }
    }

    impl SourceRepo for Replay {
        fn rev_parse(&self, rev: &str) -> rdm_kernel::Result<Option<String>> {
            match self.answer(&Read::RevParse(rev.to_string()))? {
                Answer::Rev(answer) => answer.map_err(|e| kernel(&e)),
                _ => Err(kernel("mismatched recorded read")),
            }
        }

        fn read_at(&self, rev: &str, path: &str) -> rdm_kernel::Result<SourceEntry> {
            match self.answer(&Read::Blob(rev.to_string(), path.to_string()))? {
                Answer::Entry(answer) => answer.map_err(|e| kernel(&e)),
                _ => Err(kernel("mismatched recorded read")),
            }
        }

        fn list_at(&self, rev: &str, dir: &str) -> rdm_kernel::Result<SourceListing> {
            match self.answer(&Read::List(rev.to_string(), dir.to_string()))? {
                Answer::List(answer) => answer.map_err(|e| kernel(&e)),
                _ => Err(kernel("mismatched recorded read")),
            }
        }

        fn unified_diff(
            &self,
            base: &str,
            head: &str,
            path: &str,
        ) -> rdm_kernel::Result<Option<String>> {
            match self.answer(&Read::Diff(
                base.to_string(),
                head.to_string(),
                path.to_string(),
            ))? {
                Answer::Diff(answer) => answer.map_err(|e| kernel(&e)),
                _ => Err(kernel("mismatched recorded read")),
            }
        }

        fn history_at(&self, rev: &str, days: u32) -> rdm_kernel::Result<SourceHistory> {
            match self.answer(&Read::History(rev.to_string(), days))? {
                Answer::History(answer) => answer.map_err(|e| kernel(&e)),
                _ => Err(kernel("mismatched recorded read")),
            }
        }
    }
}

/// JSON Schema fragments operation specs are written in.
pub mod schema {
    use serde_json::{Value, json};

    /// A string.
    #[must_use]
    pub fn string() -> Value {
        json!({ "type": "string" })
    }

    /// An array of strings.
    #[must_use]
    pub fn strings() -> Value {
        json!({ "type": "array", "items": { "type": "string" } })
    }

    /// `output`, the schema of one document an operation returns, with the
    /// `contributed` that [`Kit::with_contributed`](crate::Kit::with_contributed)
    /// may add.
    ///
    /// # Panics
    ///
    /// When `output` is neither an object nor `null` (the schema `true`,
    /// say), or has a `properties` that is neither.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_extkit::schema::with_contributed;
    /// use serde_json::json;
    ///
    /// let schema = with_contributed(json!({ "type": "object" }));
    /// assert_eq!(schema["properties"]["contributed"]["type"], "array");
    /// ```
    #[must_use]
    pub fn with_contributed(mut output: Value) -> Value {
        output["properties"]["contributed"] = json!({
            "type": "array",
            "description": "The fields extensions add to the document's kind",
            "items": {
                "type": "object",
                "required": ["extension", "field", "value"],
                "properties": {
                    "extension": string(),
                    "field": string(),
                    "problems": { "type": "array", "items": { "type": "object" } }
                }
            }
        });
        output
    }

    /// `output`, the schema of one item an operation returns, with the keys
    /// that [`LastChanged::insert_into`](crate::last_changed::LastChanged::insert_into)
    /// may add.
    ///
    /// # Panics
    ///
    /// As [`with_contributed`].
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_extkit::schema::with_last_changed;
    /// use serde_json::json;
    ///
    /// let schema = with_last_changed(json!({ "type": "object" }));
    /// assert_eq!(schema["properties"]["last_changed"]["type"], "string");
    /// ```
    #[must_use]
    pub fn with_last_changed(mut output: Value) -> Value {
        output["properties"]["last_changed"] = described(
            string(),
            "The UTC date (YYYY-MM-DD) of the last commit that changed it; absent when there is \
             none or it is not known",
        );
        output["properties"]["uncommitted"] = described(
            json!({ "const": true }),
            "Whether it has changes that are not committed; absent when it has none or it is \
             not known",
        );
        output
    }

    /// A project name: a non-empty string.
    #[must_use]
    pub fn project() -> Value {
        json!({ "type": "string", "minLength": 1 })
    }

    /// A slug, stem or id: a non-empty string.
    #[must_use]
    pub fn slug() -> Value {
        json!({ "type": "string", "minLength": 1 })
    }

    /// A boolean.
    #[must_use]
    pub fn boolean() -> Value {
        json!({ "type": "boolean" })
    }

    /// An integer, at least `minimum`.
    #[must_use]
    pub fn integer(minimum: i64) -> Value {
        json!({ "type": "integer", "minimum": minimum })
    }

    /// One of `values`.
    #[must_use]
    pub fn enum_of(values: &[&str]) -> Value {
        json!({ "enum": values })
    }

    /// A closed object of `properties`, `required` naming the ones it
    /// must carry.
    #[must_use]
    pub fn object(required: &[&str], properties: Value) -> Value {
        json!({
            "type": "object",
            "required": required,
            "additionalProperties": false,
            "properties": properties,
        })
    }

    /// An open object carrying at least the keys `required`.
    #[must_use]
    pub fn object_with(required: &[&str]) -> Value {
        json!({ "type": "object", "required": required })
    }

    /// An array of `items`.
    #[must_use]
    pub fn array_of(items: Value) -> Value {
        json!({ "type": "array", "items": items })
    }

    /// `schema` with its `description`: the help its flag or positional
    /// shows on a generated command.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_extkit::schema::{described, slug};
    /// use serde_json::json;
    ///
    /// assert_eq!(
    ///     described(slug(), "Task slug"),
    ///     json!({ "type": "string", "minLength": 1, "description": "Task slug" })
    /// );
    /// ```
    #[must_use]
    pub fn described(mut schema: Value, description: &str) -> Value {
        schema["description"] = json!(description);
        schema
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::status::source_default_branch;
    use rdm_core::document::Document;
    use rdm_core::model::Project;
    use rdm_kernel::store::{MemoryStore, Store};
    use serde::Deserialize;
    use serde_json::json;

    const KIT: Kit = Kit::new("demo");

    #[test]
    fn core_keeps_the_cause_chain() {
        let err = Kit::new("x").core(CoreError::PathResolutionFailed {
            path: "/wt/alpha".into(),
            source: std::io::Error::other("permission denied"),
        });
        assert_eq!(
            err.message,
            "failed to resolve path: /wt/alpha: permission denied"
        );
        assert_eq!(err.code, "x.path-resolution-failed");
        let io = Kit::new("x").core(CoreError::Io(std::io::Error::other("disk")));
        assert_eq!(io.message, "I/O error: disk");
    }

    /// A store holding project `test`, with no `source` block.
    fn setup_store() -> MemoryStore {
        let mut store = MemoryStore::new();
        write_project(&mut store, None);
        store
    }

    /// Rewrites the test project with a `source` block.
    fn with_source(store: &mut MemoryStore, repo: &str, default_branch: Option<&str>) {
        write_project(
            store,
            Some(rdm_core::model::Source {
                repo: repo.to_string(),
                default_branch: default_branch.map(str::to_string),
            }),
        );
    }

    fn write_project(store: &mut MemoryStore, source: Option<rdm_core::model::Source>) {
        let doc = Document {
            frontmatter: Project {
                name: "test".to_string(),
                title: "Test Project".to_string(),
                source,
            },
            body: String::new(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        };
        store
            .write(
                &rdm_core::paths::project_md_path("test"),
                doc.render().unwrap(),
            )
            .unwrap();
    }

    #[test]
    fn source_default_branch_walks_project_then_config_then_main() {
        let mut store = setup_store();
        // No `source` block at all: the plan repo's config wins, else "main".
        assert_eq!(source_default_branch(&store, "test", None), "main");
        assert_eq!(
            source_default_branch(&store, "test", Some("trunk")),
            "trunk"
        );
        // A `source` block with no default_branch is still not an answer.
        with_source(&mut store, "/tmp/src", None);
        assert_eq!(
            source_default_branch(&store, "test", Some("trunk")),
            "trunk"
        );
        // The project's own default_branch outranks the config's.
        with_source(&mut store, "/tmp/src", Some("develop"));
        assert_eq!(
            source_default_branch(&store, "test", Some("trunk")),
            "develop"
        );
    }

    #[test]
    fn source_default_branch_degrades_for_an_unknown_project() {
        let store = setup_store();
        assert_eq!(
            source_default_branch(&store, "nope", Some("trunk")),
            "trunk"
        );
        assert_eq!(source_default_branch(&store, "nope", None), "main");
    }

    #[test]
    fn kit_warning_is_namespaced() {
        assert_eq!(
            KIT.warning("unknown-key", "check its spelling"),
            Warning::new("demo.unknown-key", "check its spelling")
        );
    }

    #[test]
    fn kebab_splits_on_capitals() {
        assert_eq!(kebab("TaskNotFound"), "task-not-found");
        assert_eq!(kebab("Io"), "io");
        assert_eq!(kebab("already"), "already");
    }

    #[test]
    fn class_of_maps_one_variant_per_class() {
        assert_eq!(
            class_of(&CoreError::ProjectNotFound("x".to_string())),
            ErrorClass::NotFound
        );
        assert_eq!(
            class_of(&CoreError::HistoryUnavailable),
            ErrorClass::NotFound
        );
        assert_eq!(
            class_of(&CoreError::DuplicateSlug("x".to_string())),
            ErrorClass::Conflict
        );
        assert_eq!(
            class_of(&CoreError::BodyClobberRefused),
            ErrorClass::Refused
        );
        assert_eq!(class_of(&CoreError::EmptyTitle), ErrorClass::InvalidInput);
        assert_eq!(
            class_of(&CoreError::Git("boom".to_string())),
            ErrorClass::Internal
        );
        let stopped = rdm_kernel::SyncError::TimedOut {
            step: rdm_kernel::SyncStep::Fetch,
            remote: "origin".to_string(),
            limit_secs: 45,
        };
        assert_eq!(class_of(&CoreError::Sync(stopped)), ErrorClass::Upstream);
    }

    #[test]
    fn a_core_error_keeps_its_message_and_gets_a_namespaced_kebab_code() {
        let err = KIT.core(CoreError::ProjectNotFound("x".to_string()));
        assert_eq!(err.code, "demo.project-not-found");
        assert_eq!(err.class, ErrorClass::NotFound);
        assert_eq!(
            err.message,
            CoreError::ProjectNotFound("x".to_string()).to_string()
        );
    }

    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Demo {
        #[allow(dead_code)]
        slug: String,
    }

    #[test]
    fn input_refuses_an_unknown_field() {
        let err = KIT
            .input::<Demo>(json!({ "slug": "a", "extra": 1 }))
            .unwrap_err();
        assert_eq!(err.code, "demo.invalid-input");
        assert_eq!(err.class, ErrorClass::InvalidInput);
        assert!(err.message.contains("extra"), "{}", err.message);
        assert!(KIT.input::<Demo>(json!({ "slug": "a" })).is_ok());
    }

    #[test]
    fn a_replay_answers_what_was_recorded_and_nothing_else() {
        use rdm_kernel::source::{MemorySourceRepo, SourceEntry, SourceRepo};

        let sha = "a".repeat(40);
        let source = MemorySourceRepo::new().with_file(&sha, "src/lib.rs", "fn main() {}\n");
        let recording = replay::Recording::new(&source);
        let read = recording.read_at(&sha, "src/lib.rs").unwrap();
        let listing = recording.list_at(&sha, "src").unwrap();
        let history = recording.history_at(&sha, 7).unwrap();
        let replay = recording.replay();
        assert_eq!(replay.list_at(&sha, "src").unwrap(), listing);
        assert!(replay.list_at(&sha, "").is_err());
        assert_eq!(replay.history_at(&sha, 7).unwrap(), history);
        assert!(replay.history_at(&sha, 8).is_err());
        assert_eq!(replay.read_at(&sha, "src/lib.rs").unwrap(), read);
        assert_eq!(read, SourceEntry::Blob(b"fn main() {}\n".to_vec()));
        assert!(replay.read_at(&sha, "src/other.rs").is_err());
    }

    #[test]
    fn parse_refuses_a_bad_value_as_invalid_input() {
        assert_eq!(KIT.parse::<u32>(Some("7".to_string())).unwrap(), Some(7));
        assert_eq!(KIT.parse::<u32>(None).unwrap(), None);
        let err = KIT.parse::<u32>(Some("x".to_string())).unwrap_err();
        assert_eq!(err.class, ErrorClass::InvalidInput);
    }
}
