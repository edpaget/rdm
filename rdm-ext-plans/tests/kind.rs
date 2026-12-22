//! The plan kind as the plans extension declares it: a registry knows it
//! once the extension is on its host, its reference fields expand bare
//! entries, and its typed view keeps a plan file's text — the canonical
//! layout, every field, the keys rdm does not declare, and the item
//! references it holds.

use jiff::civil::date;
use rdm_core::document::Document;
use rdm_core::item_ref::ItemRef;
use rdm_core::vocabulary::{IMPLEMENTS, base_registry};
use rdm_ext_plans::PlansExtension;
use rdm_ext_plans::model::{Plan, PlanStatus};
use rdm_host::{CallContext, ExtensionError, ExtensionHost, Ports};
use rdm_kernel::doc::Doc;
use rdm_kernel::frontmatter::UnknownKeys;
use rdm_kernel::kind::{DocRef, KindRegistry};
use rdm_kernel::link::Link;
use rdm_kernel::store::{MemoryStore, RelPath, Store};
use rdm_kernel::tags;
use serde_json::{Value, json};

const PLAN_PATH: &str = "projects/p/plans/impl.md";

/// A plan file as rdm writes one.
const CANONICAL: &str = "---\nproject: rdm\nplan: impl\ntitle: Impl\nimplements: rdm:phase/auth/phase-1-design\nstatus: draft\ncreated: 2026-03-14\nupdated: 2026-03-15\n---\n\nBody.\n";

/// Every value of a block another tool might have written, one top-level
/// key each: numbers and words a YAML reader would retype, quoting, a flow
/// list and a block mapping with a block scalar ending the frontmatter.
const UNKNOWN_BLOCK: &str = "ver: 1.10\nsci: 1e3\nsha_like: 0123456\nflag: yes\n\
    when: 2026-03-14\ndq: \"quoted: string\"\nsq: 'it''s quoted'\npair: [x, y]\n\
    meta:\n  owner: other-tool\n  ids: [1.10, 0123]\n  note: |\n    two\n    lines\n";

fn parse(text: &str) -> Document<Plan> {
    Document::parse(text).unwrap_or_else(|err| panic!("{err}\n{text}"))
}

/// `content`, a document rdm wrote, with `block` added at the end of its
/// frontmatter.
fn with_block(content: &str, block: &str) -> String {
    let close = content[3..].find("\n---\n").unwrap() + 4;
    format!("{}{block}{}", &content[..close], &content[close..])
}

/// A host over the base registry and the plans extension.
fn host() -> ExtensionHost<'static> {
    let host = ExtensionHost::builder(base_registry())
        .extension(Box::new(PlansExtension::new()))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    host
}

/// The registry [`host`] assembles.
fn kinds() -> KindRegistry {
    host().into_kinds()
}

#[test]
fn the_plan_kind_is_registered_by_its_extension() {
    assert!(base_registry().kind("plan").is_none());

    let kinds = kinds();
    assert!(kinds.kind("plan").is_some());
    assert_eq!(kinds.label_path(PLAN_PATH), "plan/impl");
    assert_eq!(
        rdm_ext_plans::kind::plan_path("p", "impl").as_str(),
        PLAN_PATH
    );

    // A plan link parses through the host's registry, not core's alone.
    let link = rdm_kernel::link::parse_in(&kinds, "rdm:plan/impl-auth-v2").unwrap();
    assert_eq!(link, Link::Doc(DocRef::new("plan", "impl-auth-v2")));
    assert_eq!(link.to_string(), "rdm:plan/impl-auth-v2");
    let err = rdm_kernel::link::parse_in(&kinds, "rdm:plan/").unwrap_err();
    assert_eq!(
        err.to_string(),
        "invalid item reference in 'rdm:plan/': expected plan/<plan>"
    );
}

