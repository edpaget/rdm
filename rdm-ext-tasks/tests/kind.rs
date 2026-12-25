//! The task kind as the tasks extension declares it: a registry knows it
//! once the extension is on its host, and its typed view keeps a task
//! file's text — the canonical layout, every field, the keys rdm does not
//! declare, and tags as the kernel reads and writes them.

use jiff::civil::date;
use rdm_core::document::Document;
use rdm_core::model::{GateOverride, Priority};
use rdm_core::ops::update::TagsUpdate;
use rdm_core::vocabulary::base_registry;
use rdm_ext_tasks::TasksExtension;
use rdm_ext_tasks::model::{Task, TaskStatus};
use rdm_host::{CallContext, ExtensionError, ExtensionHost, Ports};
use rdm_kernel::doc::Doc;
use rdm_kernel::frontmatter::UnknownKeys;
use rdm_kernel::store::{MemoryStore, RelPath, Store};
use rdm_kernel::tags;
use serde_json::{Value, json};

const TASK_PATH: &str = "projects/p/tasks/fix-it.md";

/// A task file as rdm writes one.
const CANONICAL: &str = "---\nproject: p\ntitle: Fix bug\nstatus: open\npriority: high\ncreated: 2026-03-14\ntags:\n- data\n---\n\nDetails.\n";

/// Every value of a block another tool might have written, one top-level
/// key each: numbers and words a YAML reader would retype, quoting, a flow
/// list and a block mapping with a block scalar ending the frontmatter.
const UNKNOWN_BLOCK: &str = "ver: 1.10\nsci: 1e3\nsha_like: 0123456\nflag: yes\n\
    when: 2026-03-14\ndq: \"quoted: string\"\nsq: 'it''s quoted'\npair: [x, y]\n\
    meta:\n  owner: other-tool\n  ids: [1.10, 0123]\n  note: |\n    two\n    lines\n";

fn parse(text: &str) -> Document<Task> {
    Document::parse(text).unwrap_or_else(|err| panic!("{err}\n{text}"))
}

/// `content`, a document rdm wrote, with `block` added at the end of its
/// frontmatter.
fn with_block(content: &str, block: &str) -> String {
    let close = content[3..].find("\n---\n").unwrap() + 4;
    format!("{}{block}{}", &content[..close], &content[close..])
}

/// A host over the base registry and the tasks extension.
fn host() -> ExtensionHost<'static> {
    let host = ExtensionHost::builder(base_registry())
        .extension(Box::new(TasksExtension::new()))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    host
}

#[test]
fn the_task_kind_is_registered_by_its_extension() {
    assert!(base_registry().kind("task").is_none());

    let kinds = host().into_kinds();
    assert!(kinds.kind("task").is_some());
    assert_eq!(kinds.label_path(TASK_PATH), "task/fix-it");
    assert_eq!(
        rdm_ext_tasks::kind::task_path("p", "fix-it").as_str(),
        TASK_PATH
    );
}

#[test]
fn a_canonical_task_is_read_and_written_back_byte_for_byte() {
    let doc = parse(CANONICAL);
    assert_eq!(doc.frontmatter.project, "p");
    assert_eq!(doc.frontmatter.status, TaskStatus::Open);
    assert_eq!(doc.frontmatter.priority, Priority::High);
    assert_eq!(doc.frontmatter.tags, Some(vec!["data".to_string()]));
    assert_eq!(doc.render().unwrap(), CANONICAL);

    // Read from a `Doc`, it is what `Document::parse` reads, and writes the
    // same document.
    let read = Doc::parse(CANONICAL).unwrap();
    assert_eq!(read.render().unwrap(), CANONICAL);
    let viewed = Document::<Task>::from_doc(read).unwrap();
    assert_eq!(viewed, doc);
    assert_eq!(viewed.to_doc().unwrap().render().unwrap(), CANONICAL);
}

