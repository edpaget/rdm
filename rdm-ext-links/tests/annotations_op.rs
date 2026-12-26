//! `link.annotations`: what annotates a code location, each annotation with
//! its permalink, or the attached source location's note when no source is
//! attached.

use rdm_host::{CallContext, ExtensionHost, Ports, RepoLocation, RepoPorts, Workspace};
use rdm_kernel::source::MemorySourceRepo;
use rdm_kernel::store::{MemoryStore, RelPath, Store};
use serde_json::{Value, json};

const PROJECT: &str = "demo";
const HEAD: &str = "1111111111111111111111111111111111111111";

/// A project whose source is `https://example.com/o/r`, with task `t`
/// linking `src/lib.rs` at [`HEAD`].
fn seeded() -> MemoryStore {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, PROJECT, "Demo").unwrap();
    let path = RelPath::new(&format!("projects/{PROJECT}/project.md")).unwrap();
    let text = store.read(&path).unwrap();
    let text = text.replacen(
        "---\n",
        "---\nsource:\n  repo: https://example.com/o/r\n",
        1,
    );
    store.write(&path, text).unwrap();
    store.commit().unwrap();
    let context = CallContext::new(None);
    host()
        .call(
            Ports::new(&mut store, &context),
            "task.create",
            json!({
                "project": PROJECT,
                "slug": "t",
                "title": "T",
                "body": format!("See [lib](rdm:src/src/lib.rs@{HEAD})."),
            }),
        )
        .unwrap();
    store.commit().unwrap();
    store
}

fn host() -> ExtensionHost<'static> {
    let host = ExtensionHost::builder(rdm_core::vocabulary::base_registry())
        .extension(Box::new(rdm_ext_tasks::TasksExtension::new()))
        .extension(Box::new(rdm_ext_links::LinksExtension::new()))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    host
}

/// `link.annotations` of `reference` with `workspace` attached.
fn annotations(
    store: &mut MemoryStore,
    workspace: Workspace<'_>,
    reference: &str,
) -> Result<Value, rdm_host::ExtensionError> {
    let context = CallContext::new(None);
    host()
        .call(
            Ports::new(store, &context).with_workspace(workspace),
            "link.annotations",
            json!({ "project": PROJECT, "reference": reference }),
        )
        .map(|outcome| outcome.output)
        .map_err(rdm_host::ExtensionError::from)
}

#[test]
fn an_item_target_is_refused() {
    let mut store = seeded();
    let err = annotations(&mut store, Workspace::default(), "task/t").unwrap_err();
    assert!(err.message.contains("not a code location"), "{err}");
}

#[test]
fn with_no_source_attached_the_note_is_returned() {
    let mut store = seeded();
    let location = Err("this adapter found no source repository".to_string());
    let workspace = Workspace {
        source: RepoPorts {
            location: Some(&location),
            ..RepoPorts::default()
        },
        ..Workspace::default()
    };
    let out = annotations(&mut store, workspace, "rdm:src/src/lib.rs").unwrap();
    assert_eq!(
        out["source_note"],
        "this adapter found no source repository"
    );
    assert!(out.get("annotations").is_none(), "{out}");
    assert_eq!(out["target"], "src/src/lib.rs");
}

#[test]
fn annotations_carry_their_permalinks() {
    let mut store = seeded();
    let source = ChangeSourceOver(
        MemorySourceRepo::new()
            .with_file(HEAD, "src/lib.rs", "fn main() {}\n")
            .with_head(HEAD),
    );
    let location = Ok(RepoLocation {
        path: "/src".to_string(),
        git_checkout: true,
    });
    let workspace = Workspace {
        source: RepoPorts {
            changes: Some(&source),
            location: Some(&location),
            ..RepoPorts::default()
        },
        ..Workspace::default()
    };
    let out = annotations(&mut store, workspace, "rdm:src/src/lib.rs").unwrap();
    let found = out["annotations"].as_array().unwrap();
    assert_eq!(found.len(), 1, "{out}");
    assert_eq!(found[0]["document"], "task/t");
    assert_eq!(
        found[0]["web_url"],
        format!("https://example.com/o/r/blob/{HEAD}/src/lib.rs"),
        "{out}"
    );
}

/// A [`rdm_kernel::source::ChangeSource`] over a [`MemorySourceRepo`] with no
/// merge bases and no branch.
struct ChangeSourceOver(MemorySourceRepo);

impl rdm_kernel::source::SourceRepo for ChangeSourceOver {
    fn rev_parse(&self, rev: &str) -> rdm_kernel::Result<Option<String>> {
        self.0.rev_parse(rev)
    }

    fn read_at(
        &self,
        rev: &str,
        path: &str,
    ) -> rdm_kernel::Result<rdm_kernel::source::SourceEntry> {
        self.0.read_at(rev, path)
    }

    fn list_at(
        &self,
        rev: &str,
        dir: &str,
    ) -> rdm_kernel::Result<rdm_kernel::source::SourceListing> {
        self.0.list_at(rev, dir)
    }

    fn unified_diff(
        &self,
        base: &str,
        head: &str,
        path: &str,
    ) -> rdm_kernel::Result<Option<String>> {
        self.0.unified_diff(base, head, path)
    }

    fn history_at(
        &self,
        rev: &str,
        days: u32,
    ) -> rdm_kernel::Result<rdm_kernel::source::SourceHistory> {
        self.0.history_at(rev, days)
    }
}

impl rdm_kernel::source::ChangeSource for ChangeSourceOver {
    fn merge_base(&self, _a: &str, _b: &str) -> rdm_kernel::Result<Option<String>> {
        Ok(None)
    }

    fn current_branch(&self) -> rdm_kernel::Result<Option<String>> {
        Ok(None)
    }

    fn is_reachable(&self, _commit: &str) -> rdm_kernel::Result<bool> {
        Ok(true)
    }
}
