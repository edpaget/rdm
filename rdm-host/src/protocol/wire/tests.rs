use super::*;
use crate::event::{EventFailure, Reason, SubscriberFailure};
use crate::extension::ErrorClass;
use rdm_kernel::edge::EdgeFilter;
use serde::de::DeserializeOwned;

/// `value` through JSON text and back.
fn through_json<T: Serialize + DeserializeOwned>(value: &T) -> T {
    let text = serde_json::to_string(value).unwrap();
    serde_json::from_str(&text).unwrap_or_else(|err| panic!("{text}: {err}"))
}

#[test]
fn documents_and_references_round_trip() {
    let doc = DocRef::new("widget", "top/bolt");
    assert_eq!(encode_doc_ref(&doc), "widget/top/bolt");
    assert_eq!(decode_doc_ref("widget/top/bolt").unwrap(), doc);
    assert!(decode_doc_ref("widget").is_err());

    let text = "---\ntitle: A\ntags: [x, y]\nn: 1.10\n---\n\nBody.\n";
    let parsed = Doc::parse(text).unwrap();
    let encoded = encode_doc(&parsed).unwrap();
    assert_eq!(encoded, text);
    assert_eq!(decode_doc(&encoded).unwrap(), parsed);

    let listed = ListedDoc {
        doc: doc.clone(),
        path: RelPath::new("projects/p/widgets/top/bolt.md").unwrap(),
        tags: vec!["x".to_string(), "y".to_string()],
        content: parsed,
    };
    let wire = WireListedDoc::encode(&listed).unwrap();
    assert_eq!(through_json(&wire).decode().unwrap(), listed);
}

fn edges() -> Vec<Edge> {
    let source = DocRef::new("widget", "a");
    let edge = |target: Link, locator: Locator| Edge {
        source: source.clone(),
        target,
        rel: "links-to",
        locator,
    };
    vec![
        edge(
            Link::Doc(DocRef::new("widget", "top/bolt")),
            Locator::Body { byte_range: 4..21 },
        ),
        edge(
            Link::Part {
                doc: DocRef::new("widget", "top/bolt"),
                fragment: "c",
                part: 12,
            },
            Locator::Body { byte_range: 4..25 },
        ),
        edge(
            Link::Code {
                path: "src/lib.rs".to_string(),
                rev: Some("abc1234".to_string()),
                fragment: Some(CodeFragment::Lines(3, Some(9))),
            },
            Locator::Part {
                number: 2,
                byte_range: 0..12,
            },
        ),
        edge(
            Link::Code {
                path: "src/main.rs".to_string(),
                rev: None,
                fragment: Some(CodeFragment::Lines(7, None)),
            },
            Locator::Field {
                path: FieldPath::new(vec![
                    PathSegment::Key("notes".to_string()),
                    PathSegment::Index(0),
                    PathSegment::Key("see.also[1]".to_string()),
                ]),
                part: Some(4),
            },
        ),
        edge(
            Link::Code {
                path: "README".to_string(),
                rev: None,
                fragment: None,
            },
            Locator::Field {
                path: FieldPath::new(vec![PathSegment::Key("depends".to_string())]),
                part: None,
            },
        ),
        edge(
            Link::Code {
                path: "docs/guide.md".to_string(),
                rev: None,
                fragment: Some(CodeFragment::Heading("some-heading".to_string())),
            },
            Locator::Body { byte_range: 0..9 },
        ),
        edge(
            Link::Commit {
                rev: "deadbeef".to_string(),
            },
            Locator::Body { byte_range: 0..1 },
        ),
    ]
}

#[test]
fn every_link_and_locator_round_trips() {
    for edge in edges() {
        let wire = WireEdge::encode(&edge);
        let decoded = through_json(&wire).decode().unwrap();
        assert_eq!(decoded, edge);
        assert!(std::ptr::eq(decoded.rel, intern("links-to")));
    }
}

