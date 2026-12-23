//! The operation registry: [`ExtensionHost`], built from extensions in
//! dependency order, refusing those that cannot register and saying why.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::time::Duration;

use rdm_kernel::kind::{ContributedField, Kind, KindRegistry, KindSpec};
use semver::{Version, VersionReq};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::Error;
use crate::event::{DEFAULT_CALL_DEADLINE, DEFAULT_EVENT_DEADLINE, EventName, Subscription};
use crate::extension::{ErrorClass, Extension, ExtensionError};
use crate::host_api::Host;
use crate::http::{HttpMounts, Pages, Resolved, RouteMethod, RoutePattern, mounted, split_path};
use crate::kernel_ops::KernelExtension;
use crate::manifest::{API_VERSION, Manifest, ManifestError, OperationSpec, api_version};
use crate::protocol::wire::intern;
use crate::repo_ops::RepoExtension;
use crate::schema::{Schema, SchemaError};
use crate::ui::{
    Contributor, Contributors, DEFAULT_FRAGMENT_BUDGET, DEFAULT_FRAGMENT_DEADLINE, SlotSpec,
};

/// An extension the host refused to register, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refusal {
    /// The extension's name: the name it was given
    /// ([`ExtensionHostBuilder::named_extension`]) or, when it was given
    /// none, its manifest's — or `#<n>` (its position among the extensions
    /// given, the built-in `kernel` extension being `#0`) when it was given
    /// no name and its manifest could not be read.
    pub extension: String,
    /// Why it was refused.
    pub reason: RefusalReason,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "extension `{}` was not registered: {}",
            self.extension, self.reason
        )
    }
}

/// Why an extension was refused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "reason", rename_all = "kebab-case")]
pub enum RefusalReason {
    /// Its `api` range does not match the host's API version.
    ApiUnsupported {
        /// The range it requires.
        required: String,
        /// The host's API version.
        host: String,
    },
    /// It requires an extension that is not present.
    MissingRequirement {
        /// The required extension.
        name: String,
        /// The range required.
        range: String,
    },
    /// It requires an extension whose version is out of range.
    RequirementVersion {
        /// The required extension.
        name: String,
        /// The range required.
        range: String,
        /// The version present.
        found: String,
    },
    /// It requires an extension that was itself refused.
    RequirementRefused {
        /// The required extension.
        name: String,
    },
    /// Its requirements form a cycle.
    Cycle {
        /// The extensions on the cycle, starting and ending with the same
        /// one.
        chain: Vec<String>,
    },
    /// An extension of the same name was given first: only the first of a
    /// name is considered, whether or not it was itself registered.
    DuplicateExtension,
    /// One of its operations has the name of an operation declared by an
    /// extension given before it, whether or not that extension was itself
    /// registered.
    OperationConflict {
        /// The operation.
        op: String,
        /// The extension given first that declares it.
        owner: String,
    },
    /// A path one of its routes or assets answers, on a host that mounts
    /// them ([`ExtensionHostBuilder::http`]), could also be one the adapter
    /// keeps for itself or one of an extension given before it, whatever
    /// the methods and whether or not that extension was itself registered.
    RouteConflict {
        /// The route or asset, mount included: `GET /x/acme/list`.
        route: String,
        /// The extension given first that declares the other, or
        /// `the server`.
        owner: String,
    },
    /// Its manifest is invalid.
    InvalidManifest(ManifestError),
    /// One of its operations' schemas is invalid.
    InvalidSchema {
        /// The operation.
        op: String,
        /// What is wrong with the schema.
        error: SchemaError,
    },
    /// It failed to produce a manifest.
    ManifestFailed(ExtensionError),
    /// It was given one name, and its manifest gives another.
    NameMismatch {
        /// The name it was given.
        expected: String,
        /// The name its manifest gives.
        found: String,
    },
    /// A kind it declares ([`Extension::kinds`]) cannot be registered: its
    /// declaration is malformed, its name is reserved, or the kind is
    /// already registered or declared by an extension given before it.
    InvalidKind {
        /// The kind.
        kind: String,
        /// Why it cannot be registered: the text of the
        /// [`KindError`](rdm_kernel::kind::KindError).
        error: String,
    },
    /// One of its subscriptions names a kind the host does not register:
    /// neither a base kind nor one a registered extension declares.
    UnknownKind {
        /// The event subscribed to.
        event: EventName,
        /// The kind named.
        kind: String,
    },
    /// A field it contributes is one the kind uses itself, or one declared
    /// by an extension given before it, whether or not that extension was
    /// itself registered.
    FieldConflict {
        /// The kind.
        kind: String,
        /// The field.
        field: String,
        /// Whose field it is.
        owner: FieldOwner,
    },
    /// It contributes a field to a kind the host does not register.
    UnknownFieldKind {
        /// The field.
        field: String,
        /// The kind named.
        kind: String,
    },
    /// The schema of a field it contributes is invalid.
    InvalidFieldSchema {
        /// The kind.
        kind: String,
        /// The field.
        field: String,
        /// What is wrong with the schema.
        error: SchemaError,
    },
}

/// Whose field another extension's contribution would take
/// ([`RefusalReason::FieldConflict`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FieldOwner {
    /// The kind's own.
    Kind,
    /// The extension of this name, given first.
    Extension(String),
}

impl fmt::Display for RefusalReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RefusalReason::ApiUnsupported { required, host } => write!(
                f,
                "it requires host API {required}, but this host implements {host} — use a \
                 version of the extension built for this rdm"
            ),
            RefusalReason::MissingRequirement { name, range } => write!(
                f,
                "it requires extension `{name}` {range}, which is not present — install or \
                 enable `{name}`"
            ),
            RefusalReason::RequirementVersion { name, range, found } => write!(
                f,
                "it requires extension `{name}` {range}, but `{name}` is {found} — install a \
                 matching version of either extension"
            ),
            RefusalReason::RequirementRefused { name } => write!(
                f,
                "it requires extension `{name}`, which was itself not registered — fix `{name}` \
                 first"
            ),
            RefusalReason::Cycle { chain } => write!(
                f,
                "its requirements form a cycle ({}) — extensions must depend on each other \
                 acyclically",
                chain.join(" -> ")
            ),
            RefusalReason::DuplicateExtension => {
                write!(
                    f,
                    "an extension of the same name was given first — only the first of a name \
                     is considered, whether or not it registers"
                )
            }
            RefusalReason::OperationConflict { op, owner } => write!(
                f,
                "its operation `{op}` is already declared by extension `{owner}`, given before \
                 it — an operation name belongs to the first extension that declares it"
            ),
            RefusalReason::RouteConflict { route, owner } => {
                write!(f, "its `{route}` answers a path that ")?;
                if owner == SERVER {
                    write!(f, "{SERVER} keeps for itself")?;
                } else {
                    write!(f, "extension `{owner}`, given before it, declares")?;
                }
                f.write_str(
                    " — a path belongs to whoever claims it first: declare a path of its own, or \
                     mount the extension elsewhere",
                )
            }
            RefusalReason::InvalidManifest(err) => write!(f, "its manifest is invalid: {err}"),
            RefusalReason::InvalidSchema { op, error } => {
                write!(f, "operation `{op}` has an invalid schema: {error}")
            }
            RefusalReason::ManifestFailed(err) => {
                write!(f, "it failed to describe itself: {err}")
            }
            RefusalReason::NameMismatch { expected, found } => write!(
                f,
                "it was registered as `{expected}`, but its manifest names it `{found}` — \
                 register it under that name or, when another extension has it, rename it in \
                 its manifest"
            ),
            RefusalReason::InvalidKind { kind, error } => write!(
                f,
                "it declares kind `{kind}`, which cannot be registered: {error} — a kind needs a \
                 well-formed declaration, and belongs to the first extension that declares it"
            ),
            RefusalReason::UnknownKind { event, kind } => write!(
                f,
                "its `{event}` subscription names kind `{kind}`, which this rdm does not \
                 register — subscribe only to registered kinds"
            ),
            RefusalReason::FieldConflict { kind, field, owner } => match owner {
                FieldOwner::Kind => write!(
                    f,
                    "it contributes the field `{field}` to kind `{kind}`, which has that field \
                     itself — contribute it under another name"
                ),
                FieldOwner::Extension(owner) => write!(
                    f,
                    "it contributes the field `{field}` to kind `{kind}`, which extension \
                     `{owner}`, given before it, already declares — a field belongs to the first \
                     extension that declares it: contribute it under another name, or remove one \
                     of the two extensions"
                ),
            },
            RefusalReason::UnknownFieldKind { field, kind } => write!(
                f,
                "it contributes the field `{field}` to kind `{kind}`, which this rdm does not \
                 register — name a registered kind, one for each field, or install the extension \
                 that declares `{kind}`"
            ),
            RefusalReason::InvalidFieldSchema { kind, field, error } => write!(
                f,
                "the field `{field}` it contributes to kind `{kind}` has an invalid schema: \
                 {error}"
            ),
        }
    }
}

