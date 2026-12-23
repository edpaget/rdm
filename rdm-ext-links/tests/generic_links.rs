//! Link checking, backlinks and resolution over a registry holding only
//! made-up kinds: nothing here names a kind rdm itself stores.

use rdm_core::error::Error;
use rdm_ext_links::ops::{
    BacklinkEntry, BacklinkRef, BacklinkTarget, ReferringDoc, Resolved, check_document,
    check_project, project_edges, resolve_link,
};
use rdm_kernel::FrontmatterError;
use rdm_kernel::ViewError;
use rdm_kernel::kind::{
    Alias, AliasForm, Backlink, DocRef, FieldCommit, KindHooks, KindRegistry, KindSpec, Layout,
    Parts, ReferenceField, Roles,
};
use rdm_kernel::link::Link;
use rdm_kernel::store::{MemoryStore, RelPath, Store};

const NO_ROLES: Roles = Roles {
    title: None,
    status: None,
    searchable: false,
    ref_keys: &[],
    commit: None,
    statuses: &[],
};

/// Shelves.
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
    hooks: KindHooks::NONE,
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
        form: AliasForm::U32 { field: "n" },
    }],
    roles: Roles {
        commit: Some("stamp"),
        statuses: &[],
        ..NO_ROLES
    },
    references: &[],
    view_check: None,
    hooks: KindHooks::NONE,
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
    hooks: KindHooks::NONE,
    parts: Some(Parts {
        field: "remarks",
        name: "remark",
        number: "n",
        body: "text",
        fragment: Some("r"),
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
    hooks: KindHooks::NONE,
    parts: None,
};

/// Tickets, whose typed view refuses a ticket marked `bad: true`.
const TICKET: KindSpec = KindSpec {
    name: "ticket",
    id: "{ticket}",
    layouts: &[Layout {
        name: "active",
        template: "projects/{project}/tickets/{ticket}.md",
    }],
    aliases: &[],
    roles: NO_ROLES,
    references: &[],
    view_check: Some(ticket_check),
    hooks: KindHooks {
        missing: Some(ticket_missing),
        commit_refs: Some(ticket_commits),
        describe: None,
        declared_keys: None,
    },
    parts: None,
};

/// The error [`ticket_check`] refuses the ticket at `path` with.
/// [`rdm_ext_links::ops::backlinks`] over the edges of the project as it is.
fn backlinks(
    kinds: &KindRegistry,
    store: &MemoryStore,
    project: &str,
    target: &BacklinkTarget,
) -> rdm_ext_links::Result<Vec<BacklinkEntry>> {
    let table = project_edges(kinds, store, project)?;
    rdm_ext_links::ops::backlinks(kinds, store, &table, project, target)
}

fn ticket_refusal(path: &str) -> Error {
    Error::FrontmatterParse(FrontmatterError::new("a bad ticket", None).in_document(path))
}

/// The ticket view's check: it refuses a ticket marked `bad: true` with
/// one of rdm-core's own errors, as rdm's typed views do.
fn ticket_check(path: &RelPath, text: &str) -> Result<(), ViewError> {
    if text.contains("\nbad: true\n") {
        return Err(ViewError::new(ticket_refusal(path.as_str())));
    }
    Ok(())
}

/// The tickets' not-found error, one of rdm-core's own.
fn ticket_missing(doc: &DocRef) -> ViewError {
    ViewError::new(Error::DocumentNotFound(format!("ticket {}", doc.id())))
}

/// The commit a ticket's `fixed_in:` line names.
fn ticket_commits(_: &RelPath, text: &str) -> Result<Vec<FieldCommit>, ViewError> {
    Ok(text
        .lines()
        .filter_map(|line| line.strip_prefix("fixed_in: "))
        .map(|rev| FieldCommit {
            field: "fixed_in",
            part: None,
            rev: rev.to_string(),
        })
        .collect())
}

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

/// A store holding project `p` and `files`, relative to `projects/p/`.
fn store_with(files: &[(&str, &str)]) -> MemoryStore {
    let mut store = MemoryStore::new();
    let mut put = |path: &str, text: &str| {
        store
            .write(&RelPath::new(path).unwrap(), text.to_string())
            .unwrap();
    };
    put("projects/p/project.md", "---\nname: p\ntitle: P\n---\n");
    for (path, text) in files {
        put(&format!("projects/p/{path}"), text);
    }
    store
}

/// The labels of the documents a report's dangling links are in, in order.
fn dangling_in(report: &rdm_ext_links::ops::LinkCheckReport) -> Vec<String> {
    report.dangling.iter().map(|d| d.document.label()).collect()
}

#[test]
fn check_project_walks_contained_documents_after_their_container_in_alias_order() {
    let kinds = registry();
    let dangling = "[x](rdm:memo/gone)";
    let store = store_with(&[
        (
            "shelves/top/shelf.md",
            &format!("---\nt: 1\n---\n{dangling}\n"),
        ),
        (
            "shelves/top/a.md",
            &format!("---\nn: 10\n---\n{dangling}\n"),
        ),
        ("shelves/top/b.md", &format!("---\nn: 2\n---\n{dangling}\n")),
        (
            "shelves/low/shelf.md",
            &format!("---\nt: 1\n---\n{dangling}\n"),
        ),
        ("shelves/low/c.md", &format!("---\nn: 1\n---\n{dangling}\n")),
        // A widget whose shelf has no shelf document is not walked.
        (
            "shelves/none/d.md",
            &format!("---\nn: 1\n---\n{dangling}\n"),
        ),
        ("memos/m.md", &format!("---\nt: 1\n---\n{dangling}\n")),
    ]);
    let report = check_project(&kinds, &store, "p").unwrap();
    assert_eq!(
        dangling_in(&report),
        [
            "shelf/low",
            "widget/low/c",
            "shelf/top",
            "widget/top/b",
            "widget/top/a",
            "memo/m",
        ]
    );
}

#[test]
fn check_project_checks_every_part_body() {
    let kinds = registry();
    let store = store_with(&[(
        "notes/n1.md",
        "---\nremarks:\n- n: 2\n  text: See [x](rdm:memo/gone).\n- n: 1\n  text: And [y](rdm:bad/link).\n---\nBody [z](rdm:memo/also-gone).\n",
    )]);
    let report = check_project(&kinds, &store, "p").unwrap();
    assert_eq!(dangling_in(&report), ["note/n1", "note/n1#remark-2"]);
    let diagnostics: Vec<String> = report
        .diagnostics
        .iter()
        .map(|d| d.document.label())
        .collect();
    assert_eq!(diagnostics, ["note/n1#remark-1"]);
}

#[test]
fn a_link_to_a_part_exists_when_its_document_has_that_part() {
    let kinds = registry();
    let store = store_with(&[
        (
            "notes/n1.md",
            "---\nremarks:\n- n: 2\n  text: Some text.\n- n: 5\n---\nBody.\n",
        ),
        (
            "memos/m.md",
            "---\nt: 1\n---\n[a](rdm:note/n1) [b](rdm:note/n1#r2) [c](rdm:note/n1#r5) [d](rdm:note/n1#r3) [e](rdm:note/gone#r2) [f](rdm:note/n1#x)\n",
        ),
    ]);
    let link = |part| Link::Part {
        doc: DocRef::new("note", "n1"),
        fragment: "r",
        part,
    };
    // A part with no body is a part all the same.
    for (part, exists) in [(2, true), (5, true), (3, false)] {
        assert_eq!(
            resolve_link(&kinds, &store, "p", None, &link(part)).unwrap(),
            Resolved::Item {
                target: DocRef::new("note", "n1"),
                exists,
            },
            "{part}"
        );
    }

    let report = check_project(&kinds, &store, "p").unwrap();
    let dangling: Vec<(&str, &str)> = report
        .dangling
        .iter()
        .map(|d| (d.uri.as_str(), d.target.as_str()))
        .collect();
    assert_eq!(
        dangling,
        [
            ("rdm:note/n1#r3", "note/n1#r3"),
            ("rdm:note/gone#r2", "note/gone#r2"),
        ]
    );
    let malformed: Vec<&str> = report
        .diagnostics
        .iter()
        .map(|d| d.diagnostic.uri.as_str())
        .collect();
    assert_eq!(malformed, ["rdm:note/n1#x"]);

    // Every link to the note or one of its remarks refers to the note.
    let entries = backlinks(
        &kinds,
        &store,
        "p",
        &BacklinkTarget::Item(DocRef::new("note", "n1")),
    )
    .unwrap();
    let documents: Vec<String> = entries.iter().map(|e| e.document.label()).collect();
    assert_eq!(documents, ["memo/m"; 4]);
}

#[test]
fn a_floating_code_link_resolves_at_the_commit_role() {
    let kinds = registry();
    let store = store_with(&[
        ("shelves/top/shelf.md", "---\nt: 1\n---\n"),
        (
            "shelves/top/bolt.md",
            "---\nn: 1\nstamp: abc1234\n---\n[a](rdm:src/a.rs) [b](rdm:src/b.rs@def5678)\n",
        ),
        ("memos/m.md", "---\nt: 1\n---\n[a](rdm:src/a.rs)\n"),
    ]);
    let report = check_document(&kinds, &store, "p", &DocRef::new("widget", "top/bolt")).unwrap();
    let revs: Vec<Option<&str>> = report
        .code_links
        .iter()
        .map(|link| link.rev.as_deref())
        .collect();
    assert_eq!(revs, [Some("abc1234"), Some("def5678")]);
    // A kind with no commit role resolves a floating link at no revision.
    let report = check_document(&kinds, &store, "p", &DocRef::new("memo", "m")).unwrap();
    assert_eq!(report.code_links[0].rev, None);
}

#[test]
fn resolve_link_resolves_an_aliased_id() {
    let kinds = registry();
    let store = store_with(&[
        ("shelves/top/shelf.md", "---\nt: 1\n---\n"),
        ("shelves/top/bolt.md", "---\nn: 7\n---\n"),
    ]);
    let resolve = |id: &str| {
        let link = Link::Doc(DocRef::new("widget", format!("top/{id}")));
        resolve_link(&kinds, &store, "p", None, &link).unwrap()
    };
    for (id, exists) in [("7", true), ("bolt", true), ("8", false), ("nut", false)] {
        assert_eq!(
            resolve(id),
            Resolved::Item {
                target: DocRef::new("widget", format!("top/{id}")),
                exists,
            },
            "{id}"
        );
    }
    // An unregistered kind is broken, not missing.
    let gadget = Link::Doc(DocRef::new("gadget", "g"));
    assert!(matches!(
        resolve_link(&kinds, &store, "p", None, &gadget).unwrap(),
        Resolved::Broken { .. }
    ));
}

#[test]
fn resolve_link_resolves_an_aliased_id_whose_container_document_is_missing() {
    let kinds = registry();
    // The widget's shelf directory holds no shelf document.
    let store = store_with(&[("shelves/top/bolt.md", "---\nn: 7\n---\n")]);
    for (id, exists) in [("7", true), ("bolt", true), ("8", false)] {
        let target = DocRef::new("widget", format!("top/{id}"));
        let link = Link::Doc(target.clone());
        assert_eq!(
            resolve_link(&kinds, &store, "p", None, &link).unwrap(),
            Resolved::Item { target, exists },
            "{id}"
        );
    }
}

/// A widget, two notes about it (one through a waypoint field, one through
/// a hidden one), a remark linking it, and a memo following the waypoint
/// note.
fn backlink_store() -> MemoryStore {
    store_with(&[
        ("shelves/top/shelf.md", "---\nt: 1\n---\n"),
        ("shelves/top/bolt.md", "---\nn: 3\n---\n"),
        (
            "notes/n1.md",
            "---\nabout: widget/top/bolt\nremarks:\n- n: 1\n  text: On [it](rdm:widget/top/3).\n---\n",
        ),
        ("notes/n2.md", "---\nsee: widget/top/bolt\n---\n"),
        ("memos/m1.md", "---\nfollows: note/n1\n---\n"),
        ("memos/m2.md", "---\nfollows: rdm:note/n2\n---\n"),
    ])
}

#[test]
fn backlinks_list_waypoint_and_onward_fields_and_the_hop() {
    let kinds = registry();
    let store = backlink_store();
    let target = BacklinkTarget::Item(DocRef::new("widget", "top/3"));
    let entries = backlinks(&kinds, &store, "p", &target).unwrap();
    let found: Vec<(String, Option<String>)> = entries
        .iter()
        .map(|entry| {
            let via = match &entry.reference {
                BacklinkRef::Field { field, via } => Some(format!(
                    "{field}{}",
                    via.as_ref()
                        .map(|doc| format!(" via {doc}"))
                        .unwrap_or_default()
                )),
                _ => None,
            };
            (entry.document.label(), via)
        })
        .collect();
    assert_eq!(
        found,
        [
            ("note/n1".to_string(), Some("about".to_string())),
            ("note/n1#remark-1".to_string(), None),
            (
                "memo/m1".to_string(),
                Some("follows via note/n1".to_string())
            ),
        ]
    );
    // The waypoint note itself lists the memo following it, directly.
    let note = BacklinkTarget::Item(DocRef::new("note", "n1"));
    let entries = backlinks(&kinds, &store, "p", &note).unwrap();
    let labels: Vec<String> = entries.iter().map(|e| e.document.label()).collect();
    assert_eq!(labels, ["memo/m1"]);
}

#[test]
fn backlinks_ignore_a_hidden_reference_field() {
    let kinds = registry();
    let store = backlink_store();
    let target = BacklinkTarget::Item(DocRef::new("widget", "top/bolt"));
    let entries = backlinks(&kinds, &store, "p", &target).unwrap();
    assert!(
        entries
            .iter()
            .all(|entry| entry.document.doc() != &DocRef::new("note", "n2")),
        "{entries:?}"
    );
    // A memo following the note that refers only through a hidden field is
    // not reached either.
    assert!(
        entries
            .iter()
            .all(|entry| entry.document.doc() != &DocRef::new("memo", "m2")),
        "{entries:?}"
    );
}

#[test]
fn an_undeclared_or_contributed_link_is_a_backlink() {
    use rdm_kernel::kind::ContributedField;
    let mut kinds = registry();
    let blocks = ContributedField {
        extension: "acme",
        field: "acme_blocks",
        rel: Some("blocks"),
    };
    kinds.contribute("note", blocks).unwrap();
    let store = store_with(&[
        ("shelves/top/shelf.md", "---\nt: 1\n---\n"),
        // `stamp` is the widget kind's own field, so a link there is not one.
        (
            "shelves/top/bolt.md",
            "---\nn: 3\nstamp: rdm:widget/top/bolt\n---\n",
        ),
        (
            "notes/n1.md",
            "---\nacme_blocks:\n- rdm:widget/top/3\n- rdm:widget/top/bolt\nextra:\n  \
             deep: [rdm:widget/top/bolt]\nremarks:\n- n: 1\n  text: None.\n  see_also: \
             rdm:widget/top/bolt\n---\n",
        ),
        ("memos/m1.md", "---\nfollows: note/n1\n---\n"),
    ]);
    let target = BacklinkTarget::Item(DocRef::new("widget", "top/bolt"));
    let entries = backlinks(&kinds, &store, "p", &target).unwrap();
    let field = |field: &'static str| BacklinkEntry {
        document: referring(&kinds, "note", "n1", None),
        reference: BacklinkRef::Field {
            field: field.into(),
            via: None,
        },
    };
    // Once for each key, not from the remark, and with no hop to the memo
    // that follows the note.
    assert_eq!(entries, [field("acme_blocks"), field("extra")]);
}

