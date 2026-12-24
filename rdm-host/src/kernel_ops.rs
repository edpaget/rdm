//! The built-in `kernel` extension: the kernel's own queries as
//! operations, so adapters have one thing to render: documents and one
//! document's history, links and tags.
//!
//! It is written only against [`Host`], like any other extension, which
//! shows the host API is enough for them.

use std::collections::BTreeMap;

use rdm_kernel::Doc;
use rdm_kernel::edge::{Edge, EdgeFilter};
use rdm_kernel::kind::DocRef;
use rdm_kernel::query::{DocQuery, FieldPredicate};
use semver::{Version, VersionReq};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::doc_history;
use crate::extension::{ErrorClass, Extension, ExtensionError};
use crate::host_api::{EdgeQuery, Host};
use crate::manifest::{AdapterHints, Manifest, OperationSpec};
use crate::protocol::wire::locator_json;

/// The built-in `kernel` extension, always registered first: `doc.list`,
/// `doc.get`, `doc.history`, `edge.list` and `doc.tags`, all read-only.
#[derive(Debug, Default)]
pub struct KernelExtension;

impl KernelExtension {
    /// The extension's name.
    pub const NAME: &'static str = "kernel";

    /// The extension.
    #[must_use]
    pub fn new() -> KernelExtension {
        KernelExtension
    }
}

/// The schema of one document object.
fn doc_schema() -> Value {
    json!({
        "type": "object",
        "required": ["kind", "id", "path", "tags", "entries", "body"],
        "properties": {
            "kind": { "type": "string" },
            "id": { "type": "string" },
            "path": { "type": "string" },
            "tags": { "type": "array", "items": { "type": "string" } },
            "entries": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["key", "text", "value"],
                    "properties": {
                        "key": { "type": "string" },
                        "text": { "type": "string" },
                        "value": { "type": ["string", "null"] }
                    }
                }
            },
            "body": { "type": "string" },
            "contributed": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["extension", "field", "value"],
                    "properties": {
                        "extension": { "type": "string" },
                        "field": { "type": "string" },
                        "problems": { "type": "array" }
                    }
                }
            }
        }
    })
}

/// The schema of a page of a document's history, or null.
fn history_schema() -> Value {
    json!({
        "type": ["object", "null"],
        "required": ["kind", "id", "path", "uncommitted", "revisions", "next"],
        "properties": {
            "kind": { "type": "string" },
            "id": { "type": "string" },
            "path": { "type": ["string", "null"], "description": "Where the document is now." },
            "uncommitted": { "type": "boolean" },
            "revisions": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["sha", "committed_at", "summary", "path", "diff"],
                    "properties": {
                        "sha": { "type": "string" },
                        "committed_at": { "type": "string" },
                        "summary": { "type": "string" },
                        "path": {
                            "type": ["string", "null"],
                            "description": "Where the commit left it; null when it removed it."
                        },
                        "moved_from": { "type": "string" },
                        "problem": {
                            "type": "string",
                            "description": "Why the document cannot be read at the commit."
                        },
                        "diff": {
                            "type": "string",
                            "description": "The unified diff against the next older revision."
                        }
                    }
                }
            },
            "next": {
                "type": ["string", "null"],
                "description": "The `before` of the next page, when there are older revisions."
            }
        }
    })
}

fn strings() -> Value {
    json!({ "type": "array", "items": { "type": "string" } })
}

fn project_hints() -> AdapterHints {
    AdapterHints {
        env: BTreeMap::from([("project".to_string(), "RDM_PROJECT".to_string())]),
        ..AdapterHints::default()
    }
}