#[test]
fn a_part_link_on_the_wire_names_its_document_fragment_and_number() {
    let link = Link::Part {
        doc: DocRef::new("widget", "top/bolt"),
        fragment: "c",
        part: 12,
    };
    assert_eq!(
        serde_json::to_value(WireLink::encode(&link)).unwrap(),
        json!({ "part": { "doc": "widget/top/bolt", "fragment": "c", "number": 12 } })
    );
    let zero: WireLink = serde_json::from_value(
        json!({ "part": { "doc": "widget/top/bolt", "fragment": "c", "number": 0 } }),
    )
    .unwrap();
    assert!(zero.decode().is_err());
}

#[test]
fn a_heading_link_on_the_wire_names_its_heading_and_no_lines() {
    let link = Link::Code {
        path: "docs/guide.md".to_string(),
        rev: Some("abc1234".to_string()),
        fragment: Some(CodeFragment::Heading("some-heading".to_string())),
    };
    assert_eq!(
        serde_json::to_value(WireLink::encode(&link)).unwrap(),
        json!({ "code": {
            "path": "docs/guide.md", "rev": "abc1234", "heading": "some-heading",
        } })
    );
    let both: WireLink = serde_json::from_value(json!({ "code": {
        "path": "docs/guide.md", "lines": { "start": 3 }, "heading": "some-heading",
    } }))
    .unwrap();
    assert!(both.decode().is_err());
}

#[test]
fn a_locator_on_the_wire_is_the_edge_list_form_plus_segments() {
    let locator = Locator::Field {
        path: FieldPath::new(vec![
            PathSegment::Key("notes".to_string()),
            PathSegment::Index(0),
        ]),
        part: None,
    };
    assert_eq!(
        encode_locator(&locator),
        json!({ "in": "field", "path": "notes[0]", "segments": ["notes", 0] })
    );
    assert_eq!(
        locator_json(&Locator::Body { byte_range: 1..2 }),
        json!({ "in": "body", "start": 1, "end": 2 })
    );
    assert!(decode_locator(&json!({ "in": "nowhere" })).is_err());
}

#[test]
fn source_listings_round_trip() {
    let file = |path: &str, kind, id: Option<&str>| ListedFile {
        path: path.to_string(),
        kind,
        id: id.map(str::to_string),
    };
    let files = SourceListing::Files(vec![
        file("src/lib.rs", ListedKind::File, Some("abc")),
        file("src/link.rs", ListedKind::Symlink, None),
        file("src/vendor", ListedKind::Gitlink, None),
    ]);
    for listing in [
        SourceListing::RevMissing,
        SourceListing::PathMissing,
        SourceListing::NotADirectory,
        SourceListing::Files(Vec::new()),
        files.clone(),
    ] {
        let wire = WireSourceListing::encode(&listing);
        assert_eq!(through_json(&wire).decode(), listing);
    }
    assert_eq!(
        serde_json::to_value(WireSourceListing::encode(&files)).unwrap(),
        json!({ "listing": "files", "files": [
            { "path": "src/lib.rs", "kind": "file", "id": "abc" },
            { "path": "src/link.rs", "kind": "symlink" },
            { "path": "src/vendor", "kind": "gitlink" },
        ]})
    );
    for (listing, tag) in [
        (SourceListing::RevMissing, "rev-missing"),
        (SourceListing::PathMissing, "path-missing"),
        (SourceListing::NotADirectory, "not-a-directory"),
    ] {
        assert_eq!(
            serde_json::to_value(WireSourceListing::encode(&listing)).unwrap(),
            json!({ "listing": tag })
        );
    }
}

