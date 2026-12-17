//! Registering a new kind through the public API makes its documents
//! locatable and enumerable, with no change to rdm's path-handling code.

use rdm_core::builtin_kinds::{ACTIVE, REVIEW, builtin};
use rdm_core::kind::{
    Alias, AliasForm, DocRef, Found, KindError, KindHooks, KindRegistry, KindSpec, Layout, Roles,
};
use rdm_core::link::{self, Link, LinkParseError};
use rdm_core::store::{MemoryStore, RelPath, Store};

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
        title: Some("title"),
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

/// The builtin registry with `spec` registered on a clone of it.
fn with(spec: KindSpec) -> KindRegistry {
    let mut registry = builtin().clone();
    registry.register(spec).unwrap();
    registry
}

fn put(store: &mut MemoryStore, path: &str, content: &str) {
    store
        .write(&RelPath::new(path).unwrap(), content.to_string())
        .unwrap();
}

fn ids(found: Vec<Found>) -> Vec<String> {
    found.into_iter().map(|f| f.at.id().to_string()).collect()
}

#[test]
fn registering_a_new_kind_makes_its_documents_enumerable() {
    let registry = with(WIDGET);
    let mut store = MemoryStore::new();
    for path in [
        "projects/p/widgets/a.md",
        "projects/p/widgets/b.md",
        "projects/p/widgets/notes.txt",
        "projects/p/widgets/sub/c.md",
        "projects/p/archive/widgets/z.md",
        "projects/q/widgets/x.md",
    ] {
        put(&mut store, path, "---\ntitle: W\n---\n");
    }
    put(
        &mut store,
        "projects/p/reviews/fix-it.md",
        "---\nid: fix-it\nauthor: ed\n---\n",
    );
    let p = [("project", "p")];

    assert_eq!(
        ids(registry
            .enumerate(&store, "widget", Some("active"), &p)
            .unwrap()),
        ["a", "b"]
    );
    assert_eq!(
        ids(registry
            .enumerate(&store, "widget", Some("archive"), &p)
            .unwrap()),
        ["z"]
    );
    assert_eq!(
        ids(registry.enumerate(&store, "widget", None, &p).unwrap()),
        ["a", "b", "z"]
    );
    let everywhere: Vec<String> = registry
        .enumerate(&store, "widget", Some("active"), &[])
        .unwrap()
        .into_iter()
        .map(|f| f.path.as_str().to_string())
        .collect();
    assert_eq!(
        everywhere,
        [
            "projects/p/widgets/a.md",
            "projects/p/widgets/b.md",
            "projects/q/widgets/x.md"
        ]
    );

    assert_eq!(
        registry
            .classify("projects/p/widgets/a.md")
            .unwrap()
            .label(),
        "widget/a"
    );
    assert_eq!(
        registry
            .path("widget", "active", &[("project", "p"), ("widget", "a")])
            .unwrap()
            .as_str(),
        "projects/p/widgets/a.md"
    );

    // The builtin kinds are unchanged on the extended registry.
    assert_eq!(
        ids(registry
            .enumerate(&store, REVIEW, Some(ACTIVE), &p)
            .unwrap()),
        ["fix-it"]
    );
    assert_eq!(
        ids(builtin()
            .enumerate(&store, REVIEW, Some(ACTIVE), &p)
            .unwrap()),
        ["fix-it"]
    );
    // And the builtin registry itself does not know the new kind.
    assert!(builtin().kind("widget").is_none());
}

#[test]
fn a_new_kind_can_declare_a_field_alias() {
    let mut widget = WIDGET;
    widget.aliases = &[Alias {
        var: "widget",
        form: AliasForm::U32 { field: "n" },
    }];
    let registry = with(widget);
    let mut store = MemoryStore::new();
    put(&mut store, "projects/p/widgets/bolt.md", "---\nn: 7\n---\n");
    put(&mut store, "projects/p/widgets/nut.md", "---\nn: 3\n---\n");
    let p = [("project", "p")];
    let resolve = |value: &str| {
        registry
            .resolve_alias(&store, "widget", "active", &p, "widget", value)
            .unwrap()
    };
    assert_eq!(resolve("7").as_deref(), Some("bolt"));
    assert_eq!(resolve("8"), None);
}

#[test]
fn a_layout_identical_to_a_registered_one_is_refused() {
    let mut registry = builtin().clone();
    let result = registry.register(KindSpec {
        name: "gadget",
        id: "{x}",
        layouts: &[Layout {
            name: "active",
            template: "projects/{project}/reviews/{x}.md",
        }],
        aliases: &[],
        roles: Roles::default(),
        references: &[],
        view_check: None,
        hooks: KindHooks::NONE,
        parts: None,
    });
    assert!(
        matches!(result, Err(KindError::DuplicateLayout { .. })),
        "{result:?}"
    );
}

/// A kind whose documents sit two levels deep, so its ID has two variables.
const SHELVED_WIDGET: KindSpec = KindSpec {
    name: "widget",
    id: "{shelf}/{widget}",
    layouts: &[Layout {
        name: "active",
        template: "projects/{project}/shelves/{shelf}/{widget}.md",
    }],
    aliases: &[],
    roles: Roles {
        title: Some("title"),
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

#[test]
fn a_kind_registered_after_startup_is_linkable() {
    let reg = with(SHELVED_WIDGET);
    let doc = DocRef::new("widget", "top/a");

    assert_eq!(
        link::parse_in(&reg, "rdm:widget/top/a"),
        Ok(Link::Doc(doc.clone()))
    );
    match link::parse_in(&reg, "rdm:widget/top") {
        Err(LinkParseError::InvalidDocRef { expected, .. }) => {
            assert_eq!(expected, "widget/<shelf>/<widget>");
        }
        other => panic!("expected InvalidDocRef, got {other:?}"),
    }
    // The builtin registry never learned the kind.
    assert!(matches!(
        link::parse_in(rdm_core::builtin_kinds::builtin(), "rdm:widget/top/a"),
        Err(LinkParseError::UnknownKind { .. })
    ));

    let (links, diagnostics) = link::extract_links_in(&reg, "[w](rdm:widget/top/a)");
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    assert_eq!(
        links.into_iter().map(|(_, l)| l).collect::<Vec<_>>(),
        vec![Link::Doc(doc.clone())]
    );

    assert_eq!(
        reg.doc_path(&doc, "p").unwrap().as_str(),
        "projects/p/shelves/top/a.md"
    );

    // Builtin links still parse on the extended registry.
    assert_eq!(
        link::parse_in(&reg, "rdm:review/fix"),
        Ok(Link::Doc(DocRef::new(REVIEW, "fix")))
    );
}

#[test]
fn a_reserved_kind_name_is_neither_registrable_nor_linkable() {
    let mut reg = KindRegistry::new();
    reg.reserve("gizmo", "a gizmo, not a document").unwrap();

    let gizmo = KindSpec {
        name: "gizmo",
        ..WIDGET
    };
    assert_eq!(
        reg.register(gizmo),
        Err(KindError::ReservedName("gizmo".to_string()))
    );
    assert_eq!(
        link::parse_in(&reg, "rdm:gizmo/x").unwrap_err().to_string(),
        "'rdm:gizmo/x' names a gizmo, not a document"
    );
}