#[test]
fn check_document_of_a_missing_document_without_a_hook_is_document_not_found() {
    let kinds = registry();
    let store = store_with(&[("shelves/top/shelf.md", "---\nt: 1\n---\n")]);
    for doc in [
        DocRef::new("memo", "nope"),
        DocRef::new("widget", "top/nope"),
        DocRef::new("widget", "top/9"),
    ] {
        let err = check_document(&kinds, &store, "p", &doc).unwrap_err();
        assert!(
            matches!(&err, rdm_ext_links::Error::Core(Error::DocumentNotFound(label)) if *label == doc.label()),
            "{doc}: {err:?}"
        );
    }
}

#[test]
fn a_kind_declares_its_not_found_error_and_its_commit_references() {
    let mut kinds = registry();
    kinds.register(TICKET).unwrap();
    let store = store_with(&[("tickets/fixed.md", "---\nfixed_in: abc1234\n---\nBody.\n")]);

    // The hook's own error comes back, not the generic one (which names
    // `ticket/nope`).
    let err = check_document(&kinds, &store, "p", &DocRef::new("ticket", "nope")).unwrap_err();
    assert!(
        matches!(&err, rdm_ext_links::Error::Core(Error::DocumentNotFound(id)) if id == "ticket nope"),
        "{err:?}"
    );

    let commit = BacklinkTarget::Commit {
        rev: "abc1234".to_string(),
    };
    let entries = backlinks(&kinds, &store, "p", &commit).unwrap();
    assert_eq!(entries.len(), 1, "{entries:?}");
    assert_eq!(entries[0].document.label(), "ticket/fixed");
    assert_eq!(
        entries[0].reference,
        BacklinkRef::Field {
            field: "fixed_in".into(),
            via: None
        }
    );
    let report = check_project(&kinds, &store, "p").unwrap();
    let revs: Vec<&str> = report.commit_links.iter().map(|c| c.rev.as_str()).collect();
    assert_eq!(revs, ["abc1234"]);
}

