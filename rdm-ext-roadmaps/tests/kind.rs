//! The roadmap and phase kinds as the roadmaps extension declares them: a
//! registry knows them once the extension is on its host, their paths and
//! labels are the ones the CLI spells, and their typed views keep a
//! roadmap or phase file's text — the canonical layout, every field, the
//! keys rdm does not declare, and tags as the kernel reads and writes them.

use std::collections::{BTreeSet, HashSet};
use std::sync::LazyLock;

use jiff::civil::date;
use rdm_core::document::{DeclaredKeys, Document};
use rdm_core::item_ref::ItemRef;
use rdm_core::model::{Difficulty, GateOverride, ModelTier, Priority, ReviewTarget};
use rdm_core::ops::update::TagsUpdate;
use rdm_core::vocabulary::base_registry;
use rdm_core::vocabulary::{ACTIVE, ARCHIVE, PHASE, ROADMAP, phase_stem_alias_form};
use rdm_ext_roadmaps::RoadmapsExtension;
use rdm_ext_roadmaps::kind::{
    archived_phase_path, archived_roadmap_dir, archived_roadmap_path, phase_entity, phase_path,
    roadmap_dir, roadmap_entity, roadmap_path,
};
use rdm_ext_roadmaps::model::{Phase, PhaseStatus, Roadmap};
use rdm_host::{CallContext, ExtensionError, ExtensionHost, Ports};
use rdm_kernel::describe::{EntityInfo, FieldInfo};
use rdm_kernel::doc::Doc;
use rdm_kernel::frontmatter::UnknownKeys;
use rdm_kernel::kind::{AliasForm, DocRef, KindRegistry};
use rdm_kernel::store::{DirEntryKind, MemoryStore, RelPath, Store};
use rdm_kernel::tags;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// A host over the base registry and the roadmaps extension.
fn host() -> ExtensionHost<'static> {
    let host = ExtensionHost::builder(base_registry())
        .extension(Box::new(RoadmapsExtension::new()))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    host
}

/// The registry of [`host`].
fn kinds() -> &'static KindRegistry {
    static KINDS: LazyLock<KindRegistry> = LazyLock::new(|| host().into_kinds());
    &KINDS
}

// -- the kinds, their paths and their labels --

#[test]
fn the_roadmap_and_phase_kinds_are_registered_by_their_extension() {
    assert!(base_registry().kind(ROADMAP).is_none());
    assert!(base_registry().kind(PHASE).is_none());

    for name in [ROADMAP, PHASE] {
        let kind = kinds().kind(name).unwrap_or_else(|| panic!("{name}"));
        let layouts: Vec<&str> = kind.layouts().iter().map(|l| l.name).collect();
        assert_eq!(layouts, [ACTIVE, ARCHIVE], "{name}");
        assert!(kind.view_check().is_some(), "{name}");
        assert!(kind.parts().is_none(), "{name}");
    }
    assert_eq!(
        kinds().label_path("projects/p/roadmaps/auth/roadmap.md"),
        "roadmap/auth"
    );
    assert_eq!(
        kinds().label_path("projects/p/roadmaps/auth/phase-1-design.md"),
        "phase/auth/phase-1-design"
    );
}

#[test]
fn the_path_builders_spell_where_each_kind_lives() {
    for (built, expected) in [
        (
            roadmap_dir("fbm", "two-way-players"),
            "projects/fbm/roadmaps/two-way-players",
        ),
        (
            roadmap_path("fbm", "two-way-players"),
            "projects/fbm/roadmaps/two-way-players/roadmap.md",
        ),
        (
            phase_path("fbm", "two-way-players", "phase-1-core-valuation"),
            "projects/fbm/roadmaps/two-way-players/phase-1-core-valuation.md",
        ),
        (
            archived_roadmap_dir("fbm", "alpha"),
            "projects/fbm/archive/roadmaps/alpha",
        ),
        (
            archived_roadmap_path("fbm", "alpha"),
            "projects/fbm/archive/roadmaps/alpha/roadmap.md",
        ),
        (
            archived_phase_path("fbm", "alpha", "phase-1-one"),
            "projects/fbm/archive/roadmaps/alpha/phase-1-one.md",
        ),
    ] {
        assert_eq!(built.as_str(), expected);
    }
}

#[test]
fn label_path_spells_roadmaps_and_phases_as_review_targets_label_them() {
    // The spellings must match `ReviewTarget::label` exactly, or the CLI
    // ends up with two vocabularies for the same items.
    assert_eq!(
        kinds().label_path(roadmap_path("rdm", "auth").as_str()),
        ReviewTarget::Item(ItemRef::Roadmap {
            roadmap: "auth".to_string()
        })
        .label()
    );
    assert_eq!(
        kinds().label_path(phase_path("rdm", "auth", "phase-1-design").as_str()),
        ReviewTarget::Item(ItemRef::Phase {
            roadmap: "auth".to_string(),
            stem: "phase-1-design".to_string()
        })
        .label()
    );
    assert_eq!(
        kinds().label_path(archived_phase_path("rdm", "auth", "phase-1-design").as_str()),
        "phase/auth/phase-1-design"
    );
}

#[test]
fn declared_reference_fields_expand_bare_entries() {
    let roadmap = kinds().kind(ROADMAP).unwrap();
    let r = [("roadmap", "auth")];
    assert_eq!(
        roadmap
            .reference("phases")
            .unwrap()
            .relative_ref(&r, "phase-1-a")
            .as_deref(),
        Some("phase/auth/phase-1-a")
    );
    assert_eq!(roadmap.reference("phases").unwrap().rel, "contains");
    assert_eq!(
        roadmap
            .reference("dependencies")
            .unwrap()
            .relative_ref(&r, "beta")
            .as_deref(),
        Some("roadmap/beta")
    );
}

