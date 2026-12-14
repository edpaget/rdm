//! Link checking, backlinks and resolution over a registry holding only
//! made-up kinds: nothing here names a kind rdm itself stores.

use rdm_core::kind::{
    Alias, AliasForm, Backlink, DocRef, KindRegistry, KindSpec, Layout, Parts, ReferenceField,
    Roles,
};
use rdm_core::ops::links::ReferringDoc;

const NO_ROLES: Roles = Roles {
    title: None,
    status: None,
    searchable: false,
    ref_keys: &[],
    commit: None,
};

/// Shelves, numbered by their `n` field.
const SHELF: KindSpec = KindSpec {
    name: "shelf",
    id: "{shelf}",
    layouts: &[Layout {
        name: "active",
        template: "projects/{project}/shelves/{shelf}/shelf.md",
    }],
    aliases: &[],
    roles: NO_ROLES,
    references: &[],
    view_check: None,
    parts: None,
};

/// Widgets on a shelf, numbered by their `n` field, stamped with a commit.
const WIDGET: KindSpec = KindSpec {
    name: "widget",
    id: "{shelf}/{widget}",
    layouts: &[Layout {
        name: "active",
        template: "projects/{project}/shelves/{shelf}/{widget}.md",
    }],
    aliases: &[Alias {
        var: "widget",
        form: AliasForm::U32,
        field: "n",
    }],
    roles: Roles {
        commit: Some("stamp"),
        ..NO_ROLES
    },
    references: &[],
    view_check: None,
    parts: None,
};

/// Notes, whose `remarks` are parts, and whose `about` is a waypoint.
const NOTE: KindSpec = KindSpec {
    name: "note",
    id: "{note}",
    layouts: &[Layout {
        name: "active",
        template: "projects/{project}/notes/{note}.md",
    }],
    aliases: &[],
    roles: Roles {
        ref_keys: &["slug"],
        ..NO_ROLES
    },
    references: &[
        ReferenceField {
            field: "about",
            rel: "about",
            relative: "{value}",
            backlinks: Backlink::Waypoint,
            link_floor: false,
        },
        ReferenceField {
            field: "see",
            rel: "see",
            relative: "{value}",
            backlinks: Backlink::Hidden,
            link_floor: false,
        },
    ],
    view_check: None,
    parts: Some(Parts {
        field: "remarks",
        name: "remark",
        number: "n",
        body: "text",
    }),
};

/// Memos, whose `follows` is followed on from a waypoint.
const MEMO: KindSpec = KindSpec {
    name: "memo",
    id: "{memo}",
    layouts: &[Layout {
        name: "active",
        template: "projects/{project}/memos/{memo}.md",
    }],
    aliases: &[],
    roles: NO_ROLES,
    references: &[ReferenceField {
        field: "follows",
        rel: "follows",
        relative: "{value}",
        backlinks: Backlink::Onward,
        link_floor: false,
    }],
    view_check: None,
    parts: None,
};

fn registry() -> KindRegistry {
    let mut registry = KindRegistry::new();
    for spec in [SHELF, WIDGET, NOTE, MEMO] {
        registry.register(spec).unwrap();
    }
    registry
}

fn referring(kinds: &KindRegistry, kind: &str, id: &str, part: Option<u32>) -> ReferringDoc {
    ReferringDoc::new(kinds, &DocRef::new(kind, id), part).unwrap()
}

#[test]
fn referring_doc_json_spells_ref_keys_and_the_part_name() {
    let kinds = registry();
    let json = |doc: &ReferringDoc| serde_json::to_value(doc).unwrap();
    assert_eq!(
        json(&referring(&kinds, "widget", "top/bolt", None)),
        serde_json::json!({"kind": "widget", "shelf": "top", "widget": "bolt"})
    );
    assert_eq!(
        json(&referring(&kinds, "note", "n1", None)),
        serde_json::json!({"kind": "note", "slug": "n1", "remark": null})
    );
    let remark = referring(&kinds, "note", "n1", Some(3));
    assert_eq!(
        json(&remark),
        serde_json::json!({"kind": "note", "slug": "n1", "remark": 3})
    );
    assert_eq!(remark.label(), "note/n1#remark-3");
    assert_eq!(remark.binding("slug"), Some("n1"));
    assert_eq!(remark.doc(), &DocRef::new("note", "n1"));
    assert_eq!(remark.part(), Some(3));
    assert!(ReferringDoc::new(&kinds, &DocRef::new("gadget", "g"), None).is_none());
    assert!(ReferringDoc::new(&kinds, &DocRef::new("widget", "top"), None).is_none());
}

#[test]
fn referring_docs_order_by_registration_then_bindings_then_part() {
    let kinds = registry();
    let mut docs = [
        referring(&kinds, "memo", "a", None),
        referring(&kinds, "note", "b", Some(1)),
        referring(&kinds, "note", "b", None),
        referring(&kinds, "note", "a", Some(2)),
        referring(&kinds, "widget", "top/a", None),
        referring(&kinds, "widget", "low/z", None),
        referring(&kinds, "shelf", "z", None),
    ];
    docs.sort();
    let labels: Vec<String> = docs.iter().map(ReferringDoc::label).collect();
    assert_eq!(
        labels,
        [
            "shelf/z",
            "widget/low/z",
            "widget/top/a",
            "note/a#remark-2",
            "note/b",
            "note/b#remark-1",
            "memo/a",
        ]
    );
}