#[test]
fn source_histories_round_trip() {
    let commits = SourceHistory::Commits(vec![
        SourceCommit {
            id: "abc".to_string(),
            paths: vec!["src/lib.rs".to_string(), "src/new.rs".to_string()],
        },
        SourceCommit {
            id: "def".to_string(),
            paths: vec!["src/lib.rs".to_string()],
        },
    ]);
    for (history, expected) in [
        (
            SourceHistory::RevMissing,
            json!({ "history": "rev-missing" }),
        ),
        (
            SourceHistory::Incomplete,
            json!({ "history": "incomplete" }),
        ),
        (
            SourceHistory::Commits(Vec::new()),
            json!({ "history": "commits", "commits": [] }),
        ),
        (
            commits,
            json!({ "history": "commits", "commits": [
                { "id": "abc", "paths": ["src/lib.rs", "src/new.rs"] },
                { "id": "def", "paths": ["src/lib.rs"] },
            ]}),
        ),
    ] {
        let wire = WireSourceHistory::encode(history.clone());
        assert_eq!(serde_json::to_value(&wire).unwrap(), expected);
        assert_eq!(through_json(&wire).decode(), history);
    }
}

#[test]
fn tags_source_entries_worktrees_dir_entries_and_revisions_round_trip() {
    let used = TagUse {
        tag: "ui".to_string(),
        count: 3,
        by_kind: vec![("widget", 2), ("gadget", 1)],
    };
    assert_eq!(through_json(&WireTagUse::encode(&used)).decode(), used);

    for entry in [
        SourceEntry::RevMissing,
        SourceEntry::PathMissing,
        SourceEntry::Blob(vec![0xff, 0xfe, 0x00, b'a']),
        SourceEntry::Blob(Vec::new()),
        SourceEntry::Tree,
        SourceEntry::Gitlink,
    ] {
        let wire = WireSourceEntry::encode(&entry);
        assert_eq!(through_json(&wire).decode().unwrap(), entry);
    }
    assert_eq!(
        serde_json::to_value(WireSourceEntry::encode(&SourceEntry::Blob(b"hi".to_vec()))).unwrap(),
        json!({ "entry": "blob", "base64": "aGk=" })
    );

    let worktree = LinkedWorktree {
        key: "roadmap/x".to_string(),
        branch: "roadmap/x".to_string(),
        path: PathBuf::from("/tmp/wt/x"),
    };
    let wire = WireLinkedWorktree::encode(&worktree).unwrap();
    assert_eq!(through_json(&wire).decode(), worktree);

    for kind in [DirEntryKind::File, DirEntryKind::Dir] {
        let entry = DirEntry {
            name: "a.md".to_string(),
            kind,
        };
        assert_eq!(through_json(&WireDirEntry::encode(&entry)).decode(), entry);
    }

    let revision = Revision {
        sha: "mem-3".to_string(),
        committed_at: "2026-12-12T10:11:12.345Z".parse().unwrap(),
        summary: "Add a".to_string(),
    };
    let wire = WireRevision::encode(&revision);
    assert_eq!(through_json(&wire).decode().unwrap(), revision);
    assert!(
        WireRevision {
            committed_at: "yesterday".to_string(),
            ..wire
        }
        .decode()
        .is_err()
    );
}

#[test]
fn last_changes_round_trip() {
    let revision = Revision {
        sha: "abc".to_string(),
        committed_at: "2026-12-12T10:11:12Z".parse().unwrap(),
        summary: "Add a".to_string(),
    };
    let known = LastChanges::Known(vec![
        LastChange {
            commit: Some(revision),
            uncommitted: false,
        },
        LastChange {
            commit: None,
            uncommitted: true,
        },
    ]);
    for (changes, json) in [
        (LastChanges::NotIndexed, json!({ "state": "not-indexed" })),
        (LastChanges::Reading, json!({ "state": "reading" })),
        (
            known,
            json!({ "state": "known", "docs": [
                { "commit": {
                    "sha": "abc",
                    "committed_at": "2026-12-12T10:11:12+00:00",
                    "summary": "Add a"
                }, "uncommitted": false },
                { "uncommitted": true },
            ] }),
        ),
    ] {
        let wire = WireLastChanges::encode(&changes);
        assert_eq!(serde_json::to_value(&wire).unwrap(), json);
        assert_eq!(through_json(&wire).decode().unwrap(), changes);
    }
    let undated = json!({ "state": "known", "docs": [
        { "commit": { "sha": "abc", "committed_at": "yesterday", "summary": "" },
          "uncommitted": false },
    ] });
    let undated: WireLastChanges = serde_json::from_value(undated).unwrap();
    assert!(undated.decode().is_err());
}

