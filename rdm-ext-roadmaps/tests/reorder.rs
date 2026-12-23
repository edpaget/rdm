//! Reorganizing a roadmap's phases in place: `renumber_phases`, an
//! inserting `create_phase` and `split_phase` rewrite only `phase:` fields
//! and the roadmap's `phases` list (adding the new phase's file), so no
//! phase file is renamed or deleted and every reference keeps naming the
//! same phase.

use std::collections::BTreeMap;

use rdm_core::document::Document;
use rdm_core::error::Error as CoreError;
use rdm_ext_roadmaps::Error;
use rdm_ext_roadmaps::model::Phase;
use rdm_ext_roadmaps::ops::reorder::{Renumber, SplitPhase, renumber_phases, split_phase};
use rdm_extkit::test_support::seed::{
    SeedPhase, SeedRoadmap, seed_bare_phase, seed_phase, seed_roadmap,
};
use rdm_kernel::store::{DirEntryKind, MemoryStore, RelPath, Store, VersionedStore};

const PROJECT: &str = "fbm";
const ROADMAP: &str = "r";

/// Every file beneath `dir`, path to contents.
fn files_beneath(store: &MemoryStore, dir: &RelPath) -> BTreeMap<String, String> {
    let mut files = BTreeMap::new();
    for entry in store.list(dir).unwrap() {
        let path = dir.join(&entry.name).unwrap();
        match entry.kind {
            DirEntryKind::File => {
                files.insert(path.as_str().to_string(), store.read(&path).unwrap());
            }
            DirEntryKind::Dir => files.extend(files_beneath(store, &path)),
        }
    }
    files
}

fn project_dir() -> RelPath {
    RelPath::new(&format!("projects/{PROJECT}")).unwrap()
}

/// A committed project with roadmap `r` holding `phases`: each `(number,
/// slug, bare)`, stored under `<slug>` when `bare`, else under the legacy
/// `phase-<number>-<slug>`.
fn seeded(phases: &[(u32, &str, bool)]) -> MemoryStore {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, PROJECT, "FBM").unwrap();
    seed_roadmap(
        &mut store,
        SeedRoadmap {
            project: PROJECT,
            slug: ROADMAP,
            title: "R",
            ..Default::default()
        },
    )
    .unwrap();
    for &(number, slug, bare) in phases {
        let req = SeedPhase {
            project: PROJECT,
            roadmap: ROADMAP,
            slug,
            title: slug,
            number: Some(number),
            body: Some("Body.\n"),
            tags: Some(vec!["t".to_string()]),
            ..Default::default()
        };
        if bare {
            seed_bare_phase(&mut store, req).unwrap();
        } else {
            seed_phase(&mut store, req).unwrap();
        }
    }
    store.commit().unwrap();
    store
}

/// Five bare phases `a`..`e`, numbered 1..=5.
fn five() -> MemoryStore {
    seeded(&[
        (1, "a", true),
        (2, "b", true),
        (3, "c", true),
        (4, "d", true),
        (5, "e", true),
    ])
}

/// The roadmap's phases as `(stem, number)`, in number order.
fn numbering(store: &MemoryStore) -> Vec<(String, u32)> {
    rdm_ext_roadmaps::io::list_phases(store, PROJECT, ROADMAP)
        .unwrap()
        .into_iter()
        .map(|(stem, doc)| (stem, doc.frontmatter.phase))
        .collect()
}

/// The roadmap's `phases` list.
fn listed(store: &MemoryStore) -> Vec<String> {
    rdm_ext_roadmaps::io::load_roadmap(store, PROJECT, ROADMAP)
        .unwrap()
        .frontmatter
        .phases
}

fn pairs(expected: &[(&str, u32)]) -> Vec<(String, u32)> {
    expected.iter().map(|(s, n)| (s.to_string(), *n)).collect()
}

fn phase(store: &MemoryStore, stem: &str) -> Document<Phase> {
    rdm_ext_roadmaps::io::load_phase(store, PROJECT, ROADMAP, stem).unwrap()
}

