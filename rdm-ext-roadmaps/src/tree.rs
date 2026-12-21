//! Hierarchical tree view of plan repo contents.
//!
//! Builds a tree representation showing projects, roadmaps, phases, and
//! tasks with their statuses; `tree.show`'s view prints it
//! ([`crate::display::view::tree`]).
use serde::Serialize;

use crate::model::{Phase, Roadmap};
use rdm_core::document::Document;
use rdm_core::item_ref::ItemRef;
use rdm_core::model::ReviewTarget;
use rdm_kernel::store::Store;

/// A node in the plan hierarchy tree.
#[derive(Debug, Clone, Serialize)]
pub struct TreeNode {
    /// Display name (slug, stem, or project name).
    pub name: String,
    /// Kind of entity this node represents.
    pub kind: TreeNodeKind,
    /// Status string, if applicable.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    /// The item reference (`<roadmap>`, `<roadmap>/<stem>`, or
    /// `task/<slug>`); `None` for the project node.
    #[serde(rename = "ref", skip_serializing_if = "Option::is_none")]
    pub item_ref: Option<String>,
    /// The review-target reference `rdm review --on` accepts; `None` for
    /// the project node.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub review_ref: Option<String>,
    /// Child nodes.
    pub children: Vec<TreeNode>,
}

/// Criteria narrowing the tree [`build_tree`] builds.
///
/// The default value keeps every roadmap, phase, and task.
#[derive(Debug, Clone, Copy, Default)]
pub struct TreeFilter {
    /// Keep only the "active work" group: phases and tasks whose status
    /// [`is_active`](crate::ops::phase::is_active) (in-progress,
    /// needs-review, or reviewed). A roadmap left with no active phase is
    /// dropped.
    pub active: bool,
}

/// The kind of entity a tree node represents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TreeNodeKind {
    /// A project.
    Project,
    /// A roadmap.
    Roadmap,
    /// A phase within a roadmap.
    Phase,
    /// A standalone task.
    Task,
}

/// One task leaf of the tree: a task's slug and status, as the host's
/// `task.list` gives it. The tree does not read tasks itself — the task
/// kind's list filter is the tasks extension's — so its caller hands it the
/// leaves, already narrowed by [`TreeFilter::active`].
pub use rdm_extkit::items::TaskLeaf;

/// Builds a tree for a single project, narrowed by `filter`, with `tasks`
/// as its task leaves (in the order given, after the roadmaps).
///
/// # Errors
///
/// Returns an error if any repo operations fail (loading roadmaps or phases).
pub fn build_tree(
    store: &impl Store,
    project: &str,
    filter: &TreeFilter,
    tasks: &[TaskLeaf],
) -> crate::error::Result<TreeNode> {
    let mut children = Vec::new();

    let phase_filter = crate::ops::phase::PhaseFilter {
        active: filter.active,
    };
    let roadmaps = crate::ops::roadmap::list_roadmaps(store, project, None, None)?;
    for roadmap_doc in &roadmaps {
        let slug = &roadmap_doc.frontmatter.roadmap;
        let phases = crate::ops::phase::filter_phases(
            crate::io::list_phases(store, project, slug)?,
            &phase_filter,
        );
        if filter.active && phases.is_empty() {
            continue;
        }
        children.push(build_roadmap_node(roadmap_doc, &phases));
    }

    for task in tasks {
        children.push(build_task_node(task));
    }

    Ok(TreeNode {
        name: project.to_string(),
        kind: TreeNodeKind::Project,
        status: None,
        item_ref: None,
        review_ref: None,
        children,
    })
}

/// A node for the item `target` names, with its `ref` and `review_ref`.
fn item_node(
    name: String,
    kind: TreeNodeKind,
    status: Option<String>,
    target: &ReviewTarget,
    children: Vec<TreeNode>,
) -> TreeNode {
    TreeNode {
        name,
        kind,
        status,
        item_ref: target.item_ref(),
        review_ref: Some(target.label()),
        children,
    }
}

fn build_roadmap_node(doc: &Document<Roadmap>, phases: &[(String, Document<Phase>)]) -> TreeNode {
    let roadmap = &doc.frontmatter.roadmap;
    let phase_children: Vec<TreeNode> = phases
        .iter()
        .map(|(stem, pd)| {
            item_node(
                stem.clone(),
                TreeNodeKind::Phase,
                Some(pd.frontmatter.status.to_string()),
                &ReviewTarget::Item(ItemRef::Phase {
                    roadmap: roadmap.clone(),
                    stem: stem.clone(),
                }),
                Vec::new(),
            )
        })
        .collect();

    item_node(
        roadmap.clone(),
        TreeNodeKind::Roadmap,
        None,
        &ReviewTarget::Item(ItemRef::Roadmap {
            roadmap: roadmap.clone(),
        }),
        phase_children,
    )
}

fn build_task_node(task: &TaskLeaf) -> TreeNode {
    item_node(
        task.slug.clone(),
        TreeNodeKind::Task,
        Some(task.status.clone()),
        &ReviewTarget::Item(ItemRef::Task {
            slug: task.slug.clone(),
        }),
        Vec::new(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::PhaseStatus;
    use rdm_ext_tasks::model::TaskStatus;

    fn make_tree() -> TreeNode {
        TreeNode {
            name: "myproject".to_string(),
            kind: TreeNodeKind::Project,
            status: None,
            item_ref: None,
            review_ref: None,
            children: vec![
                TreeNode {
                    name: "alpha".to_string(),
                    kind: TreeNodeKind::Roadmap,
                    status: None,
                    item_ref: None,
                    review_ref: None,
                    children: vec![
                        TreeNode {
                            name: "phase-1-setup".to_string(),
                            kind: TreeNodeKind::Phase,
                            status: Some(PhaseStatus::Done.to_string()),
                            item_ref: None,
                            review_ref: None,
                            children: Vec::new(),
                        },
                        TreeNode {
                            name: "phase-2-impl".to_string(),
                            kind: TreeNodeKind::Phase,
                            status: Some(PhaseStatus::InProgress.to_string()),
                            item_ref: None,
                            review_ref: None,
                            children: Vec::new(),
                        },
                    ],
                },
                TreeNode {
                    name: "fix-bug".to_string(),
                    kind: TreeNodeKind::Task,
                    status: Some(TaskStatus::Open.to_string()),
                    item_ref: None,
                    review_ref: None,
                    children: Vec::new(),
                },
            ],
        }
    }

    #[test]
    fn tree_json_serializes() {
        let tree = make_tree();
        let json = serde_json::to_string_pretty(&tree).unwrap();
        assert!(json.contains("\"myproject\""));
        assert!(json.contains("\"project\""));
        assert!(json.contains("\"roadmap\""));
        assert!(json.contains("\"phase\""));
        assert!(json.contains("\"task\""));
    }
}