/// A required extension the host does not satisfy, and why: see
/// [`ExtensionHost::unmet_requirements`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UnmetRequirement {
    /// The extension's name.
    pub name: String,
    /// The range required.
    pub range: VersionReq,
    /// Why it is unmet.
    pub reason: Unmet,
}

impl fmt::Display for UnmetRequirement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "extension `{}` {} is required, but {}",
            self.name, self.range, self.reason
        )
    }
}

/// Why a required extension is unmet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "kebab-case")]
pub enum Unmet {
    /// No extension of the name was given.
    Absent,
    /// An extension of the name was given and refused.
    Refused(RefusalReason),
    /// It is registered at a version outside the range.
    OutOfRange {
        /// The registered version.
        found: Version,
    },
}

impl fmt::Display for Unmet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Unmet::Absent => f.write_str("it is not present"),
            Unmet::Refused(reason) => write!(f, "it was not registered: {reason}"),
            Unmet::OutOfRange { found } => write!(f, "it is version {found}"),
        }
    }
}

/// One registered operation: who offers it and its compiled schemas.
pub(crate) struct OpEntry {
    /// The index of the extension that offers it.
    pub(crate) extension: usize,
    /// Whether it may stage writes.
    pub(crate) mutates: bool,
    /// The compiled input schema.
    pub(crate) input: Schema,
    /// The compiled output schema.
    pub(crate) output: Schema,
    /// Whether it is a host operation: one of the host's own `repo`
    /// extension, which the dispatcher serves itself, top-level only.
    pub(crate) host: bool,
}

/// The compiled schemas of contributed fields: by kind, then by field.
#[derive(Default)]
pub(crate) struct FieldSchemas(BTreeMap<String, BTreeMap<String, Schema>>);

impl FieldSchemas {
    /// The fields contributed to `kind`, in the order they were, each with
    /// its schema.
    pub(crate) fn of<'s>(
        &'s self,
        kind: &'s Kind,
    ) -> impl Iterator<Item = (&'s ContributedField, &'s Schema)> {
        let schemas = self.0.get(kind.name());
        kind.contributed()
            .iter()
            .filter_map(move |field| Some((field, schemas?.get(field.field)?)))
    }
}

/// Where a registered extension is.
pub(crate) enum Slot {
    /// Ready to be called.
    Ready(Box<dyn Extension>),
    /// On the call stack: calling into it is re-entry.
    Busy,
    /// It crashed, so its state can no longer be trusted: unavailable for
    /// the rest of the host's life.
    Crashed {
        /// What the crash said.
        message: String,
    },
}

/// The registered extensions and their operations, and the dispatcher
/// that calls them (see [`ExtensionHost::call`]).
///
/// The built-in `kernel` extension (`doc.list`, `doc.get`, `edge.list`,
/// `doc.tags`) is always registered first.
pub struct ExtensionHost<'k> {
    /// The base kinds the builder was given, borrowed while no registered
    /// extension declares one.
    pub(crate) kinds: Cow<'k, KindRegistry>,
    pub(crate) manifests: Vec<Manifest>,
    /// Each registered extension, by index.
    pub(crate) slots: Vec<Slot>,
    pub(crate) ops: BTreeMap<String, OpEntry>,
    /// The compiled schema of each contributed field of `kinds`.
    pub(crate) fields: FieldSchemas,
    /// How long a subscriber may take to answer one event.
    pub(crate) event_deadline: Duration,
    /// How long an operation call may take.
    pub(crate) call_deadline: Duration,
    /// What the adapter does not serve, if it said.
    pub(crate) call_guard: Option<CallGuard>,
    /// The extensions that fill the slots of the adapter's pages; none when
    /// nothing is mounted.
    pub(crate) contributors: Contributors,
    refusals: Vec<Refusal>,
    /// Every mounted route and asset; none when nothing is mounted.
    served: Vec<Served>,
    /// The pages the mounted routes contribute.
    pub(crate) pages: Pages,
}

/// The owner [`RefusalReason::RouteConflict`] names for a path the adapter
/// keeps.
const SERVER: &str = "the server";

/// A mounted route or asset.
struct Served {
    /// The index of the extension that declares it.
    extension: usize,
    /// Where that extension is mounted, empty at the root.
    mount: String,
    /// Its whole path.
    pattern: RoutePattern,
    item: Item,
}

/// What a [`Served`] path answers with, by its index in its manifest.
#[derive(Clone, Copy)]
enum Item {
    Route(usize),
    Asset(usize),
}

/// The routes, then the assets, `manifest` declares, each with the method
/// and whole path it has when mounted by `mounts`.
fn declared_paths(
    manifest: &Manifest,
    mounts: &HttpMounts,
) -> Vec<(Item, RouteMethod, RoutePattern)> {
    let mount = mounts.mount_of(&manifest.name);
    let routes = manifest.routes.iter().enumerate().map(|(index, route)| {
        (
            Item::Route(index),
            route.method,
            mounted(&mount, &route.path),
        )
    });
    let assets = manifest.assets.iter().enumerate().map(|(index, asset)| {
        (
            Item::Asset(index),
            RouteMethod::Get,
            mounted(&mount, &asset.path),
        )
    });
    routes.chain(assets).collect()
}

/// An adapter's check of one operation call: see
/// [`ExtensionHostBuilder::call_guard`].
pub(crate) type CallGuard = Box<dyn Fn(&OperationSpec, &Value) -> Result<(), String> + Send + Sync>;