/// A revision's time is written with a numeric offset and every digit it
/// had; `Z` is read as well.
#[test]
fn a_revision_time_crosses_the_wire_with_a_numeric_offset() {
    let revision = Revision {
        sha: "mem-3".to_string(),
        committed_at: "2026-12-12T10:11:12.340Z".parse().unwrap(),
        summary: "Add a".to_string(),
    };
    let wire = WireRevision::encode(&revision);
    assert_eq!(wire.committed_at, "2026-12-12T10:11:12.340+00:00");
    assert_eq!(wire.clone().decode().unwrap(), revision);
    let zulu = WireRevision {
        committed_at: "2026-12-12T10:11:12.340Z".to_string(),
        ..wire
    };
    assert_eq!(zulu.decode().unwrap(), revision);
}

#[cfg(unix)]
#[test]
fn a_path_that_is_not_utf8_does_not_encode() {
    use std::os::unix::ffi::OsStrExt;
    let path = Path::new(std::ffi::OsStr::from_bytes(b"/tmp/\xff"));
    assert!(encode_path(path).is_err());
}

#[test]
fn an_edge_filter_round_trips_and_defaults_to_everything() {
    let filter = EdgeFilter::new()
        .source_kind("widget")
        .target_kind("src")
        .rel("links-to")
        .field("see");
    assert_eq!(through_json(&filter), filter);
    assert_eq!(
        serde_json::from_value::<EdgeFilter>(json!({})).unwrap(),
        EdgeFilter::new()
    );
}

/// A view check that accepts everything.
fn accept(_: &RelPath, _: &str) -> Result<(), ViewError> {
    Ok(())
}

/// A hook naming any missing document.
fn missing(doc: &DocRef) -> ViewError {
    ViewError::new(format!("no {doc}"))
}

#[test]
fn the_registry_round_trips() {
    let mut registry = KindRegistry::new();
    registry
        .register(KindSpec {
            name: "shelf",
            id: "{shelf}",
            layouts: &[Layout {
                name: "active",
                template: "projects/{project}/shelves/{shelf}.md",
            }],
            aliases: &[],
            roles: Roles {
                title: Some("title"),
                status: Some("status"),
                searchable: true,
                ref_keys: &[],
                commit: None,
                statuses: &[],
            },
            references: &[],
            view_check: Some(accept),
            hooks: KindHooks {
                missing: Some(missing),
                ..KindHooks::NONE
            },
            parts: Some(Parts {
                field: "items",
                name: "item",
                number: "n",
                body: "text",
                fragment: None,
            }),
        })
        .unwrap();
    registry
        .register(KindSpec {
            name: "widget",
            id: "{shelf}/{widget}",
            layouts: &[
                Layout {
                    name: "active",
                    template: "projects/{project}/shelves/{shelf}/{widget}.md",
                },
                Layout {
                    name: "archive",
                    template: "projects/{project}/archive/{shelf}/{widget}.md",
                },
            ],
            aliases: &[
                Alias {
                    var: "widget",
                    form: AliasForm::U32 { field: "number" },
                },
                Alias {
                    var: "widget",
                    form: AliasForm::NumberedPrefix { prefix: "w-" },
                },
            ],
            roles: Roles::default(),
            references: &[ReferenceField {
                field: "shelf_ref",
                rel: "on-shelf",
                relative: "shelf/{value}",
                backlinks: Backlink::Hidden,
                link_floor: false,
            }],
            view_check: None,
            hooks: KindHooks::default(),
            parts: None,
        })
        .unwrap();
    registry
        .reserve("change", "a change, not a document")
        .unwrap();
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
    registry.contribute("widget", blocks).unwrap();
    registry.contribute("widget", weight).unwrap();

    let wire = WireRegistry::encode(&registry);
    let value = serde_json::to_value(&wire).unwrap();
    assert!(value["kinds"][0].get("contributed").is_none());
    assert_eq!(
        value["kinds"][1]["contributed"],
        json!([
            { "extension": "acme-dag", "field": "acme_blocks", "rel": "blocks" },
            { "extension": "acme-dag", "field": "acme_weight" },
        ])
    );
    let decoded = through_json(&wire).decode().unwrap();
    assert_eq!(
        decoded.kind("widget").unwrap().contributed(),
        [blocks, weight]
    );
    assert_eq!(WireRegistry::encode(&decoded), wire);
    assert_eq!(decoded.reserved("change"), Some("a change, not a document"));
    assert!(decoded.kind("shelf").unwrap().view_check().is_none());
    assert!(decoded.kind("shelf").unwrap().hooks().missing.is_none());
    assert_eq!(
        decoded
            .doc_path(&DocRef::new("widget", "s/1"), "p")
            .unwrap(),
        registry
            .doc_path(&DocRef::new("widget", "s/1"), "p")
            .unwrap()
    );
}

