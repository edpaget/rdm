//! Relocating a document between its kind's layouts: both the write at the
//! target and the delete at the source are staged in the store's open
//! changeset, and one flush lands them; a document already in the target
//! layout, and every refusal, stage nothing. A store failure partway can
//! leave the target write staged, for the caller to discard.

use rdm_kernel::kind::{DocRef, KindHooks, KindRegistry, KindSpec, Layout, Roles};
use rdm_kernel::relocate::{RelocateError, Relocation, plan, relocate};
use rdm_kernel::store::{DirEntry, MemoryStore, RelPath, Store};

const WIDGET: KindSpec = KindSpec {
    name: "widget",
    id: "{widget}",
    layouts: &[
        Layout {
            name: "active",
            template: "projects/{project}/widgets/{widget}.md",
        },
        Layout {
            name: "archive",
            template: "projects/{project}/archive/widgets/{widget}.md",
        },
    ],
    aliases: &[],
    roles: Roles {
        title: None,
        status: None,
        searchable: false,
        ref_keys: &[],
        commit: None,
        statuses: &[],
    },
    references: &[],
    view_check: None,
    hooks: KindHooks::NONE,
    parts: None,
};

const ACTIVE: &str = "projects/p/widgets/a.md";
const ARCHIVE: &str = "projects/p/archive/widgets/a.md";
const TEXT: &str = "---\ntitle: A\n---\n\nThe widget.\n";

fn registry() -> KindRegistry {
    let mut registry = KindRegistry::new();
    registry.register(WIDGET).unwrap();
    registry
}

fn path(path: &str) -> RelPath {
    RelPath::new(path).unwrap()
}

/// A [`MemoryStore`] that counts its commits.
#[derive(Default)]
struct Counting {
    inner: MemoryStore,
    commits: usize,
}

impl Store for Counting {
    fn read(&self, path: &RelPath) -> rdm_kernel::Result<String> {
        self.inner.read(path)
    }
    fn exists(&self, path: &RelPath) -> bool {
        self.inner.exists(path)
    }
    fn list(&self, path: &RelPath) -> rdm_kernel::Result<Vec<DirEntry>> {
        self.inner.list(path)
    }
    fn write(&mut self, path: &RelPath, content: String) -> rdm_kernel::Result<()> {
        self.inner.write(path, content)
    }
    fn delete(&mut self, path: &RelPath) -> rdm_kernel::Result<()> {
        self.inner.delete(path)
    }
    fn commit(&mut self) -> rdm_kernel::Result<()> {
        self.commits += 1;
        self.inner.commit()
    }
    fn discard(&mut self) {
        self.inner.discard();
    }
}

/// A store holding widget `a` committed in the active layout.
fn seeded() -> Counting {
    let mut store = Counting::default();
    store.write(&path(ACTIVE), TEXT.to_string()).unwrap();
    store.commit().unwrap();
    store.commits = 0;
    store
}

fn widget() -> DocRef {
    DocRef::new("widget", "a")
}

#[test]
fn relocating_stages_the_move_without_flushing_it() {
    let mut store = seeded();
    let moved = relocate(&registry(), &mut store, "p", &widget(), "archive").unwrap();
    assert_eq!(
        moved,
        Some(Relocation {
            from: path(ACTIVE),
            to: path(ARCHIVE),
        })
    );
    assert_eq!(store.read(&path(ARCHIVE)).unwrap(), TEXT);
    assert!(!store.exists(&path(ACTIVE)));
    assert_eq!(store.commits, 0);

    store.discard();
    assert_eq!(store.read(&path(ACTIVE)).unwrap(), TEXT);
    assert!(!store.exists(&path(ARCHIVE)));
}

#[test]
fn one_flush_lands_both_halves_of_the_move() {
    let mut store = seeded();
    relocate(&registry(), &mut store, "p", &widget(), "archive").unwrap();
    store.commit().unwrap();
    assert_eq!(store.commits, 1);
    store.discard();
    assert_eq!(store.read(&path(ARCHIVE)).unwrap(), TEXT);
    assert!(!store.exists(&path(ACTIVE)));
}

#[test]
fn a_document_already_in_the_target_layout_stages_nothing() {
    let mut store = seeded();
    let registry = registry();
    assert_eq!(
        plan(&registry, &store, "p", &widget(), "active").unwrap(),
        None
    );
    assert_eq!(
        relocate(&registry, &mut store, "p", &widget(), "active").unwrap(),
        None
    );
    store.commit().unwrap();
    assert_eq!(store.read(&path(ACTIVE)).unwrap(), TEXT);
    assert!(!store.exists(&path(ARCHIVE)));
}