fn operations() -> Vec<OperationSpec> {
    vec![
        OperationSpec {
            name: "doc.list".to_string(),
            summary: "List a project's documents, filtered by kind, tags and field values"
                .to_string(),
            input: json!({
                "type": "object",
                "required": ["project"],
                "additionalProperties": false,
                "properties": {
                    "project": { "type": "string", "minLength": 1 },
                    "kinds": strings(),
                    "tags": strings(),
                    "where": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "required": ["field", "equals"],
                            "additionalProperties": false,
                            "properties": {
                                "field": { "type": "string" },
                                "equals": { "type": "string" }
                            }
                        }
                    }
                }
            }),
            output: json!({ "type": "array", "items": doc_schema() }),
            mutates: false,
            hints: project_hints(),
            renders: Vec::new(),
            view: false,
        },
        OperationSpec {
            name: "doc.get".to_string(),
            summary: "Show one document, as it is now or at a revision".to_string(),
            input: json!({
                "type": "object",
                "required": ["project", "kind", "id"],
                "additionalProperties": false,
                "properties": {
                    "project": { "type": "string", "minLength": 1 },
                    "kind": { "type": "string" },
                    "id": { "type": "string" },
                    "at": { "type": "string" }
                }
            }),
            output: json!({
                "type": ["object", "null"],
                "required": ["kind", "id", "path", "tags", "entries", "body"]
            }),
            mutates: false,
            hints: AdapterHints {
                positional: vec!["kind".to_string(), "id".to_string()],
                ..project_hints()
            },
            renders: Vec::new(),
            view: false,
        },
        OperationSpec {
            name: "doc.history".to_string(),
            summary: "List the commits that changed a document, newest first, each with its diff"
                .to_string(),
            input: json!({
                "type": "object",
                "required": ["project", "kind", "id"],
                "additionalProperties": false,
                "properties": {
                    "project": { "type": "string", "minLength": 1 },
                    "kind": { "type": "string" },
                    "id": { "type": "string" },
                    "before": {
                        "type": "string",
                        "description": "A commit of the history: list those older than it, \
                                        as `next` of the page before says."
                    }
                }
            }),
            output: history_schema(),
            mutates: false,
            hints: AdapterHints {
                positional: vec!["kind".to_string(), "id".to_string()],
                ..project_hints()
            },
            renders: Vec::new(),
            view: false,
        },
        OperationSpec {
            name: "edge.list".to_string(),
            summary: "List a project's links, filtered by kind, relation, field and endpoint"
                .to_string(),
            input: json!({
                "type": "object",
                "required": ["project"],
                "additionalProperties": false,
                "properties": {
                    "project": { "type": "string", "minLength": 1 },
                    "source_kind": { "type": "string" },
                    "target_kind": { "type": "string" },
                    "rel": { "type": "string" },
                    "field": { "type": "string" },
                    "from": { "type": "string", "description": "A document, `<kind>/<id>`." },
                    "to": { "type": "string", "description": "A document, `<kind>/<id>`." }
                }
            }),
            output: json!({
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["source", "target", "rel", "locator"],
                    "properties": {
                        "source": { "type": "string" },
                        "target": { "type": "string" },
                        "rel": { "type": "string" },
                        "locator": { "type": "object" }
                    }
                }
            }),
            mutates: false,
            hints: project_hints(),
            renders: Vec::new(),
            view: false,
        },
        OperationSpec {
            name: "doc.tags".to_string(),
            summary: "List the tags in use with how many documents carry each".to_string(),
            input: json!({
                "type": "object",
                "required": ["project"],
                "additionalProperties": false,
                "properties": {
                    "project": { "type": "string", "minLength": 1 },
                    "kinds": strings()
                }
            }),
            output: json!({
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["tag", "count", "kinds"],
                    "properties": {
                        "tag": { "type": "string" },
                        "count": { "type": "integer", "minimum": 0 },
                        "kinds": { "type": "object" }
                    }
                }
            }),
            mutates: false,
            hints: project_hints(),
            renders: Vec::new(),
            view: false,
        },
    ]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListInput {
    project: String,
    #[serde(default)]
    kinds: Vec<String>,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default, rename = "where")]
    fields: Vec<FieldPredicate>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GetInput {
    project: String,
    kind: String,
    id: String,
    at: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HistoryInput {
    project: String,
    kind: String,
    id: String,
    before: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EdgesInput {
    project: String,
    source_kind: Option<String>,
    target_kind: Option<String>,
    rel: Option<String>,
    field: Option<String>,
    from: Option<String>,
    to: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TagsInput {
    project: String,
    #[serde(default)]
    kinds: Vec<String>,
}

fn invalid_input(message: impl Into<String>) -> ExtensionError {
    ExtensionError::new("kernel.invalid-input", message, ErrorClass::InvalidInput)
}

fn input<T: for<'de> Deserialize<'de>>(input: Value) -> Result<T, ExtensionError> {
    serde_json::from_value(input).map_err(|err| invalid_input(err.to_string()))
}

fn output(value: impl serde::Serialize) -> Result<Value, ExtensionError> {
    serde_json::to_value(value).map_err(|err| {
        ExtensionError::new("kernel.serialize", err.to_string(), ErrorClass::Internal)
    })
}

/// A document as `doc.list` and `doc.get` return it. Each entry carries
/// its source `text` and its `value`: the field's value when it is a
/// single YAML scalar, decoded by [`rdm_kernel::query::scalar`] — aliases
/// followed, quoting and block styles removed — else null. Under
/// `contributed`, when there are any, are the fields extensions add to the
/// kind that `content` has.
pub(crate) fn doc_json(
    host: &dyn Host,
    doc: &DocRef,
    path: &str,
    content: &Doc,
) -> Result<Value, ExtensionError> {
    let tags = rdm_kernel::tags::read(content)?.unwrap_or_default();
    let entries = content
        .entries()
        .iter()
        .map(|entry| {
            let value = rdm_kernel::query::scalar(content, entry.key())?;
            Ok(json!({ "key": entry.key(), "text": entry.text(), "value": value }))
        })
        .collect::<Result<Vec<Value>, ExtensionError>>()?;
    let mut shown = json!({
        "kind": doc.kind(),
        "id": doc.id(),
        "path": path,
        "tags": tags,
        "entries": entries,
        "body": content.body(),
    });
    let contributed = host.contributed(doc.kind(), content)?;
    if !contributed.is_empty() {
        shown["contributed"] = output(contributed)?;
    }
    Ok(shown)
}

/// `<kind>/<id>` as a reference to a registered document.
fn doc_ref(host: &dyn Host, label: &str) -> Result<DocRef, ExtensionError> {
    label
        .split_once('/')
        .and_then(|(kind, id)| host.kinds().doc_ref(kind, id))
        .ok_or_else(|| {
            invalid_input(format!(
                "`{label}` is not a document reference `<kind>/<id>` of a registered kind"
            ))
        })
}

fn edge_json(edge: &Edge) -> Value {
    json!({
        "source": edge.source.label(),
        "target": edge.target.to_string(),
        "rel": edge.rel,
        "locator": locator_json(&edge.locator),
    })
}

/// The path document `doc` is at, now or at revision `at`, found through
/// the store port.
fn path_of(host: &dyn Host, project: &str, doc: &DocRef, at: Option<&str>) -> Option<String> {
    let kinds = host.kinds();
    let kind = kinds.kind(doc.kind())?;
    let bindings = kinds.id_bindings(doc)?;
    let mut pairs: Vec<(&str, &str)> = vec![("project", project)];
    pairs.extend(bindings.iter().map(|(var, value)| (*var, value.as_str())));
    kind.layouts()
        .iter()
        .filter_map(|layout| kinds.path(kind.name(), layout.name, &pairs))
        .find(|path| match at {
            None => host.path_exists(path),
            Some(rev) => host.read_path_at(path, rev).is_ok(),
        })
        .map(|path| path.as_str().to_string())
}

impl Extension for KernelExtension {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        let internal =
            |err: String| ExtensionError::new("kernel.manifest", err, ErrorClass::Internal);
        Ok(Manifest {
            name: KernelExtension::NAME.to_string(),
            version: Version::parse(env!("CARGO_PKG_VERSION"))
                .map_err(|err| internal(err.to_string()))?,
            api: VersionReq::parse("^0.1").map_err(|err| internal(err.to_string()))?,
            requires: BTreeMap::new(),
            operations: operations(),
            subscriptions: Vec::new(),
            routes: Vec::new(),
            assets: Vec::new(),
            slots: Vec::new(),
            fields: Vec::new(),
        })
    }

    fn call(&mut self, op: &str, raw: Value, host: &mut dyn Host) -> Result<Value, ExtensionError> {
        match op {
            "doc.list" => {
                let ListInput {
                    project,
                    kinds,
                    tags,
                    fields,
                } = input(raw)?;
                let query = DocQuery {
                    project,
                    kinds,
                    tags,
                    fields,
                };
                let listed = host.list(&query)?;
                let docs = listed
                    .iter()
                    .map(|listed| {
                        doc_json(host, &listed.doc, listed.path.as_str(), &listed.content)
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(Value::Array(docs))
            }
            "doc.get" => {
                let GetInput {
                    project,
                    kind,
                    id,
                    at,
                } = input(raw)?;
                let doc = doc_ref(host, &format!("{kind}/{id}"))?;
                let Some(content) = host.get(&project, &doc, at.as_deref())? else {
                    return Ok(Value::Null);
                };
                let path = path_of(host, &project, &doc, at.as_deref()).unwrap_or_default();
                doc_json(host, &doc, &path, &content)
            }
            "doc.history" => {
                let HistoryInput {
                    project,
                    kind,
                    id,
                    before,
                } = input(raw)?;
                let doc = doc_ref(host, &format!("{kind}/{id}"))?;
                let page = doc_history::read(host, &project, &doc, before.as_deref())?;
                Ok(page.unwrap_or(Value::Null))
            }
            "edge.list" => {
                let EdgesInput {
                    project,
                    source_kind,
                    target_kind,
                    rel,
                    field,
                    from,
                    to,
                } = input(raw)?;
                let mut filter = EdgeFilter::new();
                if let Some(kind) = source_kind {
                    filter = filter.source_kind(kind);
                }
                if let Some(kind) = target_kind {
                    filter = filter.target_kind(kind);
                }
                if let Some(rel) = rel {
                    filter = filter.rel(rel);
                }
                if let Some(field) = field {
                    filter = filter.field(field);
                }
                let query = EdgeQuery {
                    filter,
                    from: from.map(|label| doc_ref(host, &label)).transpose()?,
                    to: to.map(|label| doc_ref(host, &label)).transpose()?,
                };
                let edges = host.edges(&project, &query)?;
                Ok(Value::Array(edges.iter().map(edge_json).collect()))
            }
            "doc.tags" => {
                let TagsInput { project, kinds } = input(raw)?;
                let used = host.tag_counts(&project, &kinds)?;
                output(
                    used.iter()
                        .map(|tag| {
                            let by_kind: serde_json::Map<String, Value> = tag
                                .by_kind
                                .iter()
                                .map(|(kind, count)| ((*kind).to_string(), json!(count)))
                                .collect();
                            json!({ "tag": tag.tag, "count": tag.count, "kinds": by_kind })
                        })
                        .collect::<Vec<_>>(),
                )
            }
            other => Err(ExtensionError::new(
                "kernel.unknown-operation",
                format!("the kernel extension has no operation `{other}`"),
                ErrorClass::NotFound,
            )),
        }
    }
}