#[test]
fn a_document_its_view_refuses_fails_link_check_and_backlinks() {
    let mut kinds = registry();
    kinds.register(TICKET).unwrap();
    let mut files = vec![
        ("shelves/top/shelf.md", "---\nt: 1\n---\n"),
        ("shelves/top/bolt.md", "---\nn: 3\n---\n"),
        (
            "tickets/fine.md",
            "---\nbad: false\n---\nOn [it](rdm:widget/top/bolt) at [c](rdm:src@abc1234).\n",
        ),
    ];
    let widget = BacklinkTarget::Item(DocRef::new("widget", "top/bolt"));
    let commit = BacklinkTarget::Commit {
        rev: "abc1234".to_string(),
    };

    // A ticket the view accepts is walked like any other document.
    let store = store_with(&files);
    check_project(&kinds, &store, "p").unwrap();
    for target in [&widget, &commit] {
        let entries = backlinks(&kinds, &store, "p", target).unwrap();
        let labels: Vec<String> = entries.iter().map(|e| e.document.label()).collect();
        assert_eq!(labels, ["ticket/fine"], "{target:?}");
    }

    // One the view refuses fails each of them with the view's own error.
    files.push((
        "tickets/worn.md",
        "---\nbad: true\n---\nOn [it](rdm:widget/top/bolt).\n",
    ));
    let store = store_with(&files);
    let expected = ticket_refusal("projects/p/tickets/worn.md").to_string();
    let refusals = [
        ("check_project", check_project(&kinds, &store, "p").err()),
        (
            "item backlinks",
            backlinks(&kinds, &store, "p", &widget).err(),
        ),
        (
            "commit backlinks",
            backlinks(&kinds, &store, "p", &commit).err(),
        ),
    ];
    for (read, err) in refusals {
        let err = err.unwrap_or_else(|| panic!("{read} read past the refused ticket"));
        assert!(
            matches!(err, rdm_ext_links::Error::Core(Error::FrontmatterParse(_))),
            "{read}: {err:?}"
        );
        assert_eq!(err.to_string(), expected, "{read}");
    }
}