#[test]
fn plan_names_the_move_without_staging_it() {
    let store = seeded();
    assert_eq!(
        plan(&registry(), &store, "p", &widget(), "archive").unwrap(),
        Some(Relocation {
            from: path(ACTIVE),
            to: path(ARCHIVE),
        })
    );
    assert!(!store.exists(&path(ARCHIVE)));
}

/// Relocating `doc` to `layout` is refused, and nothing is staged.
fn refused(doc: &DocRef, layout: &str) -> RelocateError {
    let mut store = seeded();
    let err = relocate(&registry(), &mut store, "p", doc, layout).unwrap_err();
    store.commit().unwrap();
    assert_eq!(store.read(&path(ACTIVE)).unwrap(), TEXT);
    assert!(!store.exists(&path(ARCHIVE)));
    err
}

#[test]
fn an_invalid_doc_ref_is_refused() {
    let err = refused(&DocRef::new("gadget", "a"), "archive");
    assert!(
        matches!(&err, RelocateError::InvalidDocRef { doc } if doc == "gadget/a"),
        "{err:?}"
    );
    let err = refused(&DocRef::new("widget", "a/b"), "archive");
    assert!(
        matches!(&err, RelocateError::InvalidDocRef { .. }),
        "{err:?}"
    );
}

#[test]
fn an_unknown_layout_is_refused() {
    let err = refused(&widget(), "attic");
    assert!(
        matches!(&err, RelocateError::UnknownLayout { kind, layout } if kind == "widget" && layout == "attic"),
        "{err:?}"
    );
}

#[test]
fn a_missing_document_is_refused() {
    let err = refused(&DocRef::new("widget", "b"), "archive");
    assert!(
        matches!(&err, RelocateError::NotFound { doc } if doc == "widget/b"),
        "{err:?}"
    );
}

/// A [`Counting`] store whose every delete fails.
struct DeleteFails(Counting);

impl Store for DeleteFails {
    fn read(&self, path: &RelPath) -> rdm_kernel::Result<String> {
        self.0.read(path)
    }
    fn exists(&self, path: &RelPath) -> bool {
        self.0.exists(path)
    }
    fn list(&self, path: &RelPath) -> rdm_kernel::Result<Vec<DirEntry>> {
        self.0.list(path)
    }
    fn write(&mut self, path: &RelPath, content: String) -> rdm_kernel::Result<()> {
        self.0.write(path, content)
    }
    fn delete(&mut self, path: &RelPath) -> rdm_kernel::Result<()> {
        Err(rdm_kernel::Error::Io(std::io::Error::other(format!(
            "{path}: deletes fail here"
        ))))
    }
    fn commit(&mut self) -> rdm_kernel::Result<()> {
        self.0.commit()
    }
    fn discard(&mut self) {
        self.0.discard();
    }
}

#[test]
fn a_failed_delete_leaves_the_target_write_staged_for_the_caller_to_discard() {
    let mut store = DeleteFails(seeded());
    let err = relocate(&registry(), &mut store, "p", &widget(), "archive").unwrap_err();
    assert!(matches!(&err, RelocateError::Store(_)), "{err:?}");
    assert_eq!(store.read(&path(ARCHIVE)).unwrap(), TEXT);
    assert_eq!(store.read(&path(ACTIVE)).unwrap(), TEXT);
    assert_eq!(store.0.commits, 0);

    store.discard();
    assert_eq!(store.read(&path(ACTIVE)).unwrap(), TEXT);
    assert!(!store.exists(&path(ARCHIVE)));
}

#[test]
fn the_refusals_name_the_document_and_layout() {
    assert_eq!(
        RelocateError::UnknownLayout {
            kind: "widget".into(),
            layout: "attic".into()
        }
        .to_string(),
        "kind `widget` has no layout named `attic`"
    );
    assert_eq!(
        RelocateError::NotFound {
            doc: "widget/b".into()
        }
        .to_string(),
        "document `widget/b` does not exist"
    );
    assert_eq!(
        RelocateError::InvalidDocRef {
            doc: "gadget/a".into()
        }
        .to_string(),
        "`gadget/a` names no document: its kind is not registered or its ID does not fit the kind's ID shape"
    );
}
