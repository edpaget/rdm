//! The link migration over every kind that declares a reference field,
//! read through the registry the extensions that declare the kinds
//! assemble.

mod support;

use rdm_ext_links::migrate::*;
use rdm_kernel::store::{RelPath, Store};
use support::kinds;

use rdm_core::document::Document;
use rdm_core::error::Error;
use rdm_ext_plans::model::Plan;
use rdm_ext_reviews::model::Review;
use rdm_ext_roadmaps::model::Roadmap;
use rdm_kernel::store::{MemoryStore, VersionedStore};

const ROADMAP: &str = "projects/p/roadmaps/alpha/roadmap.md";
const ARCHIVED: &str = "projects/p/archive/roadmaps/old/roadmap.md";
const PLAN: &str = "projects/p/plans/p1.md";
const REVIEW: &str = "projects/p/reviews/2026-07-01-1200-ffff.md";
const CONFIG: &str = "rdm.toml";

/// A hand-written roadmap: keys out of struct order, a comment, every
/// quoting style, a flow list, unknown keys between declared ones, an
/// entry already a link and one no link can spell.
const HAND_WRITTEN_ROADMAP: &str = "---
roadmap: alpha
# hand-written comment
phases:
- phase-1-a
- 'phase-2-b'
- \"phase-3-c\"
- rdm:phase/alpha/phase-4-d
- a/b
owner_tool: 1.10
dependencies: [beta, 'gamma']
code: 0123456
notes: |
  keep me
extra: [x, y]
tags: [x]
title: Alpha
project: p
---

Body mentions phase-1-a and beta.
";

/// [`HAND_WRITTEN_ROADMAP`] with only its reference entries respelled.
const HAND_WRITTEN_ROADMAP_MIGRATED: &str = "---
roadmap: alpha
# hand-written comment
phases:
- rdm:phase/alpha/phase-1-a
- 'rdm:phase/alpha/phase-2-b'
- \"rdm:phase/alpha/phase-3-c\"
- rdm:phase/alpha/phase-4-d
- a/b
owner_tool: 1.10
dependencies: [rdm:roadmap/beta, 'rdm:roadmap/gamma']
code: 0123456
notes: |
  keep me
extra: [x, y]
tags: [x]
title: Alpha
project: p
---

Body mentions phase-1-a and beta.
";

const BARE_PLAN: &str = "---
project: p
plan: p1
title: Plan one
implements: phase/alpha/phase-1-a
supersedes: 'plan/p0'
status: draft
created: 2026-07-01
updated: 2026-07-01
---

Plan body naming phase/alpha/phase-1-a.
";

const BARE_PLAN_MIGRATED: &str = "---
project: p
plan: p1
title: Plan one
implements: rdm:phase/alpha/phase-1-a
supersedes: 'rdm:plan/p0'
status: draft
created: 2026-07-01
updated: 2026-07-01
---

Plan body naming phase/alpha/phase-1-a.
";

/// A review with a bare `implements` and a bare nested
/// `comments[].document`, which is not a top-level reference field.
const BARE_REVIEW: &str = "---
id: 2026-07-01-1200-ffff
author: fixture
target:
  kind: change
  head: aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
state: submitted
verdict: comment
created: 2026-07-01T12:00:00Z
implements: plan/p1
comments:
- id: 1
  status: open
  document: phase/alpha/phase-1-a
  body: A comment.
---

Review summary.
";

const BARE_REVIEW_MIGRATED: &str = "---
id: 2026-07-01-1200-ffff
author: fixture
target:
  kind: change
  head: aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
state: submitted
verdict: comment
created: 2026-07-01T12:00:00Z
implements: rdm:plan/p1
comments:
- id: 1
  status: open
  document: phase/alpha/phase-1-a
  body: A comment.
---

Review summary.
";

fn read(store: &MemoryStore, path: &str) -> String {
    store.read(&RelPath::new(path).unwrap()).unwrap()
}

/// Whether `store` has nothing staged: committing it makes no commit.
fn nothing_staged(store: &mut MemoryStore) -> bool {
    let before = store.head_sha().unwrap();
    store.commit().unwrap();
    store.head_sha().unwrap() == before
}

fn migrated(files: Vec<(&str, &str)>) -> (MemoryStore, LinkMigration) {
    let mut store = MemoryStore::with_contents(files);
    let migration = migrate_links(kinds(), &mut store).unwrap();
    (store, migration)
}