#[test]
fn the_phase_aliases_are_a_number_and_a_legacy_stem() {
    for value in ["1", "+2", "0"] {
        assert_eq!(
            phase_stem_alias_form(value),
            Some(AliasForm::U32 { field: "phase" }),
            "{value}"
        );
    }
    for value in ["phase-1-a", "phase-10-a-b"] {
        assert_eq!(
            phase_stem_alias_form(value),
            Some(AliasForm::NumberedPrefix { prefix: "phase-" }),
            "{value}"
        );
    }
    for value in ["4294967296", "-1", "", "a", "phase-1-", "phase-x-a"] {
        assert_eq!(phase_stem_alias_form(value), None, "{value}");
    }
}

// -- what each kind describes --

/// Asserts that the field names `entity` describes match the keys serde
/// produces when serializing `sample`. Only top-level names are compared:
/// a dotted name documents a nested field.
fn assert_fields_match<T: Serialize>(sample: &T, entity: &EntityInfo) {
    let value = serde_json::to_value(sample).expect("sample should serialize");
    let serde_keys: HashSet<&str> = value
        .as_object()
        .expect("sample should serialize to a mapping")
        .keys()
        .map(String::as_str)
        .collect();
    let describe_keys: HashSet<&str> = entity
        .fields
        .iter()
        .map(|f| f.name)
        .filter(|name| !name.contains('.'))
        .collect();
    assert_eq!(serde_keys, describe_keys, "{}", entity.name);
}

#[test]
fn the_described_fields_are_the_written_keys() {
    let FullFixtures { roadmap, phase } = full_fixtures();
    assert_fields_match(&roadmap, &roadmap_entity());
    // The review stamp and the head a phase started at are not described.
    let phase = Phase {
        review_sha: None,
        review_branch: None,
        started_head: None,
        ..phase
    };
    assert_fields_match(&phase, &phase_entity());
}

fn field(entity: &EntityInfo, name: &str) -> FieldInfo {
    entity
        .fields
        .iter()
        .find(|f| f.name == name)
        .unwrap_or_else(|| panic!("{} describes {name}", entity.name))
        .clone()
}

#[test]
fn phase_status_metadata_matches_the_status_type() {
    use PhaseStatus as S;
    // Exhaustive: a new variant fails to compile here until listed.
    let _ = |s: S| match s {
        S::NotStarted
        | S::InProgress
        | S::NeedsReview
        | S::Reviewed
        | S::Done
        | S::Blocked
        | S::WontFix => {}
    };
    let all = [
        S::NotStarted,
        S::InProgress,
        S::NeedsReview,
        S::Reviewed,
        S::Done,
        S::Blocked,
        S::WontFix,
    ];
    let f = field(&phase_entity(), "status");
    let names: Vec<String> = all.iter().map(ToString::to_string).collect();
    assert_eq!(f.enum_values, names.as_slice());
    let terminal: Vec<String> = all
        .iter()
        .filter(|s| s.is_terminal())
        .map(ToString::to_string)
        .collect();
    assert_eq!(f.terminal_values, terminal);
    assert_eq!(f.terminal_values, vec!["done", "wont-fix"]);
    let flags: Vec<(String, &str)> = all
        .iter()
        .filter_map(|s| s.note().map(|n| (s.to_string(), n.flag())))
        .collect();
    let got: Vec<(String, &str)> = f
        .value_flags
        .iter()
        .map(|vf| (vf.value.to_string(), vf.flag))
        .collect();
    assert_eq!(got, flags);
}

// -- the typed views keep a file's text --

/// Canonical files of each kind: what rdm itself writes.
const CANONICAL: &[(&str, &str)] = &[
    (
        "roadmap",
        "---\nproject: p\nroadmap: r\ntitle: R\nphases:\n- rdm:phase/r/phase-1-a\n- rdm:phase/r/phase-2-b\npriority: high\ntags:\n- x\n---\n\nSummary.\n",
    ),
    (
        "phase",
        "---\nphase: 1\ntitle: Core valuation\nstatus: done\ncompleted: 2026-03-13\n---\n\n## Context\n\nDetails.\n",
    ),
];

/// Top-level keys no frontmatter type declares, as another tool might
/// write them.
const BLOCK: &str = "other_tool: 1.10\nmeta:\n  owner: other-tool\n  ids: [1.10, 0123]\n";

/// Every value of a block another tool might have written, one top-level
/// key each: numbers and words a YAML reader would retype, quoting, a flow
/// list and a block mapping with a block scalar ending the frontmatter.
const UNKNOWN_BLOCK: &str = "ver: 1.10\nsci: 1e3\nsha_like: 0123456\nflag: yes\n\
    when: 2026-03-14\ndq: \"quoted: string\"\nsq: 'it''s quoted'\npair: [x, y]\n\
    meta:\n  owner: other-tool\n  ids: [1.10, 0123]\n  note: |\n    two\n    lines\n";

/// `content`, a document rdm wrote, with `block` added at the end of its
/// frontmatter.
fn with_block(content: &str, block: &str) -> String {
    let close = content[3..].find("\n---\n").unwrap() + 4;
    format!("{}{block}{}", &content[..close], &content[close..])
}

/// `content`, a canonical document, with [`BLOCK`] after its keys, as rdm
/// writes it: a block scalar that ended the frontmatter no longer does, so
/// the empty line after it goes.
fn with_unknown_keys_as_written(content: &str) -> String {
    let close = content[3..].find("\n---\n").unwrap() + 4;
    let head = &content[..close];
    let head = head
        .strip_suffix('\n')
        .filter(|head| head.ends_with('\n'))
        .unwrap_or(head);
    format!("{head}{BLOCK}{}", &content[close..])
}

/// `content` read as a `T` and written back.
fn rewritten<T>(content: &str) -> String
where
    T: Serialize + DeserializeOwned + DeclaredKeys,
{
    Document::<T>::parse(content)
        .unwrap_or_else(|err| panic!("{err}\n{content}"))
        .render()
        .unwrap()
}

