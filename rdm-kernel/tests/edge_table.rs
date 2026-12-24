//! The edge table over made-up kinds: one read returns every edge of a
//! project, filtered reads return exactly the matching subset, undeclared
//! `rdm:` values are edges, and edges inside a part carry its number.

use std::ops::Range;

use rdm_kernel::edge::{
    Edge, EdgeFilter, EdgeTable, FieldPath, LINKS_TO, Locator, PathSegment, REFERS_TO,
    document_edges,
};
use rdm_kernel::error::{Error, Result, ViewError};
use rdm_kernel::kind::{
    Backlink, ContributedField, DocRef, KindHooks, KindRegistry, KindSpec, Layout, Parts,
    ReferenceField, Roles,
};
use rdm_kernel::link::{CodeFragment, Link};
use rdm_kernel::store::{MemoryStore, RelPath, Store};

const WIDGET: KindSpec = KindSpec {
    name: "widget",
    id: "{shelf}/{widget}",
    layouts: &[
        Layout {
            name: "active",
            template: "projects/{project}/shelves/{shelf}/{widget}.md",
        },
        Layout {
            name: "archive",
            template: "projects/{project}/old/{shelf}/{widget}.md",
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
    references: &[ReferenceField {
        field: "parts",
        rel: "contains",
        relative: "gadget/{shelf}/{value}",
        backlinks: Backlink::Hidden,
        link_floor: false,
    }],
    view_check: None,
    hooks: KindHooks::NONE,
    parts: Some(Parts {
        field: "notes",
        name: "note",
        number: "n",
        body: "text",
        fragment: None,
    }),
};

const GADGET: KindSpec = KindSpec {
    name: "gadget",
    id: "{shelf}/{gadget}",
    layouts: &[Layout {
        name: "active",
        template: "projects/{project}/gadgets/{shelf}/{gadget}.md",
    }],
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

fn registry_of(specs: &[KindSpec]) -> KindRegistry {
    let mut registry = KindRegistry::new();
    for spec in specs {
        registry.register(*spec).unwrap();
    }
    registry
}

fn registry() -> KindRegistry {
    registry_of(&[WIDGET, GADGET])
}

fn put(store: &mut MemoryStore, path: &str, content: &str) {
    store
        .write(&RelPath::new(path).unwrap(), content.to_string())
        .unwrap();
}

const WIDGET_A: &str = "---
parts:
- bolt
- rdm:gadget/top/nut
- rdm:nope/x
see_also: rdm:gadget/top/a
notes:
- n: 3
  see: rdm:gadget/top/c
- n: 7
  text: Note [d](rdm:gadget/top/d).
---

Body [a](rdm:gadget/top/a), [code](rdm:src/a.rs@abc1234#L2), [c](rdm:src@abc1234).
";

const WIDGET_B: &str = "---
parts: nut
---

To [a](rdm:widget/top/a).
";

const GADGET_A: &str = "---
title: A
---

Back to [w](rdm:widget/top/a).
";

/// Project `p` (widgets `top/a` and `top/b`, gadget `top/a`, and an
/// archived widget), and project `q` (widget `top/z`).
fn store() -> MemoryStore {
    let mut store = MemoryStore::new();
    put(&mut store, "projects/p/shelves/top/a.md", WIDGET_A);
    put(&mut store, "projects/p/shelves/top/b.md", WIDGET_B);
    put(&mut store, "projects/p/gadgets/top/a.md", GADGET_A);
    put(
        &mut store,
        "projects/p/old/top/gone.md",
        "---\nparts: [bolt]\n---\n\n[a](rdm:gadget/top/a)\n",
    );
    put(
        &mut store,
        "projects/q/shelves/top/z.md",
        "---\nparts: [bolt]\n---\n\n[a](rdm:gadget/top/a)\n",
    );
    store
}

fn doc(kind: &str, id: &str) -> DocRef {
    DocRef::new(kind, id)
}

fn to(kind: &str, id: &str) -> Link {
    Link::Doc(doc(kind, id))
}

fn path(segments: &[&str]) -> FieldPath {
    FieldPath::new(
        segments
            .iter()
            .map(|s| match s.parse::<usize>() {
                Ok(index) => PathSegment::Index(index),
                Err(_) => PathSegment::Key((*s).to_string()),
            })
            .collect(),
    )
}

/// The byte range of `needle` in the body of `text`.
fn range_in_body(text: &str, needle: &str) -> Range<usize> {
    let body = &text[text.find("\n---\n").unwrap() + 6..];
    let start = body.find(needle).unwrap();
    start..start + needle.len()
}

fn body(source: &DocRef, target: Link, byte_range: Range<usize>) -> Edge {
    Edge {
        source: source.clone(),
        target,
        rel: LINKS_TO,
        locator: Locator::Body { byte_range },
    }
}

fn field(source: &DocRef, target: Link, rel: &'static str, at: &[&str], part: Option<u32>) -> Edge {
    Edge {
        source: source.clone(),
        target,
        rel,
        locator: Locator::Field {
            path: path(at),
            part,
        },
    }
}

/// Every edge of project `p`, in table order.
fn expected_p() -> Vec<Edge> {
    let a = doc("widget", "top/a");
    let b = doc("widget", "top/b");
    let ga = doc("gadget", "top/a");
    let note = "Note [d](rdm:gadget/top/d).";
    vec![
        body(
            &a,
            to("gadget", "top/a"),
            range_in_body(WIDGET_A, "[a](rdm:gadget/top/a)"),
        ),
        body(
            &a,
            Link::Code {
                path: "a.rs".to_string(),
                rev: Some("abc1234".to_string()),
                fragment: Some(CodeFragment::Lines(2, None)),
            },
            range_in_body(WIDGET_A, "[code](rdm:src/a.rs@abc1234#L2)"),
        ),
        body(
            &a,
            Link::Commit {
                rev: "abc1234".to_string(),
            },
            range_in_body(WIDGET_A, "[c](rdm:src@abc1234)"),
        ),
        field(
            &a,
            to("gadget", "top/bolt"),
            "contains",
            &["parts", "0"],
            None,
        ),
        field(
            &a,
            to("gadget", "top/nut"),
            "contains",
            &["parts", "1"],
            None,
        ),
        field(&a, to("gadget", "top/a"), REFERS_TO, &["see_also"], None),
        field(
            &a,
            to("gadget", "top/c"),
            REFERS_TO,
            &["notes", "0", "see"],
            Some(3),
        ),
        Edge {
            source: a.clone(),
            target: to("gadget", "top/d"),
            rel: LINKS_TO,
            locator: Locator::Part {
                number: 7,
                byte_range: 5..note.len() - 1,
            },
        },
        body(
            &b,
            to("widget", "top/a"),
            range_in_body(WIDGET_B, "[a](rdm:widget/top/a)"),
        ),
        field(&b, to("gadget", "top/nut"), "contains", &["parts"], None),
        body(
            &ga,
            to("widget", "top/a"),
            range_in_body(GADGET_A, "[w](rdm:widget/top/a)"),
        ),
    ]
}

#[test]
fn one_read_returns_every_edge_of_a_project() -> Result<()> {
    let table = EdgeTable::build(&registry(), &store(), "p")?;
    let all: Vec<Edge> = table
        .read(&EdgeFilter::new())
        .into_iter()
        .cloned()
        .collect();
    assert_eq!(all, expected_p());
    assert_eq!(table.edges(), expected_p().as_slice());
    assert!(all.iter().all(|edge| edge.source.id() != "top/z"));
    Ok(())
}

#[test]
fn filtered_reads_return_exactly_the_matching_subset() -> Result<()> {
    let table = EdgeTable::build(&registry(), &store(), "p")?;
    let all = table.edges();
    let is_src = |edge: &Edge| matches!(edge.target, Link::Code { .. } | Link::Commit { .. });
    let under = |edge: &Edge, key: &str| match &edge.locator {
        Locator::Field { path, .. } => {
            path.segments().first() == Some(&PathSegment::Key(key.to_string()))
        }
        _ => false,
    };
    type Check = Box<dyn Fn(&Edge) -> bool>;
    let cases: Vec<(EdgeFilter, Check)> = vec![
        (
            EdgeFilter::new().source_kind("gadget"),
            Box::new(|e: &Edge| e.source.kind() == "gadget"),
        ),
        (
            EdgeFilter::new().target_kind("widget"),
            Box::new(|e: &Edge| matches!(&e.target, Link::Doc(d) if d.kind() == "widget")),
        ),
        (EdgeFilter::new().target_kind("src"), Box::new(is_src)),
        (
            EdgeFilter::new().rel("contains"),
            Box::new(|e: &Edge| e.rel == "contains"),
        ),
        (
            EdgeFilter::new().rel(LINKS_TO),
            Box::new(|e: &Edge| e.rel == "links-to"),
        ),
        (
            EdgeFilter::new().rel(REFERS_TO),
            Box::new(|e: &Edge| e.rel == "refers-to"),
        ),
        (
            EdgeFilter::new().field("notes"),
            Box::new(move |e: &Edge| under(e, "notes")),
        ),
        (
            EdgeFilter::new()
                .source_kind("widget")
                .target_kind("widget"),
            Box::new(|e: &Edge| {
                e.source.kind() == "widget"
                    && matches!(&e.target, Link::Doc(d) if d.kind() == "widget")
            }),
        ),
        (
            EdgeFilter::new().rel(LINKS_TO).target_kind("gadget"),
            Box::new(|e: &Edge| {
                e.rel == "links-to" && matches!(&e.target, Link::Doc(d) if d.kind() == "gadget")
            }),
        ),
        (
            EdgeFilter::new().field("parts").field("see_also"),
            Box::new(move |e: &Edge| under(e, "parts") || under(e, "see_also")),
        ),
    ];
    for (filter, check) in cases {
        let read: Vec<&Edge> = table.read(&filter);
        let expected: Vec<&Edge> = all.iter().filter(|e| check(e)).collect();
        assert!(!expected.is_empty(), "{filter:?}");
        assert_eq!(read, expected, "{filter:?}");
    }
    let by_field = table.read(&EdgeFilter::new().field("notes"));
    assert!(
        by_field
            .iter()
            .all(|e| matches!(e.locator, Locator::Field { .. })),
        "{by_field:?}"
    );
    Ok(())
}

#[test]
fn a_link_to_a_part_is_an_edge_to_its_document() -> Result<()> {
    let linkable = KindSpec {
        parts: Some(Parts {
            fragment: Some("n"),
            ..WIDGET.parts.unwrap()
        }),
        ..WIDGET
    };
    let mut store = MemoryStore::new();
    put(
        &mut store,
        "projects/p/gadgets/top/a.md",
        "---\nsee: rdm:widget/top/a#n7\n---\n\n[b](rdm:widget/top/a#n3) [not one](rdm:widget/top/a#x)\n",
    );
    let table = EdgeTable::build(&registry_of(&[linkable, GADGET]), &store, "p")?;
    let targets: Vec<String> = table.edges().iter().map(|e| e.target.to_string()).collect();
    assert_eq!(targets, ["rdm:widget/top/a#n3", "rdm:widget/top/a#n7"]);
    for edge in table.edges() {
        assert_eq!(edge.target.doc(), Some(&doc("widget", "top/a")));
        assert_eq!(edge.target_kind(), "widget");
    }
    assert_eq!(
        table.read(&EdgeFilter::new().target_kind("widget")).len(),
        2
    );
    Ok(())
}

#[test]
fn build_for_reads_only_the_named_kinds() -> Result<()> {
    let mut store = store();
    put(
        &mut store,
        "projects/p/gadgets/top/broken.md",
        "---\ntitle: [unclosed\n---\n",
    );
    let registry = registry();
    let widgets = EdgeTable::build_for(&registry, &store, "p", &["widget", "nope"])?;
    let expected: Vec<Edge> = expected_p()
        .into_iter()
        .filter(|e| e.source.kind() == "widget")
        .collect();
    assert_eq!(widgets.edges(), expected.as_slice());
    assert!(EdgeTable::build(&registry, &store, "p").is_err());
    Ok(())
}

/// Refuses a document whose text mentions `refuse`.
fn refuse_marked(path: &RelPath, text: &str) -> std::result::Result<(), ViewError> {
    if text.contains("refuse") {
        Err(ViewError::new(Error::InvalidPath(
            path.as_str().to_string(),
        )))
    } else {
        Ok(())
    }
}

#[test]
fn a_document_its_kind_refuses_fails_the_read() {
    let mut checked = GADGET;
    checked.view_check = Some(refuse_marked);
    let refusing = registry_of(&[WIDGET, checked]);
    let mut store = store();
    put(
        &mut store,
        "projects/p/gadgets/top/bad.md",
        "---\ntitle: refuse\n---\n",
    );
    assert!(matches!(
        EdgeTable::build(&refusing, &store, "p"),
        Err(Error::ViewRefused(refusal))
            if matches!(
                refusal.get_ref().downcast_ref::<Error>(),
                Some(Error::InvalidPath(path)) if path == "projects/p/gadgets/top/bad.md"
            )
    ));

    let mut store = self::store();
    put(
        &mut store,
        "projects/p/gadgets/top/bad.md",
        "---\ntitle: [unclosed\n---\n",
    );
    let Err(Error::FrontmatterParse(problem)) = EdgeTable::build(&registry(), &store, "p") else {
        panic!("expected a frontmatter error");
    };
    assert!(
        problem
            .to_string()
            .starts_with("projects/p/gadgets/top/bad.md: "),
        "{problem}"
    );
}

#[test]
fn an_rdm_link_in_an_undeclared_field_is_an_edge() -> Result<()> {
    let source = doc("gadget", "top/x");
    let text = "---
see_also: rdm:gadget/top/a
extra:
  refs:
  - rdm:gadget/top/b
  - see rdm:gadget/top/a
landed: rdm:src@abc1234
broken: rdm:nope/x
count: 3
---
";
    let edges = document_edges(&registry(), &source, text)?;
    assert_eq!(
        edges,
        vec![
            field(
                &source,
                to("gadget", "top/a"),
                REFERS_TO,
                &["see_also"],
                None
            ),
            field(
                &source,
                to("gadget", "top/b"),
                REFERS_TO,
                &["extra", "refs", "0"],
                None
            ),
            field(
                &source,
                Link::Commit {
                    rev: "abc1234".to_string()
                },
                REFERS_TO,
                &["landed"],
                None
            ),
        ]
    );
    Ok(())
}

#[test]
fn edges_inside_a_part_carry_its_number() -> Result<()> {
    let source = doc("widget", "top/a");
    let edges = document_edges(&registry(), &source, WIDGET_A)?;
    let in_parts: Vec<(Option<u32>, Locator)> = edges
        .iter()
        .filter(|e| e.part().is_some())
        .map(|e| (e.part(), e.locator.clone()))
        .collect();
    let note = "Note [d](rdm:gadget/top/d).";
    assert_eq!(
        in_parts,
        vec![
            (
                Some(3),
                Locator::Field {
                    path: path(&["notes", "0", "see"]),
                    part: Some(3),
                }
            ),
            (
                Some(7),
                Locator::Part {
                    number: 7,
                    byte_range: 5..note.len() - 1,
                }
            ),
        ]
    );
    assert_eq!(&note[5..note.len() - 1], "[d](rdm:gadget/top/d)");

    let unnumbered = "---
notes:
- text: '[d](rdm:gadget/top/d)'
- n: x
  see: rdm:gadget/top/f
---
";
    let edges = document_edges(&registry(), &source, unnumbered)?;
    assert_eq!(
        edges,
        vec![field(
            &source,
            to("gadget", "top/f"),
            REFERS_TO,
            &["notes", "1", "see"],
            None
        )]
    );
    Ok(())
}

/// A gadget with links in fields its kind does not declare, at any depth.
const CONTRIBUTED: &str = "---
acme_blocks:
- rdm:gadget/top/b
- why: rdm:gadget/top/c
- bolt
acme_weight: rdm:gadget/top/d
see_also: rdm:gadget/top/e
---
";

#[test]
fn a_contributed_reference_field_names_its_edges() {
    let mut registry = registry();
    let blocks = ContributedField {
        extension: "acme-dag",
        field: "acme_blocks",
        rel: Some("blocks"),
    };
    let weight = ContributedField {
        field: "acme_weight",
        rel: None,
        ..blocks
    };
    registry.contribute("gadget", blocks).unwrap();
    registry.contribute("gadget", weight).unwrap();
    let source = doc("gadget", "top/a");
    assert_eq!(
        document_edges(&registry, &source, CONTRIBUTED).unwrap(),
        contributed_edges(&source, "blocks")
    );
    // On another kind the same key is nobody's field.
    let source = doc("widget", "top/a");
    assert_eq!(
        document_edges(&registry, &source, CONTRIBUTED).unwrap(),
        contributed_edges(&source, REFERS_TO)
    );
}

#[test]
fn without_the_contribution_the_same_edges_are_refers_to() {
    let source = doc("gadget", "top/a");
    assert_eq!(
        document_edges(&registry(), &source, CONTRIBUTED).unwrap(),
        contributed_edges(&source, REFERS_TO)
    );
}

fn contributed_edges(source: &DocRef, rel: &'static str) -> Vec<Edge> {
    let to = |id| to("gadget", id);
    vec![
        field(source, to("top/b"), rel, &["acme_blocks", "0"], None),
        field(source, to("top/c"), rel, &["acme_blocks", "1", "why"], None),
        field(source, to("top/d"), REFERS_TO, &["acme_weight"], None),
        field(source, to("top/e"), REFERS_TO, &["see_also"], None),
    ]
}
