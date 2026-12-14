//! What an extension declares about itself: its [`Manifest`], the
//! [`OperationSpec`]s it offers, and their [`AdapterHints`].
//!
//! Every type here is `Serialize + Deserialize`: the same JSON is what an
//! executable extension will answer `initialize` with.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use semver::{Version, VersionReq};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::event::{EventName, Subscription};
use crate::schema::{Schema, SchemaError};

/// The version of the host API this host implements, versioned separately
/// from rdm releases. An extension's [`Manifest::api`] must match it.
pub const API_VERSION: &str = "0.1.4";

/// The host API version as a [`Version`].
///
/// # Panics
///
/// Never: [`API_VERSION`] is a valid semantic version.
#[must_use]
pub fn api_version() -> Version {
    Version::parse(API_VERSION).expect("API_VERSION is a valid semantic version")
}

/// What an extension declares about itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    /// The extension's name: lowercase kebab-case (`tasks`, `acme-dag`).
    pub name: String,
    /// The extension's own version.
    pub version: Version,
    /// The host API versions it works with; must match [`API_VERSION`].
    pub api: VersionReq,
    /// Other extensions it needs, by name and version range. It is
    /// registered after them, and refused when one is missing, out of
    /// range or itself refused.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub requires: BTreeMap<String, VersionReq>,
    /// The operations it offers.
    #[serde(default)]
    pub operations: Vec<OperationSpec>,
    /// The write-path events it subscribes to, at most one subscription
    /// per event. It must handle each in
    /// [`Extension::event`](crate::extension::Extension::event).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub subscriptions: Vec<Subscription>,
}

/// One named, schema-described unit of behaviour.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OperationSpec {
    /// `<group>.<verb>`, both lowercase kebab-case (`task.list`).
    pub name: String,
    /// A one-line summary.
    pub summary: String,
    /// The JSON Schema (the supported subset) its input satisfies.
    pub input: Value,
    /// The JSON Schema (the supported subset) its output satisfies.
    pub output: Value,
    /// Whether it may stage writes. A read-only operation that stages a
    /// write fails.
    #[serde(default)]
    pub mutates: bool,
    /// Advisory hints for adapters rendering it.
    #[serde(default)]
    pub hints: AdapterHints,
    /// The output formats the extension renders this operation's output in
    /// itself, through [`Extension::render`](crate::extension::Extension::render).
    /// An adapter asks for these and renders any other format generically.
    ///
    /// Unlike [`hints`](Self::hints), this is a promise the host acts on: it
    /// sends a render request only for a format listed here. An extension
    /// that lists any should require host API `^0.1.1`, the first that
    /// knows it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub renders: Vec<RenderFormat>,
}

/// An output format other than JSON, which an extension may render an
/// operation's output in itself ([`OperationSpec::renders`]).
///
/// # Examples
///
/// ```
/// use rdm_host::RenderFormat;
///
/// assert_eq!(RenderFormat::Markdown.to_string(), "markdown");
/// assert_eq!(
///     serde_json::from_str::<RenderFormat>("\"human\"").unwrap(),
///     RenderFormat::Human
/// );
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RenderFormat {
    /// Text for a person at a terminal.
    Human,
    /// A table.
    Table,
    /// Markdown.
    Markdown,
}

impl fmt::Display for RenderFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            RenderFormat::Human => "human",
            RenderFormat::Table => "table",
            RenderFormat::Markdown => "markdown",
        })
    }
}

/// Advisory hints for an adapter rendering an operation, each naming a
/// top-level property of the input schema. A transport that ignores them
/// still works.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdapterHints {
    /// Properties taken positionally on a command line, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub positional: Vec<String>,
    /// Properties that take their default from an environment variable:
    /// property name to variable name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
    /// The property that is the document body, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
}

/// Why a manifest is invalid.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "problem", rename_all = "kebab-case")]
pub enum ManifestError {
    /// The extension name is not lowercase kebab-case.
    InvalidExtensionName {
        /// The name given.
        name: String,
    },
    /// An operation name is not `<group>.<verb>` in lowercase kebab-case.
    InvalidOperationName {
        /// The name given.
        op: String,
    },
    /// Two operations of the manifest share a name.
    DuplicateOperation {
        /// The repeated name.
        op: String,
    },
    /// An adapter hint names a property the input schema does not declare.
    InvalidHint {
        /// The operation.
        op: String,
        /// The property hinted.
        property: String,
    },
    /// A subscription names no kind.
    EmptySubscription {
        /// The event subscribed to.
        event: EventName,
    },
    /// Two subscriptions name the same event.
    DuplicateSubscription {
        /// The repeated event.
        event: EventName,
    },
}