#[test]
fn declared_reference_fields_expand_bare_entries() {
    let kinds = kinds();
    let plan = kinds.kind("plan").unwrap();
    let implements = plan.reference(IMPLEMENTS).unwrap();
    assert_eq!(implements.rel, IMPLEMENTS);
    assert_eq!(
        implements.relative_ref(&[], "task/fix").as_deref(),
        Some("task/fix")
    );
    let supersedes = plan.reference("supersedes").unwrap();
    assert_eq!(supersedes.rel, "supersedes");
    assert_eq!(
        supersedes.relative_ref(&[], "plan/old").as_deref(),
        Some("plan/old")
    );
}

#[test]
fn a_canonical_plan_is_read_and_written_back_byte_for_byte() {
    let doc = parse(CANONICAL);
    assert_eq!(doc.frontmatter.status, PlanStatus::Draft);
    assert_eq!(doc.render().unwrap(), CANONICAL);

    // Read from a `Doc`, it is what `Document::parse` reads, and writes the
    // same document.
    let read = Doc::parse(CANONICAL).unwrap();
    assert_eq!(read.render().unwrap(), CANONICAL);
    let viewed = Document::<Plan>::from_doc(read).unwrap();
    assert_eq!(viewed, doc);
    assert_eq!(viewed.to_doc().unwrap().render().unwrap(), CANONICAL);
}

/// The canonical plan with its `created` date spelled `created` and its
/// `updated` date spelled `updated`.
fn dated(created: &str, updated: &str) -> String {
    CANONICAL
        .replace("created: 2026-03-14\n", &format!("created: {created}\n"))
        .replace("updated: 2026-03-15\n", &format!("updated: {updated}\n"))
}

#[test]
fn a_plan_s_hand_written_dates_are_read_and_written_padded() {
    for (created, updated) in [("2026-3-4", "2026-03-05"), ("2026-03-04", "2026-3-5")] {
        let doc = parse(&dated(created, updated));
        assert_eq!(doc.frontmatter.created, date(2026, 3, 4));
        assert_eq!(doc.frontmatter.updated, date(2026, 3, 5));
        assert_eq!(doc.render().unwrap(), dated("2026-03-04", "2026-03-05"));
    }
}

#[test]
fn a_plan_s_date_with_a_time_is_refused() {
    for (created, updated) in [
        ("2026-03-14T10:00:00", "2026-03-15"),
        ("2026-03-14", "2026-03-15T10:00:00"),
    ] {
        let text = dated(created, updated);
        let Err(err) = Document::<Plan>::parse(&text) else {
            panic!("it was read:\n{text}");
        };
        assert!(err.to_string().contains("YYYY-MM-DD"), "{err}\n{text}");
    }
}

#[test]
fn a_plan_without_unknown_keys_is_written_as_before() {
    // Keys out of order, a single-quoted string and a bare item reference.
    assert_eq!(
        parse("---\nplan: impl\nproject: rdm\nstatus: approved\nimplements: task/fix-login\ntitle: 'Impl'\nupdated: 2026-03-15\ncreated: 2026-03-14\n---\n\nBody.\n").render().unwrap(),
        "---\nproject: rdm\nplan: impl\ntitle: Impl\nimplements: rdm:task/fix-login\nstatus: approved\ncreated: 2026-03-14\nupdated: 2026-03-15\n---\n\nBody.\n"
    );
}

#[test]
fn parse_render_plan_round_trip() {
    // Every field populated (including `supersedes`) so the `rdm:` serde
    // shim is exercised in BOTH directions.
    let original = Document {
        frontmatter: Plan {
            project: "rdm".to_string(),
            plan: "impl-auth-v2".to_string(),
            title: "Auth implementation, second attempt".to_string(),
            implements: ItemRef::Phase {
                roadmap: "auth".to_string(),
                stem: "phase-1-design".to_string(),
            },
            supersedes: Some(ItemRef::Plan {
                slug: "impl-auth-v1".to_string(),
            }),
            status: PlanStatus::ChangesRequested,
            created: date(2026, 3, 14),
            updated: date(2026, 3, 15),
        },
        body: "## Approach\n\nDetails.\n".to_string(),
        unknown: UnknownKeys::default(),
    };
    let rendered = original.render().unwrap();
    // The canonical `rdm:`-prefixed URI form, not a tagged mapping.
    assert!(rendered.contains("implements: rdm:phase/auth/phase-1-design"));
    assert!(rendered.contains("supersedes: rdm:plan/impl-auth-v1"));
    assert!(rendered.contains("status: changes-requested"));

    let parsed: Document<Plan> = Document::parse(&rendered).unwrap();
    assert_eq!(parsed.frontmatter, original.frontmatter);
    assert_eq!(parsed.body, original.body);
}