#[test]
fn migrate_links_changes_only_reference_spellings_byte_for_byte() {
    let (store, _) = migrated(vec![
        (ROADMAP, HAND_WRITTEN_ROADMAP),
        (PLAN, BARE_PLAN),
        (REVIEW, BARE_REVIEW),
    ]);
    assert_eq!(read(&store, ROADMAP), HAND_WRITTEN_ROADMAP_MIGRATED);
    assert_eq!(read(&store, PLAN), BARE_PLAN_MIGRATED);
    assert_eq!(read(&store, REVIEW), BARE_REVIEW_MIGRATED);
}

#[test]
fn migrate_links_keeps_crlf_line_endings() {
    let crlf = |text: &str| text.replace('\n', "\r\n");
    let (store, _) = migrated(vec![(ROADMAP, &crlf(HAND_WRITTEN_ROADMAP))]);
    assert_eq!(read(&store, ROADMAP), crlf(HAND_WRITTEN_ROADMAP_MIGRATED));
}

#[test]
fn migrate_links_respells_a_frontmatter_indented_as_a_whole() {
    let before = "---\n  project: p\n  roadmap: alpha\n  title: A\n  phases:\n  - phase-1-a\n  dependencies:\n  - 'beta'\n---\n";
    let after = "---\n  project: p\n  roadmap: alpha\n  title: A\n  phases:\n  - rdm:phase/alpha/phase-1-a\n  dependencies:\n  - 'rdm:roadmap/beta'\n---\n";
    let (store, _) = migrated(vec![(ROADMAP, before)]);
    assert_eq!(read(&store, ROADMAP), after);
}

#[test]
fn migrate_links_leaves_the_parsed_model_and_unknown_keys_as_they_were() {
    let (store, _) = migrated(vec![(ROADMAP, HAND_WRITTEN_ROADMAP)]);
    let before = Document::<Roadmap>::parse(HAND_WRITTEN_ROADMAP).unwrap();
    let after = Document::<Roadmap>::parse(&read(&store, ROADMAP)).unwrap();
    assert_eq!(after.frontmatter, before.frontmatter);
    assert_eq!(after.unknown, before.unknown);
    assert_eq!(after.body, before.body);
}

#[test]
fn migrate_links_reports_each_document_with_its_fields() {
    let (_, migration) = migrated(vec![
        (ROADMAP, HAND_WRITTEN_ROADMAP),
        (ARCHIVED, &HAND_WRITTEN_ROADMAP.replace("alpha", "old")),
        (PLAN, BARE_PLAN),
        (REVIEW, BARE_REVIEW),
    ]);
    let report: Vec<_> = migration
        .documents
        .iter()
        .map(|doc| {
            (
                doc.path.as_str(),
                doc.kind,
                doc.id.as_str(),
                doc.fields.clone(),
            )
        })
        .collect();
    assert_eq!(
        report,
        vec![
            (ROADMAP, "roadmap", "alpha", vec!["phases", "dependencies"]),
            (ARCHIVED, "roadmap", "old", vec!["phases", "dependencies"]),
            (PLAN, "plan", "p1", vec!["implements", "supersedes"]),
            (REVIEW, "review", "2026-07-01-1200-ffff", vec!["implements"]),
        ]
    );
}

#[test]
fn a_roadmap_is_respelled_and_reported_by_its_directory_not_its_roadmap_field() {
    let before = "---\nproject: p\nroadmap: other\ntitle: A\nphases:\n- phase-1-a\ndependencies:\n- beta\n---\n";
    let after = "---\nproject: p\nroadmap: other\ntitle: A\nphases:\n- rdm:phase/alpha/phase-1-a\ndependencies:\n- rdm:roadmap/beta\n---\n";
    let (store, migration) = migrated(vec![(ROADMAP, before)]);
    assert_eq!(read(&store, ROADMAP), after);
    let report: Vec<_> = migration
        .documents
        .iter()
        .map(|doc| (doc.path.as_str(), doc.kind, doc.id.as_str()))
        .collect();
    assert_eq!(report, vec![(ROADMAP, "roadmap", "alpha")]);
}