/// `text`, a document of `kind`, read through the kind's typed view and
/// written back.
fn rewritten_as(kind: &str, text: &str) -> String {
    match kind {
        ROADMAP => rewritten::<Roadmap>(text),
        PHASE => rewritten::<Phase>(text),
        other => panic!("not a roadmaps kind: {other}"),
    }
}

/// `content` read as a `T` from a [`Doc`] writes the same document, and
/// reading it that way gives what [`Document::parse`] gives.
fn assert_viewed_through_a_doc<T>(content: &str, what: &str)
where
    T: Serialize + DeserializeOwned + DeclaredKeys + PartialEq + std::fmt::Debug,
{
    let read = Doc::parse(content).unwrap_or_else(|err| panic!("{what}: {err}"));
    let viewed =
        Document::<T>::from_doc(read.clone()).unwrap_or_else(|err| panic!("{what}: {err}"));
    assert_eq!(
        viewed,
        Document::<T>::parse(content).unwrap(),
        "{what}: parse is from_doc of Doc::parse"
    );
    let written = viewed.to_doc().unwrap();
    assert_eq!(written.render().unwrap(), content, "{what}");
    for key in ["other_tool", "meta"] {
        if read.entry(key).is_some() {
            assert_eq!(written.entry(key), read.entry(key), "{what}: {key}");
        }
    }
}

fn assert_viewed_through_a_doc_as(kind: &str, content: &str, what: &str) {
    match kind {
        ROADMAP => assert_viewed_through_a_doc::<Roadmap>(content, what),
        PHASE => assert_viewed_through_a_doc::<Phase>(content, what),
        other => panic!("not a roadmaps kind: {other}"),
    }
}

/// `content` read into a [`Doc`] and rendered back.
fn doc_round_trip(content: &str) -> String {
    Doc::parse(content)
        .unwrap_or_else(|err| panic!("{err}\n{content}"))
        .render()
        .unwrap_or_else(|err| panic!("{err}\n{content}"))
}

#[test]
fn a_canonical_roadmap_and_phase_are_read_and_written_back_byte_for_byte() {
    for (kind, content) in CANONICAL {
        assert_eq!(&rewritten_as(kind, content), content, "{kind}");
        assert_eq!(&doc_round_trip(content), content, "{kind} through a Doc");
        assert_viewed_through_a_doc_as(kind, content, kind);

        let with_keys = with_unknown_keys_as_written(content);
        let read = Doc::parse(&with_keys).unwrap();
        assert!(read.entry("other_tool").is_some(), "{kind}");
        assert!(read.entry("meta").is_some(), "{kind}");
        assert_viewed_through_a_doc_as(kind, &with_keys, &format!("{kind} with unknown keys"));
        let with_keys = with_block(content, BLOCK);
        assert_eq!(
            doc_round_trip(&with_keys),
            with_keys,
            "{kind} with unknown keys through a Doc"
        );
    }
}

#[test]
fn a_roadmap_and_phase_without_unknown_keys_are_written_as_before() {
    // Keys out of order, single-quoted strings, flow lists, explicit
    // nulls, and a block scalar ending the frontmatter.
    let cases: &[(&str, &str, &str)] = &[
        (
            "roadmap",
            "---\ntitle: 'R'\nroadmap: r\nproject: p\nphases: [phase-1-a]\ntags: [a, b]\ndependencies: ~\n---\n\nSummary.\n",
            "---\nproject: p\nroadmap: r\ntitle: R\nphases:\n- rdm:phase/r/phase-1-a\ntags:\n- a\n- b\n---\n\nSummary.\n",
        ),
        (
            "phase",
            "---\nstatus: in-progress\nphase: 2\ntitle: 'Keeper: service'\ntags: [a, b]\ncommit: ~\nblocked_reason: |\n  waiting\n  on x\n---\n\nBody.\n",
            "---\nphase: 2\ntitle: \"Keeper: service\"\nstatus: in-progress\ntags:\n- a\n- b\nblocked_reason: |-\n  waiting\n  on x\n---\n\nBody.\n",
        ),
    ];
    for (kind, content, expected) in cases {
        assert_eq!(&rewritten_as(kind, content), expected, "{kind}");
    }
}

#[test]
fn parse_phase_document() {
    let content = "---\nphase: 1\ntitle: Core valuation\nstatus: done\ncompleted: 2026-03-13\n---\n\n## Context\n\nSome details.\n";
    let doc: Document<Phase> = Document::parse(content).unwrap();
    assert_eq!(doc.frontmatter.phase, 1);
    assert_eq!(doc.frontmatter.title, "Core valuation");
    assert_eq!(doc.frontmatter.status, PhaseStatus::Done);
    assert_eq!(doc.frontmatter.completed, Some(date(2026, 3, 13)));
    assert_eq!(doc.body, "## Context\n\nSome details.\n");
}

#[test]
fn a_phase_s_completed_date_is_written_back_byte_for_byte() {
    let content = "---\nphase: 1\ntitle: Core valuation\nstatus: done\ncompleted: 2026-03-04\n---\n\nDetails.\n";
    let doc: Document<Phase> = Document::parse(content).unwrap();
    assert_eq!(doc.frontmatter.completed, Some(date(2026, 3, 4)));
    assert_eq!(doc.render().unwrap(), content);
}

/// A phase file whose `completed` date is spelled `completed` and whose gate
/// override's `at` date is spelled `at`.
fn dated_phase(completed: &str, at: &str) -> String {
    format!(
        "---\nphase: 1\ntitle: Core valuation\nstatus: reviewed\ncompleted: {completed}\ngate_override:\n  reason: hotfix\n  actor: ed\n  at: {at}\n---\n\nDetails.\n"
    )
}

#[test]
fn a_phase_s_hand_written_completed_date_is_read_and_written_padded() {
    let doc: Document<Phase> = Document::parse(&dated_phase("2026-3-4", "2026-03-14")).unwrap();
    assert_eq!(doc.frontmatter.completed, Some(date(2026, 3, 4)));
    assert_eq!(
        doc.render().unwrap(),
        dated_phase("2026-03-04", "2026-03-14")
    );
}