#[test]
fn a_kind_spec_round_trips_its_link_declarations() {
    let spec = KindSpec {
        name: "widget",
        id: "{shelf}/{widget}",
        layouts: &[Layout {
            name: "active",
            template: "projects/{project}/shelves/{shelf}/{widget}.md",
        }],
        aliases: &[],
        roles: Roles {
            title: None,
            status: None,
            searchable: false,
            ref_keys: &["rack", "slug"],
            commit: Some("stamped"),
            statuses: &[],
        },
        references: &[
            ReferenceField {
                field: "hidden_ref",
                rel: "a",
                relative: "{value}",
                backlinks: Backlink::Hidden,
                link_floor: true,
            },
            ReferenceField {
                field: "waypoint_ref",
                rel: "b",
                relative: "{value}",
                backlinks: Backlink::Waypoint,
                link_floor: false,
            },
            ReferenceField {
                field: "onward_ref",
                rel: "c",
                relative: "{value}",
                backlinks: Backlink::Onward,
                link_floor: false,
            },
        ],
        view_check: None,
        hooks: KindHooks::default(),
        parts: Some(Parts {
            field: "notes",
            name: "note",
            number: "n",
            body: "text",
            fragment: Some("c"),
        }),
    };
    let wire = WireKind::encode(&spec);
    let value = serde_json::to_value(&wire).unwrap();
    assert_eq!(value["roles"]["ref_keys"], json!(["rack", "slug"]));
    assert_eq!(value["roles"]["commit"], "stamped");
    assert_eq!(value["references"][0]["link_floor"], true);
    assert!(value["references"][0].get("backlinks").is_none());
    assert_eq!(value["references"][1]["backlinks"], "waypoint");
    assert_eq!(value["references"][2]["backlinks"], "onward");
    assert_eq!(value["parts"]["name"], "note");
    let decoded = through_json(&wire).decode().unwrap();
    assert_eq!(decoded.roles, spec.roles);
    assert_eq!(decoded.references, spec.references);
    assert_eq!(decoded.parts, spec.parts);

    // Parts from a peer that knows no fragments are not linkable.
    assert_eq!(value["parts"]["fragment"], "c");
    let mut older = value.clone();
    older["parts"].as_object_mut().unwrap().remove("fragment");
    let decoded = serde_json::from_value::<WireKind>(older)
        .unwrap()
        .decode()
        .unwrap();
    assert_eq!(decoded.parts.unwrap().fragment, None);
    let encoded = serde_json::to_value(WireKind::encode(&decoded)).unwrap();
    assert!(encoded["parts"].get("fragment").is_none());

    let mut bad = value.clone();
    bad["references"][1]["backlinks"] = json!("sideways");
    let refused = serde_json::from_value::<WireKind>(bad)
        .unwrap()
        .decode()
        .unwrap_err();
    assert_eq!(refused, "unknown backlinks role `sideways`");
}