/// Each reference `migration` left as written, as (path, field, value,
/// reason).
fn skipped(migration: &LinkMigration) -> Vec<(&str, &str, &str, SkipReason)> {
    migration
        .skipped
        .iter()
        .map(|skip| {
            (
                skip.path.as_str(),
                skip.field,
                skip.value.as_str(),
                skip.reason,
            )
        })
        .collect()
}

#[test]
fn unspellable_and_verbatim_entries_are_left_and_a_second_run_changes_nothing() {
    let roadmap = "---
project: p
roadmap: alpha
title: A
phases:
- a/b
- ''
- rdm:phase/other/x
- rdm:x
- &anchored phase-1-a
- !!str phase-2-b
- |-
  phase-3-c
- phase-4-d
- !!str 'phase-5-e'
- >-
  phase-6-f
dependencies:
- rdm:fbm/phase/a/b
---
";
    let mut store = MemoryStore::with_contents(vec![(ROADMAP, roadmap)]);
    let first = migrate_links(kinds(), &mut store).unwrap();
    assert_eq!(first.documents.len(), 1);
    let respelled = read(&store, ROADMAP);
    // A tag and a block scalar's indicator stay; only the value changes.
    assert_eq!(
        respelled,
        roadmap
            .replace("- !!str phase-2-b", "- !!str rdm:phase/alpha/phase-2-b")
            .replace("  phase-3-c", "  rdm:phase/alpha/phase-3-c")
            .replace("- phase-4-d", "- rdm:phase/alpha/phase-4-d")
            .replace("'phase-5-e'", "'rdm:phase/alpha/phase-5-e'")
            .replace("  phase-6-f", "  rdm:phase/alpha/phase-6-f")
    );
    let read_back = Document::<Roadmap>::parse(&respelled).unwrap();
    assert_eq!(
        read_back.frontmatter.phases,
        [
            "a/b",
            "",
            "rdm:phase/other/x",
            "rdm:x",
            "phase-1-a",
            "phase-2-b",
            "phase-3-c",
            "phase-4-d",
            "phase-5-e",
            "phase-6-f"
        ]
    );
    // The anchored entry is left, and said so.
    let anchored = vec![(ROADMAP, "phases", "phase-1-a", SkipReason::Anchored)];
    assert_eq!(skipped(&first), anchored);
    store.commit().unwrap();

    let second = migrate_links(kinds(), &mut store).unwrap();
    assert!(second.is_empty());
    assert!(nothing_staged(&mut store));
    assert_eq!(read(&store, ROADMAP), respelled);
    assert_eq!(skipped(&second), anchored);
}

#[test]
fn an_anchored_list_and_every_alias_of_it_are_left_as_written_and_reported() {
    // Respelling `phases` in place would change `x_mirror` and
    // `dependencies` through the aliases.
    let aliased = "---
project: p
roadmap: alpha
title: A
phases: &ps
- phase-1-a
x_mirror: *ps
dependencies: *ps
---
";
    // The anchored list is left; a reference field aliasing nothing is
    // still respelled.
    let anchored = "---
project: p
roadmap: old
title: O
phases: &ps
- phase-1-a
x_mirror: *ps
dependencies:
- beta
---
";
    let plan = BARE_PLAN.replace(
        "implements: phase/alpha/phase-1-a",
        "x_target: &t phase/alpha/phase-1-a\nimplements: *t",
    );
    let mut store = MemoryStore::with_contents(vec![
        (ROADMAP, aliased),
        (ARCHIVED, anchored),
        (PLAN, plan.as_str()),
    ]);
    let migration = migrate_links(kinds(), &mut store).unwrap();

    assert_eq!(read(&store, ROADMAP), aliased);
    assert_eq!(
        read(&store, ARCHIVED),
        anchored.replace("- beta", "- rdm:roadmap/beta")
    );
    assert_eq!(
        read(&store, PLAN),
        plan.replace("'plan/p0'", "'rdm:plan/p0'")
    );
    let documents: Vec<_> = migration
        .documents
        .iter()
        .map(|doc| (doc.path.as_str(), doc.fields.clone()))
        .collect();
    assert_eq!(
        documents,
        vec![(ARCHIVED, vec!["dependencies"]), (PLAN, vec!["supersedes"])]
    );
    let report: Vec<_> = migration
        .skipped
        .iter()
        .map(|skip| (skip.project.as_str(), skip.kind, skip.id.as_str()))
        .collect();
    assert_eq!(
        report,
        vec![
            ("p", "roadmap", "alpha"),
            ("p", "roadmap", "alpha"),
            ("p", "roadmap", "old"),
            ("p", "plan", "p1"),
        ]
    );
    assert_eq!(
        skipped(&migration),
        vec![
            (ROADMAP, "phases", "phase-1-a", SkipReason::Anchored),
            (ROADMAP, "dependencies", "phase-1-a", SkipReason::Alias),
            (ARCHIVED, "phases", "phase-1-a", SkipReason::Anchored),
            (
                PLAN,
                "implements",
                "phase/alpha/phase-1-a",
                SkipReason::Alias
            ),
        ]
    );
}