#[test]
fn a_gate_override_s_hand_written_date_is_read_and_written_padded() {
    let doc: Document<Phase> = Document::parse(&dated_phase("2026-03-14", "2026-3-4")).unwrap();
    let recorded = doc.frontmatter.gate_override.as_ref().unwrap();
    assert_eq!(recorded.at, date(2026, 3, 4));
    assert_eq!(
        doc.render().unwrap(),
        dated_phase("2026-03-14", "2026-03-04")
    );
}

/// Asserts that `text`, a phase file holding a date with a time, is refused
/// for the form of its date.
fn assert_date_refused(text: &str) {
    let Err(err) = Document::<Phase>::parse(text) else {
        panic!("it was read:\n{text}");
    };
    assert!(err.to_string().contains("YYYY-MM-DD"), "{err}\n{text}");
}

#[test]
fn a_phase_s_completed_date_with_a_time_is_refused() {
    assert_date_refused(&dated_phase("2026-03-14T10:00:00", "2026-03-14"));
}

#[test]
fn a_gate_override_s_date_with_a_time_is_refused() {
    assert_date_refused(&dated_phase("2026-03-14", "2026-03-14T10:00:00"));
}

#[test]
fn render_phase_document() {
    let doc = Document {
        frontmatter: Phase {
            phase: 1,
            title: "Core valuation".to_string(),
            status: PhaseStatus::Done,
            tags: None,
            completed: Some(date(2026, 3, 13)),
            commit: None,
            review_sha: None,
            review_branch: None,
            started_head: None,
            difficulty: None,
            model: None,
            blocked_reason: None,
            gate_override: None,
        },
        body: "## Context\n\nDetails.\n".to_string(),
        unknown: UnknownKeys::default(),
    };
    let rendered = doc.render().unwrap();
    assert!(rendered.starts_with("---\n"));
    assert!(rendered.contains("phase: 1"));
    assert!(rendered.contains("status: done"));
    assert!(rendered.contains("## Context"));
}

/// A roadmap and a phase, each with every field set.
struct FullFixtures {
    roadmap: Roadmap,
    phase: Phase,
}

fn full_fixtures() -> FullFixtures {
    let date = date(2026, 3, 14);
    let s = || "s".to_string();
    let roadmap = Roadmap {
        project: "p".to_string(),
        roadmap: "r".to_string(),
        title: s(),
        phases: vec!["phase-1-a".to_string()],
        dependencies: Some(vec![s()]),
        priority: Some(Priority::Low),
        tags: Some(vec![s()]),
    };
    let phase = Phase {
        phase: 3,
        title: s(),
        status: PhaseStatus::Reviewed,
        tags: Some(vec![s()]),
        completed: Some(date),
        commit: Some(s()),
        review_sha: Some(s()),
        review_branch: Some(s()),
        started_head: Some(s()),
        difficulty: Some(Difficulty::Hard),
        model: Some(ModelTier::Large),
        blocked_reason: Some(s()),
        gate_override: Some(GateOverride {
            reason: s(),
            actor: s(),
            at: date,
        }),
    };
    FullFixtures { roadmap, phase }
}

/// Writes `full` with a block of unknown keys added, reads it, changes a
/// declared field with `mutate` and writes it again: the declared keys are
/// written as rdm writes them, and the block follows them unchanged.
fn assert_unknown_kept_through_a_rewrite<T>(full: T, mutate: impl FnOnce(&mut T), what: &str)
where
    T: Serialize + DeserializeOwned + DeclaredKeys + Clone + PartialEq + std::fmt::Debug,
{
    let block = "other_tool: 1.10\nmeta:\n  owner: other-tool\n  ids: [1, 0123]\n";
    let declared = Document {
        frontmatter: full,
        body: "Body.\n".to_string(),
        unknown: UnknownKeys::default(),
    };
    let content = with_block(&declared.render().unwrap(), block);
    let mut doc = Document::<T>::parse(&content).unwrap_or_else(|err| panic!("{what}: {err}"));
    assert_eq!(doc.frontmatter, declared.frontmatter, "{what}");

    mutate(&mut doc.frontmatter);
    assert_ne!(doc.frontmatter, declared.frontmatter, "{what}");
    let rendered = doc.render().unwrap();
    let mutated = Document {
        frontmatter: doc.frontmatter.clone(),
        body: doc.body.clone(),
        unknown: UnknownKeys::default(),
    };
    assert_eq!(
        rendered,
        with_block(&mutated.render().unwrap(), block),
        "{what}"
    );
    let reread = Document::<T>::parse(&rendered).unwrap_or_else(|err| panic!("{what}: {err}"));
    assert_eq!(reread.frontmatter, doc.frontmatter, "{what}");
    assert_eq!(reread.render().unwrap(), rendered, "{what}");
}

/// `full`, with [`UNKNOWN_BLOCK`] in its unknown keys, converts to a
/// [`Doc`] and back with nothing lost.
fn assert_converts_without_loss<T>(full: T, what: &str)
where
    T: Serialize + DeserializeOwned + DeclaredKeys + Clone + PartialEq + std::fmt::Debug,
{
    let plain = Document {
        frontmatter: full,
        body: "Body.\n".to_string(),
        unknown: UnknownKeys::default(),
    };
    let doc = Document::<T>::parse(&with_block(&plain.render().unwrap(), UNKNOWN_BLOCK))
        .unwrap_or_else(|err| panic!("{what}: {err}"));
    assert!(!doc.unknown.is_empty(), "{what}");
    let back = Document::<T>::from_doc(doc.to_doc().unwrap())
        .unwrap_or_else(|err| panic!("{what}: {err}"));
    assert_eq!(back, doc, "{what}");
}