#[test]
fn a_task_s_created_and_completed_dates_are_written_back_byte_for_byte() {
    const DATED: &str = "---\nproject: p\ntitle: Fix bug\nstatus: done\npriority: high\ncreated: 2026-03-04\ncompleted: 2026-11-15\n---\n\nDetails.\n";
    let doc = parse(DATED);
    assert_eq!(doc.frontmatter.created, date(2026, 3, 4));
    assert_eq!(doc.frontmatter.completed, Some(date(2026, 11, 15)));
    assert_eq!(doc.render().unwrap(), DATED);
}

/// The canonical task with its `created` date spelled `created` and a
/// `completed` date spelled `completed`.
fn dated(created: &str, completed: &str) -> String {
    CANONICAL
        .replace("created: 2026-03-14\n", &format!("created: {created}\n"))
        .replace("- data\n", &format!("- data\ncompleted: {completed}\n"))
}

#[test]
fn a_hand_written_date_is_read_and_written_padded() {
    for (spelled, padded) in [
        ("2026-3-4", "2026-03-04"),
        ("' 2026 - 03 - 14'", "2026-03-14"),
    ] {
        let doc = parse(&dated(spelled, spelled));
        assert_eq!(doc.frontmatter.created.to_string(), padded, "{spelled}");
        assert_eq!(
            doc.frontmatter.completed,
            Some(doc.frontmatter.created),
            "{spelled}"
        );
        assert_eq!(doc.render().unwrap(), dated(padded, padded), "{spelled}");
    }
}

#[test]
fn a_value_that_is_not_a_calendar_date_is_refused() {
    for spelled in [
        "2026-03-14T10:00:00",
        "20260314",
        "2026-02-30",
        "2026-13-01",
        "''",
    ] {
        for text in [dated(spelled, "2026-03-14"), dated("2026-03-14", spelled)] {
            let Err(err) = Document::<Task>::parse(&text) else {
                panic!("{spelled} was read:\n{text}");
            };
            assert!(err.to_string().contains("YYYY-MM-DD"), "{spelled}: {err}");
        }
    }
}

#[test]
fn a_task_without_unknown_keys_is_written_as_before() {
    // Keys out of order, a single-quoted string, an explicit null, and a
    // block scalar ending the frontmatter with the empty line after it.
    let content = "---\ntitle: 'Fix it'\nproject: p\npriority: low\nstatus: done\ncreated: 2026-03-14\ntags: ~\nclose_reason: |\n  done here\n\n---\n\nDetails.\n";
    assert_eq!(
        parse(content).render().unwrap(),
        "---\nproject: p\ntitle: Fix it\nstatus: done\npriority: low\ncreated: 2026-03-14\nclose_reason: |\n  done here\n\n---\n\nDetails.\n"
    );
}

/// A task with every field set to `s` (and its dates to 2026-03-14).
fn full_task() -> Task {
    let date = date(2026, 3, 14);
    let s = || "s".to_string();
    Task {
        project: "p".to_string(),
        title: s(),
        status: TaskStatus::Reviewed,
        priority: Priority::High,
        created: date,
        tags: Some(vec![s()]),
        fingerprints: Some(vec![s()]),
        completed: Some(date),
        commit: Some(s()),
        review_sha: Some(s()),
        review_branch: Some(s()),
        started_head: Some(s()),
        close_reason: Some(s()),
        gate_override: Some(GateOverride {
            reason: s(),
            actor: s(),
            at: date,
        }),
    }
}