#[test]
fn parse_plan_document_accepts_a_bare_item_ref() {
    // Hand-edited files may omit the `rdm:` scheme prefix.
    let content = "---\nproject: rdm\nplan: impl-auth\ntitle: Auth plan\nimplements: task/fix-login\nstatus: draft\ncreated: 2026-03-14\nupdated: 2026-03-14\n---\n\nBody.\n";
    let doc = parse(content);
    assert_eq!(
        doc.frontmatter.implements,
        ItemRef::Task {
            slug: "fix-login".to_string()
        }
    );
    assert_eq!(doc.frontmatter.supersedes, None);
    assert_eq!(doc.frontmatter.status, PlanStatus::Draft);
    // ...and it is re-serialized in the canonical form regardless.
    assert!(
        doc.render()
            .unwrap()
            .contains("implements: rdm:task/fix-login")
    );
}

#[test]
fn parse_plan_document_rejects_a_code_reference() {
    let content = "---\nproject: rdm\nplan: impl-auth\ntitle: Auth plan\nimplements: rdm:src/main.rs\nstatus: draft\ncreated: 2026-03-14\nupdated: 2026-03-14\n---\n\nBody.\n";
    assert!(Document::<Plan>::parse(content).is_err());
}

#[test]
fn plan_reference_frontmatter_renders_back_byte_for_byte() {
    // A plan's `implements` and `supersedes`, spelled bare and as links.
    let plan = |implements: &str, supersedes: &str| {
        format!(
            "---\nproject: demo\nplan: p2\ntitle: P2\nimplements: {implements}\nsupersedes: {supersedes}\nstatus: draft\ncreated: 2026-12-11\nupdated: 2026-12-11\n---\n\nPlan.\n"
        )
    };
    let canonical = plan("rdm:phase/auth/phase-2-build", "rdm:plan/p");
    for text in [&plan("phase/auth/phase-2-build", "plan/p"), &canonical] {
        let doc = Document::<Plan>::parse(text).unwrap();
        assert_eq!(
            doc.frontmatter.implements.label(),
            "phase/auth/phase-2-build"
        );
        assert_eq!(
            doc.frontmatter.supersedes.as_ref().map(|s| s.label()),
            Some("plan/p".to_string())
        );
        assert_eq!(doc.render().unwrap(), canonical);
    }
}

#[test]
fn references_that_name_no_item_are_refused_in_plan_frontmatter() {
    let plan = |implements: &str, supersedes: &str| {
        format!(
            "---\nproject: demo\nplan: p2\ntitle: P2\nimplements: {implements}\nsupersedes: {supersedes}\nstatus: draft\ncreated: 2026-12-11\nupdated: 2026-12-11\n---\n\nPlan.\n"
        )
    };
    let not_an_item = |raw: &str, kind: &str| {
        format!(
            "'{raw}' is a {kind} reference; expected an item reference like rdm:phase/<roadmap>/<stem>, rdm:task/<slug>, or rdm:plan/<slug>"
        )
    };
    let unknown = |kind: &str, uri: &str| {
        format!(
            "unknown link kind '{kind}' in '{uri}' — expected roadmap, phase, task, plan, review, or src"
        )
    };
    let problem = |err: rdm_core::error::Error| match err {
        rdm_core::error::Error::FrontmatterParse(e) => e.problem().to_string(),
        other => panic!("expected a frontmatter parse error, got {other:?}"),
    };
    for (raw, expected) in [
        ("rdm:review/r1", not_an_item("rdm:review/r1", "review")),
        ("review/r1", not_an_item("review/r1", "review")),
        (
            "rdm:review/r1#c1",
            not_an_item("rdm:review/r1#c1", "review"),
        ),
        ("rdm:review/r1#x", not_an_item("rdm:review/r1#x", "review")),
        ("rdm:review/", not_an_item("rdm:review/", "review")),
        ("my-slug", unknown("my-slug", "rdm:my-slug")),
        ("tasks/foo", unknown("tasks", "rdm:tasks/foo")),
        ("rdm:widget/x", unknown("widget", "rdm:widget/x")),
        ("rdm:run/x", unknown("run", "rdm:run/x")),
        ("run/x", unknown("run", "rdm:run/x")),
    ] {
        for (field, text) in [
            ("plan implements", plan(raw, "plan/p")),
            ("plan supersedes", plan("task/t", raw)),
        ] {
            let err = Document::<Plan>::parse(&text).unwrap_err();
            assert_eq!(problem(err), expected, "{field}: {raw}");
        }
    }
}