#[test]
fn a_rewrite_keeps_every_field_and_the_keys_rdm_does_not_declare() {
    let FullFixtures { roadmap, phase } = full_fixtures();
    assert_unknown_kept_through_a_rewrite(
        roadmap.clone(),
        |r| r.priority = Some(Priority::High),
        "roadmap",
    );
    assert_unknown_kept_through_a_rewrite(phase.clone(), |p| p.status = PhaseStatus::Done, "phase");
    assert_converts_without_loss(roadmap, "roadmap");
    assert_converts_without_loss(phase, "phase");
}

/// `full` with the body `Body.\n`, written; when `block` is not empty,
/// that text read back with `block` added at the end of its frontmatter
/// and written again.
fn written_with_block<T>(full: &T, block: &str) -> String
where
    T: Serialize + DeserializeOwned + DeclaredKeys + Clone,
{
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
    Document::<T>::parse(&with_block(&plain, block))
        .unwrap()
        .render()
        .unwrap()
}

/// The cases of one kind: written as it is, with [`UNKNOWN_BLOCK`], with
/// an unknown `|` and `|-` block scalar last, and with a declared `|`,
/// `|-` and `|+` block scalar last, which `set_last` makes.
fn rendering_cases_of<T>(
    cases: &mut Vec<(String, String)>,
    kind: &str,
    full: &T,
    set_last: fn(&mut T, String),
) where
    T: Serialize + DeserializeOwned + DeclaredKeys + Clone,
{
    for (case, block) in [
        ("as it is", ""),
        ("with the unknown block", UNKNOWN_BLOCK),
        ("with an unknown | last", "note: |\n  two\n  lines\n"),
        ("with an unknown |- last", "note: |-\n  two\n  lines\n"),
    ] {
        cases.push((format!("{kind} {case}"), written_with_block(full, block)));
    }
    for (header, value) in [("|", "a\nb\n"), ("|-", "a\nb"), ("|+", "a\nb\n\n")] {
        let mut full = full.clone();
        set_last(&mut full, value.to_string());
        cases.push((
            format!("{kind} with a declared {header} last"),
            written_with_block(&full, ""),
        ));
    }
}

/// What each rendering case was written as before the generic `Doc`, in
/// the same order. A phase's last value is a block scalar case once its
/// gate override is cleared.
const RENDERED: &[(&str, &str)] = &[
    (
        "roadmap as it is",
        "---\nproject: p\nroadmap: r\ntitle: s\nphases:\n- rdm:phase/r/phase-1-a\ndependencies:\n- rdm:roadmap/s\npriority: low\ntags:\n- s\n---\n\nBody.\n",
    ),
    (
        "roadmap with the unknown block",
        "---\nproject: p\nroadmap: r\ntitle: s\nphases:\n- rdm:phase/r/phase-1-a\ndependencies:\n- rdm:roadmap/s\npriority: low\ntags:\n- s\nver: 1.10\nsci: 1e3\nsha_like: 0123456\nflag: yes\nwhen: 2026-03-14\ndq: \"quoted: string\"\nsq: 'it''s quoted'\npair: [x, y]\nmeta:\n  owner: other-tool\n  ids: [1.10, 0123]\n  note: |\n    two\n    lines\n---\n\nBody.\n",
    ),
    (
        "roadmap with an unknown | last",
        "---\nproject: p\nroadmap: r\ntitle: s\nphases:\n- rdm:phase/r/phase-1-a\ndependencies:\n- rdm:roadmap/s\npriority: low\ntags:\n- s\nnote: |\n  two\n  lines\n---\n\nBody.\n",
    ),
    (
        "roadmap with an unknown |- last",
        "---\nproject: p\nroadmap: r\ntitle: s\nphases:\n- rdm:phase/r/phase-1-a\ndependencies:\n- rdm:roadmap/s\npriority: low\ntags:\n- s\nnote: |-\n  two\n  lines\n---\n\nBody.\n",
    ),
    (
        "roadmap with a declared | last",
        "---\nproject: p\nroadmap: r\ntitle: s\nphases:\n- rdm:phase/r/phase-1-a\ndependencies:\n- rdm:roadmap/s\npriority: low\ntags:\n- |\n  a\n  b\n\n---\n\nBody.\n",
    ),
    (
        "roadmap with a declared |- last",
        "---\nproject: p\nroadmap: r\ntitle: s\nphases:\n- rdm:phase/r/phase-1-a\ndependencies:\n- rdm:roadmap/s\npriority: low\ntags:\n- |-\n  a\n  b\n---\n\nBody.\n",
    ),
    (
        "roadmap with a declared |+ last",
        "---\nproject: p\nroadmap: r\ntitle: s\nphases:\n- rdm:phase/r/phase-1-a\ndependencies:\n- rdm:roadmap/s\npriority: low\ntags:\n- |+\n  a\n  b\n\n\n---\n\nBody.\n",
    ),
    (
        "phase as it is",
        "---\nphase: 3\ntitle: s\nstatus: reviewed\ntags:\n- s\ncompleted: 2026-03-14\ncommit: s\nreview_sha: s\nreview_branch: s\nstarted_head: s\ndifficulty: hard\nmodel: large\nblocked_reason: s\ngate_override:\n  reason: s\n  actor: s\n  at: 2026-03-14\n---\n\nBody.\n",
    ),
    (
        "phase with the unknown block",
        "---\nphase: 3\ntitle: s\nstatus: reviewed\ntags:\n- s\ncompleted: 2026-03-14\ncommit: s\nreview_sha: s\nreview_branch: s\nstarted_head: s\ndifficulty: hard\nmodel: large\nblocked_reason: s\ngate_override:\n  reason: s\n  actor: s\n  at: 2026-03-14\nver: 1.10\nsci: 1e3\nsha_like: 0123456\nflag: yes\nwhen: 2026-03-14\ndq: \"quoted: string\"\nsq: 'it''s quoted'\npair: [x, y]\nmeta:\n  owner: other-tool\n  ids: [1.10, 0123]\n  note: |\n    two\n    lines\n---\n\nBody.\n",
    ),
    (
        "phase with an unknown | last",
        "---\nphase: 3\ntitle: s\nstatus: reviewed\ntags:\n- s\ncompleted: 2026-03-14\ncommit: s\nreview_sha: s\nreview_branch: s\nstarted_head: s\ndifficulty: hard\nmodel: large\nblocked_reason: s\ngate_override:\n  reason: s\n  actor: s\n  at: 2026-03-14\nnote: |\n  two\n  lines\n---\n\nBody.\n",
    ),
    (
        "phase with an unknown |- last",
        "---\nphase: 3\ntitle: s\nstatus: reviewed\ntags:\n- s\ncompleted: 2026-03-14\ncommit: s\nreview_sha: s\nreview_branch: s\nstarted_head: s\ndifficulty: hard\nmodel: large\nblocked_reason: s\ngate_override:\n  reason: s\n  actor: s\n  at: 2026-03-14\nnote: |-\n  two\n  lines\n---\n\nBody.\n",
    ),
    (
        "phase with a declared | last",
        "---\nphase: 3\ntitle: s\nstatus: reviewed\ntags:\n- s\ncompleted: 2026-03-14\ncommit: s\nreview_sha: s\nreview_branch: s\nstarted_head: s\ndifficulty: hard\nmodel: large\nblocked_reason: |\n  a\n  b\n\n---\n\nBody.\n",
    ),
    (
        "phase with a declared |- last",
        "---\nphase: 3\ntitle: s\nstatus: reviewed\ntags:\n- s\ncompleted: 2026-03-14\ncommit: s\nreview_sha: s\nreview_branch: s\nstarted_head: s\ndifficulty: hard\nmodel: large\nblocked_reason: |-\n  a\n  b\n---\n\nBody.\n",
    ),
    (
        "phase with a declared |+ last",
        "---\nphase: 3\ntitle: s\nstatus: reviewed\ntags:\n- s\ncompleted: 2026-03-14\ncommit: s\nreview_sha: s\nreview_branch: s\nstarted_head: s\ndifficulty: hard\nmodel: large\nblocked_reason: |+\n  a\n  b\n\n\n---\n\nBody.\n",
    ),
];