/// Builds an [`ExtensionHost`]: see [`ExtensionHost::builder`].
pub struct ExtensionHostBuilder<'k> {
    kinds: &'k KindRegistry,
    /// The extensions given, in order.
    extensions: Vec<Given>,
    event_deadline: Duration,
    call_deadline: Duration,
    /// Whether the host's own `repo` extension is registered
    /// ([`ExtensionHostBuilder::repo_operations`]).
    repo: bool,
    /// Where routes and assets are mounted, if anywhere
    /// ([`ExtensionHostBuilder::http`]).
    http: Option<HttpMounts>,
    call_guard: Option<CallGuard>,
    fragment_deadline: Duration,
    fragment_budget: Duration,
}

/// An extension a builder was given.
struct Given {
    /// The name it was given, if any.
    name: Option<String>,
    /// Whether nothing but the fields it contributes is registered
    /// ([`ExtensionHostBuilder::fields_of`]).
    fields_only: bool,
    extension: Box<dyn Extension>,
}

impl Given {
    /// The whole of `extension`, under the name its manifest gives.
    fn whole(extension: Box<dyn Extension>) -> Given {
        Given {
            name: None,
            fields_only: false,
            extension,
        }
    }
}

/// An extension that is its manifest alone, none of whose operations is
/// registered.
struct FieldsOf(Manifest);

impl Extension for FieldsOf {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        Ok(self.0.clone())
    }

    fn call(&mut self, op: &str, _: Value, _: &mut dyn Host) -> Result<Value, ExtensionError> {
        Err(ExtensionError::new(
            "host.fields-only",
            format!("`{op}` cannot run: only the extension's fields are registered"),
            ErrorClass::Internal,
        ))
    }
}

/// A candidate whose manifest was read and checked.
struct Candidate {
    manifest: Manifest,
    /// Whether only its fields are registered.
    fields_only: bool,
    schemas: Vec<(Schema, Schema)>,
    /// The schema of each field its manifest contributes, in its order.
    fields: Vec<Schema>,
    /// The kinds it declares.
    kinds: Vec<KindSpec>,
    /// Its position among the extensions given.
    index: usize,
    extension: Box<dyn Extension>,
}

impl<'k> ExtensionHost<'k> {
    /// A builder over the base kinds `kinds`, to which the registered
    /// extensions' own ([`Extension::kinds`]) are added.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_host::ExtensionHost;
    /// use rdm_kernel::KindRegistry;
    ///
    /// let kinds = KindRegistry::new();
    /// let host = ExtensionHost::builder(&kinds).build();
    /// assert_eq!(host.extensions()[0].name, "kernel");
    /// assert!(host.operation("doc.list").is_some());
    /// assert!(host.refusals().is_empty());
    /// ```
    #[must_use]
    pub fn builder(kinds: &'k KindRegistry) -> ExtensionHostBuilder<'k> {
        ExtensionHostBuilder {
            kinds,
            extensions: Vec::new(),
            event_deadline: DEFAULT_EVENT_DEADLINE,
            call_deadline: DEFAULT_CALL_DEADLINE,
            fragment_deadline: DEFAULT_FRAGMENT_DEADLINE,
            fragment_budget: DEFAULT_FRAGMENT_BUDGET,
            repo: false,
            http: None,
            call_guard: None,
        }
    }

    /// The registered kinds: the base kinds the builder was given, then
    /// those the registered extensions declare, in the order the extensions
    /// were given.
    #[must_use]
    pub fn kinds(&self) -> &KindRegistry {
        &self.kinds
    }

    /// The registered [`kinds`](Self::kinds), without the host: for an
    /// adapter that reads documents outside any call.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_host::ExtensionHost;
    /// use rdm_kernel::KindRegistry;
    ///
    /// let base = KindRegistry::new();
    /// let kinds: KindRegistry = ExtensionHost::builder(&base).build().into_kinds();
    /// assert_eq!(kinds.kinds().count(), 0);
    /// ```
    #[must_use]
    pub fn into_kinds(self) -> KindRegistry {
        self.kinds.into_owned()
    }

    /// The registered extensions' manifests, in registration order.
    #[must_use]
    pub fn extensions(&self) -> &[Manifest] {
        &self.manifests
    }

    /// Every registered operation with the name of the extension that
    /// offers it, extension by extension in registration order, each
    /// extension's in manifest order.
    #[must_use]
    pub fn operations(&self) -> Vec<(&str, &OperationSpec)> {
        self.manifests
            .iter()
            .flat_map(|manifest| {
                manifest
                    .operations
                    .iter()
                    .map(move |op| (manifest.name.as_str(), op))
            })
            .collect()
    }

    /// The registered operation `name`, with the extension that offers it.
    #[must_use]
    pub fn operation(&self, name: &str) -> Option<(&str, &OperationSpec)> {
        let entry = self.ops.get(name)?;
        let manifest = &self.manifests[entry.extension];
        let spec = manifest.operations.iter().find(|op| op.name == name)?;
        Some((manifest.name.as_str(), spec))
    }

    /// Checks `input` against operation `op`'s input schema, as
    /// [`call`](Self::call) does before it runs anything, so an adapter can
    /// refuse invalid input before it opens a store or starts an
    /// extension.
    ///
    /// # Errors
    ///
    /// [`Error::UnknownOperation`], or [`Error::InvalidInput`] with every
    /// violation: exactly what `call` would refuse the input with.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_host::{Error, ExtensionHost};
    /// use rdm_kernel::KindRegistry;
    /// use serde_json::json;
    ///
    /// let kinds = KindRegistry::new();
    /// let host = ExtensionHost::builder(&kinds).build();
    /// let err = host.check_input("doc.list", &json!({})).unwrap_err();
    /// let Error::InvalidInput { violations, .. } = err else { panic!() };
    /// assert_eq!(violations[0].pointer, "/project");
    /// ```
    pub fn check_input(&self, op: &str, input: &Value) -> crate::error::Result<()> {
        let entry = self
            .ops
            .get(op)
            .ok_or_else(|| Error::UnknownOperation { op: op.to_string() })?;
        let violations = entry.input.validate(input);
        if violations.is_empty() {
            Ok(())
        } else {
            Err(Error::InvalidInput {
                op: op.to_string(),
                violations,
            })
        }
    }

    /// The extensions refused at build, in the order they were refused.
    #[must_use]
    pub fn refusals(&self) -> &[Refusal] {
        &self.refusals
    }

    /// Every registered subscription with the name of the extension that
    /// declares it, extension by extension in registration order — the
    /// order events are delivered in — each extension's in manifest order.
    #[must_use]
    pub fn subscriptions(&self) -> Vec<(&str, &Subscription)> {
        self.manifests
            .iter()
            .flat_map(|manifest| {
                manifest
                    .subscriptions
                    .iter()
                    .map(move |subscription| (manifest.name.as_str(), subscription))
            })
            .collect()
    }

    /// How long a subscriber may take to answer one event.
    #[must_use]
    pub fn event_deadline(&self) -> Duration {
        self.event_deadline
    }

    /// How long an operation call may take.
    #[must_use]
    pub fn call_deadline(&self) -> Duration {
        self.call_deadline
    }

    /// What `method` and `path` — a request's, as sent, without its query —
    /// name among the routes and assets this host mounts
    /// ([`ExtensionHostBuilder::http`]).
    ///
    /// The most specific of the paths that match wins, whatever its
    /// methods ([`RoutePattern::by_specificity`]); the method is then
    /// looked up among the routes and the asset declared at that path.
    /// `HEAD` names the `GET` route or the asset.
    #[must_use]
    pub fn resolve(&self, method: &str, path: &str) -> Resolved<'_> {
        if self.served.is_empty() {
            return Resolved::NotFound;
        }
        let segments = match split_path(path) {
            Ok(segments) => segments,
            Err(segment) => return Resolved::Malformed(segment),
        };
        let matching = |served: &&Served| served.pattern.matches(&segments).is_some();
        let Some(best) = self
            .served
            .iter()
            .filter(matching)
            .min_by(|a, b| a.pattern.by_specificity(&b.pattern))
        else {
            return Resolved::NotFound;
        };
        let wanted = match method {
            "HEAD" => Some(RouteMethod::Get),
            method => RouteMethod::parse(method),
        };
        let mut allowed = Vec::new();
        for served in self
            .served
            .iter()
            .filter(|served| served.pattern.same_shape(&best.pattern))
        {
            let manifest = &self.manifests[served.extension];
            let answers = match served.item {
                Item::Route(index) => manifest.routes[index].method,
                Item::Asset(_) => RouteMethod::Get,
            };
            if wanted != Some(answers) {
                allowed.push(answers);
                continue;
            }
            return match served.item {
                Item::Route(index) => Resolved::Route {
                    extension: &manifest.name,
                    route: &manifest.routes[index],
                    params: served.pattern.matches(&segments).unwrap_or_default(),
                    mount: &served.mount,
                },
                Item::Asset(index) => Resolved::Asset(&manifest.assets[index]),
            };
        }
        Resolved::MethodNotAllowed(
            RouteMethod::ALL
                .iter()
                .filter(|method| allowed.contains(method))
                .flat_map(|method| match method {
                    RouteMethod::Get => vec![method.as_str(), "HEAD"],
                    _ => vec![method.as_str()],
                })
                .collect(),
        )
    }