#[test]
fn a_kind_spec_round_trips_its_status_values() {
    const STATUSES: &[StatusValue] = &[
        StatusValue {
            value: "fresh",
            stage: Lifecycle::Pending,
        },
        StatusValue {
            value: "checking",
            stage: Lifecycle::NeedsReview,
        },
        StatusValue {
            value: "scrapped",
            stage: Lifecycle::WontFix,
        },
    ];
    let spec = KindSpec {
        name: "widget",
        id: "{widget}",
        layouts: &[Layout {
            name: "active",
            template: "projects/{project}/widgets/{widget}.md",
        }],
        aliases: &[],
        roles: Roles {
            status: Some("status"),
            statuses: STATUSES,
            ..Roles::default()
        },
        references: &[],
        view_check: None,
        hooks: KindHooks::default(),
        parts: None,
    };
    let wire = WireKind::encode(&spec);
    let value = serde_json::to_value(&wire).unwrap();
    assert_eq!(
        value["roles"]["statuses"],
        json!([
            {"value": "fresh", "stage": "pending"},
            {"value": "checking", "stage": "needs-review"},
            {"value": "scrapped", "stage": "wont-fix"},
        ])
    );
    let decoded = through_json(&wire).decode().unwrap();
    assert_eq!(decoded.roles, spec.roles);

    // A kind that declares no statuses encodes none, and one from a peer
    // that sends none decodes with none.
    let bare = KindSpec {
        roles: Roles::default(),
        ..spec
    };
    let value = serde_json::to_value(WireKind::encode(&bare)).unwrap();
    assert!(value["roles"].get("statuses").is_none());
    let decoded = serde_json::from_value::<WireKind>(value)
        .unwrap()
        .decode()
        .unwrap();
    assert!(decoded.roles.statuses.is_empty());
}

#[test]
fn a_0_1_2_kind_decodes_with_default_link_declarations() {
    let wire: WireKind = serde_json::from_value(json!({
        "name": "widget",
        "id": "{widget}",
        "layouts": [{"name": "active", "template": "projects/{project}/widgets/{widget}.md"}],
        "roles": {"title": "title", "searchable": true},
        "references": [{"field": "next", "rel": "precedes", "relative": "widget/{value}"}],
        "parts": {"field": "notes", "number": "n", "body": "text"}
    }))
    .unwrap();
    let spec = wire.decode().unwrap();
    assert!(spec.roles.ref_keys.is_empty());
    assert_eq!(spec.roles.commit, None);
    assert_eq!(spec.references[0].backlinks, Backlink::Hidden);
    assert!(!spec.references[0].link_floor);
    assert_eq!(spec.parts.unwrap().name, "notes");
}

#[test]
fn both_alias_forms_round_trip_and_a_missing_member_is_refused() {
    let spec = KindSpec {
        name: "widget",
        id: "{widget}",
        layouts: &[Layout {
            name: "active",
            template: "projects/{project}/widgets/{widget}.md",
        }],
        aliases: &[
            Alias {
                var: "widget",
                form: AliasForm::U32 { field: "n" },
            },
            Alias {
                var: "widget",
                form: AliasForm::NumberedPrefix { prefix: "w-" },
            },
        ],
        roles: Roles::default(),
        references: &[],
        view_check: None,
        hooks: KindHooks::default(),
        parts: None,
    };
    let wire = WireKind::encode(&spec);
    let value = serde_json::to_value(&wire).unwrap();
    assert_eq!(
        value["aliases"],
        json!([
            {"var": "widget", "form": "u32", "field": "n"},
            {"var": "widget", "form": "numbered-prefix", "prefix": "w-"},
        ])
    );
    assert_eq!(through_json(&wire).decode().unwrap().aliases, spec.aliases);

    for (index, member, refusal) in [
        (0, "field", "alias on `widget`: form `u32` needs a `field`"),
        (
            1,
            "prefix",
            "alias on `widget`: form `numbered-prefix` needs a `prefix`",
        ),
    ] {
        let mut bad = value.clone();
        bad["aliases"][index]
            .as_object_mut()
            .unwrap()
            .remove(member);
        let refused = serde_json::from_value::<WireKind>(bad)
            .unwrap()
            .decode()
            .unwrap_err();
        assert_eq!(refused, refusal);
    }
}