#[test]
fn a_multi_line_block_entry_is_left_as_written_and_reported() {
    let roadmap = "---
project: p
roadmap: alpha
title: A
phases:
- |
  phase-1-a
  more
- >
  phase-2-b
  more
- rdm:phase/alpha/phase-3-c
dependencies:
- rdm:roadmap/beta
---
";
    let plan = BARE_PLAN_MIGRATED.replace(
        "implements: rdm:phase/alpha/phase-1-a\n",
        "implements: >-\n  phase/alpha/\n  phase-1-a\n",
    );
    let mut store = MemoryStore::with_contents(vec![(ROADMAP, roadmap), (PLAN, plan.as_str())]);
    let left = vec![
        (
            ROADMAP,
            "phases",
            "phase-1-a\nmore\n",
            SkipReason::MultiLineBlock,
        ),
        (
            ROADMAP,
            "phases",
            "phase-2-b more\n",
            SkipReason::MultiLineBlock,
        ),
        (
            PLAN,
            "implements",
            "phase/alpha/ phase-1-a",
            SkipReason::MultiLineBlock,
        ),
    ];
    for _ in 0..2 {
        let migration = migrate_links(kinds(), &mut store).unwrap();
        assert!(migration.is_empty());
        assert_eq!(skipped(&migration), left);
        assert!(nothing_staged(&mut store));
        assert_eq!(read(&store, ROADMAP), roadmap);
        assert_eq!(read(&store, PLAN), plan);
    }
}

/// Each way a plain YAML scalar is written to read as null.
const NULLS: [&str; 5] = ["null", "~", "Null", "NULL", ""];

/// The frontmatter line of top-level `field` with the plain value
/// `value`; `field:` alone when it is empty.
fn field_line(field: &str, value: &str) -> String {
    if value.is_empty() {
        format!("{field}:\n")
    } else {
        format!("{field}: {value}\n")
    }
}

/// Migrates a store holding only `content` at `path`, and checks the
/// migration left it byte for byte, reported nothing and staged nothing.
fn assert_left_alone(path: &str, content: &str) {
    let mut store = MemoryStore::with_contents(vec![(path, content)]);
    let migration = migrate_links(kinds(), &mut store).unwrap();
    assert!(migration.is_empty(), "{content}");
    assert_eq!(migration.documents, Vec::new(), "{content}");
    assert_eq!(migration.skipped, Vec::new(), "{content}");
    assert!(nothing_staged(&mut store), "{content}");
    assert_eq!(read(&store, path), content);
}

#[test]
fn a_null_roadmap_dependencies_is_left_as_written_and_not_reported() {
    for null in NULLS {
        let roadmap = format!(
            "---\nproject: p\nroadmap: alpha\ntitle: A\nphases:\n- rdm:phase/alpha/phase-1-a\n{}---\n",
            field_line("dependencies", null)
        );
        assert_left_alone(ROADMAP, &roadmap);
        let read_back =
            Document::<Roadmap>::parse(&roadmap).unwrap_or_else(|err| panic!("{err}\n{roadmap}"));
        assert_eq!(read_back.frontmatter.dependencies, None);
    }
}

#[test]
fn a_null_roadmap_phases_fails_the_migration_as_any_unreadable_roadmap_does() {
    // `phases` is required to be a list, so the roadmap never loaded:
    // the migration names it and leaves it, like any document that
    // does not parse.
    for null in NULLS {
        let roadmap = format!(
            "---\nproject: p\nroadmap: alpha\ntitle: A\n{}dependencies:\n- rdm:roadmap/beta\n---\n",
            field_line("phases", null)
        );
        assert!(Document::<Roadmap>::parse(&roadmap).is_err(), "{roadmap}");
        let mut store = MemoryStore::with_contents(vec![(ROADMAP, roadmap.as_str())]);
        let err = migrate_links(kinds(), &mut store).unwrap_err();
        assert!(matches!(err, Error::FrontmatterParse(_)), "{err:?}");
        assert!(err.to_string().contains(ROADMAP), "{err}");
        assert!(nothing_staged(&mut store));
        assert_eq!(read(&store, ROADMAP), roadmap);
    }
}