#[test]
fn a_roadmap_and_phase_are_written_as_before_for_every_last_value_shape() {
    let FullFixtures { roadmap, phase } = full_fixtures();
    let mut cases = Vec::new();
    rendering_cases_of(&mut cases, "roadmap", &roadmap, |r, v| {
        *r.tags.as_mut().unwrap().last_mut().unwrap() = v;
    });
    rendering_cases_of(&mut cases, "phase", &phase, |p, v| {
        p.gate_override = None;
        p.blocked_reason = Some(v);
    });
    assert_eq!(cases.len(), RENDERED.len());
    for ((name, written), (expected_name, expected)) in cases.iter().zip(RENDERED) {
        assert_eq!(name, expected_name);
        assert_eq!(written, expected, "{name}");
    }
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

/// A task with every string-valued field, its tags and its gate override's
/// reason and actor set to `s`.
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

/// Asserts that `frontmatter`, written as a document, reads back as
/// exactly what was written, and that what was read is written to the
/// same bytes.
fn assert_stable<T>(frontmatter: T, body: &str, what: &str)
where
    T: Serialize + DeserializeOwned + DeclaredKeys + PartialEq + std::fmt::Debug,
{
    let doc = Document {
        frontmatter,
        body: body.to_string(),
        unknown: UnknownKeys::default(),
    };
    let first = doc.render().unwrap();
    let read = Document::<T>::parse(&first).unwrap_or_else(|err| panic!("{what}: {err}\n{first}"));
    assert_eq!(read, doc, "{what}\n{first}");
    let second = read.render().unwrap();
    assert_eq!(second, first, "{what}: written a second time");
}

#[test]
fn a_phase_is_read_back_whole_and_written_the_same_twice() {
    for s in strings_for_every_position() {
        // `blocked_reason` is the last value.
        let phase = Phase {
            phase: 3,
            title: s.clone(),
            status: PhaseStatus::Blocked,
            tags: Some(vec![s.clone(), "z".to_string()]),
            completed: Some(date(2026, 3, 13)),
            commit: Some(s.clone()),
            review_sha: Some(s.clone()),
            review_branch: Some(s.clone()),
            started_head: Some(s.clone()),
            difficulty: Some(Difficulty::Hard),
            model: Some(ModelTier::Large),
            blocked_reason: Some(s.clone()),
            gate_override: None,
        };
        let overridden = Phase {
            gate_override: Some(GateOverride {
                reason: s.clone(),
                actor: s.clone(),
                at: date(2026, 1, 2),
            }),
            ..phase.clone()
        };
        assert_stable(phase, "Body.\n", &format!("phase {s:?}"));
        assert_stable(overridden, "Body.\n", &format!("overridden phase {s:?}"));
    }
}

#[test]
fn a_roadmap_is_read_back_whole_and_written_the_same_twice() {
    for s in strings_for_every_position() {
        // The last tag is the last value.
        let roadmap = Roadmap {
            project: "p".to_string(),
            roadmap: "r".to_string(),
            title: s.clone(),
            phases: vec!["phase-1-a".to_string(), s.clone()],
            dependencies: Some(vec![s.clone()]),
            priority: Some(Priority::Low),
            tags: Some(vec!["a".to_string(), s.clone()]),
        };
        assert_stable(roadmap, "Body.\n", &format!("roadmap {s:?}"));
    }
}

// -- every roadmap and phase file rdm writes --

/// A store holding project `p`; roadmap `live` with phase `phase-1-first`,
/// blocked with a multi-line reason; and roadmap `old`, with the same
/// phase, archived.
fn store_with_every_layout() -> MemoryStore {
    let mut store = MemoryStore::new();
    rdm_core::ops::project::create_project(&mut store, "p", "P").unwrap();
    for (slug, reason) in [("live", Some("waiting on\nanother team\n")), ("old", None)] {
        let roadmap = Document {
            frontmatter: Roadmap {
                project: "p".to_string(),
                roadmap: slug.to_string(),
                title: "A roadmap".to_string(),
                phases: vec!["phase-1-first".to_string()],
                dependencies: None,
                priority: None,
                tags: Some(vec!["x".to_string()]),
            },
            body: "Summary.\n".to_string(),
            unknown: UnknownKeys::default(),
        };
        rdm_ext_roadmaps::io::write_roadmap(&mut store, "p", slug, &roadmap).unwrap();
        let phase = Document {
            frontmatter: Phase {
                phase: 1,
                title: "First".to_string(),
                status: PhaseStatus::NotStarted,
                tags: None,
                completed: None,
                commit: None,
                review_sha: None,
                review_branch: None,
                started_head: None,
                difficulty: None,
                model: None,
                blocked_reason: reason.map(str::to_string),
                gate_override: None,
            },
            body: "## Context\n\nDetails.\n".to_string(),
            unknown: UnknownKeys::default(),
        };
        rdm_ext_roadmaps::io::write_phase(&mut store, "p", slug, "phase-1-first", &phase).unwrap();
    }
    for doc in [
        DocRef::new(PHASE, "old/phase-1-first"),
        DocRef::new(ROADMAP, "old"),
    ] {
        rdm_kernel::relocate::relocate(kinds(), &mut store, "p", &doc, ARCHIVE).unwrap();
    }
    store
}

/// Every file under `dir` in `store`, recursively.
fn files_under(store: &MemoryStore, dir: &RelPath, files: &mut Vec<RelPath>) {
    for entry in store.list(dir).unwrap() {
        let path = dir.join(&entry.name).unwrap();
        match entry.kind {
            DirEntryKind::Dir => files_under(store, &path, files),
            DirEntryKind::File => files.push(path),
        }
    }
}

/// The ids of a typed list.
fn ids<T>(list: Vec<(String, T)>) -> Vec<String> {
    list.into_iter().map(|(id, _)| id).collect()
}

#[test]
fn every_roadmap_and_phase_file_is_enumerated_classified_and_read_back() {
    let store = store_with_every_layout();
    let labels = |kind: &str, layout: &str, bound: &[(&str, &str)]| -> Vec<String> {
        kinds()
            .enumerate(&store, kind, Some(layout), bound)
            .unwrap()
            .into_iter()
            .map(|found| found.at.label())
            .collect()
    };
    let p = [("project", "p")];
    let live = [("project", "p"), ("roadmap", "live")];
    let old = [("project", "p"), ("roadmap", "old")];
    assert_eq!(labels(ROADMAP, ACTIVE, &p), ["roadmap/live"]);
    assert_eq!(labels(ROADMAP, ARCHIVE, &p), ["roadmap/old"]);
    assert_eq!(labels(PHASE, ACTIVE, &live), ["phase/live/phase-1-first"]);
    assert_eq!(labels(PHASE, ARCHIVE, &old), ["phase/old/phase-1-first"]);

    // Together the two kinds account for every document but `project.md`,
    // and each renders back from a `Doc` byte for byte.
    let mut enumerated = BTreeSet::new();
    for kind in [ROADMAP, PHASE] {
        let spec = kinds().kind(kind).unwrap();
        for found in kinds().enumerate(&store, kind, None, &[]).unwrap() {
            let at = &found.at;
            let doc = at.doc_ref();
            assert_eq!(kinds().doc_ref(at.kind(), at.id()), Some(doc.clone()));
            if at.layout() == spec.layouts()[0].name {
                let project = at.var("project").unwrap();
                assert_eq!(kinds().doc_path(&doc, project), Some(found.path.clone()));
            }
            assert!(enumerated.insert(found.path.as_str().to_string()));
        }
    }
    let mut written = Vec::new();
    files_under(&store, &RelPath::new("projects").unwrap(), &mut written);
    for path in &written {
        let content = store.read(path).unwrap();
        assert_eq!(doc_round_trip(&content), content, "{path}");
    }
    let written: BTreeSet<String> = written
        .iter()
        .map(|path| path.as_str().to_string())
        .filter(|path| path.ends_with(".md") && path != "projects/p/project.md")
        .collect();
    assert_eq!(enumerated, written);

    // The typed lists return the same documents.
    let roadmaps = |docs: Vec<Document<Roadmap>>| {
        docs.into_iter()
            .map(|doc| doc.frontmatter.roadmap)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        roadmaps(rdm_ext_roadmaps::io::list_roadmaps(&store, "p").unwrap()),
        ["live"]
    );
    assert_eq!(
        roadmaps(rdm_ext_roadmaps::io::list_archived_roadmaps(&store, "p").unwrap()),
        ["old"]
    );
    assert_eq!(
        ids(rdm_ext_roadmaps::io::list_phases(&store, "p", "live").unwrap()),
        ["phase-1-first"]
    );
    assert_eq!(
        ids(rdm_ext_roadmaps::io::list_archived_phases(&store, "p", "old").unwrap()),
        ["phase-1-first"]
    );
}

// -- tags --

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_string()).collect()
}

