//! What an extension contributes to the server's own pages: the slots of
//! those pages ([`SLOTS`]) its manifest fills, each with one of its
//! operations.
//!
//! An operation that renders a page asks for the fragments of a slot with
//! [`Host::fragments`](crate::host_api::Host::fragments). The host then
//! calls the operation of every extension that fills it with a
//! [`SlotRequest`], and takes its output as a [`SlotAnswer`].
//!
//! An extension's pages of its own are routes, not slots: see
//! [`http`](crate::http) and [`RouteSpec::title`](crate::http::RouteSpec::title).
//! A server puts one in the layout of its other pages with an operation that
//! takes a [`LayoutRequest`](crate::ui::LayoutRequest).

use std::collections::BTreeMap;
use std::fmt;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::error::Error;
use crate::executable::BUSY;
use crate::http::{Pages, pages_schema};
use crate::manifest::{Manifest, ManifestError};

/// The named places in the server's pages an extension may fill:
///
/// - `task.aside`, `phase.aside`: beside a task or a phase;
/// - `roadmap.header`: under a roadmap's title;
/// - `nav`: the extensions' navigation of every page;
/// - `search.result`: in each hit of a search.
pub const SLOTS: [&str; 5] = [
    "task.aside",
    "phase.aside",
    "roadmap.header",
    "nav",
    SEARCH_RESULT,
];

/// One slot an extension fills ([`Manifest::slots`]), and the operation that
/// answers with what goes there.
///
/// # Examples
///
/// ```
/// use rdm_host::SlotSpec;
/// use serde_json::json;
///
/// let slot: SlotSpec =
///     serde_json::from_value(json!({ "slot": "task.aside", "op": "acme.task-aside" })).unwrap();
/// assert_eq!(slot, SlotSpec::new("task.aside", "acme.task-aside"));
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlotSpec {
    /// The slot, one of [`SLOTS`].
    pub slot: String,
    /// The operation, one of the same manifest's: read-only, and not a local
    /// one.
    pub op: String,
}

impl SlotSpec {
    /// Slot `slot`, filled by operation `op`.
    #[must_use]
    pub fn new(slot: impl Into<String>, op: impl Into<String>) -> SlotSpec {
        SlotSpec {
            slot: slot.into(),
            op: op.into(),
        }
    }

    /// Why `manifest` may not declare it, if it may not, leaving its other
    /// slots aside.
    fn problem(&self, manifest: &Manifest) -> Option<String> {
        if !SLOTS.contains(&self.slot.as_str()) {
            return Some(format!(
                "there is no such slot — the slots are {}",
                SLOTS.map(|slot| format!("`{slot}`")).join(", ")
            ));
        }
        let Some(op) = manifest.operations.iter().find(|op| op.name == self.op) else {
            return Some(format!(
                "its operation `{}` is not one this manifest declares",
                self.op
            ));
        };
        if op.hints.local {
            return Some(format!(
                "its operation `{}` is local: it acts on the machine it runs on, so it is not \
                 run for a page",
                self.op
            ));
        }
        op.mutates.then(|| {
            format!(
                "its operation `{}` mutates, and showing a page only reads",
                self.op
            )
        })
    }
}

/// Checks the slots `manifest` fills: each on its own, then that none is
/// filled twice.
pub(crate) fn check(manifest: &Manifest) -> Result<(), ManifestError> {
    for (index, spec) in manifest.slots.iter().enumerate() {
        let twice = manifest.slots[..index]
            .iter()
            .any(|other| other.slot == spec.slot);
        let why = spec.problem(manifest).or_else(|| {
            twice.then(|| {
                "it is filled twice — an extension fills a slot once, with one operation"
                    .to_string()
            })
        });
        if let Some(why) = why {
            return Err(ManifestError::InvalidSlot {
                slot: spec.slot.clone(),
                why,
            });
        }
    }
    Ok(())
}

/// The slot whose fragments are asked for all of a page's documents at once.
const SEARCH_RESULT: &str = "search.result";

/// How long one fragment may take, the start of an executable that does not
/// run yet included. A host is built with another deadline by
/// [`ExtensionHostBuilder::fragment_deadline`](crate::registry::ExtensionHostBuilder::fragment_deadline).
pub const DEFAULT_FRAGMENT_DEADLINE: Duration = Duration::from_secs(3);

/// How long all the fragments of one top-level call may take together. A
/// host is built with another by
/// [`ExtensionHostBuilder::fragment_budget`](crate::registry::ExtensionHostBuilder::fragment_budget).
pub const DEFAULT_FRAGMENT_BUDGET: Duration = Duration::from_secs(6);