#[test]
fn a_roadmap_dependencies_aliasing_a_null_is_left_and_not_reported() {
    // The alias reads as `~`, but the roadmap holds no such dependency:
    // the field is null, not a list.
    let roadmap = "---\nproject: p\nroadmap: alpha\ntitle: A\nx_none: &n ~\nphases:\n- rdm:phase/alpha/phase-1-a\ndependencies: *n\n---\n";
    assert_left_alone(ROADMAP, roadmap);
    let read_back = Document::<Roadmap>::parse(roadmap).unwrap();
    assert_eq!(read_back.frontmatter.dependencies, None);
}

#[test]
fn a_null_roadmap_reference_field_stays_null_when_the_other_is_respelled() {
    for null in NULLS {
        let roadmap = format!(
            "---\nproject: p\nroadmap: alpha\ntitle: A\nphases:\n- phase-1-a\n{}---\n",
            field_line("dependencies", null)
        );
        let (store, migration) = migrated(vec![(ROADMAP, &roadmap)]);
        let respelled = read(&store, ROADMAP);
        assert_eq!(
            respelled,
            roadmap.replace("- phase-1-a", "- rdm:phase/alpha/phase-1-a")
        );
        assert_eq!(migration.documents[0].fields, vec!["phases"]);
        assert_eq!(migration.skipped, Vec::new());
        Document::<Roadmap>::parse(&respelled).unwrap_or_else(|err| panic!("{err}\n{respelled}"));
    }
}

#[test]
fn a_null_plan_supersedes_or_review_implements_is_left_as_written() {
    for null in NULLS {
        let plan = BARE_PLAN_MIGRATED.replace(
            "supersedes: 'rdm:plan/p0'\n",
            &field_line("supersedes", null),
        );
        assert_left_alone(PLAN, &plan);
        assert_eq!(
            Document::<Plan>::parse(&plan)
                .unwrap()
                .frontmatter
                .supersedes,
            None
        );
        let review = BARE_REVIEW.replace("implements: plan/p1\n", &field_line("implements", null));
        assert_left_alone(REVIEW, &review);
        assert_eq!(
            Document::<Review>::parse(&review)
                .unwrap()
                .frontmatter
                .implements,
            None
        );
    }
}

#[test]
fn a_null_plan_implements_fails_the_migration_as_any_unreadable_plan_does() {
    // A plan must implement something, so it never loaded: the
    // migration names it and leaves it.
    for null in NULLS {
        let plan = BARE_PLAN_MIGRATED.replace(
            "implements: rdm:phase/alpha/phase-1-a\n",
            &field_line("implements", null),
        );
        assert!(Document::<Plan>::parse(&plan).is_err(), "{plan}");
        let mut store = MemoryStore::with_contents(vec![(PLAN, plan.as_str())]);
        let err = migrate_links(kinds(), &mut store).unwrap_err();
        assert!(matches!(err, Error::FrontmatterParse(_)), "{err:?}");
        assert!(err.to_string().contains(PLAN), "{err}");
        assert!(nothing_staged(&mut store));
        assert_eq!(read(&store, PLAN), plan);
    }
}

#[test]
fn a_double_quoted_dependency_holding_an_escaped_line_break_keeps_its_value() {
    let original = "---\nproject: p\nroadmap: alpha\ntitle: A\nphases: []\ndependencies: [\"be\\nta\"]\n---\n\nBody.\n";
    let expected = "---\nproject: p\nroadmap: alpha\ntitle: A\nphases: []\ndependencies: [\"rdm:roadmap/be\\nta\"]\n---\n\nBody.\n";
    let (mut store, _) = migrated(vec![(ROADMAP, original)]);
    let written = read(&store, ROADMAP);
    assert_eq!(written, expected);
    let before = Document::<Roadmap>::parse(original).unwrap();
    let after = Document::<Roadmap>::parse(&written).unwrap();
    assert_eq!(before.frontmatter.dependencies, Some(vec!["be\nta".into()]));
    assert_eq!(after.frontmatter, before.frontmatter);
    store.commit().unwrap();
    migrate_links(kinds(), &mut store).unwrap();
    assert!(nothing_staged(&mut store));
}