/// Every phase's document with its number blanked: what must not change.
fn without_numbers(store: &MemoryStore) -> BTreeMap<String, Document<Phase>> {
    rdm_ext_roadmaps::io::list_phases(store, PROJECT, ROADMAP)
        .unwrap()
        .into_iter()
        .map(|(stem, mut doc)| {
            doc.frontmatter.phase = 0;
            (stem, doc)
        })
        .collect()
}

fn renumber(store: &mut MemoryStore, how: Renumber<'_>) -> Result<Vec<(String, u32)>, Error> {
    renumber_phases(store, PROJECT, ROADMAP, how).map(|phases| {
        phases
            .into_iter()
            .map(|(stem, doc)| (stem, doc.frontmatter.phase))
            .collect()
    })
}

fn order(stems: &[&str]) -> Vec<String> {
    stems.iter().map(ToString::to_string).collect()
}

#[test]
fn renumber_moves_a_phase_later_and_earlier_and_renames_no_file() {
    for (stem, to, expected) in [
        ("b", 4, [("a", 1), ("c", 2), ("d", 3), ("b", 4), ("e", 5)]),
        ("d", 1, [("d", 1), ("a", 2), ("b", 3), ("c", 4), ("e", 5)]),
    ] {
        let mut store = five();
        let before = files_beneath(&store, &project_dir());
        let fields = without_numbers(&store);

        let out = renumber(&mut store, Renumber::To { stem, to }).unwrap();

        let expected = pairs(&expected);
        assert_eq!(out, expected);
        assert_eq!(numbering(&store), expected);
        assert_eq!(
            listed(&store),
            expected.iter().map(|(s, _)| s.clone()).collect::<Vec<_>>()
        );
        let after = files_beneath(&store, &project_dir());
        assert_eq!(
            before.keys().collect::<Vec<_>>(),
            after.keys().collect::<Vec<_>>(),
            "no file is added, renamed or deleted"
        );
        assert_eq!(without_numbers(&store), fields, "only `phase:` changes");
    }
}

#[test]
fn renumber_rewrites_only_the_phases_whose_number_changes() {
    let mut store = five();
    let before = files_beneath(&store, &project_dir());
    renumber(&mut store, Renumber::To { stem: "b", to: 3 }).unwrap();
    let after = files_beneath(&store, &project_dir());
    let changed: Vec<&str> = before
        .keys()
        .filter(|path| before.get(*path) != after.get(*path))
        .map(String::as_str)
        .collect();
    assert_eq!(
        changed,
        [
            "projects/fbm/roadmaps/r/b.md",
            "projects/fbm/roadmaps/r/c.md",
            "projects/fbm/roadmaps/r/roadmap.md",
        ]
    );
}

#[test]
fn renumber_by_order_sets_the_whole_order() {
    let mut store = five();
    let out = renumber(
        &mut store,
        Renumber::Order(&order(&["e", "d", "c", "b", "a"])),
    )
    .unwrap();
    let expected = pairs(&[("e", 1), ("d", 2), ("c", 3), ("b", 4), ("a", 5)]);
    assert_eq!(out, expected);
    assert_eq!(numbering(&store), expected);
    assert_eq!(listed(&store), order(&["e", "d", "c", "b", "a"]));
}

#[test]
fn renumber_closes_a_gap() {
    let mut store = seeded(&[(1, "a", true), (2, "b", true), (5, "c", true)]);
    renumber(&mut store, Renumber::Order(&order(&["a", "b", "c"]))).unwrap();
    assert_eq!(numbering(&store), pairs(&[("a", 1), ("b", 2), ("c", 3)]));
}