    /// The canonical page of each kind of document, as the mounted routes
    /// contribute them
    /// ([`RouteSpec::page`](crate::http::RouteSpec::page)) — for a kind two
    /// extensions contribute one for, that of the extension given first — and
    /// the titled pages a navigation lists
    /// ([`Pages::navigation`](crate::http::Pages::navigation)).
    #[must_use]
    pub fn pages(&self) -> Pages {
        self.pages.clone()
    }

    /// The extensions of `required` this host does not satisfy, in name
    /// order, each with why.
    ///
    /// A requirement is met when an extension of its name is registered at
    /// a version in its range, whether it is built in or an executable.
    /// Otherwise it is [`Unmet::OutOfRange`] when registered at another
    /// version, [`Unmet::Refused`] with the first refusal under its name
    /// when one was given and refused, and [`Unmet::Absent`] when none was
    /// given.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::collections::BTreeMap;
    ///
    /// use rdm_host::semver::VersionReq;
    /// use rdm_host::{ExtensionHost, Unmet};
    /// use rdm_kernel::KindRegistry;
    ///
    /// let kinds = KindRegistry::new();
    /// let host = ExtensionHost::builder(&kinds).build();
    /// let required = BTreeMap::from([
    ///     ("kernel".to_string(), VersionReq::STAR),
    ///     ("acme".to_string(), VersionReq::parse("^1").unwrap()),
    /// ]);
    /// let unmet = host.unmet_requirements(&required);
    /// assert_eq!(unmet.len(), 1);
    /// assert_eq!(unmet[0].name, "acme");
    /// assert_eq!(unmet[0].reason, Unmet::Absent);
    /// ```
    #[must_use]
    pub fn unmet_requirements(
        &self,
        required: &BTreeMap<String, VersionReq>,
    ) -> Vec<UnmetRequirement> {
        required
            .iter()
            .filter_map(|(name, range)| {
                let reason = if let Some(manifest) = self.manifests.iter().find(|m| &m.name == name)
                {
                    if range.matches(&manifest.version) {
                        return None;
                    }
                    Unmet::OutOfRange {
                        found: manifest.version.clone(),
                    }
                } else if let Some(refusal) = self.refusals.iter().find(|r| &r.extension == name) {
                    Unmet::Refused(refusal.reason.clone())
                } else {
                    Unmet::Absent
                };
                Some(UnmetRequirement {
                    name: name.clone(),
                    range: range.clone(),
                    reason,
                })
            })
            .collect()
    }
}

impl<'k> ExtensionHostBuilder<'k> {
    /// Adds `extension`, registered under the name its manifest gives.
    #[must_use]
    pub fn extension(mut self, extension: Box<dyn Extension>) -> Self {
        self.extensions.push(Given::whole(extension));
        self
    }

    /// Adds `extension` under `name`, the name its configuration gives it
    /// (for an executable, the name it is trusted as), and holds it to that
    /// name:
    ///
    /// - when an extension of `name` was given before it, it is refused as
    ///   [`RefusalReason::DuplicateExtension`] without its manifest being
    ///   read — so an executable is not started — and the earlier one is
    ///   unaffected;
    /// - when its manifest cannot be read, it is refused under `name`
    ///   ([`RefusalReason::ManifestFailed`]) rather than by position;
    /// - when its manifest gives another name, it is refused as
    ///   [`RefusalReason::NameMismatch`].
    ///
    /// Refused either of the last two ways, `name` counts as given and
    /// refused: an extension requiring it is refused with
    /// [`RefusalReason::RequirementRefused`], and a later one of that name
    /// with [`RefusalReason::DuplicateExtension`].
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_host::{ExtensionHost, KernelExtension, RefusalReason};
    /// use rdm_kernel::KindRegistry;
    ///
    /// let kinds = KindRegistry::new();
    /// let host = ExtensionHost::builder(&kinds)
    ///     .named_extension("acme", Box::new(KernelExtension::new()))
    ///     .build();
    /// let refusal = &host.refusals()[0];
    /// assert_eq!(refusal.extension, "acme");
    /// assert_eq!(
    ///     refusal.reason,
    ///     RefusalReason::NameMismatch {
    ///         expected: "acme".to_string(),
    ///         found: "kernel".to_string(),
    ///     }
    /// );
    /// ```
    #[must_use]
    pub fn named_extension(
        mut self,
        name: impl Into<String>,
        extension: Box<dyn Extension>,
    ) -> Self {
        self.extensions.push(Given {
            name: Some(name.into()),
            ..Given::whole(extension)
        });
        self
    }