#[test]
fn every_respelled_entry_reads_back_as_the_link_of_its_value() {
    // (spelling as written in the original, the value it reads as,
    // whether it is also written in a flow list)
    let rows: &[(&str, &str, bool)] = &[
        ("'a\n\n  b'", "a\nb", true),
        ("\"a\\nb\"", "a\nb", true),
        ("\"a\\rb\"", "a\rb", true),
        ("a\tb", "a\tb", true),
        ("'a\tb'", "a\tb", true),
        ("\"a\\tb\"", "a\tb", true),
        ("\"a\\ab\"", "a\u{7}b", true),
        ("\"a\\x07b\"", "a\u{7}b", true),
        ("\"a\\x7Fb\"", "a\u{7F}b", true),
        ("\"a\\Nb\"", "a\u{85}b", true),
        ("\"a\\Lb\"", "a\u{2028}b", true),
        ("\"a\\Pb\"", "a\u{2029}b", true),
        ("\"a\\uFEFFb\"", "a\u{FEFF}b", true),
        ("a\"b", "a\"b", true),
        ("'a\"b'", "a\"b", true),
        ("\"a\\\"b\"", "a\"b", true),
        ("a\\b", "a\\b", true),
        ("'a\\b'", "a\\b", true),
        ("\"a\\\\b\"", "a\\b", true),
        ("a'b", "a'b", true),
        ("'a''b'", "a'b", true),
        ("\"a'b\"", "a'b", true),
        ("'ab:'", "ab:", true),
        ("\"ab:\"", "ab:", true),
        ("' ab'", " ab", true),
        ("\" ab\"", " ab", true),
        ("phase-1-a", "phase-1-a", true),
        ("'phase-1-a'", "phase-1-a", true),
        ("\"phase-1-a\"", "phase-1-a", true),
    ];
    let roadmap = |phases: &str, dependencies: &str| {
        format!(
            "---\nproject: p\nroadmap: alpha\ntitle: A\nphases:{phases}\ndependencies:{dependencies}\n---\n\nBody.\n"
        )
    };
    for &(spelling, value, flow) in rows {
        // (original file, field, link the entry should read as)
        let mut cases = vec![
            (
                roadmap(&format!("\n- {spelling}"), " []"),
                "phases",
                format!("rdm:phase/alpha/{value}"),
            ),
            (
                roadmap(" []", &format!("\n- {spelling}")),
                "dependencies",
                format!("rdm:roadmap/{value}"),
            ),
        ];
        if flow {
            cases.push((
                roadmap(" []", &format!(" [{spelling}]")),
                "dependencies",
                format!("rdm:roadmap/{value}"),
            ));
        }
        for (original, field, link) in cases {
            let before = Document::<Roadmap>::parse(&original)
                .unwrap_or_else(|err| panic!("{original:?}: {err}"));
            let read_as = match field {
                "phases" => before.frontmatter.phases.clone(),
                _ => before.frontmatter.dependencies.clone().unwrap(),
            };
            assert_eq!(read_as, vec![value.to_string()], "{original:?}");

            let (mut store, migration) = migrated(vec![(ROADMAP, &original)]);
            let written = read(&store, ROADMAP);
            let after = Document::<Roadmap>::parse(&written)
                .unwrap_or_else(|err| panic!("{written:?}: {err}"));
            assert_eq!(after.frontmatter, before.frontmatter, "{written:?}");
            assert_eq!(migration.skipped, Vec::new(), "{original:?}");

            let edges = rdm_kernel::edge::document_edges(
                kinds(),
                &rdm_kernel::kind::DocRef::new("roadmap", "alpha"),
                &written,
            )
            .unwrap();
            let targets: Vec<String> = edges
                .iter()
                .filter(|edge| edge.field() == Some(field))
                .map(|edge| edge.target.to_string())
                .collect();
            assert_eq!(targets, std::slice::from_ref(&link), "{written:?}");

            store.commit().unwrap();
            migrate_links(kinds(), &mut store).unwrap();
            assert!(nothing_staged(&mut store), "{written:?}");
        }
    }
}