#[test]
fn a_mixed_roadmap_renumbers_by_legacy_alias_and_bare_identifiers() {
    let mut store = seeded(&[(1, "legacy", false), (3, "bare", true), (4, "x", false)]);
    let before = files_beneath(&store, &project_dir());
    // Callers resolve identifiers first: a legacy stem, a legacy-spelled
    // alias of a bare phase, and a number each name their phase.
    let resolve = |store: &MemoryStore, id: &str| {
        rdm_ext_roadmaps::io::resolve_phase_stem(store, PROJECT, ROADMAP, id).unwrap()
    };
    let ids: Vec<String> = ["4", "phase-9-bare", "phase-1-legacy"]
        .iter()
        .map(|id| resolve(&store, id))
        .collect();
    assert_eq!(ids, ["phase-4-x", "bare", "phase-1-legacy"]);

    renumber(&mut store, Renumber::Order(&ids)).unwrap();

    assert_eq!(
        numbering(&store),
        pairs(&[("phase-4-x", 1), ("bare", 2), ("phase-1-legacy", 3)])
    );
    let after = files_beneath(&store, &project_dir());
    assert_eq!(
        before.keys().collect::<Vec<_>>(),
        after.keys().collect::<Vec<_>>()
    );
    // Stems stay stable; numbers name whichever phase holds them now.
    assert_eq!(resolve(&store, "phase-1-legacy"), "phase-1-legacy");
    assert_eq!(resolve(&store, "1"), "phase-4-x");
    assert_eq!(resolve(&store, "phase-1-bare"), "bare");
    assert_eq!(phase(&store, "phase-1-legacy").frontmatter.phase, 3);
}

#[test]
fn a_renumber_that_changes_nothing_stages_nothing() {
    let mut store = five();
    let head = store.head_sha().unwrap();
    renumber(&mut store, Renumber::To { stem: "c", to: 3 }).unwrap();
    renumber(
        &mut store,
        Renumber::Order(&order(&["a", "b", "c", "d", "e"])),
    )
    .unwrap();
    store.commit().unwrap();
    assert_eq!(store.head_sha().unwrap(), head, "something was staged");
}

#[test]
fn an_order_naming_an_unknown_duplicate_or_missing_stem_is_refused_unchanged() {
    let mut store = five();
    let before = files_beneath(&store, &project_dir());
    let unknown = renumber(
        &mut store,
        Renumber::Order(&order(&["a", "b", "zz", "c", "d", "e"])),
    );
    assert!(
        matches!(
            unknown,
            Err(Error::PhaseOrderUnknownStem { ref stem, ref roadmap })
                if stem == "zz" && roadmap == ROADMAP
        ),
        "{unknown:?}"
    );
    let duplicate = renumber(
        &mut store,
        Renumber::Order(&order(&["a", "b", "b", "c", "d", "e"])),
    );
    assert!(
        matches!(duplicate, Err(Error::PhaseOrderDuplicateStem(ref s)) if s == "b"),
        "{duplicate:?}"
    );
    let missing = renumber(&mut store, Renumber::Order(&order(&["a", "b", "d", "e"])));
    assert!(
        matches!(
            missing,
            Err(Error::PhaseOrderMissingStem { ref stem, ref roadmap })
                if stem == "c" && roadmap == ROADMAP
        ),
        "{missing:?}"
    );
    assert!(
        missing.unwrap_err().to_string().contains("'c'"),
        "the message names the stem"
    );
    assert_eq!(files_beneath(&store, &project_dir()), before);
}

#[test]
fn a_position_outside_the_roadmap_is_refused_unchanged() {
    let mut store = five();
    let before = files_beneath(&store, &project_dir());
    for to in [0, 6] {
        let err = renumber(&mut store, Renumber::To { stem: "b", to });
        assert!(
            matches!(
                err,
                Err(Error::PhasePositionOutOfRange { to: t, count: 5, ref roadmap })
                    if t == to && roadmap == ROADMAP
            ),
            "{err:?}"
        );
    }
    let missing = renumber(&mut store, Renumber::To { stem: "zz", to: 1 });
    assert!(
        matches!(missing, Err(Error::PhaseNotFound(ref s)) if s == "zz"),
        "{missing:?}"
    );
    assert_eq!(files_beneath(&store, &project_dir()), before);
}

#[test]
fn renumbering_a_missing_roadmap_is_roadmap_not_found() {
    let mut store = five();
    let err = renumber_phases(
        &mut store,
        PROJECT,
        "nope",
        Renumber::To { stem: "a", to: 1 },
    );
    assert!(matches!(err, Err(Error::RoadmapNotFound(_))), "{err:?}");
}

// -- The operations, through an extension host --

/// The registry of the kinds core and the roadmaps extension declare: what
/// these tests read roadmap and phase files through.
fn kinds() -> &'static rdm_kernel::kind::KindRegistry {
    static KINDS: std::sync::LazyLock<rdm_kernel::kind::KindRegistry> =
        std::sync::LazyLock::new(|| host().into_kinds());
    &KINDS
}