    /// Adds the frontmatter fields the extension described by `manifest`
    /// contributes ([`Manifest::fields`]), and nothing else it offers: none
    /// of its operations, subscriptions, routes, assets or slots is
    /// registered, so the host never calls it.
    ///
    /// The whole manifest is judged, under `name`, as
    /// [`named_extension`](Self::named_extension) would judge the
    /// extension's: one it refuses is refused here for the same reason, and
    /// contributes no field. A host built this way and one the extension
    /// itself was given to therefore agree on the fields of a document. (A
    /// manifest names no kind, so this is not for an extension that declares
    /// its own.)
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_host::{ExtensionHost, Manifest, RefusalReason};
    /// use rdm_kernel::KindRegistry;
    /// use serde_json::json;
    ///
    /// let manifest: Manifest = serde_json::from_value(json!({
    ///     "name": "acme",
    ///     "version": "1.0.0",
    ///     "api": "^0.1.10",
    ///     "fields": [{ "kind": "gizmo", "field": "acme_note", "schema": {} }],
    /// }))
    /// .unwrap();
    /// let kinds = KindRegistry::new();
    /// let host = ExtensionHost::builder(&kinds).fields_of("acme", manifest).build();
    /// assert!(matches!(
    ///     host.refusals()[0].reason,
    ///     RefusalReason::UnknownFieldKind { .. }
    /// ));
    /// ```
    #[must_use]
    pub fn fields_of(mut self, name: impl Into<String>, manifest: Manifest) -> Self {
        self.extensions.push(Given {
            name: Some(name.into()),
            fields_only: true,
            extension: Box::new(FieldsOf(manifest)),
        });
        self
    }

    /// Sets how long a subscriber may take to answer one event before its
    /// answer is discarded and counted as
    /// [`SubscriberFailure::DeadlineExceeded`](crate::event::SubscriberFailure::DeadlineExceeded);
    /// [`DEFAULT_EVENT_DEADLINE`] when not set.
    ///
    /// A built-in subscriber runs on the caller's thread and cannot be
    /// preempted, so the deadline is applied to its answer when it arrives,
    /// leaving out the time the nested calls it made took.
    #[must_use]
    pub fn event_deadline(mut self, deadline: Duration) -> Self {
        self.event_deadline = deadline;
        self
    }

    /// Sets how long one operation call may take;
    /// [`DEFAULT_CALL_DEADLINE`] when not set.
    ///
    /// Each call has its own deadline, a nested call a fresh one — during
    /// which its caller's clock stops — read by the extension through
    /// [`Host::deadline`](crate::host_api::Host::deadline).
    /// An executable extension that misses it is stopped and the call fails
    /// with [`Error::DeadlineExceeded`](crate::error::Error::DeadlineExceeded).
    /// A built-in runs on the caller's thread and cannot be preempted; for
    /// it the call deadline is advisory, and its answer is not judged by it.
    #[must_use]
    pub fn call_deadline(mut self, deadline: Duration) -> Self {
        self.call_deadline = deadline;
        self
    }

    /// Sets how long one extension may take to fill one slot of a page
    /// ([`Host::fragments`](crate::host_api::Host::fragments));
    /// [`DEFAULT_FRAGMENT_DEADLINE`] when not set. Never longer than the
    /// call deadline.
    ///
    /// It is fixed ([`Host::deadline_is_fixed`](crate::host_api::Host::deadline_is_fixed)):
    /// the start of an executable extension, its wait for a process other
    /// requests are using, and the operations it calls all count. An
    /// executable extension that misses it is stopped. A built-in cannot be
    /// preempted, and what it answers late is used.
    #[must_use]
    pub fn fragment_deadline(mut self, deadline: Duration) -> Self {
        self.fragment_deadline = deadline;
        self
    }

    /// Sets how long all the slots one top-level call fills may take
    /// together; [`DEFAULT_FRAGMENT_BUDGET`] when not set. The extensions
    /// left when less than half a
    /// [`fragment_deadline`](Self::fragment_deadline) of it remains are not
    /// asked, and fail as
    /// [`FailureKind::TimeSpent`](crate::ui::FailureKind::TimeSpent).
    #[must_use]
    pub fn fragment_budget(mut self, budget: Duration) -> Self {
        self.fragment_budget = budget;
        self
    }

    /// Mounts the extensions' routes and assets where `mounts` says, for an
    /// adapter that serves them ([`ExtensionHost::resolve`],
    /// [`ExtensionHost::serve_route`]). Without it nothing is mounted, and a
    /// manifest's routes are checked but never answered.
    ///
    /// An extension declaring a path that could also be the adapter's or an
    /// earlier extension's is refused
    /// ([`RefusalReason::RouteConflict`]).
    ///
    /// Only a host with mounts asks the extensions that fill a slot
    /// ([`Host::fragments`](crate::host_api::Host::fragments)).
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_host::ExtensionHost;
    /// use rdm_host::http::{HttpMounts, Resolved};
    /// use rdm_kernel::KindRegistry;
    ///
    /// let kinds = KindRegistry::new();
    /// let mounts = HttpMounts::new("/x", "/docs/{project}/{kind}/{id}").reserve("/healthz");
    /// let host = ExtensionHost::builder(&kinds).http(mounts).build();
    /// assert_eq!(host.resolve("GET", "/x/acme/list"), Resolved::NotFound);
    /// ```
    #[must_use]
    pub fn http(mut self, mounts: HttpMounts) -> Self {
        self.http = Some(mounts);
        self
    }

    /// Has `guard` check every call of an extension's operation, at every
    /// depth: the top-level one, those an operation or an event handler
    /// makes through its [`Host`](crate::Host), and those of an executable
    /// extension. It is given the operation's spec and its input, after the
    /// input satisfied the operation's schema and before anything runs.
    /// Refusing, it says why, and the call fails with
    /// [`Error::CallNotServed`], which poisons no caller.
    ///
    /// This is where an adapter that serves strangers states what it does
    /// not do for them, since the operation named in a request may call any
    /// other. The host's own operations
    /// ([`repo_operations`](Self::repo_operations)) are not checked: they run
    /// at top level only, where the adapter names them itself. A guard given
    /// later replaces the earlier one; without one, every call is served.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_host::{CallContext, Error, ExtensionHost, Ports};
    /// use rdm_kernel::KindRegistry;
    /// use rdm_kernel::store::MemoryStore;
    /// use serde_json::json;
    ///
    /// let kinds = KindRegistry::new();
    /// let mut host = ExtensionHost::builder(&kinds)
    ///     .call_guard(|spec, _| match spec.name.as_str() {
    ///         "doc.list" => Err("listing is not served here".to_string()),
    ///         _ => Ok(()),
    ///     })
    ///     .build();
    /// let (mut store, context) = (MemoryStore::new(), CallContext::new(None));
    /// let ports = Ports::new(&mut store, &context);
    /// let err = host.call(ports, "doc.list", json!({ "project": "p" })).unwrap_err();
    /// assert!(matches!(err, Error::CallNotServed { .. }));
    /// ```
    #[must_use]
    pub fn call_guard(
        mut self,
        guard: impl Fn(&OperationSpec, &Value) -> Result<(), String> + Send + Sync + 'static,
    ) -> Self {
        self.call_guard = Some(Box::new(guard));
        self
    }

    /// Registers the host's own `repo` extension, second after `kernel`: the
    /// plan repo's version control as *host operations* —
    /// `repo.{status,commit,discard,conflicts,resolve}`,
    /// `session.{id,journal,list,adopt,discard,gc}` and
    /// `remote.{add,remove,list,fetch,push,pull}` (see
    /// [`repo_ops`](crate::repo_ops)).
    ///
    /// The dispatcher serves them itself, top-level only, over the plan repo
    /// the call's store offers. As with `kernel`, an extension given under
    /// the name `repo` is refused as a duplicate, and one declaring one of
    /// their names as an operation conflict.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_host::ExtensionHost;
    /// use rdm_kernel::KindRegistry;
    ///
    /// let kinds = KindRegistry::new();
    /// let host = ExtensionHost::builder(&kinds).repo_operations().build();
    /// assert_eq!(host.extensions()[1].name, "repo");
    /// assert!(host.operation("repo.commit").is_some());
    /// ```
    #[must_use]
    pub fn repo_operations(mut self) -> Self {
        self.repo = true;
        self
    }