fn kernel_errors() -> Vec<rdm_kernel::Error> {
    use rdm_kernel::Error as K;
    let item = || "task/x".to_string();
    let path = || "tasks/x.md".to_string();
    vec![
        K::Io(std::io::Error::new(std::io::ErrorKind::NotFound, "gone")),
        K::InvalidPath("path must not be empty".to_string()),
        K::Git("fatal: bad object".to_string()),
        K::BodyAtRevisionMissing {
            path: path(),
            sha: "abc".to_string(),
        },
        K::RevisionUnknown {
            sha: "abc".to_string(),
        },
        K::HistoryUnavailable,
        K::StaleWrite {
            item: item(),
            path: path(),
        },
        K::ChangesetPathOverwritten {
            item: item(),
            path: path(),
        },
        K::ChangesetDeletePathRecreated {
            item: item(),
            path: path(),
        },
        K::FrontmatterParse(
            FrontmatterError::new("did not find expected key", Some((3, 7)))
                .in_document("tasks/x.md")
                .at_revision("abc"),
        ),
        K::FrontmatterParse(FrontmatterError::new("not a mapping", None)),
        K::FrontmatterMissing,
        K::InvalidTag("  ".to_string()),
        K::ViewRefused(ViewError::new("a task needs a status")),
        K::InvalidRevisionInput("-x".to_string()),
        K::WriteRefused {
            path: path(),
            reason: "no".to_string(),
        },
        K::PlanRepoBusy { waited_secs: 30 },
    ]
}

fn host_errors() -> Vec<Error> {
    let violations = || {
        vec![Violation {
            pointer: "/a".to_string(),
            problem: "is required".to_string(),
        }]
    };
    let failure = || ExtensionError::new("x.failed", "it failed", ErrorClass::Conflict);
    let mut errors = vec![
        Error::UnknownOperation {
            op: "a.b".to_string(),
        },
        Error::InvalidInput {
            op: "a.b".to_string(),
            violations: violations(),
        },
        Error::InvalidOutput {
            op: "a.b".to_string(),
            violations: violations(),
        },
        Error::Reentrant {
            op: "a.b".to_string(),
            extension: "a".to_string(),
            stack: vec!["a".to_string(), "c".to_string()],
        },
        Error::NestedCallFailed {
            op: "a.b".to_string(),
            nested: "c.d".to_string(),
            source: failure(),
        },
        Error::ReadOnlyOperationWrote {
            op: "a.b".to_string(),
            paths: vec!["x.md".to_string()],
        },
        Error::Extension {
            extension: "a".to_string(),
            op: "a.b".to_string(),
            error: failure(),
        },
        Error::InvalidDocRef {
            doc: "nope/x".to_string(),
        },
        Error::DocumentNotFound {
            doc: "widget/x".to_string(),
        },
        Error::UnknownLayout {
            kind: "widget".to_string(),
            layout: "attic".to_string(),
        },
        Error::NoRepository {
            role: RepoRole::Checkout,
            facet: RepoFacet::Worktrees,
        },
        Error::NoPlanRepo {
            op: "repo.status".to_string(),
        },
        Error::TopLevelOnly {
            op: "repo.commit".to_string(),
        },
        Error::CallNotServed {
            op: "config.set".to_string(),
            reason: "no".to_string(),
        },
        Error::Refused {
            op: "a.b".to_string(),
            event: EventName::Validate,
            failures: vec![EventFailure {
                extension: "guard".to_string(),
                event: EventName::Validate,
                failure: SubscriberFailure::Refused {
                    reasons: vec![Reason {
                        doc: Some("widget/a".to_string()),
                        message: "no".to_string(),
                    }],
                },
            }],
        },
        Error::WriteRefused {
            path: "x.md".to_string(),
            doc: Some("widget/x".to_string()),
        },
        Error::InvalidField {
            doc: "widget/x".to_string(),
            field: "acme_weight".to_string(),
            extension: "acme-dag".to_string(),
            violations: violations(),
        },
        Error::WriteInEvent {
            event: EventName::PreWrite,
        },
        Error::WriteInFragment,
        Error::UnknownSlot {
            slot: "footer".to_string(),
        },
        Error::ExtensionUnavailable {
            extension: "a".to_string(),
            op: "a.b".to_string(),
        },
        Error::DeadlineExceeded {
            extension: "a".to_string(),
            op: "a.b".to_string(),
            deadline_ms: 300,
            elapsed_ms: 301,
        },
        Error::ExtensionCrashed {
            extension: "a".to_string(),
            op: "a.b".to_string(),
            message: "it exited".to_string(),
        },
    ];
    errors.extend(kernel_errors().into_iter().map(Error::Kernel));
    errors
}