/// `full` with the body `Body.\n`, written; when `block` is not empty, that
/// text read back with `block` added at the end of its frontmatter and
/// written again.
fn written_with_block(full: &Task, block: &str) -> String {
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

#[test]
fn a_task_is_written_as_before_with_every_field_set() {
    const FULL: &str = "---\nproject: p\ntitle: s\nstatus: reviewed\npriority: high\ncreated: 2026-03-14\ntags:\n- s\nfingerprints:\n- s\ncompleted: 2026-03-14\ncommit: s\nreview_sha: s\nreview_branch: s\nstarted_head: s\nclose_reason: s\ngate_override:\n  reason: s\n  actor: s\n  at: 2026-03-14\n";
    // Without its gate override, a task's last value is its close reason.
    const LAST: &str = "---\nproject: p\ntitle: s\nstatus: reviewed\npriority: high\ncreated: 2026-03-14\ntags:\n- s\nfingerprints:\n- s\ncompleted: 2026-03-14\ncommit: s\nreview_sha: s\nreview_branch: s\nstarted_head: s\n";
    let full = full_task();
    for (case, block, expected) in [
        ("as it is", "", format!("{FULL}---\n\nBody.\n")),
        (
            "with the unknown block",
            UNKNOWN_BLOCK,
            format!("{FULL}{UNKNOWN_BLOCK}---\n\nBody.\n"),
        ),
        (
            "with an unknown | last",
            "note: |\n  two\n  lines\n",
            format!("{FULL}note: |\n  two\n  lines\n---\n\nBody.\n"),
        ),
        (
            "with an unknown |- last",
            "note: |-\n  two\n  lines\n",
            format!("{FULL}note: |-\n  two\n  lines\n---\n\nBody.\n"),
        ),
    ] {
        assert_eq!(written_with_block(&full, block), expected, "{case}");
    }

    for (header, value, expected) in [
        (
            "|",
            "a\nb\n",
            format!("{LAST}close_reason: |\n  a\n  b\n\n---\n\nBody.\n"),
        ),
        (
            "|-",
            "a\nb",
            format!("{LAST}close_reason: |-\n  a\n  b\n---\n\nBody.\n"),
        ),
        (
            "|+",
            "a\nb\n\n",
            format!("{LAST}close_reason: |+\n  a\n  b\n\n\n---\n\nBody.\n"),
        ),
    ] {
        let mut task = full.clone();
        task.gate_override = None;
        task.close_reason = Some(value.to_string());
        assert_eq!(
            written_with_block(&task, ""),
            expected,
            "a declared {header} last"
        );
    }
}

#[test]
fn a_rewrite_keeps_every_field_and_the_keys_rdm_does_not_declare() {
    let block = "other_tool: 1.10\nmeta:\n  owner: other-tool\n  ids: [1, 0123]\n";
    let declared = Document {
        frontmatter: full_task(),
        body: "Body.\n".to_string(),
        unknown: UnknownKeys::default(),
    };
    let content = with_block(&declared.render().unwrap(), block);
    let mut doc = parse(&content);
    assert_eq!(doc.frontmatter, declared.frontmatter);
    assert_eq!(doc.render().unwrap(), content);

    doc.frontmatter.status = TaskStatus::Done;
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
        Document::<Task>::from_doc(doc.to_doc().unwrap()).unwrap(),
        doc
    );
}

/// Strings a YAML reader could take for something else: other types,
/// syntax, indentation, line breaks. In
/// [`a_task_with_awkward_strings_reads_back_as_written`] none is the last
/// value of its document; [`strings_for_every_position`] puts them there
/// too.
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

/// A task with every string-valued field, its tags, its fingerprints and its gate
/// override's reason and actor set to `s`.
fn task_of(s: &str, status: TaskStatus) -> Task {
    let date = date(2026, 3, 14);
    Task {
        project: s.to_string(),
        title: s.to_string(),
        status,
        priority: Priority::High,
        created: date,
        tags: Some(vec![s.to_string(), "z".to_string()]),
        fingerprints: Some(vec![s.to_string(), "z".to_string()]),
        completed: Some(date),
        commit: Some(s.to_string()),
        review_sha: Some(s.to_string()),
        review_branch: Some(s.to_string()),
        started_head: Some(s.to_string()),
        close_reason: Some(s.to_string()),
        gate_override: Some(GateOverride {
            reason: s.to_string(),
            actor: s.to_string(),
            at: date,
        }),
    }
}