    /// Reads every extension's manifest and registers those that can be,
    /// in dependency order, ties broken by name, after the built-in
    /// `kernel` extension.
    ///
    /// An extension is refused, and not registered, when its manifest
    /// cannot be read or is invalid, a schema or hint is invalid, its `api`
    /// does not match [`API_VERSION`], a kind it declares cannot be
    /// registered, a subscription or a contributed field names a kind the
    /// host does not register, a field it contributes is the kind's own or
    /// declared by an extension given before it, an extension of its name
    /// was given first (registered or not), it was given a name its manifest
    /// does not give
    /// ([`ExtensionHostBuilder::named_extension`]), a requirement is
    /// missing, out of range, refused or on a cycle with it, one of its
    /// operation names is declared by an extension given before it, or, when
    /// routes are mounted ([`http`](Self::http)), one of its paths could
    /// also be the adapter's or an earlier extension's; see
    /// [`ExtensionHost::refusals`].
    ///
    /// An operation name or a kind belongs to the first extension given that
    /// declares it, decided before requirements are resolved and whether or
    /// not that extension registers: the built-in `kernel` extension is
    /// given first, so a built-in given before an executable always keeps
    /// its operations, whatever either is called. A mounted path and a
    /// contributed field, of one kind, are claimed on the same terms.
    ///
    /// The host's [`kinds`](ExtensionHost::kinds) are the builder's, then
    /// those of the extensions that register, in the order the extensions
    /// were given, each with the fields those extensions contribute to it. A
    /// refused extension contributes none, so subscriptions and contributed
    /// fields are checked last, against that registry: an extension may
    /// subscribe to a kind declared by one given later, or contribute a field
    /// to it, without requiring it.
    #[must_use]
    pub fn build(self) -> ExtensionHost<'k> {
        let mut refusals = Vec::new();
        let host_api = api_version();
        let mut given = vec![Given::whole(Box::new(KernelExtension::new()))];
        // The host's own `repo` extension is given second, so it is `#1`
        // and keeps its name and its operations whatever else is given.
        let first: &[&str] = if self.repo {
            given.push(Given::whole(Box::new(RepoExtension::new())));
            &[KernelExtension::NAME, RepoExtension::NAME]
        } else {
            &[KernelExtension::NAME]
        };
        given.extend(self.extensions);

        // Read and check every manifest; the first of a name wins, even
        // when it is itself refused, so a later copy is always refused.
        let mut candidates: BTreeMap<String, Candidate> = BTreeMap::new();
        let mut refused: BTreeSet<String> = BTreeSet::new();
        // Each operation name, with the extension that claimed it first.
        let mut claimed: BTreeMap<String, String> = BTreeMap::new();
        // Each mounted path claimed, with the extension that claimed it.
        let mut claimed_paths: Vec<(RoutePattern, String)> = Vec::new();
        // Each contributed field, with the extension that claimed it.
        let mut claimed_fields: BTreeMap<(String, String), String> = BTreeMap::new();
        // The base kinds and every kind claimed so far.
        let mut claimed_kinds = Cow::Borrowed(self.kinds);
        let refuse = |refusals: &mut Vec<Refusal>, name: String, reason| {
            refusals.push(Refusal {
                extension: name,
                reason,
            });
        };
        for (index, given) in given.into_iter().enumerate() {
            let Given {
                name: expected,
                fields_only,
                mut extension,
            } = given;
            // A name given is taken before the manifest is read, so an
            // earlier extension of it — a built-in, say — is never evicted
            // by a later one that fails, and the later one is not started.
            if let Some(expected) = &expected
                && (candidates.contains_key(expected) || refused.contains(expected))
            {
                refuse(
                    &mut refusals,
                    expected.clone(),
                    RefusalReason::DuplicateExtension,
                );
                continue;
            }
            let manifest = match extension.manifest() {
                Ok(manifest) => manifest,
                Err(err) => {
                    let name = match expected {
                        Some(expected) => {
                            refused.insert(expected.clone());
                            expected
                        }
                        None => format!("#{index}"),
                    };
                    refuse(&mut refusals, name, RefusalReason::ManifestFailed(err));
                    continue;
                }
            };
            let name = manifest.name.clone();
            if let Some(expected) = expected
                && expected != name
            {
                refused.insert(expected.clone());
                refuse(
                    &mut refusals,
                    expected.clone(),
                    RefusalReason::NameMismatch {
                        expected,
                        found: name,
                    },
                );
                continue;
            }
            if candidates.contains_key(&name) || refused.contains(&name) {
                refuse(&mut refusals, name, RefusalReason::DuplicateExtension);
                continue;
            }
            match check(&manifest, &host_api) {
                Ok(Compiled { schemas, fields }) => {
                    // An operation name belongs to the first extension given
                    // that declares it — so a built-in keeps its operations
                    // whatever a later extension is called — whether or not
                    // that owner goes on to register.
                    if let Some((op, owner)) = manifest.operations.iter().find_map(|op| {
                        claimed
                            .get(&op.name)
                            .map(|owner: &String| (op.name.clone(), owner.clone()))
                    }) {
                        refused.insert(name.clone());
                        refuse(
                            &mut refusals,
                            name,
                            RefusalReason::OperationConflict { op, owner },
                        );
                        continue;
                    }
                    // So does a mounted path, whatever the method. The
                    // extension's own paths may overlap: the more specific
                    // wins.
                    let paths = self
                        .http
                        .as_ref()
                        .map(|mounts| declared_paths(&manifest, mounts))
                        .unwrap_or_default();
                    if let Some((route, owner)) = paths.iter().find_map(|(_, method, pattern)| {
                        let kept = self
                            .http
                            .as_ref()
                            .is_some_and(|mounts| mounts.keeps(&name, pattern));
                        let owner = if kept {
                            SERVER.to_string()
                        } else {
                            let (_, owner) = claimed_paths
                                .iter()
                                .find(|(claimed, _)| claimed.overlaps(pattern))?;
                            owner.clone()
                        };
                        Some((format!("{method} {pattern}"), owner))
                    }) {
                        refused.insert(name.clone());
                        refuse(
                            &mut refusals,
                            name,
                            RefusalReason::RouteConflict { route, owner },
                        );
                        continue;
                    }
                    // And so does a field of one kind.
                    if let Some(reason) = manifest.fields.iter().find_map(|spec| {
                        let owner = claimed_fields.get(&(spec.kind.clone(), spec.field.clone()))?;
                        Some(RefusalReason::FieldConflict {
                            kind: spec.kind.clone(),
                            field: spec.field.clone(),
                            owner: FieldOwner::Extension(owner.clone()),
                        })
                    }) {
                        refused.insert(name.clone());
                        refuse(&mut refusals, name, reason);
                        continue;
                    }
                    // A kind belongs to the first extension given that
                    // declares it, on the same terms; all of an extension's
                    // kinds register or none does.
                    let kinds = extension.kinds();
                    match with_kinds(&claimed_kinds, &kinds) {
                        Ok(None) => {}
                        Ok(Some(registry)) => claimed_kinds = Cow::Owned(registry),
                        Err(reason) => {
                            refused.insert(name.clone());
                            refuse(&mut refusals, name, reason);
                            continue;
                        }
                    }
                    for op in &manifest.operations {
                        claimed.insert(op.name.clone(), name.clone());
                    }
                    for spec in &manifest.fields {
                        claimed_fields
                            .insert((spec.kind.clone(), spec.field.clone()), name.clone());
                    }
                    claimed_paths.extend(
                        paths
                            .into_iter()
                            .map(|(_, _, pattern)| (pattern, name.clone())),
                    );
                    candidates.insert(
                        name,
                        Candidate {
                            manifest,
                            fields_only,
                            schemas,
                            fields,
                            kinds,
                            index,
                            extension,
                        },
                    );
                }
                Err(reason) => {
                    refused.insert(name.clone());
                    refuse(&mut refusals, name, reason);
                }
            }
        }