#[test]
fn every_host_error_survives_the_wire() {
    for err in host_errors() {
        let wire = WireError::from(&err);
        assert_eq!(
            serde_json::to_value(&wire).unwrap()["code"],
            json!(err.code()),
            "{err:?}"
        );
        let decoded = Error::from(through_json(&wire));
        assert_eq!(decoded.to_string(), err.to_string(), "{err:?}");
        assert_eq!(
            ExtensionError::from(&decoded),
            ExtensionError::from(&err),
            "{err:?}"
        );
        assert_eq!(WireError::from(&decoded), wire, "{err:?}");
    }
}

#[test]
fn every_kernel_error_survives_the_wire() {
    for err in kernel_errors() {
        let wire = WireKernelError::from(&err);
        let decoded = rdm_kernel::Error::from(through_json(&wire));
        assert_eq!(decoded.to_string(), err.to_string(), "{err:?}");
        assert_eq!(WireKernelError::from(&decoded), wire, "{err:?}");
        let via_host = rdm_kernel::Error::from(WireError::from(&err));
        assert_eq!(via_host.to_string(), err.to_string(), "{err:?}");
    }
}

#[test]
fn the_lossy_kernel_variants_keep_their_message() {
    let io = rdm_kernel::Error::from(WireKernelError::from(&rdm_kernel::Error::Io(
        std::io::Error::new(std::io::ErrorKind::PermissionDenied, "denied"),
    )));
    let rdm_kernel::Error::Io(inner) = &io else {
        panic!("{io:?}");
    };
    assert_eq!(inner.to_string(), "denied");

    let busy = rdm_kernel::SyncError::Busy;
    let text = busy.to_string();
    let sync = rdm_kernel::Error::from(WireKernelError::from(&rdm_kernel::Error::Sync(busy)));
    assert!(
        matches!(&sync, rdm_kernel::Error::Git(message) if *message == text),
        "{sync:?}"
    );
    assert_eq!(io.to_string(), "I/O error: denied");

    let view = rdm_kernel::Error::from(WireKernelError::from(&rdm_kernel::Error::ViewRefused(
        ViewError::new("a task needs a status"),
    )));
    assert!(
        matches!(view, rdm_kernel::Error::ViewRefused(_)),
        "{view:?}"
    );
    assert_eq!(view.to_string(), "a task needs a status");
}

#[test]
fn a_host_error_decoded_for_a_store_port_method_keeps_its_message() {
    let err = Error::WriteInEvent {
        event: EventName::Validate,
    };
    let kernel = rdm_kernel::Error::from(WireError::from(&err));
    assert!(matches!(kernel, rdm_kernel::Error::Io(_)), "{kernel:?}");
    assert!(kernel.to_string().ends_with(&err.to_string()), "{kernel}");
}