/// A plan with every field set to `s` (and its dates to 2026-03-14).
fn full_plan() -> Plan {
    let date = date(2026, 3, 14);
    let s = || "s".to_string();
    Plan {
        project: "p".to_string(),
        plan: "impl".to_string(),
        title: s(),
        implements: ItemRef::Task { slug: s() },
        supersedes: Some(ItemRef::Plan { slug: s() }),
        status: PlanStatus::Draft,
        created: date,
        updated: date,
    }
}

/// `full` with the body `Body.\n`, written; when `block` is not empty, that
/// text read back with `block` added at the end of its frontmatter and
/// written again.
fn written_with_block(full: &Plan, block: &str) -> String {
    let plain = Document {
        frontmatter: full.clone(),
        body: "Body.\n".to_string(),
        unknown: UnknownKeys::default(),
    }
    .render()
    .unwrap();
    if block.is_empty() {
        return plain;
    }
    parse(&with_block(&plain, block)).render().unwrap()
}

/// What a plan with every field set is written as. A plan's last value is
/// a date, so it has no declared block scalar case.
const RENDERED: &[(&str, &str)] = &[
    (
        "plan as it is",
        "---\nproject: p\nplan: impl\ntitle: s\nimplements: rdm:task/s\nsupersedes: rdm:plan/s\nstatus: draft\ncreated: 2026-03-14\nupdated: 2026-03-14\n---\n\nBody.\n",
    ),
    (
        "plan with the unknown block",
        "---\nproject: p\nplan: impl\ntitle: s\nimplements: rdm:task/s\nsupersedes: rdm:plan/s\nstatus: draft\ncreated: 2026-03-14\nupdated: 2026-03-14\nver: 1.10\nsci: 1e3\nsha_like: 0123456\nflag: yes\nwhen: 2026-03-14\ndq: \"quoted: string\"\nsq: 'it''s quoted'\npair: [x, y]\nmeta:\n  owner: other-tool\n  ids: [1.10, 0123]\n  note: |\n    two\n    lines\n---\n\nBody.\n",
    ),
    (
        "plan with an unknown | last",
        "---\nproject: p\nplan: impl\ntitle: s\nimplements: rdm:task/s\nsupersedes: rdm:plan/s\nstatus: draft\ncreated: 2026-03-14\nupdated: 2026-03-14\nnote: |\n  two\n  lines\n---\n\nBody.\n",
    ),
    (
        "plan with an unknown |- last",
        "---\nproject: p\nplan: impl\ntitle: s\nimplements: rdm:task/s\nsupersedes: rdm:plan/s\nstatus: draft\ncreated: 2026-03-14\nupdated: 2026-03-14\nnote: |-\n  two\n  lines\n---\n\nBody.\n",
    ),
];

#[test]
fn a_plan_is_written_as_before_with_every_field_set() {
    let full = full_plan();
    let cases = [
        ("plan as it is", ""),
        ("plan with the unknown block", UNKNOWN_BLOCK),
        ("plan with an unknown | last", "note: |\n  two\n  lines\n"),
        ("plan with an unknown |- last", "note: |-\n  two\n  lines\n"),
    ];
    assert_eq!(cases.len(), RENDERED.len());
    for ((case, block), (name, expected)) in cases.into_iter().zip(RENDERED) {
        assert_eq!(case, *name);
        assert_eq!(written_with_block(&full, block), *expected, "{case}");
    }
}

