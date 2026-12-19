//! The `worktrees` extension: the review-source pin and the worktree side
//! of a status write as host operations.

use rdm_core::item_ref::ItemRef;
use rdm_core::ops::status_write::SourceBinding;
use rdm_extkit::Kit;
use rdm_extkit::schema::{boolean, described, object, object_with, project, slug, string};
use rdm_host::{
    AdapterHints, CommandHint, Extension, ExtensionError, Host, HostStore, Manifest, OperationSpec,
    View, ViewRequest,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::items::PlanItems;
use crate::status::{HostWorktrees, StatusRequest, worktree_status};

/// The built-in `worktrees` extension.
///
/// It offers two read-only operations:
///
/// - **`review.source`**: the committed source identity a review of an item
///   binds — the registered checkout, its branch, the base and head, the
///   changed files and the diff. It is the `rdm review source` command,
///   generated from its spec and printed through its view
///   ([`crate::display::review_source`]).
/// - **`worktree.status`**: the worktree side of one `phase.update` or
///   `task.update` status write — the explicit source binding's identity,
///   the validated `start_commit`, and the `reviewed` gate's observation of
///   the item's worktree — which those writers call.
///
/// Both read the repositories through the host's workspace ports, and plan
/// items only through the item operations (`phase.get`, `task.get`,
/// `roadmap.get`, and `roadmap.show` for a roadmap's progress; see
/// [`crate::items`]).
#[derive(Debug, Default)]
pub struct WorktreesExtension;

impl WorktreesExtension {
    /// The extension's name.
    pub const NAME: &'static str = "worktrees";

    /// The extension.
    #[must_use]
    pub fn new() -> WorktreesExtension {
        WorktreesExtension
    }
}

const KIT: Kit = Kit::new(WorktreesExtension::NAME);

fn operations() -> Vec<OperationSpec> {
    vec![
        OperationSpec {
            name: "review.source".to_string(),
            summary: "The source identity a review of an item binds: checkout, branch, base, head"
                .to_string(),
            input: object(
                &["project", "on"],
                json!({
                    "project": described(project(), "Project the item belongs to"),
                    "on": described(slug(), "Intended phase/<roadmap>/<stem> or task/<slug>"),
                    "source": described(
                        string(),
                        "Existing registered source checkout (task bindings also require --base)"
                    ),
                    "base": described(string(), "Explicit committed review base"),
                    "expected_head": described(
                        string(),
                        "Full expected source HEAD; refuse a moved checkout. The one exception \
                         is `--no-code`, which reports a moved head as `headMovedFrom` and \
                         exits 0"
                    ),
                    "expected_branch": described(string(), "Expected source branch"),
                    "no_code": described(
                        boolean(),
                        "Declare an intentional review with no committed code diff. It also \
                         turns a HEAD that differs from `--expected-head` into a \
                         `headMovedFrom` field on the report instead of a refusal"
                    )
                }),
            ),
            output: object_with(&["item", "repository", "path", "branch", "base", "head"]),
            mutates: false,
            hints: AdapterHints::default().project("project").command(
                CommandHint::default().about(
                    "Never creates or changes a worktree: it reads the registered checkout's \
                     committed range.",
                ),
            ),
            renders: Vec::new(),
            view: true,
        },
        OperationSpec {
            name: "worktree.status".to_string(),
            summary: "The worktree side of a status write: source binding, start commit, \
                      worktree observation"
                .to_string(),
            input: object(
                &["project", "item"],
                json!({
                    "project": project(),
                    "item": { "type": "object" },
                    "source": { "type": "object" },
                    "start_commit": string(),
                    "started_head": string(),
                    "observe": boolean()
                }),
            ),
            output: json!({ "type": "object" }),
            mutates: false,
            hints: rdm_extkit::hints(&[], None),
            renders: Vec::new(),
            view: false,
        },
    ]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceInput {
    project: String,
    on: String,
    source: Option<String>,
    base: Option<String>,
    expected_head: Option<String>,
    expected_branch: Option<String>,
    #[serde(default)]
    no_code: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StatusInput {
    project: String,
    item: ItemRef,
    #[serde(default)]
    source: SourceBinding,
    start_commit: Option<String>,
    started_head: Option<String>,
    #[serde(default)]
    observe: bool,
}

fn fail(err: crate::Error) -> ExtensionError {
    err.into_extension_error()
}

impl Extension for WorktreesExtension {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        KIT.manifest(env!("CARGO_PKG_VERSION"), operations())
    }

    fn view(&mut self, request: &ViewRequest<'_>) -> Result<View, ExtensionError> {
        if request.op != "review.source" {
            return Err(KIT.unknown_operation(request.op));
        }
        crate::display::review_source(request.output).map_err(|err| {
            KIT.internal(
                "unreadable-output",
                format!("`review.source` returned output its view cannot read: {err}"),
            )
        })
    }

    fn call(&mut self, op: &str, raw: Value, host: &mut dyn Host) -> Result<Value, ExtensionError> {
        let mut store = HostStore::new(host);
        match op {
            "review.source" => {
                let SourceInput {
                    project,
                    on,
                    source,
                    base,
                    expected_head,
                    expected_branch,
                    no_code,
                } = KIT.input(raw)?;
                let (item, started_head) =
                    crate::source::resolve_target(&mut PlanItems::new(&mut store), &project, &on)
                        .map_err(fail)?;
                let default_branch = rdm_extkit::status::default_branch(KIT, &store, &project)?;
                let bridges = HostWorktrees::new(store.host_ref());
                let (_, identity) = crate::source::bind_source(
                    &bridges.review_source_worktrees(),
                    &item,
                    &SourceBinding {
                        path: source,
                        base,
                        expected_head,
                        expected_branch,
                        no_code,
                    },
                    &default_branch,
                    started_head,
                    no_code,
                )
                .map_err(fail)?;
                KIT.output(identity)
            }
            "worktree.status" => {
                let StatusInput {
                    project,
                    item,
                    source,
                    start_commit,
                    started_head,
                    observe,
                } = KIT.input(raw)?;
                let default_branch = rdm_extkit::status::default_branch(KIT, &store, &project)?;
                let bridges = HostWorktrees::new(store.host_ref());
                let status = worktree_status(
                    &bridges.ports(),
                    &StatusRequest {
                        item,
                        source,
                        default_branch,
                        started_head,
                        start_commit,
                        observe,
                    },
                )
                .map_err(fail)?;
                KIT.output(status)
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
        let kinds = rdm_core::vocabulary::base_registry();
        let host = rdm_host::ExtensionHost::builder(kinds)
            .extension(Box::new(WorktreesExtension::new()))
            .build();
        assert!(host.refusals().is_empty(), "{:?}", host.refusals());
        // `review.source` is `rdm review source`, with `--on` a required
        // flag and no positional, described through the shared vocabulary;
        // `worktree.status`, which the status writers call, is no command.
        let reserved = ["root", "format", "no-index", "help", "body"];
        let (_, spec) = host.operation("review.source").unwrap();
        let shape = rdm_host::adapter::CommandShape::new(spec, &reserved).unwrap();
        assert_eq!(shape.path, ["review", "source"]);
        assert_eq!(shape.project.as_deref(), Some("project"));
        assert!(spec.view);
        let (_, spec) = host.operation("worktree.status").unwrap();
        assert!(spec.hints.command.is_none());
        assert!(!spec.view);
    }
}