#[test]
fn a_task_with_awkward_strings_reads_back_as_written() {
    for s in awkward_strings() {
        // The gate override's date is the last value.
        let doc = Document {
            frontmatter: task_of(&s, TaskStatus::Reviewed),
            body: "Body.\n".to_string(),
            unknown: UnknownKeys::default(),
        };
        let rendered = doc.render().unwrap();
        assert_eq!(parse(&rendered), doc, "task strings {s:?}\n{rendered}");
    }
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
fn a_task_is_read_back_whole_and_written_the_same_twice() {
    for s in strings_for_every_position() {
        // Without a gate override, `close_reason` is the last value.
        let closed = Task {
            gate_override: None,
            ..task_of(&s, TaskStatus::WontFix)
        };
        let overridden = task_of(&s, TaskStatus::Reviewed);
        for (what, task) in [("won't-fix task", closed), ("overridden task", overridden)] {
            let doc = Document {
                frontmatter: task,
                body: "Body.\n".to_string(),
                unknown: UnknownKeys::default(),
            };
            let first = doc.render().unwrap();
            let read = parse(&first);
            assert_eq!(read, doc, "{what} {s:?}\n{first}");
            assert_eq!(
                read.render().unwrap(),
                first,
                "{what} {s:?}: written a second time"
            );
        }
    }
}

#[test]
fn kernel_tags_read_as_the_typed_view_reads_them() {
    let mut untagged = Doc::parse(CANONICAL).unwrap();
    tags::write(&mut untagged, None).unwrap();
    let untagged = untagged.render().unwrap();
    for spelling in [
        "tags: [a, b]\n",
        "tags:\n- a\n- b\n",
        "tags:\n  - Bug\n  - bug\n  - Bug\n",
        "tags: []\n",
        "tags: ~\n",
        "",
        "base: &b [p, q]\ntags: *b\n",
    ] {
        let text = with_block(&untagged, spelling);
        assert_eq!(
            tags::read(&Doc::parse(&text).unwrap()).unwrap(),
            parse(&text).frontmatter.tags,
            "{spelling:?}"
        );
    }
}

#[test]
fn a_kernel_tag_write_is_byte_identical_to_a_typed_write() {
    let path = RelPath::new(TASK_PATH).unwrap();
    let mut store = MemoryStore::with_contents(vec![(TASK_PATH, CANONICAL)]);
    let strings = |values: &[&str]| values.iter().map(|v| v.to_string()).collect::<Vec<_>>();
    let raw = || strings(&[" k", "x", "k", ""]);
    let set = |store: &mut MemoryStore, update: TagsUpdate| {
        let mut doc = rdm_ext_tasks::io::load_task(store, "p", "fix-it").unwrap();
        update.apply(&mut doc.frontmatter.tags);
        rdm_ext_tasks::io::write_task(store, "p", "fix-it", &doc).unwrap();
    };

    // Over a task carrying tags, the entry is rewritten in place: byte for
    // byte what the typed write gives.
    set(&mut store, TagsUpdate::Set(strings(&["old"])));
    let mut kernel = Doc::parse(&store.read(&path).unwrap()).unwrap();
    tags::write(&mut kernel, Some(raw())).unwrap();
    set(&mut store, TagsUpdate::Set(raw()));
    let typed = store.read(&path).unwrap();
    assert_eq!(kernel.render().unwrap(), typed);

    // Over one without, the entry is appended after the last; read back and
    // rewritten through the typed view, it is the same document (key order
    // carries no meaning).
    set(&mut store, TagsUpdate::Clear);
    let mut kernel = Doc::parse(&store.read(&path).unwrap()).unwrap();
    tags::write(&mut kernel, Some(raw())).unwrap();
    assert_eq!(parse(&kernel.render().unwrap()).render().unwrap(), typed);
}

/// The host's `doc.tags` over project `p` holding `task` at the task path.
fn tag_counts(task: &str) -> Result<Value, ExtensionError> {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "p", "P").unwrap();
    store
        .write(&RelPath::new(TASK_PATH).unwrap(), task.to_string())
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
fn a_tasks_tags_are_counted_and_a_malformed_task_is_refused_by_path() {
    let counts = tag_counts(CANONICAL).unwrap();
    assert_eq!(counts[0]["tag"], "data", "{counts}");
    assert_eq!(counts[0]["kinds"]["task"], 1, "{counts}");

    let error = tag_counts(&CANONICAL.replace("status: open", "status: sideways")).unwrap_err();
    assert!(
        error.message.contains(TASK_PATH) && error.message.contains("sideways"),
        "{error}"
    );
}