fn host() -> rdm_host::ExtensionHost<'static> {
    let host = rdm_host::ExtensionHost::builder(rdm_core::vocabulary::base_registry())
        .extension(Box::new(rdm_ext_roadmaps::RoadmapsExtension::new()))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    host
}

fn call(
    store: &mut MemoryStore,
    op: &str,
    input: serde_json::Value,
) -> Result<serde_json::Value, rdm_host::ExtensionError> {
    let context = rdm_host::CallContext::new(None);
    host()
        .call(rdm_host::Ports::new(store, &context), op, input)
        .map(|outcome| outcome.output)
        .map_err(rdm_host::ExtensionError::from)
}

#[test]
fn phase_renumber_takes_a_stem_with_a_position_or_a_whole_order() {
    let mut store = five();
    for input in [
        serde_json::json!({ "project": PROJECT, "roadmap": ROADMAP, "stem": "b" }),
        serde_json::json!({ "project": PROJECT, "roadmap": ROADMAP, "to": 2 }),
        serde_json::json!({ "project": PROJECT, "roadmap": ROADMAP }),
        serde_json::json!({
            "project": PROJECT, "roadmap": ROADMAP, "stem": "b", "to": 2,
            "order": ["a", "b", "c", "d", "e"]
        }),
    ] {
        let err = call(&mut store, "phase.renumber", input.clone()).unwrap_err();
        assert_eq!(
            err.class,
            rdm_host::ErrorClass::InvalidInput,
            "{input}: {err:?}"
        );
    }
    let head = store.head_sha().unwrap();
    store.commit().unwrap();
    assert_eq!(store.head_sha().unwrap(), head, "a refusal stages nothing");

    let out = call(
        &mut store,
        "phase.renumber",
        serde_json::json!({ "project": PROJECT, "roadmap": ROADMAP, "stem": "5", "to": 1 }),
    )
    .unwrap();
    let stems: Vec<&str> = out
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["stem"].as_str().unwrap())
        .collect();
    assert_eq!(stems, ["e", "a", "b", "c", "d"]);
    assert_eq!(out[0]["number"], 1);

    let err = call(
        &mut store,
        "phase.renumber",
        serde_json::json!({ "project": PROJECT, "roadmap": ROADMAP, "order": ["1", "2"] }),
    )
    .unwrap_err();
    assert_eq!(err.code, "roadmaps.phase-order-missing-stem", "{err:?}");
}

// -- Inserting `create_phase` --

fn create(
    store: &mut MemoryStore,
    slug: &str,
    number: Option<u32>,
) -> Result<Document<Phase>, Error> {
    rdm_ext_roadmaps::ops::phase::create_phase(
        kinds(),
        store,
        rdm_ext_roadmaps::ops::phase::CreatePhase {
            project: PROJECT,
            roadmap: ROADMAP,
            slug,
            title: slug,
            number,
            ..Default::default()
        },
    )
}

#[test]
fn creating_on_an_occupied_number_inserts_there_and_shifts_later_phases() {
    let mut store = seeded(&[(1, "a", true), (2, "b", true), (3, "c", false)]);
    let before = files_beneath(&store, &project_dir());
    let fields = without_numbers(&store);

    let doc = create(&mut store, "mid", Some(2)).unwrap();

    assert_eq!(doc.frontmatter.phase, 2);
    let expected = pairs(&[("a", 1), ("mid", 2), ("b", 3), ("phase-3-c", 4)]);
    assert_eq!(numbering(&store), expected);
    assert_eq!(listed(&store), order(&["a", "mid", "b", "phase-3-c"]));
    let after = files_beneath(&store, &project_dir());
    let added: Vec<&String> = after.keys().filter(|p| !before.contains_key(*p)).collect();
    assert_eq!(added, ["projects/fbm/roadmaps/r/mid.md"]);
    assert!(
        before.keys().all(|p| after.contains_key(p)),
        "no file is renamed or deleted"
    );
    let mut fields_after = without_numbers(&store);
    fields_after.remove("mid");
    assert_eq!(fields_after, fields, "only `phase:` changes");
    assert_eq!(
        before.get("projects/fbm/roadmaps/r/a.md"),
        after.get("projects/fbm/roadmaps/r/a.md"),
        "a phase below the number is not rewritten"
    );
}