        // Requirements: missing, out of range, refused, or cyclic. Then
        // subscriptions and contributed fields, against the kinds of the
        // candidates left. Refusing a candidate for either can leave
        // another's requirement, subscription or field unmet, so both repeat
        // until nothing more is refused; each round removes a candidate, so
        // it ends.
        let mut kinds = loop {
            let mut verdicts: BTreeMap<String, Option<RefusalReason>> = BTreeMap::new();
            let names: Vec<String> = candidates.keys().cloned().collect();
            for name in &names {
                resolve(name, &candidates, &refused, &mut verdicts, &mut Vec::new());
            }
            for (name, verdict) in &verdicts {
                if let Some(reason) = verdict {
                    refused.insert(name.clone());
                    refuse(&mut refusals, name.clone(), reason.clone());
                }
            }
            candidates.retain(|name, _| !refused.contains(name));

            let kinds = assemble(self.kinds, &candidates);
            let unknown: Vec<(String, RefusalReason)> = candidates
                .iter()
                .filter_map(|(name, candidate)| {
                    let manifest = &candidate.manifest;
                    let reason = unknown_kind(manifest, &kinds)
                        .or_else(|| unusable_field(manifest, &kinds))?;
                    Some((name.clone(), reason))
                })
                .collect();
            if unknown.is_empty() {
                break kinds;
            }
            for (name, reason) in unknown {
                candidates.remove(&name);
                refused.insert(name.clone());
                refuse(&mut refusals, name, reason);
            }
        };

        let fields = contribute(&mut kinds, &mut candidates);

        // Dependency order, ties by name, `kernel` (then `repo`) first.
        let order = topological(&candidates, first);

        let mut host = ExtensionHost {
            kinds,
            manifests: Vec::new(),
            slots: Vec::new(),
            ops: BTreeMap::new(),
            fields,
            event_deadline: self.event_deadline,
            call_deadline: self.call_deadline,
            call_guard: self.call_guard,
            contributors: Contributors {
                by_slot: BTreeMap::new(),
                deadline: self.fragment_deadline,
                budget: self.fragment_budget,
            },
            refusals: Vec::new(),
            served: Vec::new(),
            pages: self
                .http
                .as_ref()
                .map(HttpMounts::pages)
                .unwrap_or_default(),
        };
        // Each registered extension's position among those given.
        let mut positions = Vec::new();
        for name in order {
            let Some(mut candidate) = candidates.remove(&name) else {
                continue;
            };
            if let Some(required) = candidate
                .manifest
                .requires
                .keys()
                .find(|required| !host.manifests.iter().any(|m| &m.name == *required))
            {
                refuse(
                    &mut refusals,
                    name,
                    RefusalReason::RequirementRefused {
                        name: required.clone(),
                    },
                );
                continue;
            }
            // Only now, once the whole manifest was judged.
            if candidate.fields_only {
                candidate.manifest.operations.clear();
                candidate.manifest.subscriptions.clear();
                candidate.manifest.routes.clear();
                candidate.manifest.assets.clear();
                candidate.manifest.slots.clear();
            }
            let index = host.manifests.len();
            let host_ops = self.repo && candidate.index == 1;
            for (op, (input, output)) in candidate.manifest.operations.iter().zip(candidate.schemas)
            {
                host.ops.insert(
                    op.name.clone(),
                    OpEntry {
                        extension: index,
                        mutates: op.mutates,
                        input,
                        output,
                        host: host_ops,
                    },
                );
            }
            if let Some(mounts) = &self.http {
                let mount = mounts.mount_of(&candidate.manifest.name);
                host.served
                    .extend(declared_paths(&candidate.manifest, mounts).into_iter().map(
                        |(item, _, pattern)| Served {
                            extension: index,
                            mount: mount.clone(),
                            pattern,
                            item,
                        },
                    ));
            }
            positions.push(candidate.index);
            host.manifests.push(candidate.manifest);
            host.slots.push(Slot::Ready(candidate.extension));
        }
        let mut contributed: Vec<&Served> = host.served.iter().collect();
        contributed.sort_by_key(|served| positions[served.extension]);
        for served in contributed {
            let Item::Route(route) = served.item else {
                continue;
            };
            let manifest = &host.manifests[served.extension];
            let route = &manifest.routes[route];
            let path = served.pattern.as_str();
            let mut pages = std::mem::take(&mut host.pages).listing(&manifest.name, route, path);
            if let Some(page) = &route.page {
                pages = pages.page(page, path);
            }
            host.pages = pages;
        }
        if let Some(mounts) = &self.http {
            let mut given: Vec<usize> = (0..host.manifests.len()).collect();
            given.sort_by_key(|extension| positions[*extension]);
            for extension in given {
                let manifest = &host.manifests[extension];
                for SlotSpec { slot, op } in &manifest.slots {
                    let fills = host.contributors.by_slot.entry(slot.clone()).or_default();
                    fills.push(Contributor {
                        extension,
                        op: op.clone(),
                        mount: mounts.mount_of(&manifest.name),
                    });
                }
            }
        }
        host.refusals = refusals;
        host
    }
}

/// `base` with `kinds` registered after its own, `None` when there are none
/// to register, or the [`RefusalReason::InvalidKind`] naming the first that
/// cannot be.
fn with_kinds(
    base: &KindRegistry,
    kinds: &[KindSpec],
) -> Result<Option<KindRegistry>, RefusalReason> {
    if kinds.is_empty() {
        return Ok(None);
    }
    let mut registry = base.clone();
    for spec in kinds {
        registry
            .register(*spec)
            .map_err(|error| RefusalReason::InvalidKind {
                kind: spec.name.to_string(),
                error: error.to_string(),
            })?;
    }
    Ok(Some(registry))
}

/// `base` with the kinds `candidates` declare registered after its own, in
/// the order the candidates were given.
fn assemble<'k>(
    base: &'k KindRegistry,
    candidates: &BTreeMap<String, Candidate>,
) -> Cow<'k, KindRegistry> {
    let mut given: Vec<&Candidate> = candidates.values().collect();
    given.sort_by_key(|candidate| candidate.index);
    let kinds: Vec<KindSpec> = given
        .into_iter()
        .flat_map(|candidate| candidate.kinds.iter().copied())
        .collect();
    match with_kinds(base, &kinds) {
        Ok(None) => Cow::Borrowed(base),
        Ok(Some(registry)) => Cow::Owned(registry),
        Err(reason) => {
            // Unreachable: each candidate's kinds were registered over the
            // base and every kind claimed before them, and fewer kinds
            // cannot make a conflict.
            debug_assert!(false, "{reason}");
            Cow::Borrowed(base)
        }
    }
}