/// What a page asks [`Host::fragments`](crate::host_api::Host::fragments):
/// which slot, and what the page shows there.
///
/// # Examples
///
/// ```
/// use rdm_host::ui::SlotQuery;
///
/// let query = SlotQuery {
///     project: Some("rdm".to_string()),
///     doc: Some("task/fix".to_string()),
///     ..SlotQuery::new("task.aside")
/// };
/// assert_eq!(query.at, None);
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlotQuery {
    /// The slot, one of [`SLOTS`].
    pub slot: String,
    /// The project of the page, when it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// The document the page shows, `<kind>/<id>`, when it is one's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc: Option<String>,
    /// The documents a search found, each `<kind>/<id>`, for
    /// `search.result`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub docs: Vec<String>,
    /// The revision the document is shown at, when it is not as it is now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
}

impl SlotQuery {
    /// Slot `slot`, of a page of no project.
    #[must_use]
    pub fn new(slot: impl Into<String>) -> SlotQuery {
        SlotQuery {
            slot: slot.into(),
            ..SlotQuery::default()
        }
    }

    /// Whether the page has nothing the slot could be filled for: a search
    /// that found nothing.
    pub(crate) fn is_moot(&self) -> bool {
        self.slot == SEARCH_RESULT && self.docs.is_empty()
    }
}

/// The input of an operation that fills a slot: what the page shows there,
/// and what the fragment's links are made from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlotRequest {
    /// The page's query.
    #[serde(flatten)]
    pub query: SlotQuery,
    /// Where the extension's own routes and assets are mounted; empty at the
    /// root.
    pub mount: String,
    /// The canonical pages to link documents to.
    pub pages: Pages,
}

/// The output of an operation that fills a slot. One with nothing to show
/// answers `{}`.
///
/// The HTML goes into the page as it is: nothing sanitises it, so whoever
/// writes it escapes what they did not write themselves.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SlotAnswer {
    /// The fragment, for every slot but `search.result`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub html: Option<String>,
    /// For `search.result`, the fragment of each document that has one, by
    /// its label in [`SlotQuery::docs`].
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub docs: BTreeMap<String, String>,
}

/// What one extension put in a slot, or why it did not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fragment {
    /// The extension.
    pub extension: String,
    /// What came of asking it.
    #[serde(flatten)]
    pub content: FragmentContent,
}

/// What came of asking an extension to fill a slot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FragmentContent {
    /// Its HTML, not blank.
    Html(String),
    /// For `search.result`, the HTML of each document that has any, by
    /// label; at least one.
    Docs(BTreeMap<String, String>),
    /// It failed.
    Failed(FragmentFailure),
}

/// Why an extension did not fill a slot it declares.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FragmentFailure {
    /// What went wrong, for the page.
    pub kind: FailureKind,
    /// What went wrong, for the operator: it may name files.
    pub message: String,
}

/// The ways an extension fails to fill a slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FailureKind {
    /// It did not answer by the fragment's deadline and was stopped.
    Deadline,
    /// It, or an extension it needs, was busy with other requests for as
    /// long as the fragment could wait.
    Busy,
    /// It crashed or broke the protocol.
    Crashed,
    /// It crashed or was stopped earlier in this request.
    Unavailable,
    /// It answered with an error, or with something that fills no slot.
    Failed,
    /// It was not asked: the page's other fragments had used up the time.
    TimeSpent,
}

/// A slot an extension did not fill, for the operator
/// ([`CallOutcome::fragment_failures`](crate::dispatch::CallOutcome::fragment_failures)).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FailedFragment {
    /// The extension.
    pub extension: String,
    /// The slot.
    pub slot: String,
    /// Why.
    pub failure: FragmentFailure,
}

impl fmt::Display for FailedFragment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "extension `{}` did not fill slot `{}`: {}",
            self.extension, self.slot, self.failure.message
        )
    }
}

impl FragmentFailure {
    pub(crate) fn new(kind: FailureKind, message: impl Into<String>) -> FragmentFailure {
        FragmentFailure {
            kind,
            message: message.into(),
        }
    }
}

impl From<&Error> for FragmentFailure {
    fn from(err: &Error) -> FragmentFailure {
        let kind = match err {
            Error::DeadlineExceeded { .. } => FailureKind::Deadline,
            Error::ExtensionCrashed { .. } => FailureKind::Crashed,
            Error::ExtensionUnavailable { .. } => FailureKind::Unavailable,
            Error::Extension { error, .. } if error.code == BUSY => FailureKind::Busy,
            _ => FailureKind::Failed,
        };
        FragmentFailure::new(kind, err.to_string())
    }
}

