//! `rdm-extkit`'s `test-support` stand-in seeds, reads and writes roadmap
//! and phase files generically, through no typed view: these pin that what
//! it writes and answers is what the roadmap and phase kinds render and the
//! roadmaps extension itself writes and answers, byte for byte, on
//! canonical files.

use rdm_core::document::Document;
use rdm_core::model::{Difficulty, GateOverride, ModelTier, Priority};
use rdm_ext_roadmaps::RoadmapsExtension;
use rdm_ext_roadmaps::model::{Phase, PhaseStatus, Roadmap};
use rdm_extkit::items::{Calls, TopLevel};
use rdm_extkit::test_support::StoreItems;
use rdm_extkit::test_support::seed::{
    SeedPhase, SeedRoadmap, seed_bare_phase, seed_phase, seed_roadmap, set_phase_status,
};
use rdm_host::{CallContext, ExtensionHost};
use rdm_kernel::frontmatter::UnknownKeys;
use rdm_kernel::store::{MemoryStore, RelPath, Store};
use serde_json::{Value, json};

const PROJECT: &str = "demo";
const ROADMAP: &str = "rm";
const STEM: &str = "phase-1-core";

/// The registry of the kinds core and the roadmaps extension declare.
fn kinds() -> &'static rdm_kernel::kind::KindRegistry {
    static KINDS: std::sync::LazyLock<rdm_kernel::kind::KindRegistry> =
        std::sync::LazyLock::new(|| host().into_kinds());
    &KINDS
}

fn host() -> ExtensionHost<'static> {
    let host = ExtensionHost::builder(rdm_core::vocabulary::base_registry())
        .extension(Box::new(RoadmapsExtension::new()))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    host
}

fn roadmap_path() -> RelPath {
    rdm_ext_roadmaps::kind::roadmap_path(PROJECT, ROADMAP)
}

fn phase_path() -> RelPath {
    rdm_ext_roadmaps::kind::phase_path(PROJECT, ROADMAP, STEM)
}

/// `text` with `other_tool: 1.10`, a key no kind declares, after the
/// frontmatter's own keys.
fn with_unknown_key(text: &str) -> String {
    let close = text[3..].find("\n---\n").unwrap() + 4;
    format!("{}other_tool: 1.10\n{}", &text[..close], &text[close..])
}

/// A canonical roadmap holding phase 1, with tags, a priority, a
/// dependency and a key no roadmap declares.
fn canonical_roadmap() -> String {
    let doc = Document {
        frontmatter: Roadmap {
            project: PROJECT.to_string(),
            roadmap: ROADMAP.to_string(),
            title: "Roadmap: one".to_string(),
            phases: vec![STEM.to_string()],
            dependencies: Some(vec!["other".to_string()]),
            priority: Some(Priority::High),
            tags: Some(vec!["api".to_string(), "cli".to_string()]),
        },
        body: "The plan.\n".to_string(),
        unknown: UnknownKeys::default(),
    };
    with_unknown_key(&doc.render().unwrap())
}

/// A canonical phase, done, with every field a stamp or a status write
/// changes set, tags, estimates, a gate override and a key no phase
/// declares after the phase's own.
fn canonical_phase() -> String {
    let doc = Document {
        frontmatter: Phase {
            phase: 1,
            title: "Core: it".to_string(),
            status: PhaseStatus::Done,
            tags: Some(vec!["bug".to_string(), "ui".to_string()]),
            completed: Some("2026-01-02".parse().unwrap()),
            commit: Some("0123abc".to_string()),
            review_sha: Some("abc123".to_string()),
            review_branch: Some("feature".to_string()),
            started_head: Some("fedcba9".to_string()),
            difficulty: Some(Difficulty::Hard),
            model: Some(ModelTier::Large),
            blocked_reason: None,
            gate_override: Some(GateOverride {
                reason: "waived".to_string(),
                actor: "ed".to_string(),
                at: "2026-01-03".parse().unwrap(),
            }),
        },
        body: "Build it.\n".to_string(),
        unknown: UnknownKeys::default(),
    };
    with_unknown_key(&doc.render().unwrap())
}

/// A project holding [`canonical_roadmap`] and [`canonical_phase`],
/// committed.
fn store() -> MemoryStore {
    let mut store = MemoryStore::new();
    rdm_core::ops::project::create_project(&mut store, PROJECT, "Demo").unwrap();
    store.write(&roadmap_path(), canonical_roadmap()).unwrap();
    store.write(&phase_path(), canonical_phase()).unwrap();
    store.commit().unwrap();
    store
}