impl fmt::Display for ManifestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ManifestError::InvalidExtensionName { name } => write!(
                f,
                "extension name `{name}` is not lowercase kebab-case (e.g. `acme-dag`)"
            ),
            ManifestError::InvalidOperationName { op } => write!(
                f,
                "operation name `{op}` is not `<group>.<verb>` in lowercase kebab-case \
                 (e.g. `task.list`)"
            ),
            ManifestError::DuplicateOperation { op } => {
                write!(f, "operation `{op}` is declared more than once")
            }
            ManifestError::InvalidHint { op, property } => write!(
                f,
                "operation `{op}` hints property `{property}`, which its input schema does \
                 not declare under `properties`"
            ),
            ManifestError::EmptySubscription { event } => write!(
                f,
                "its `{event}` subscription names no kind — list the kinds whose documents \
                 it handles"
            ),
            ManifestError::DuplicateSubscription { event } => write!(
                f,
                "it subscribes to `{event}` more than once — merge the subscriptions' kinds \
                 into one"
            ),
        }
    }
}

impl std::error::Error for ManifestError {}

/// Whether `name` is lowercase kebab-case: lowercase ASCII words of
/// letters and digits, starting with a letter, joined by single hyphens.
///
/// # Examples
///
/// ```
/// use rdm_host::manifest::is_kebab_case;
///
/// assert!(is_kebab_case("acme-dag"));
/// assert!(!is_kebab_case("Acme"));
/// assert!(!is_kebab_case("a--b"));
/// assert!(!is_kebab_case("-a"));
/// ```
#[must_use]
pub fn is_kebab_case(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_lowercase())
        && name.split('-').all(|word| {
            !word.is_empty()
                && word
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        })
}

/// Whether `name` is an operation name: `<group>.<verb>`, both
/// [kebab-case](is_kebab_case).
///
/// # Examples
///
/// ```
/// use rdm_host::manifest::is_operation_name;
///
/// assert!(is_operation_name("task.list"));
/// assert!(is_operation_name("graph.topo-sort"));
/// assert!(!is_operation_name("task"));
/// assert!(!is_operation_name("task.list.all"));
/// ```
#[must_use]
pub fn is_operation_name(name: &str) -> bool {
    match name.split_once('.') {
        Some((group, verb)) => is_kebab_case(group) && is_kebab_case(verb),
        None => false,
    }
}

impl Manifest {
    /// Checks the manifest's names, hints and subscriptions: the extension
    /// and every operation are well named, no operation name repeats, every
    /// hinted property is a top-level property of its operation's input
    /// schema, and every subscription names a kind and an event no other
    /// subscription names.
    ///
    /// Schemas are not compiled here; see [`OperationSpec::compile`].
    ///
    /// # Errors
    ///
    /// Returns the first [`ManifestError`] found.
    pub fn check(&self) -> Result<(), ManifestError> {
        if !is_kebab_case(&self.name) {
            return Err(ManifestError::InvalidExtensionName {
                name: self.name.clone(),
            });
        }
        let mut seen = BTreeSet::new();
        for op in &self.operations {
            if !is_operation_name(&op.name) {
                return Err(ManifestError::InvalidOperationName {
                    op: op.name.clone(),
                });
            }
            if !seen.insert(op.name.as_str()) {
                return Err(ManifestError::DuplicateOperation {
                    op: op.name.clone(),
                });
            }
            let properties: BTreeSet<&str> = op
                .input
                .get("properties")
                .and_then(Value::as_object)
                .map(|props| props.keys().map(String::as_str).collect())
                .unwrap_or_default();
            let hinted = op
                .hints
                .positional
                .iter()
                .chain(op.hints.env.keys())
                .chain(op.hints.body.iter());
            for property in hinted {
                if !properties.contains(property.as_str()) {
                    return Err(ManifestError::InvalidHint {
                        op: op.name.clone(),
                        property: property.clone(),
                    });
                }
            }
        }
        let mut events = BTreeSet::new();
        for subscription in &self.subscriptions {
            if subscription.kinds.is_empty() {
                return Err(ManifestError::EmptySubscription {
                    event: subscription.event,
                });
            }
            if !events.insert(subscription.event) {
                return Err(ManifestError::DuplicateSubscription {
                    event: subscription.event,
                });
            }
        }
        Ok(())
    }
}

impl OperationSpec {
    /// Compiles the input and output schemas.
    ///
    /// # Errors
    ///
    /// Returns the [`SchemaError`] of the first schema that does not
    /// compile, input first.
    pub fn compile(&self) -> Result<(Schema, Schema), SchemaError> {
        Ok((
            Schema::compile(&self.input)?,
            Schema::compile(&self.output)?,
        ))
    }
}