/// What `output`, the answer of operation `op` to `query`, puts in the slot;
/// `None` when it is nothing.
pub(crate) fn content(query: &SlotQuery, op: &str, output: Value) -> Option<FragmentContent> {
    let invalid = |why: String| {
        let message = format!("operation `{op}` answered with nothing the slot can hold: {why}");
        Some(FragmentContent::Failed(FragmentFailure::new(
            FailureKind::Failed,
            message,
        )))
    };
    let SlotAnswer { html, docs } = match serde_json::from_value(output) {
        Ok(answer) => answer,
        Err(err) => return invalid(err.to_string()),
    };
    if query.slot != SEARCH_RESULT {
        if !docs.is_empty() {
            return invalid(format!("only slot `{SEARCH_RESULT}` is filled by `docs`"));
        }
        return html
            .filter(|html| !html.trim().is_empty())
            .map(FragmentContent::Html);
    }
    if html.is_some() {
        return invalid("a search's hits are filled by `docs`, not `html`".to_string());
    }
    if let Some(label) = docs.keys().find(|label| !query.docs.contains(label)) {
        return invalid(format!("`{label}` is no document it was sent"));
    }
    let shown: BTreeMap<String, String> = docs
        .into_iter()
        .filter(|(_, html)| !html.trim().is_empty())
        .collect();
    (!shown.is_empty()).then_some(FragmentContent::Docs(shown))
}

/// The JSON Schema of a [`SlotRequest`]: the input schema of an operation
/// that fills a slot. An extension may declare a tighter one.
#[must_use]
pub fn slot_request_schema() -> Value {
    json!({
        "type": "object",
        "description": "What a page shows where the extension fills a slot.",
        "properties": {
            "slot": { "type": "string", "enum": SLOTS },
            "project": { "type": ["string", "null"] },
            "doc": { "type": ["string", "null"], "description": "`<kind>/<id>`" },
            "docs": { "type": "array", "items": { "type": "string" } },
            "at": { "type": ["string", "null"], "description": "A revision" },
            "mount": { "type": "string" },
            "pages": pages_schema(),
        },
        "required": ["slot", "mount", "pages"],
    })
}

/// The JSON Schema of a [`SlotAnswer`]: the output schema of an operation
/// that fills a slot. The host checks the answer itself as well, whatever
/// schema the operation declares.
#[must_use]
pub fn slot_answer_schema() -> Value {
    json!({
        "type": "object",
        "description": "The HTML to show in the slot, which nothing sanitises.",
        "properties": {
            "html": { "type": ["string", "null"] },
            "docs": { "type": "object", "additionalProperties": { "type": "string" } },
        },
        "additionalProperties": false,
    })
}

/// A page of an extension's own to put in the layout of the server's pages:
/// the input of the operation a server is told to do that with.
///
/// # Examples
///
/// ```
/// use rdm_host::Pages;
/// use rdm_host::ui::LayoutRequest;
///
/// let page = LayoutRequest {
///     title: "Board".to_string(),
///     extension: "acme".to_string(),
///     content: "<h1>Board</h1>".to_string(),
///     path: "/x/acme/board".to_string(),
///     project: None,
///     pages: Pages::fallback("/projects/{project}/docs/{kind}/{id}"),
/// };
/// assert_eq!(serde_json::to_value(&page).unwrap()["title"], "Board");
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayoutRequest {
    /// The page's title ([`RouteSpec::title`](crate::http::RouteSpec::title)).
    pub title: String,
    /// The extension whose page it is.
    pub extension: String,
    /// The page's HTML, which goes into the layout as it is.
    pub content: String,
    /// The path the client asked for.
    pub path: String,
    /// The project of the page, when its path or its query names one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// The canonical pages, and the pages for the navigation.
    pub pages: Pages,
}

/// The answer to a [`LayoutRequest`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayoutAnswer {
    /// The whole HTML document.
    pub html: String,
}

/// The JSON Schema of a [`LayoutRequest`].
#[must_use]
pub fn layout_request_schema() -> Value {
    json!({
        "type": "object",
        "description": "An extension's page to put in the layout.",
        "properties": {
            "title": { "type": "string" },
            "extension": { "type": "string" },
            "content": { "type": "string", "description": "HTML, which nothing sanitises" },
            "path": { "type": "string" },
            "project": { "type": ["string", "null"] },
            "pages": pages_schema(),
        },
        "required": ["title", "extension", "content", "path", "pages"],
    })
}

/// The JSON Schema of a [`LayoutAnswer`].
#[must_use]
pub fn layout_answer_schema() -> Value {
    json!({
        "type": "object",
        "description": "The whole HTML document.",
        "properties": { "html": { "type": "string" } },
        "required": ["html"],
    })
}

/// The extensions that fill each slot, and how long they may take: what a
/// host keeps to answer [`Host::fragments`](crate::host_api::Host::fragments).
pub(crate) struct Contributors {
    /// By slot, in the order the extensions were given; no entry when none
    /// fills it.
    pub(crate) by_slot: BTreeMap<String, Vec<Contributor>>,
    /// How long one fragment may take.
    pub(crate) deadline: Duration,
    /// How long all of one top-level call may take.
    pub(crate) budget: Duration,
}

/// One extension that fills a slot.
pub(crate) struct Contributor {
    /// Its position among the host's extensions.
    pub(crate) extension: usize,
    /// The operation that fills it.
    pub(crate) op: String,
    /// Where the extension is mounted.
    pub(crate) mount: String,
}