#[test]
fn a_rewrite_keeps_every_field_and_the_keys_rdm_does_not_declare() {
    let block = "other_tool: 1.10\nmeta:\n  owner: other-tool\n  ids: [1, 0123]\n";
    let declared = Document {
        frontmatter: full_plan(),
        body: "Body.\n".to_string(),
        unknown: UnknownKeys::default(),
    };
    let content = with_block(&declared.render().unwrap(), block);
    let mut doc = parse(&content);
    assert_eq!(doc.frontmatter, declared.frontmatter);
    assert_eq!(doc.render().unwrap(), content);

    doc.frontmatter.status = PlanStatus::Approved;
    let rendered = doc.render().unwrap();
    let mutated = Document {
        frontmatter: doc.frontmatter.clone(),
        body: doc.body.clone(),
        unknown: UnknownKeys::default(),
    };
    assert_eq!(rendered, with_block(&mutated.render().unwrap(), block));
    let reread = parse(&rendered);
    assert_eq!(reread.frontmatter, doc.frontmatter);
    assert_eq!(reread.render().unwrap(), rendered);

    // With every unknown spelling, it converts to a `Doc` and back with
    // nothing lost.
    let doc = parse(&with_block(&declared.render().unwrap(), UNKNOWN_BLOCK));
    assert!(!doc.unknown.is_empty());
    assert_eq!(
        Document::<Plan>::from_doc(doc.to_doc().unwrap()).unwrap(),
        doc
    );
}

/// Strings a YAML reader could take for something else: other types,
/// syntax, indentation, line breaks.
fn awkward_strings() -> Vec<String> {
    let mut strings: Vec<String> = [
        "",
        " ",
        "plain",
        // Other types' spellings.
        "yes",
        "No",
        "on",
        "OFF",
        "y",
        "n",
        "true",
        "False",
        "null",
        "~",
        "0",
        "-1",
        "123",
        "007",
        "0755",
        "0o17",
        "0x1F",
        "1_000",
        "1.0",
        ".5",
        "1e3",
        "1e999",
        "12345e6789012345678901234567890123456789",
        ".inf",
        "-.inf",
        ".nan",
        "12:30:45",
        "2026-03-13",
        "2026-03-13T10:00:00Z",
        "18446744073709551616",
        // Syntax.
        "- foo",
        "-",
        "---",
        "...",
        "a: b",
        "x:",
        "key: value # comment",
        "#hash",
        "@at",
        "`tick`",
        "!bang",
        "!!str x",
        "*star",
        "&amp",
        "%pct",
        "'single",
        "it's",
        "\"double",
        "a \"q\" b",
        "\\back",
        "?",
        "|",
        "> x",
        "[a]",
        "{a}",
        "a, b",
        "<<",
        // Whitespace and line breaks.
        " leading",
        "trailing ",
        "\ttab",
        "a\tb",
        "multi\nline",
        "multi\n\nline\n",
        "\nlead-nl",
        "trail-nl\n",
        "trail-nls\n\n",
        "  indented first\nsecond",
        "a\n  b\n c",
        "trailing space \nnext",
        "crlf\r\nline",
        "nel\u{85}x",
        "nul\u{0}x",
        // Text.
        "héllo",
        "日本語",
        "emoji 🎉",
        "naïve—dash",
        "## Acceptance Criteria",
        "```rust\nfn x() {}\n```",
        "rdm:phase/auth/phase-1-design",
        "http://x.y/z?a=b#c",
    ]
    .iter()
    .map(ToString::to_string)
    .collect();
    strings.push("word ".repeat(60));
    strings.push(format!("{}\n{}", "long ".repeat(40), "second ".repeat(40)));
    strings
}