/// `op` on `input`, once through the stand-in and once through the
/// roadmaps extension, each over its own [`store`]: the two outputs, and
/// the two phase files after.
fn both(op: &str, input: Value) -> ((Value, String), (Value, String)) {
    let mut stand_in = store();
    let by_stand_in = StoreItems::new(&mut stand_in, kinds())
        .call(op, input.clone())
        .unwrap();
    let mut real = store();
    let mut host = host();
    let by_extension = TopLevel::new(&mut host, &mut real, CallContext::new(None))
        .call(op, input)
        .unwrap();
    (
        (by_stand_in, stand_in.read(&phase_path()).unwrap()),
        (by_extension, real.read(&phase_path()).unwrap()),
    )
}

/// `stand_in` and `extension`, each kept to the keys both answer,
/// recursing through objects and arrays: the stand-in answers some keys the
/// extension does not (`number`, `lifecycle`, the review stamp) and the
/// extension some the stand-in does not.
fn shared(stand_in: &Value, extension: &Value) -> (Value, Value) {
    match (stand_in, extension) {
        (Value::Object(ours), Value::Object(theirs)) => {
            let (ours, theirs): (serde_json::Map<_, _>, serde_json::Map<_, _>) = ours
                .iter()
                .filter_map(|(key, value)| {
                    let (ours, theirs) = shared(value, theirs.get(key)?);
                    Some(((key.clone(), ours), (key.clone(), theirs)))
                })
                .unzip();
            (Value::Object(ours), Value::Object(theirs))
        }
        (Value::Array(ours), Value::Array(theirs)) if ours.len() == theirs.len() => {
            let (ours, theirs) = ours
                .iter()
                .zip(theirs)
                .map(|(ours, theirs)| shared(ours, theirs))
                .unzip();
            (Value::Array(ours), Value::Array(theirs))
        }
        _ => (stand_in.clone(), extension.clone()),
    }
}

/// Asserts `stand_in` and `extension` agree on every key both answer, and
/// that they share `keys` at the top level (of each element of an array).
fn assert_agrees(stand_in: &Value, extension: &Value, keys: &[&str]) {
    let (ours, theirs) = shared(stand_in, extension);
    assert_eq!(ours, theirs);
    let records = match &ours {
        Value::Array(records) => records.clone(),
        record => vec![record.clone()],
    };
    assert!(!records.is_empty());
    for record in records {
        for key in keys {
            assert!(record.get(key).is_some(), "{key} in {record}");
        }
    }
}

/// The text at `path`, which parses as a `Document<T>` holding no key `T`
/// does not declare and renders back byte for byte.
fn assert_renders_back<T>(store: &MemoryStore, path: &RelPath)
where
    T: serde::de::DeserializeOwned + serde::Serialize + rdm_core::document::DeclaredKeys,
{
    let text = store.read(path).unwrap();
    let doc = Document::<T>::parse(&text).unwrap();
    assert!(doc.unknown.is_empty(), "{text}");
    assert_eq!(doc.render().unwrap(), text);
}