#[test]
fn the_floor_is_raised_once_when_roadmaps_are_respelled() {
    let mut store = MemoryStore::with_contents(vec![
        (CONFIG, "min_rdm_version = \"0.1.0\"\n"),
        (ROADMAP, HAND_WRITTEN_ROADMAP),
        (ARCHIVED, &HAND_WRITTEN_ROADMAP.replace("alpha", "old")),
    ]);
    let migration = migrate_links(kinds(), &mut store).unwrap();
    let floor = rdm_core::config::links_min_rdm_version();
    assert_eq!(migration.min_rdm_version, Some(floor.clone()));
    assert_eq!(
        read(&store, CONFIG),
        format!("min_rdm_version = \"{floor}\"\n")
    );

    // Every change lands in one commit.
    store.commit().unwrap();
    let sha = store.head_sha().unwrap();
    for path in [CONFIG, ROADMAP, ARCHIVED] {
        let revisions = store.revisions_of(&RelPath::new(path).unwrap()).unwrap();
        assert_eq!(revisions.first().map(|r| r.sha.clone()), Some(sha.clone()));
    }
}

#[test]
fn the_floor_is_not_raised_when_nothing_is_respelled() {
    let config = "min_rdm_version = \"0.1.0\"\n";
    let mut store = MemoryStore::with_contents(vec![
        (CONFIG, config),
        (ROADMAP, HAND_WRITTEN_ROADMAP_MIGRATED),
    ]);
    let migration = migrate_links(kinds(), &mut store).unwrap();
    assert!(migration.is_empty());
    assert_eq!(migration.min_rdm_version, None);
    assert!(nothing_staged(&mut store));
    assert_eq!(read(&store, CONFIG), config);
}

#[test]
fn the_floor_is_not_raised_for_a_plan_or_review_only_change() {
    let config = "min_rdm_version = \"0.1.0\"\n";
    let (store, migration) = migrated(vec![
        (CONFIG, config),
        (PLAN, BARE_PLAN),
        (REVIEW, BARE_REVIEW),
    ]);
    assert_eq!(migration.documents.len(), 2);
    assert_eq!(migration.min_rdm_version, None);
    assert_eq!(read(&store, CONFIG), config);
}

#[test]
fn an_unparseable_rdm_toml_refuses_a_roadmap_respelling_and_stages_nothing() {
    let mut store = MemoryStore::with_contents(vec![
        (CONFIG, "this is = = not toml\n"),
        (ROADMAP, HAND_WRITTEN_ROADMAP),
    ]);
    let err = migrate_links(kinds(), &mut store).unwrap_err();
    assert!(
        matches!(err, Error::LinksFloorConfigParse { ref path, .. } if path == CONFIG),
        "{err:?}"
    );
    assert!(nothing_staged(&mut store));
    assert_eq!(read(&store, ROADMAP), HAND_WRITTEN_ROADMAP);
}

#[test]
fn an_unparseable_rdm_toml_does_not_stop_a_migration_with_nothing_to_do() {
    let mut store = MemoryStore::with_contents(vec![
        (CONFIG, "this is = = not toml\n"),
        (ROADMAP, HAND_WRITTEN_ROADMAP_MIGRATED),
    ]);
    assert!(migrate_links(kinds(), &mut store).unwrap().is_empty());
    assert!(nothing_staged(&mut store));
}

#[test]
fn plan_link_migration_writes_nothing() {
    let mut store = MemoryStore::with_contents(vec![
        (CONFIG, "min_rdm_version = \"0.1.0\"\n"),
        (ROADMAP, HAND_WRITTEN_ROADMAP),
    ]);
    let migration = plan_link_migration(kinds(), &store).unwrap();
    assert_eq!(migration.documents.len(), 1);
    assert!(migration.min_rdm_version.is_some());
    assert!(nothing_staged(&mut store));
}

#[test]
fn a_document_that_does_not_parse_fails_the_migration_naming_it() {
    let mut store = MemoryStore::with_contents(vec![
        (ROADMAP, HAND_WRITTEN_ROADMAP),
        ("projects/p/plans/broken.md", "---\nplan: [\n---\n"),
    ]);
    let err = migrate_links(kinds(), &mut store).unwrap_err();
    assert!(
        err.to_string().contains("projects/p/plans/broken.md"),
        "{err}"
    );
    assert!(nothing_staged(&mut store));
}
