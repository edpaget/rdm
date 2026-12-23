//! Registering a new kind through the public API makes its documents
//! locatable and enumerable, with no change to rdm's path-handling code.

use std::sync::LazyLock;

use rdm_core::vocabulary::ACTIVE;
use rdm_kernel::kind::{
    Alias, AliasForm, ContributedField, DocRef, Found, KindError, KindHooks, KindRegistry,
    KindSpec, Layout, Parts, ReferenceField, Roles,
};
use rdm_kernel::link::{self, Link, LinkParseError};
use rdm_kernel::store::{MemoryStore, RelPath, Store};

/// A kind registered before [`WIDGET`], standing for the kinds a host
/// already holds.
const GADGET: KindSpec = KindSpec {
    name: "gadget",
    id: "{gadget}",
    layouts: &[Layout {
        name: ACTIVE,
        template: "projects/{project}/gadgets/{gadget}.md",
    }],
    aliases: &[],
    roles: Roles {
        title: None,
        status: None,
        searchable: false,
        ref_keys: &["id"],
        commit: None,
        statuses: &[],
    },
    references: &[],
    view_check: None,
    hooks: KindHooks::NONE,
    parts: None,
};

/// The base registry with [`GADGET`] registered: what a new kind is
/// registered beside.
fn base() -> &'static KindRegistry {
    static BASE: LazyLock<KindRegistry> = LazyLock::new(|| {
        let mut registry = rdm_core::vocabulary::base_registry().clone();
        registry.register(GADGET).unwrap();
        registry
    });
    &BASE
}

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

/// [`base`] with `spec` registered on a clone of it.
fn with(spec: KindSpec) -> KindRegistry {
    let mut registry = base().clone();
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
        "projects/p/gadgets/fix-it.md",
        "---\nid: fix-it\n---\n",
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

    // The kinds already registered are unchanged on the extended registry.
    assert_eq!(
        ids(registry
            .enumerate(&store, "gadget", Some(ACTIVE), &p)
            .unwrap()),
        ["fix-it"]
    );
    assert_eq!(
        ids(base()
            .enumerate(&store, "gadget", Some(ACTIVE), &p)
            .unwrap()),
        ["fix-it"]
    );
    // And the registry it was cloned from does not know the new kind.
    assert!(base().kind("widget").is_none());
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
    let mut registry = base().clone();
    let result = registry.register(KindSpec {
        name: "gizmo",
        id: "{x}",
        layouts: &[Layout {
            name: "active",
            template: "projects/{project}/gadgets/{x}.md",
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
    // The registry it was cloned from never learned the kind.
    assert!(matches!(
        link::parse_in(base(), "rdm:widget/top/a"),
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

    // Links to the kinds already registered still parse on the extended
    // registry.
    assert_eq!(
        link::parse_in(&reg, "rdm:gadget/fix"),
        Ok(Link::Doc(DocRef::new("gadget", "fix")))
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

/// [`WIDGET`] using a key in every way a kind can.
const OWNING: KindSpec = KindSpec {
    aliases: &[
        Alias {
            var: "widget",
            form: AliasForm::U32 { field: "number" },
        },
        Alias {
            var: "widget",
            form: AliasForm::NumberedPrefix { prefix: "widget" },
        },
    ],
    roles: Roles {
        title: Some("name"),
        status: Some("state"),
        searchable: false,
        ref_keys: &[],
        commit: Some("sha"),
        statuses: &[],
    },
    references: &[ReferenceField {
        field: "follows",
        rel: "follows",
        relative: "widget/{value}",
        backlinks: rdm_kernel::kind::Backlink::Hidden,
        link_floor: false,
    }],
    hooks: KindHooks {
        declared_keys: Some(|| &["name", "colour"]),
        ..KindHooks::NONE
    },
    parts: Some(Parts {
        field: "notes",
        name: "note",
        number: "n",
        body: "text",
        fragment: None,
    }),
    ..WIDGET
};

fn blocks(extension: &'static str) -> ContributedField {
    ContributedField {
        extension,
        field: "acme_blocks",
        rel: Some("blocks"),
    }
}

#[test]
fn a_field_is_contributed_to_a_kind_that_does_not_use_its_name() {
    let mut reg = KindRegistry::new();
    reg.register(OWNING).unwrap();
    let own = [
        "name", "state", "sha", "number", "follows", "notes", "tags", "colour",
    ];
    for field in own {
        assert!(reg.kind("widget").unwrap().own_field(field), "{field}");
        assert_eq!(
            reg.contribute(
                "widget",
                ContributedField {
                    field,
                    ..blocks("acme")
                }
            ),
            Err(KindError::OwnField {
                kind: "widget".to_string(),
                field: field.to_string()
            })
        );
    }

    let weight = ContributedField {
        field: "acme_weight",
        rel: None,
        ..blocks("acme")
    };
    reg.contribute("widget", blocks("acme")).unwrap();
    reg.contribute("widget", weight).unwrap();
    assert_eq!(
        reg.contribute("widget", blocks("acme-dag")),
        Err(KindError::DuplicateField {
            kind: "widget".to_string(),
            field: "acme_blocks".to_string(),
            extension: "acme".to_string()
        })
    );
    assert_eq!(
        reg.contribute("gizmo", weight),
        Err(KindError::UnknownKind("gizmo".to_string()))
    );
    let widget = reg.kind("widget").unwrap();
    assert_eq!(widget.contributed(), [blocks("acme"), weight]);
    assert_eq!(widget.contributed_field("acme_weight"), Some(&weight));
    assert_eq!(widget.contributed_field("name"), None);
    assert!(!widget.own_field("acme_blocks"), "it is the extension's");
}

#[test]
fn registries_with_other_contributions_are_not_the_same() {
    let with = |fields: &[ContributedField]| {
        let mut reg = KindRegistry::new();
        reg.register(WIDGET).unwrap();
        for field in fields {
            reg.contribute("widget", *field).unwrap();
        }
        reg
    };
    let renamed = ContributedField {
        rel: Some("precedes"),
        ..blocks("acme")
    };
    let plain = with(&[]);
    let blocking = with(&[blocks("acme")]);
    assert!(blocking.same_declarations(&with(&[blocks("acme")])));
    assert!(!blocking.same_declarations(&plain));
    assert!(!plain.same_declarations(&blocking));
    assert!(!blocking.same_declarations(&with(&[renamed])));
}