#[test]
fn seed_roadmap_and_phases_write_what_the_kinds_render() {
    let mut store = MemoryStore::new();
    rdm_core::ops::project::create_project(&mut store, PROJECT, "Demo").unwrap();
    let roadmap = seed_roadmap(
        &mut store,
        SeedRoadmap {
            project: PROJECT,
            slug: ROADMAP,
            title: "Roadmap: one",
            body: Some("The plan.\n"),
            priority: Some(Priority::Low),
            tags: Some(vec!["b".to_string(), "a".to_string()]),
        },
    )
    .unwrap();
    assert_eq!(roadmap, roadmap_path());
    assert_renders_back::<Roadmap>(&store, &roadmap);

    let legacy = seed_phase(
        &mut store,
        SeedPhase {
            project: PROJECT,
            roadmap: ROADMAP,
            slug: "core",
            title: "Core: it",
            body: Some("Build it.\n"),
            tags: Some(vec!["ui".to_string()]),
            difficulty: Some(Difficulty::Easy),
            model: Some(ModelTier::Small),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(legacy, phase_path());
    assert_renders_back::<Phase>(&store, &legacy);

    let bare = seed_bare_phase(
        &mut store,
        SeedPhase {
            project: PROJECT,
            roadmap: ROADMAP,
            slug: "polish",
            title: "Polish",
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        bare,
        rdm_ext_roadmaps::kind::phase_path(PROJECT, ROADMAP, "polish")
    );
    assert_renders_back::<Phase>(&store, &bare);
    let phase = Document::<Phase>::parse(&store.read(&bare).unwrap()).unwrap();
    assert_eq!(phase.frontmatter.phase, 2);

    // The roadmap after both phases are appended to it.
    assert_renders_back::<Roadmap>(&store, &roadmap);
    let doc = rdm_ext_roadmaps::io::load_roadmap(&store, PROJECT, ROADMAP).unwrap();
    assert_eq!(doc.frontmatter.phases, [STEM, "polish"]);
}

#[test]
fn phase_stamp_review_writes_what_the_roadmaps_extension_writes() {
    let input = json!({
        "project": PROJECT, "roadmap": ROADMAP, "stem": STEM, "sha": "f00d", "branch": "topic",
    });
    let ((stand_in, written), (extension, expected)) = both("phase.stamp-review", input);
    assert_eq!(written, expected);
    assert_agrees(&stand_in, &extension, &["stem", "status", "title", "body"]);
}

#[test]
fn set_phase_status_writes_what_a_typed_write_writes() {
    for status in ["in-progress", "wont-fix"] {
        let mut generic = store();
        set_phase_status(&mut generic, kinds(), PROJECT, ROADMAP, STEM, status).unwrap();

        let mut typed = store();
        let mut doc = rdm_ext_roadmaps::io::load_phase(&typed, PROJECT, ROADMAP, STEM).unwrap();
        let status: PhaseStatus = status.parse().unwrap();
        doc.frontmatter.status = status;
        if status.is_terminal() {
            doc.frontmatter.completed = Some(jiff::ZonedDateTime::now().date());
        } else {
            doc.frontmatter.completed = None;
            doc.frontmatter.commit = None;
        }
        rdm_ext_roadmaps::io::write_phase(&mut typed, PROJECT, ROADMAP, STEM, &doc).unwrap();

        assert_eq!(
            generic.read(&phase_path()).unwrap(),
            typed.read(&phase_path()).unwrap(),
            "{status}"
        );
    }
}

#[test]
fn phase_get_and_roadmap_records_answer_what_the_roadmaps_extension_answers() {
    let input = json!({ "project": PROJECT, "roadmap": ROADMAP, "stem": STEM });
    let ((stand_in, written), (extension, expected)) = both("phase.get", input);
    assert_agrees(
        &stand_in,
        &extension,
        &["stem", "status", "title", "body", "tags"],
    );
    assert_eq!(written, expected);
    assert_eq!(written, canonical_phase());

    for lenient in [false, true] {
        let input = json!({ "project": PROJECT, "lenient": lenient });
        let ((stand_in, _), (extension, _)) = both("roadmap.records", input);
        assert_agrees(
            &stand_in,
            &extension,
            &["slug", "title", "status", "phases"],
        );
    }
}

/// A commit's time keeps its trailing zeros in `phase.history`'s JSON.
#[test]
fn history_writes_each_commit_time_with_every_digit_it_had() {
    let mut store = MemoryStore::new();
    rdm_core::ops::project::create_project(&mut store, PROJECT, "Demo").unwrap();
    store.write(&roadmap_path(), canonical_roadmap()).unwrap();
    store.commit().unwrap();
    for (at, text) in [
        ("2026-07-01T14:30:05.120Z", canonical_phase()),
        (
            "2026-07-01T14:40:05.123400Z",
            canonical_phase().replace("0123abc", "4567def"),
        ),
    ] {
        store.set_next_commit_time(at.parse().unwrap());
        store.write(&phase_path(), text).unwrap();
        store.commit().unwrap();
    }
    let mut host = host();
    let history = TopLevel::new(&mut host, &mut store, CallContext::new(None))
        .call(
            "phase.history",
            json!({ "project": PROJECT, "roadmap": ROADMAP, "stem": STEM }),
        )
        .unwrap();
    let times: Vec<&Value> = history
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| &entry["committed_at"])
        .collect();
    assert_eq!(
        times,
        ["2026-07-01T14:30:05.120Z", "2026-07-01T14:40:05.123400Z"]
    );
}
