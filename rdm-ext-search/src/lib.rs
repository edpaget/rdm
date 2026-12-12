#![warn(missing_docs)]
//! rdm-ext-search: rdm's built-in `search` extension.
//!
//! It offers the commands that find and survey plan items as host
//! operations — `search.query` (`rdm search`), `backlog.report` (`rdm
//! backlog report`) and `tag.list` (`rdm tag list`) — by wrapping the same
//! `rdm_core` functions the commands call. Each operation runs them over a
//! [`HostStore`], so every read goes through the host, and returns the
//! value the command prints with `--format json`.
//!
//! The crate depends on `rdm-host`, `rdm-core` and the shared `rdm-extkit`,
//! and on no other extension crate. The `rdm` binary compiles it in behind
//! its default `ext-search` cargo feature.

use rdm_core::json;
use rdm_core::ops::backlog::{DEFAULT_STALE_THRESHOLD_DAYS, ReportOptions};
use rdm_core::search::{ItemKind, ItemStatus, SearchFilter};
use rdm_extkit::Kit;
use rdm_extkit::schema::{array_of, enum_of, object, object_with, project, string};
use rdm_host::{Extension, ExtensionError, Host, HostStore, Manifest, OperationSpec};
use serde::Deserialize;
use serde_json::{Value, json};

/// The built-in `search` extension.
#[derive(Debug, Default)]
pub struct SearchExtension;

impl SearchExtension {
    /// The extension's name.
    pub const NAME: &'static str = "search";

    /// The extension.
    #[must_use]
    pub fn new() -> SearchExtension {
        SearchExtension
    }
}

const KIT: Kit = Kit::new(SearchExtension::NAME);

/// The item kinds `search.query` can be restricted to.
const KINDS: &[&str] = &["roadmap", "phase", "task", "review"];

/// `rdm search`'s defaults.
const DEFAULT_LIMIT: u64 = 20;
const DEFAULT_MIN_SCORE_RATIO: f64 = 0.25;

fn operations() -> Vec<OperationSpec> {
    vec![
        OperationSpec {
            name: "search.query".to_string(),
            summary: "Fuzzy-search roadmaps, phases, tasks and reviews by title and body"
                .to_string(),
            input: object(
                &["query"],
                json!({
                    "query": string(),
                    "type": array_of(enum_of(KINDS)),
                    "status": string(),
                    "project": project(),
                    "tag": array_of(string()),
                    "limit": { "type": "integer", "minimum": 0, "default": DEFAULT_LIMIT },
                    "min_score_ratio": {
                        "type": "number",
                        "minimum": 0,
                        "maximum": 1,
                        "default": DEFAULT_MIN_SCORE_RATIO
                    }
                }),
            ),
            output: array_of(object_with(&["kind", "title"])),
            mutates: false,
            // `rdm search` takes `--project` as a plain filter: no default.
            hints: rdm_host::AdapterHints {
                positional: vec!["query".to_string()],
                ..rdm_host::AdapterHints::default()
            },
            renders: Vec::new(),
        },
        OperationSpec {
            name: "backlog.report".to_string(),
            summary: "Report stale tasks, duplicate and tag clusters, and archivable roadmaps"
                .to_string(),
            input: object(
                &["project"],
                json!({
                    "project": project(),
                    "older_than": {
                        "type": "integer",
                        "minimum": 0,
                        "default": DEFAULT_STALE_THRESHOLD_DAYS
                    },
                    "tag": string()
                }),
            ),
            output: object_with(&[
                "stale_tasks",
                "duplicate_clusters",
                "tag_clusters",
                "archivable_roadmaps",
            ]),
            mutates: false,
            hints: rdm_extkit::hints(&[], None),
            renders: Vec::new(),
        },
        OperationSpec {
            name: "tag.list".to_string(),
            summary: "List the tags in use, most-used first, with roadmap and task counts"
                .to_string(),
            input: object(&["project"], json!({ "project": project() })),
            output: array_of(object_with(&["tag", "count", "roadmaps", "tasks"])),
            mutates: false,
            hints: rdm_extkit::hints(&[], None),
            renders: Vec::new(),
        },
    ]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct QueryInput {
    query: String,
    #[serde(rename = "type", default)]
    kinds: Vec<String>,
    status: Option<String>,
    project: Option<String>,
    #[serde(default)]
    tag: Vec<String>,
    limit: Option<u64>,
    min_score_ratio: Option<f64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BacklogInput {
    project: String,
    older_than: Option<u32>,
    tag: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TagInput {
    project: String,
}

impl Extension for SearchExtension {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        KIT.manifest(env!("CARGO_PKG_VERSION"), operations())
    }

    fn call(&mut self, op: &str, raw: Value, host: &mut dyn Host) -> Result<Value, ExtensionError> {
        let store = HostStore::new(host);
        match op {
            "search.query" => {
                let QueryInput {
                    query,
                    kinds,
                    status,
                    project,
                    tag,
                    limit,
                    min_score_ratio,
                } = KIT.input(raw)?;
                let kinds = kinds
                    .into_iter()
                    .map(|kind| KIT.parse::<ItemKind>(Some(kind)).map(Option::unwrap))
                    .collect::<Result<Vec<_>, _>>()?;
                let status = status
                    .as_deref()
                    .map(|s| ItemStatus::parse_for_kinds(s, &kinds))
                    .transpose()
                    .map_err(|err| KIT.invalid_input(err.to_string()))?;
                let filter = SearchFilter {
                    kinds,
                    project,
                    status,
                    tags: Some(tag),
                    min_score_ratio: Some(min_score_ratio.unwrap_or(DEFAULT_MIN_SCORE_RATIO)),
                };
                let results =
                    rdm_core::search::search(&store, &query, &filter).map_err(|e| KIT.core(e))?;
                let limit = usize::try_from(limit.unwrap_or(DEFAULT_LIMIT)).unwrap_or(usize::MAX);
                KIT.output(
                    results
                        .iter()
                        .take(limit)
                        .map(json::search_result_to_json)
                        .collect::<Vec<_>>(),
                )
            }
            "backlog.report" => {
                let BacklogInput {
                    project,
                    older_than,
                    tag,
                } = KIT.input(raw)?;
                let opts = ReportOptions {
                    older_than_days: older_than.map_or(DEFAULT_STALE_THRESHOLD_DAYS, i64::from),
                    tag,
                };
                let report = rdm_core::ops::backlog::report(&store, &project, &opts)
                    .map_err(|e| KIT.core(e))?;
                KIT.output(report)
            }
            "tag.list" => {
                let TagInput { project } = KIT.input(raw)?;
                let tags =
                    rdm_core::ops::tag::tag_list(&store, &project).map_err(|e| KIT.core(e))?;
                KIT.output(tags)
            }
            other => Err(KIT.unknown_operation(other)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_manifest_registers() {
        let kinds = rdm_core::builtin_kinds::builtin();
        let host = rdm_host::ExtensionHost::builder(kinds)
            .extension(Box::new(SearchExtension::new()))
            .build();
        assert!(host.refusals().is_empty(), "{:?}", host.refusals());
        for op in ["search.query", "backlog.report", "tag.list"] {
            assert_eq!(host.operation(op).map(|(ext, _)| ext), Some("search"));
        }
    }
}