/// Writes tags `k, x` on every stored roadmap and phase, in every layout.
fn tag_every_document(store: &mut MemoryStore) {
    for kind in [ROADMAP, PHASE] {
        let found = kinds().enumerate(store, kind, None, &[]).unwrap();
        assert!(!found.is_empty(), "{kind}");
        for doc in &found {
            let mut parsed = Doc::parse(&store.read(&doc.path).unwrap()).unwrap();
            tags::write(&mut parsed, Some(strings(&["k", "x"]))).unwrap();
            store.write(&doc.path, parsed.render().unwrap()).unwrap();
        }
    }
}

#[test]
fn a_roadmap_and_phase_accept_and_preserve_tags() {
    let mut store = store_with_every_layout();
    tag_every_document(&mut store);
    for kind in [ROADMAP, PHASE] {
        let spec = kinds().kind(kind).unwrap();
        for found in kinds().enumerate(&store, kind, None, &[]).unwrap() {
            let text = store.read(&found.path).unwrap();
            let label = found.path.as_str();
            // (a) The kind's typed view accepts it.
            spec.view_check().unwrap()(&found.path, &text)
                .unwrap_or_else(|err| panic!("{label}: {err}"));
            // (b) The kernel reads the tags back.
            assert_eq!(
                tags::read(&Doc::parse(&text).unwrap()).unwrap(),
                Some(strings(&["k", "x"])),
                "{label}"
            );
            // (c) A typed rewrite keeps them, with the same value.
            let rewritten = rewritten_as(kind, &text);
            assert_eq!(
                tags::read(&Doc::parse(&rewritten).unwrap()).unwrap(),
                Some(strings(&["k", "x"])),
                "{label}:\n{rewritten}"
            );
        }
    }

    let listed: Vec<String> = tags::list(kinds(), &store, "p", &[], &strings(&["k"]))
        .unwrap()
        .into_iter()
        .map(|tagged| tagged.doc.label())
        .collect();
    assert_eq!(listed, ["roadmap/live", "phase/live/phase-1-first"]);
}