#[test]
fn an_inserting_create_shifts_only_the_phases_at_or_above_its_number() {
    let mut store = seeded(&[(1, "a", true), (2, "b", true), (5, "c", true)]);
    let before = files_beneath(&store, &project_dir());

    create(&mut store, "new", Some(5)).unwrap();

    assert_eq!(
        numbering(&store),
        pairs(&[("a", 1), ("b", 2), ("new", 5), ("c", 6)])
    );
    let after = files_beneath(&store, &project_dir());
    for unchanged in [
        "projects/fbm/roadmaps/r/a.md",
        "projects/fbm/roadmaps/r/b.md",
    ] {
        assert_eq!(before.get(unchanged), after.get(unchanged), "{unchanged}");
    }
}

#[test]
fn creating_on_an_unoccupied_number_appends() {
    let mut store = seeded(&[(1, "a", true), (2, "b", true), (3, "c", true)]);
    let before = files_beneath(&store, &project_dir());
    create(&mut store, "d", Some(5)).unwrap();
    assert_eq!(
        numbering(&store),
        pairs(&[("a", 1), ("b", 2), ("c", 3), ("d", 5)])
    );
    assert_eq!(listed(&store), order(&["a", "b", "c", "d"]));
    let after = files_beneath(&store, &project_dir());
    for (path, text) in &before {
        if !path.ends_with("roadmap.md") {
            assert_eq!(after.get(path), Some(text), "{path}");
        }
    }
}

#[test]
fn a_refused_inserting_create_writes_nothing() {
    let mut store = seeded(&[(1, "a", true), (2, "b", true)]);
    let before = files_beneath(&store, &project_dir());
    let taken = create(&mut store, "b", Some(1));
    assert!(
        matches!(taken, Err(Error::Core(CoreError::DuplicateSlug(ref s))) if s == "b"),
        "{taken:?}"
    );
    let legacy = create(&mut store, "phase-1-x", Some(1));
    assert!(
        matches!(legacy, Err(Error::LegacyShapedPhaseSlug(_))),
        "{legacy:?}"
    );
    assert_eq!(files_beneath(&store, &project_dir()), before);
}

#[test]
fn an_inserting_create_that_would_shift_a_phase_past_u32_max_writes_nothing() {
    let mut store = seeded(&[(1, "a", true), (u32::MAX, "z", true)]);
    let before = files_beneath(&store, &project_dir());
    for number in [u32::MAX, 1] {
        let err = create(&mut store, "mid", Some(number));
        assert!(
            matches!(
                err,
                Err(Error::PhasePositionOutOfRange { to, count: 2, ref roadmap })
                    if to == number && roadmap == ROADMAP
            ),
            "{err:?}"
        );
    }
    assert_eq!(files_beneath(&store, &project_dir()), before);
}

// -- `split_phase` --

fn split_req<'a>(source: &'a str, slug: &'a str) -> SplitPhase<'a> {
    SplitPhase {
        project: PROJECT,
        roadmap: ROADMAP,
        source,
        slug,
        title: "New",
        body: Some("Second half.\n"),
        ..Default::default()
    }
}

