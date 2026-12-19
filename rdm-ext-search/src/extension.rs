//! The `search` extension: its manifest, operation specs and dispatch over
//! the crate's own search and backlog functions and core's tag list.

use rdm_core::item_ref::ItemKind;
use rdm_extkit::Kit;
use rdm_extkit::schema::{array_of, described, enum_of, object, object_with, project, string};
use rdm_host::{
    AdapterHints, CommandHint, Extension, ExtensionError, FlagHint, Host, HostStore, Manifest,
    OperationSpec, View, ViewRequest,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::backlog::{DEFAULT_STALE_THRESHOLD_DAYS, ReportOptions};
use crate::json;
use crate::search::{ItemStatus, SearchFilter};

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

/// `name`'s spec, a command described in the shared rendering vocabulary
/// ([`SearchExtension::view`]).
fn spec(
    name: &str,
    summary: &str,
    input: Value,
    output: Value,
    hints: AdapterHints,
) -> OperationSpec {
    OperationSpec {
        name: name.to_string(),
        summary: summary.to_string(),
        input,
        output,
        mutates: false,
        view: hints.command.is_some(),
        hints,
        renders: Vec::new(),
    }
}

/// The hints of a search command: its `project` resolved as every command
/// resolves one, and `command` placing it.
fn command(command: CommandHint) -> AdapterHints {
    AdapterHints::default().project("project").command(command)
}

fn operations() -> Vec<OperationSpec> {
    vec![
        spec(
            "search.query",
            "Fuzzy-search roadmaps, phases, tasks and reviews by title and body",
            object(
                &["query"],
                json!({
                    "query": described(
                        string(),
                        "The search query (fuzzy matched against titles and body content)"
                    ),
                    "type": described(
                        array_of(enum_of(KINDS)),
                        "Filter by item type. Repeat, or give a comma-separated list (e.g. \
                         `--type roadmap,phase,task`), to search several types"
                    ),
                    "status": described(string(), "Filter by status (e.g., done, in-progress, open)"),
                    "project": described(project(), "Filter by project"),
                    "tag": described(
                        array_of(string()),
                        "Filter by tag. Repeat to require multiple tags (AND)"
                    ),
                    "limit": described(
                        json!({ "type": "integer", "minimum": 0, "default": DEFAULT_LIMIT }),
                        "Maximum number of results to return"
                    ),
                    "min_score_ratio": described(
                        json!({
                            "type": "number",
                            "minimum": 0,
                            "maximum": 1,
                            "default": DEFAULT_MIN_SCORE_RATIO
                        }),
                        "Minimum score ratio (0.0–1.0). Results below this fraction of the top \
                         score are dropped. Default: 0.25. Use 0 to disable"
                    )
                }),
            ),
            array_of(object_with(&["kind", "title"])),
            // `rdm search` takes `--project` as a plain filter: no default.
            AdapterHints::default()
                .positional(&["query"])
                .flag("tag", FlagHint::default().comma_separated(false))
                .command(CommandHint::default().path(&["search"])),
        ),
        spec(
            "backlog.report",
            "Report stale tasks, duplicate and tag clusters, and archivable roadmaps",
            object(
                &["project"],
                json!({
                    "project": described(project(), "Project to report on"),
                    "older_than": described(
                        json!({
                            "type": "integer",
                            "minimum": 0,
                            "default": DEFAULT_STALE_THRESHOLD_DAYS
                        }),
                        "Staleness threshold in days: a task is flagged once its `created` date \
                         is at least this many days in the past. Default: 60"
                    ),
                    "tag": described(string(), "Restrict every section to items carrying this tag")
                }),
            ),
            object_with(&[
                "stale_tasks",
                "duplicate_clusters",
                "tag_clusters",
                "archivable_roadmaps",
            ]),
            command(
                CommandHint::default()
                    .group_about(
                        "Backlog grooming signals (stale tasks, duplicates, tag clusters, \
                         archivable roadmaps)",
                    )
                    .about(
                        "Surfaces stale tasks, likely-duplicate task clusters (via the existing \
                         fuzzy search matcher), thematic tag clusters, and archivable roadmaps. \
                         Performs zero writes.",
                    ),
            ),
        ),
        spec(
            "tag.list",
            "List the tags in use, most-used first, with roadmap and task counts",
            object(
                &["project"],
                json!({ "project": described(project(), "Project to list tags for") }),
            ),
            array_of(object_with(&["tag", "count", "roadmaps", "tasks"])),
            command(
                CommandHint::default()
                    .group_about("Inspect tags in use across a project")
                    .about(
                        "Counts roadmaps and tasks (all statuses, including terminal ones); \
                         phases and archived roadmaps are not scanned. Tags are compared \
                         verbatim — `CLI` and `cli` are distinct tags. Performs zero writes.",
                    ),
            ),
        ),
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
        let mut store = HostStore::new(host);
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
                    .map(|s| ItemStatus::parse_for_kinds(s, &kinds, store.host_ref().kinds()))
                    .transpose()
                    .map_err(|err| KIT.invalid_input(err.to_string()))?;
                let filter = SearchFilter {
                    kinds,
                    project,
                    status,
                    tags: Some(tag),
                    min_score_ratio: Some(min_score_ratio.unwrap_or(DEFAULT_MIN_SCORE_RATIO)),
                };
                let kinds = store.host_ref().kinds().clone();
                let results = crate::search::search(&mut store, &kinds, &query, &filter)
                    .map_err(|e| e.into_extension_error(KIT))?;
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
                let kinds = store.host_ref().kinds().clone();
                let report = crate::backlog::report(&mut store, &kinds, &project, &opts)
                    .map_err(|e| e.into_extension_error(KIT))?;
                KIT.output(report)
            }
            "tag.list" => {
                let TagInput { project } = KIT.input(raw)?;
                let tags = rdm_core::ops::tag::tag_list(store.host_ref().kinds(), &store, &project)
                    .map_err(|e| KIT.core(e))?;
                KIT.output(tags)
            }
            other => Err(KIT.unknown_operation(other)),
        }
    }

    fn view(&mut self, request: &ViewRequest<'_>) -> Result<View, ExtensionError> {
        use crate::display::view;
        let output = request.output;
        let built = match request.op {
            "search.query" => view::search(output),
            "backlog.report" => view::backlog(output),
            "tag.list" => view::tags(output),
            other => return Err(KIT.unknown_operation(other)),
        };
        built.map_err(|err| {
            KIT.internal(
                "unreadable-output",
                format!(
                    "`{}` returned output its view cannot read: {err}",
                    request.op
                ),
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_manifest_registers() {
        let kinds = rdm_core::vocabulary::base_registry();
        let host = rdm_host::ExtensionHost::builder(kinds)
            .extension(Box::new(SearchExtension::new()))
            .build();
        assert!(host.refusals().is_empty(), "{:?}", host.refusals());
        for op in ["search.query", "backlog.report", "tag.list"] {
            assert_eq!(host.operation(op).map(|(ext, _)| ext), Some("search"));
        }
        // Each is a command, described through the shared vocabulary; all
        // but `rdm search`, whose `--project` is a plain filter, resolve a
        // project.
        let reserved = ["root", "format", "no-index", "help", "body"];
        for (op, words, project) in [
            ("search.query", &["search"][..], false),
            ("backlog.report", &["backlog", "report"], true),
            ("tag.list", &["tag", "list"], true),
        ] {
            let (_, spec) = host.operation(op).unwrap();
            let shape = rdm_host::adapter::CommandShape::new(spec, &reserved)
                .unwrap_or_else(|err| panic!("{op}: {err}"));
            assert_eq!(shape.path, words, "{op}");
            assert_eq!(shape.project.is_some(), project, "{op}");
            assert!(spec.view, "{op}");
        }
        // `--type` splits at commas, `--tag` does not.
        let (_, search) = host.operation("search.query").unwrap();
        let shape = rdm_host::adapter::CommandShape::new(search, &reserved).unwrap();
        assert!(shape.param("type").unwrap().comma_separated);
        assert!(!shape.param("tag").unwrap().comma_separated);
    }
}