#[test]
fn kernel_tags_read_as_the_typed_views_read_them() {
    for (kind, canonical) in CANONICAL {
        let mut untagged = Doc::parse(canonical).unwrap();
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
            let kernel = tags::read(&Doc::parse(&text).unwrap()).unwrap();
            let typed = match *kind {
                ROADMAP => Document::<Roadmap>::parse(&text).unwrap().frontmatter.tags,
                _ => Document::<Phase>::parse(&text).unwrap().frontmatter.tags,
            };
            assert_eq!(kernel, typed, "{kind} {spelling:?}");
        }
    }
}

#[test]
fn a_kernel_tag_write_is_byte_identical_to_a_typed_write() {
    let mut store = store_with_every_layout();
    let raw = || strings(&[" k", "x", "k", ""]);
    let set = |store: &mut MemoryStore, kind: &str, update: TagsUpdate| match kind {
        ROADMAP => {
            let mut doc = rdm_ext_roadmaps::io::load_roadmap(store, "p", "live").unwrap();
            update.apply(&mut doc.frontmatter.tags);
            rdm_ext_roadmaps::io::write_roadmap(store, "p", "live", &doc).unwrap();
        }
        _ => {
            let mut doc =
                rdm_ext_roadmaps::io::load_phase(store, "p", "live", "phase-1-first").unwrap();
            update.apply(&mut doc.frontmatter.tags);
            rdm_ext_roadmaps::io::write_phase(store, "p", "live", "phase-1-first", &doc).unwrap();
        }
    };
    for (kind, path) in [
        (ROADMAP, roadmap_path("p", "live")),
        (PHASE, phase_path("p", "live", "phase-1-first")),
    ] {
        // Over a document carrying tags, the entry is rewritten in place:
        // byte for byte what the typed write gives.
        set(&mut store, kind, TagsUpdate::Set(strings(&["old"])));
        let mut kernel = Doc::parse(&store.read(&path).unwrap()).unwrap();
        tags::write(&mut kernel, Some(raw())).unwrap();
        set(&mut store, kind, TagsUpdate::Set(raw()));
        let typed = store.read(&path).unwrap();
        assert_eq!(kernel.render().unwrap(), typed, "{kind}");

        // Over one without, the entry is appended after the last; read
        // back and rewritten through the typed view, it is the same
        // document (key order carries no meaning).
        set(&mut store, kind, TagsUpdate::Clear);
        let mut kernel = Doc::parse(&store.read(&path).unwrap()).unwrap();
        tags::write(&mut kernel, Some(raw())).unwrap();
        assert_eq!(
            rewritten_as(kind, &kernel.render().unwrap()),
            typed,
            "{kind}"
        );
    }
}

// -- a malformed file is refused by its kind's view check --

#[test]
fn a_malformed_roadmap_or_phase_file_is_refused_by_its_view_check() {
    let (roadmap, phase) = (CANONICAL[0].1, CANONICAL[1].1);
    for (kind, path, text, bad) in [
        (
            ROADMAP,
            roadmap_path("p", "r"),
            roadmap.replace("priority: high", "priority: sideways"),
            "sideways",
        ),
        (
            ROADMAP,
            roadmap_path("p", "r"),
            "---\nroadmap: [unclosed\n---\n".to_string(),
            "unclosed",
        ),
        (
            PHASE,
            phase_path("p", "r", "phase-1-a"),
            phase.replace("status: done", "status: sideways"),
            "sideways",
        ),
        (
            PHASE,
            phase_path("p", "r", "phase-1-a"),
            phase.replace("phase: 1", "phase: one"),
            "one",
        ),
    ] {
        let check = kinds().kind(kind).unwrap().view_check().unwrap();
        let canonical = if kind == ROADMAP { roadmap } else { phase };
        assert!(check(&path, canonical).is_ok(), "{kind}");
        let err = check(&path, &text).expect_err(bad);
        assert!(!err.to_string().is_empty(), "{kind} {bad}");
    }

    // Through the host, `doc.tags` names the malformed file by its path.
    let counts = tag_counts(roadmap).unwrap();
    assert_eq!(counts[0]["tag"], "x", "{counts}");
    assert_eq!(counts[0]["kinds"]["roadmap"], 1, "{counts}");
    let error = tag_counts(&roadmap.replace("priority: high", "priority: sideways")).unwrap_err();
    let path = roadmap_path("p", "r");
    assert!(
        error.message.contains(path.as_str()) && error.message.contains("sideways"),
        "{error}"
    );
}

/// The host's `doc.tags` over project `p` holding `roadmap` as roadmap `r`.
fn tag_counts(roadmap: &str) -> Result<Value, ExtensionError> {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "p", "P").unwrap();
    store
        .write(&roadmap_path("p", "r"), roadmap.to_string())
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