/// The first subscription of `manifest` to a kind `kinds` does not hold, as
/// the reason to refuse it.
fn unknown_kind(manifest: &Manifest, kinds: &KindRegistry) -> Option<RefusalReason> {
    manifest.subscriptions.iter().find_map(|subscription| {
        let kind = subscription
            .kinds
            .iter()
            .find(|kind| kinds.kind(kind).is_none())?;
        Some(RefusalReason::UnknownKind {
            event: subscription.event,
            kind: kind.clone(),
        })
    })
}

/// The first field `manifest` contributes that `kinds` cannot take — its
/// kind is not registered, or uses the field itself — as the reason to
/// refuse it.
fn unusable_field(manifest: &Manifest, kinds: &KindRegistry) -> Option<RefusalReason> {
    manifest.fields.iter().find_map(|spec| {
        let (kind, field) = (spec.kind.clone(), spec.field.clone());
        match kinds.kind(&kind) {
            None => Some(RefusalReason::UnknownFieldKind { field, kind }),
            Some(found) if found.own_field(&field) => Some(RefusalReason::FieldConflict {
                kind,
                field,
                owner: FieldOwner::Kind,
            }),
            Some(_) => None,
        }
    })
}

/// Adds the fields `candidates` contribute to `kinds`, in the order the
/// candidates were given, and returns their schemas, taken from the
/// candidates.
fn contribute(
    kinds: &mut Cow<'_, KindRegistry>,
    candidates: &mut BTreeMap<String, Candidate>,
) -> FieldSchemas {
    let mut given: Vec<&mut Candidate> = candidates.values_mut().collect();
    given.sort_by_key(|candidate| candidate.index);
    let mut schemas = FieldSchemas::default();
    for candidate in given {
        let fields = std::mem::take(&mut candidate.fields);
        for (spec, schema) in candidate.manifest.fields.iter().zip(fields) {
            let field = ContributedField {
                extension: intern(&candidate.manifest.name),
                field: intern(&spec.field),
                rel: spec.reference.as_ref().map(|to| intern(&to.rel)),
            };
            if let Err(error) = kinds.to_mut().contribute(&spec.kind, field) {
                // Unreachable: the kind is registered and does not use the
                // field, and no other candidate claimed it.
                debug_assert!(false, "{error}");
                continue;
            }
            schemas
                .0
                .entry(spec.kind.clone())
                .or_default()
                .insert(spec.field.clone(), schema);
        }
    }
    schemas
}

/// A checked manifest's schemas, compiled.
struct Compiled {
    /// Each operation's input and output schema, in the manifest's order.
    schemas: Vec<(Schema, Schema)>,
    /// Each contributed field's, in the manifest's order.
    fields: Vec<Schema>,
}

/// Checks `manifest` on its own: its names, hints and subscriptions, its
/// `api`, and its schemas, which it returns compiled.
fn check(manifest: &Manifest, host_api: &Version) -> Result<Compiled, RefusalReason> {
    manifest.check().map_err(RefusalReason::InvalidManifest)?;
    if !manifest.api.matches(host_api) {
        return Err(RefusalReason::ApiUnsupported {
            required: manifest.api.to_string(),
            host: API_VERSION.to_string(),
        });
    }
    let schemas = manifest
        .operations
        .iter()
        .map(|op| {
            op.compile().map_err(|error| RefusalReason::InvalidSchema {
                op: op.name.clone(),
                error,
            })
        })
        .collect::<Result<_, _>>()?;
    let fields = manifest
        .fields
        .iter()
        .map(|spec| {
            Schema::compile(&spec.schema).map_err(|error| RefusalReason::InvalidFieldSchema {
                kind: spec.kind.clone(),
                field: spec.field.clone(),
                error,
            })
        })
        .collect::<Result<_, _>>()?;
    Ok(Compiled { schemas, fields })
}

/// Decides whether candidate `name`'s requirements are met, recording the
/// verdict (`None` when they are) in `verdicts`. `stack` holds the
/// candidates being resolved, for cycle detection; every member of a cycle
/// is refused with the same chain.
fn resolve(
    name: &str,
    candidates: &BTreeMap<String, Candidate>,
    refused: &BTreeSet<String>,
    verdicts: &mut BTreeMap<String, Option<RefusalReason>>,
    stack: &mut Vec<String>,
) {
    if verdicts.contains_key(name) {
        return;
    }
    if let Some(start) = stack.iter().position(|on| on == name) {
        let mut chain: Vec<String> = stack[start..].to_vec();
        chain.push(name.to_string());
        for member in &stack[start..] {
            verdicts.insert(
                member.clone(),
                Some(RefusalReason::Cycle {
                    chain: chain.clone(),
                }),
            );
        }
        return;
    }
    let Some(candidate) = candidates.get(name) else {
        return;
    };
    stack.push(name.to_string());
    let mut verdict = None;
    for (required, range) in &candidate.manifest.requires {
        if refused.contains(required) {
            verdict = Some(RefusalReason::RequirementRefused {
                name: required.clone(),
            });
            break;
        }
        let Some(found) = candidates.get(required) else {
            verdict = Some(RefusalReason::MissingRequirement {
                name: required.clone(),
                range: range.to_string(),
            });
            break;
        };
        resolve(required, candidates, refused, verdicts, stack);
        if verdicts.get(name).is_some_and(Option::is_some) {
            // A cycle through this candidate was found below it.
            stack.pop();
            return;
        }
        if verdicts.get(required.as_str()).is_some_and(Option::is_some) {
            verdict = Some(RefusalReason::RequirementRefused {
                name: required.clone(),
            });
            break;
        }
        if !range.matches(&found.manifest.version) {
            verdict = Some(RefusalReason::RequirementVersion {
                name: required.clone(),
                range: range.to_string(),
                found: found.manifest.version.to_string(),
            });
            break;
        }
    }
    stack.pop();
    verdicts.insert(name.to_string(), verdict);
}

/// The candidates' names in dependency order, ties broken by name, with
/// the host's own `first` (`kernel`, then `repo` when it is given) first.
/// Every candidate's requirements are candidates and acyclic by now.
fn topological<'c>(candidates: &'c BTreeMap<String, Candidate>, first: &[&'c str]) -> Vec<String> {
    let mut order = Vec::with_capacity(candidates.len());
    let mut placed: BTreeSet<&str> = BTreeSet::new();
    for name in first {
        if candidates.contains_key(*name) {
            order.push((*name).to_string());
            placed.insert(*name);
        }
    }
    while placed.len() < candidates.len() {
        let next = candidates.iter().find(|(name, candidate)| {
            !placed.contains(name.as_str())
                && candidate
                    .manifest
                    .requires
                    .keys()
                    .all(|required| placed.contains(required.as_str()))
        });
        let Some((name, _)) = next else {
            // Unreachable once cycles are refused; stop rather than loop.
            break;
        };
        order.push(name.clone());
        placed.insert(name.as_str());
    }
    order
}