fn set_status(store: &mut MemoryStore, stem: &str, status: rdm_ext_roadmaps::model::PhaseStatus) {
    rdm_ext_roadmaps::ops::phase::update_phase(
        store,
        PROJECT,
        ROADMAP,
        stem,
        Some(status),
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    store.commit().unwrap();
}

#[test]
fn splitting_phase_two_of_five_puts_the_new_phase_at_three() {
    let mut store = five();
    rdm_ext_roadmaps::ops::phase::set_phase_estimate(
        &mut store,
        PROJECT,
        ROADMAP,
        "b",
        rdm_core::ops::DifficultyUpdate::Set(rdm_core::model::Difficulty::Hard),
        rdm_core::ops::ModelTierUpdate::Keep,
    )
    .unwrap();
    set_status(
        &mut store,
        "b",
        rdm_ext_roadmaps::model::PhaseStatus::InProgress,
    );
    let before = files_beneath(&store, &project_dir());
    let source_before = phase(&store, "b");

    let doc = split_phase(kinds(), &mut store, split_req("b", "b-two")).unwrap();

    let expected = pairs(&[
        ("a", 1),
        ("b", 2),
        ("b-two", 3),
        ("c", 4),
        ("d", 5),
        ("e", 6),
    ]);
    assert_eq!(numbering(&store), expected);
    assert_eq!(listed(&store), order(&["a", "b", "b-two", "c", "d", "e"]));
    assert_eq!(doc.frontmatter.phase, 3);
    let new = phase(&store, "b-two");
    assert_eq!(new, doc);
    assert_eq!(new.body, "Second half.\n");
    assert_eq!(new.frontmatter.title, "New");
    assert_eq!(
        new.frontmatter.status,
        rdm_ext_roadmaps::model::PhaseStatus::NotStarted
    );
    assert_eq!(new.frontmatter.tags, source_before.frontmatter.tags);
    assert_eq!(new.frontmatter.difficulty, None);
    assert_eq!(new.frontmatter.model, None);
    assert_eq!(phase(&store, "b"), source_before, "the source is untouched");

    let after = files_beneath(&store, &project_dir());
    let added: Vec<&String> = after.keys().filter(|p| !before.contains_key(*p)).collect();
    assert_eq!(added, ["projects/fbm/roadmaps/r/b-two.md"]);
    assert!(
        before.keys().all(|p| after.contains_key(p)),
        "no file is renamed or deleted"
    );
}

#[test]
fn a_split_can_replace_the_source_body_and_go_before_it() {
    let mut store = five();
    let fields = without_numbers(&store);
    let doc = split_phase(
        kinds(),
        &mut store,
        SplitPhase {
            source_body: rdm_core::ops::BodyUpdate::Set("First half.\n".to_string()),
            before: true,
            ..split_req("b", "b-zero")
        },
    )
    .unwrap();
    assert_eq!(doc.frontmatter.phase, 2);
    assert_eq!(
        numbering(&store),
        pairs(&[
            ("a", 1),
            ("b-zero", 2),
            ("b", 3),
            ("c", 4),
            ("d", 5),
            ("e", 6),
        ])
    );
    let source = phase(&store, "b");
    assert_eq!(source.body, "First half.\n");
    let mut expected = fields["b"].clone();
    expected.body = "First half.\n".to_string();
    expected.frontmatter.phase = 3;
    assert_eq!(source, expected, "only the source's body and number change");
}

#[test]
fn splitting_a_done_or_wont_fix_phase_is_refused_unchanged() {
    for status in [
        rdm_ext_roadmaps::model::PhaseStatus::Done,
        rdm_ext_roadmaps::model::PhaseStatus::WontFix,
    ] {
        let mut store = five();
        set_status(&mut store, "b", status);
        let before = files_beneath(&store, &project_dir());
        let err = split_phase(kinds(), &mut store, split_req("b", "b-two"));
        assert!(
            matches!(
                err,
                Err(Error::SplitTerminalPhase { ref stem, status: s }) if stem == "b" && s == status
            ),
            "{err:?}"
        );
        let message = err.unwrap_err().to_string();
        assert!(message.contains("--status in-progress"), "{message}");
        assert_eq!(files_beneath(&store, &project_dir()), before);
    }
}

#[test]
fn a_split_refuses_what_create_and_update_refuse_unchanged() {
    let mut store = seeded(&[(1, "a", true), (2, "b", true), (3, "legacy", false)]);
    let before = files_beneath(&store, &project_dir());
    let reserved = split_phase(kinds(), &mut store, split_req("b", "roadmap"));
    assert!(
        matches!(reserved, Err(Error::ReservedPhaseSlug { .. })),
        "{reserved:?}"
    );
    let legacy_shaped = split_phase(kinds(), &mut store, split_req("b", "phase-4-x"));
    assert!(
        matches!(legacy_shaped, Err(Error::LegacyShapedPhaseSlug(_))),
        "{legacy_shaped:?}"
    );
    let shadowing = split_phase(kinds(), &mut store, split_req("b", "legacy"));
    assert!(
        matches!(shadowing, Err(Error::PhaseSlugShadowsLegacyStem { .. })),
        "{shadowing:?}"
    );
    let taken = split_phase(kinds(), &mut store, split_req("b", "a"));
    assert!(
        matches!(taken, Err(Error::Core(CoreError::DuplicateSlug(ref s))) if s == "a"),
        "{taken:?}"
    );
    let clobber = split_phase(
        kinds(),
        &mut store,
        SplitPhase {
            source_body: rdm_core::ops::BodyUpdate::Set(String::new()),
            ..split_req("b", "b-two")
        },
    );
    assert!(
        matches!(clobber, Err(Error::Core(CoreError::BodyClobberRefused))),
        "{clobber:?}"
    );
    let missing = split_phase(kinds(), &mut store, split_req("zz", "b-two"));
    assert!(
        matches!(missing, Err(Error::PhaseNotFound(ref s)) if s == "zz"),
        "{missing:?}"
    );
    assert_eq!(files_beneath(&store, &project_dir()), before);
}

#[test]
fn phase_split_on_a_done_phase_is_a_conflict() {
    let mut store = five();
    set_status(&mut store, "a", rdm_ext_roadmaps::model::PhaseStatus::Done);
    let err = call(
        &mut store,
        "phase.split",
        serde_json::json!({
            "project": PROJECT, "roadmap": ROADMAP, "stem": "1", "slug": "a-two",
            "title": "A two", "body": "More."
        }),
    )
    .unwrap_err();
    assert_eq!(err.code, "roadmaps.split-terminal-phase", "{err:?}");
    assert_eq!(err.class, rdm_host::ErrorClass::Conflict, "{err:?}");

    let out = call(
        &mut store,
        "phase.split",
        serde_json::json!({
            "project": PROJECT, "roadmap": ROADMAP, "stem": "2", "slug": "b-two",
            "title": "B two", "body": "More.", "before": true
        }),
    )
    .unwrap();
    assert_eq!(out["stem"], "b-two", "{out}");
    assert_eq!(phase(&store, "b-two").frontmatter.phase, 2);
}

/// An extension contributing an integer field `acme_weight` to phases.
struct Acme;

impl rdm_host::Extension for Acme {
    fn manifest(&mut self) -> Result<rdm_host::Manifest, rdm_host::ExtensionError> {
        Ok(serde_json::from_value(serde_json::json!({
            "name": "acme",
            "version": "1.0.0",
            "api": "^0.1.10",
            "fields": [
                { "kind": "phase", "field": "acme_weight", "schema": { "type": "integer" } }
            ]
        }))
        .unwrap())
    }

    fn call(
        &mut self,
        op: &str,
        _: serde_json::Value,
        _: &mut dyn rdm_host::Host,
    ) -> Result<serde_json::Value, rdm_host::ExtensionError> {
        unreachable!("{op}")
    }
}

#[test]
fn splitting_a_roadmap_moves_a_phase_whose_contributed_value_is_invalid() {
    let mut store = five();
    let at = |roadmap: &str, stem: &str| rdm_ext_roadmaps::kind::phase_path(PROJECT, roadmap, stem);
    let from = at(ROADMAP, "b");
    let text = store.read(&from).unwrap();
    store
        .write(&from, text.replacen("---\n", "---\nacme_weight: soon\n", 1))
        .unwrap();
    store.commit().unwrap();

    let mut host = rdm_host::ExtensionHost::builder(rdm_core::vocabulary::base_registry())
        .extension(Box::new(rdm_ext_roadmaps::RoadmapsExtension::new()))
        .extension(Box::new(Acme))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    let context = rdm_host::CallContext::new(None);
    let split = serde_json::json!({
        "project": PROJECT, "slug": ROADMAP, "phases": ["b"], "into": "other", "title": "Other"
    });
    host.call(
        rdm_host::Ports::new(&mut store, &context),
        "roadmap.split",
        split,
    )
    .unwrap();

    assert!(!store.exists(&from));
    let moved = rdm_kernel::Doc::parse(&store.read(&at("other", "b")).unwrap()).unwrap();
    assert_eq!(moved.entry("acme_weight"), Some("acme_weight: soon"));
}