/// [`awkward_strings`], and the strings that decide how a value is laid
/// out or what happens to it at the end of the frontmatter.
fn strings_for_every_position() -> Vec<String> {
    let mut strings = awkward_strings();
    strings.extend(
        [
            // One line break at the end, two, and nothing but line breaks.
            "a\n",
            "a\nb\n",
            "a\nb\n\n",
            "\n",
            "\n\n",
            // Lines that end in spaces and tabs.
            "a \nb",
            "a\nb ",
            "a\nb \n",
            "a\t\nb",
            "a\nb\t",
            "trail\t",
            // A multi-line string that starts with a space, a tab and a
            // line break.
            " a\nb",
            "\ta\nb",
            "\n\na",
            "a\r\nb\r\n",
            // Characters a block scalar cannot carry.
            "a\u{85}b",
            "a\nb\u{85}",
            "a\u{2028}b",
            "a\nb\u{2028}",
            "a\u{2028}\n",
            "a\u{2029}b",
            "\u{2029}",
            "\u{feff}a",
            "a\nb\u{feff}",
            // Quotes and backslashes.
            "'",
            "''",
            "\"",
            "\"a\"",
            "a'b\"c",
            "\\",
            "a\\nb",
            "C:\\x",
        ]
        .map(String::from),
    );
    strings.push("x".repeat(250));
    strings.push(format!("{}  {}", "a".repeat(120), "b".repeat(120)));
    strings
}

#[test]
fn a_plan_is_read_back_whole_and_written_the_same_twice() {
    for s in strings_for_every_position() {
        let doc = Document {
            frontmatter: Plan {
                project: "p".to_string(),
                plan: "impl".to_string(),
                title: s.clone(),
                implements: ItemRef::Phase {
                    roadmap: "r".to_string(),
                    stem: "phase-1-a".to_string(),
                },
                supersedes: Some(ItemRef::Plan {
                    slug: "old".to_string(),
                }),
                status: PlanStatus::Approved,
                created: date(2026, 3, 14),
                updated: date(2026, 3, 15),
            },
            body: "Body.\n".to_string(),
            unknown: UnknownKeys::default(),
        };
        let first = doc.render().unwrap();
        let read = parse(&first);
        assert_eq!(read, doc, "plan {s:?}\n{first}");
        assert_eq!(
            read.render().unwrap(),
            first,
            "plan {s:?}: written a second time"
        );
    }
}

#[test]
fn kernel_tags_on_a_plan_are_kept_through_its_typed_view() {
    let mut kernel = Doc::parse(CANONICAL).unwrap();
    tags::write(&mut kernel, Some(vec!["k".to_string(), "x".to_string()])).unwrap();
    let tagged = kernel.render().unwrap();
    // A plan declares no tags: they are kept as a key rdm does not declare.
    let doc = parse(&tagged);
    assert_eq!(doc.render().unwrap(), tagged);
    assert_eq!(
        tags::read(&Doc::parse(&doc.render().unwrap()).unwrap()).unwrap(),
        Some(vec!["k".to_string(), "x".to_string()])
    );
}

/// The host's `doc.tags` over project `p` holding `plan` at the plan path.
fn tag_counts(plan: &str) -> Result<Value, ExtensionError> {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "p", "P").unwrap();
    store
        .write(&RelPath::new(PLAN_PATH).unwrap(), plan.to_string())
        .unwrap();
    store.commit().unwrap();
    host()
        .call(
            Ports::new(&mut store, &CallContext::new(None)),
            "doc.tags",
            json!({ "project": "p" }),
        )
        .map(|outcome| outcome.output)
        .map_err(ExtensionError::from)
}

#[test]
fn a_plans_tags_are_counted_and_a_malformed_plan_is_refused_by_path() {
    let tagged = with_block(CANONICAL, "tags:\n- lane\n");
    let counts = tag_counts(&tagged).unwrap();
    assert_eq!(counts[0]["tag"], "lane", "{counts}");
    assert_eq!(counts[0]["kinds"]["plan"], 1, "{counts}");

    let error = tag_counts(&tagged.replace("status: draft", "status: sideways")).unwrap_err();
    assert!(
        error.message.contains(PLAN_PATH) && error.message.contains("sideways"),
        "{error}"
    );
}
