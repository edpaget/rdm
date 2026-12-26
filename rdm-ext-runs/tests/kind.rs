//! The run kind as the runs extension declares it: its typed view keeps a
//! run file's text, and a host the extension is registered on reads run
//! records as it reads every other kind.

use rdm_core::document::Document;
use rdm_core::vocabulary::base_registry;
use rdm_ext_links::ops::{BacklinkTarget, backlinks, project_edges};
use rdm_ext_runs::RunsExtension;
use rdm_ext_runs::kind::RUN;
use rdm_ext_runs::model::{Run, RunDriver, RunRound, RunStatus, RunTarget, RunUnit};
use rdm_host::{CallContext, ExtensionError, ExtensionHost, Ports};
use rdm_kernel::doc::Doc;
use rdm_kernel::frontmatter::UnknownKeys;
use rdm_kernel::kind::DocRef;
use rdm_kernel::store::{MemoryStore, RelPath, Store};
use rdm_kernel::tags;
use serde_json::{Value, json};

const RUN_ID: &str = "2026-09-24-1530-a1b2";
const RUN_PATH: &str = "projects/p/runs/2026-09-24-1530-a1b2.md";

/// A run file as rdm writes one.
const CANONICAL: &str = "---\nid: r1\nproject: rdm\ndriver: autopilot\nroadmap: auth\nstatus: open\nstarted: 2026-09-24T15:30:12.345Z\nunits: []\n---\n";

/// The frontmatter of a run with every field set, as rdm writes it.
const FULL: &str = "id: r1\nproject: p\ndriver: autopilot\nroadmap: s\nsession_uuid: s\nsession_uuids:\n- s\n- t\nargs: s\nstatus: open\nstarted: 2026-07-01T14:30:00Z\nended: 2026-07-01T14:30:00Z\nstop_reason: s\nunits:\n- unit: s\n  attempt: 1\n  started: 2026-07-01T14:30:00Z\n  ended: 2026-07-01T14:30:00Z\n  outcome: s\n  rounds:\n  - step: s\n    model: s\n    effort: high\n    round: 1\n    provider: s\n";

/// Keys no run declares, `tags` among them, as another tool might write
/// them.
const UNDECLARED: &str = "tags:\n- k\n- x\nver: 1.10\nsha_like: 0123456\nsq: 'it''s quoted'\nmeta:\n  owner: other-tool\n  ids: [1.10, 0123]\n  note: |\n    two\n    lines\n";

fn parse(text: &str) -> Document<Run> {
    Document::parse(text).unwrap_or_else(|err| panic!("{err}\n{text}"))
}

#[test]
fn a_canonical_run_is_written_back_byte_for_byte() {
    assert_eq!(parse(CANONICAL).render().unwrap(), CANONICAL);
    assert_eq!(Doc::parse(CANONICAL).unwrap().render().unwrap(), CANONICAL);
    let full = format!("---\n{FULL}---\n");
    assert!(parse(&full).unknown.is_empty());
    assert_eq!(parse(&full).render().unwrap(), full);

    // Keys out of order, a quoted string and a block scalar ending the
    // frontmatter are written as rdm writes them.
    assert_eq!(
        parse("---\nproject: rdm\nid: 'r1'\ntask: fix\ndriver: autopilot\nstatus: closed\nstarted: 2026-09-24T15:30:12.345Z\nended: 2026-09-24T16:00:00Z\nstop_reason: |\n  done\n---\n")
            .render()
            .unwrap(),
        "---\nid: r1\nproject: rdm\ndriver: autopilot\ntask: fix\nstatus: closed\nstarted: 2026-09-24T15:30:12.345Z\nended: 2026-09-24T16:00:00Z\nstop_reason: done\nunits: []\n---\n"
    );
}

/// A run file whose four times are the ones given.
fn timed_run(started: &str, ended: &str, unit_started: &str, unit_ended: &str) -> String {
    format!(
        "---\nid: r1\nproject: p\ndriver: autopilot\nroadmap: s\nstatus: closed\nstarted: {started}\nended: {ended}\nstop_reason: s\nunits:\n- unit: s\n  attempt: 1\n  started: {unit_started}\n  ended: {unit_ended}\n  outcome: s\n---\n"
    )
}

/// A time is written with 0, 3, 6 or 9 fractional digits, whichever is the
/// fewest that loses nothing, trailing zeros included.
#[test]
fn a_runs_times_are_written_back_with_every_digit_they_had() {
    let times = [
        "2026-07-01T14:30:05.120Z",
        "2026-07-01T14:30:05.123400Z",
        "2026-07-01T14:30:05.123456700Z",
        "2026-07-01T14:30:05Z",
    ];
    // Each time in each field, so no field is only seen with one width.
    for shift in 0..times.len() {
        let at = |field: usize| times[(field + shift) % times.len()];
        let text = timed_run(at(0), at(1), at(2), at(3));
        assert_eq!(parse(&text).render().unwrap(), text);
    }
}

#[test]
fn a_hand_written_time_is_read_and_rewritten_in_rdms_form() {
    let run_started = |started: &str| {
        let text = timed_run(
            started,
            "2026-07-02T00:00:00Z",
            "2026-07-02T00:00:00Z",
            "2026-07-02T00:00:00Z",
        );
        Document::<Run>::parse(&text).map(|doc| {
            let written = doc.render().unwrap();
            let line = written.lines().find(|line| line.starts_with("started: "));
            line.unwrap()["started: ".len()..].to_string()
        })
    };

    for (hand_written, rewritten) in [
        // The separators and the offset.
        ("2026-07-01t14:30:05.120z", "2026-07-01T14:30:05.120Z"),
        ("2026-07-01 14:30:05.120Z", "2026-07-01T14:30:05.120Z"),
        ("2026-07-01T14:30:05.120-00:00", "2026-07-01T14:30:05.120Z"),
        ("2026-07-01T14:30:05.120+02:00", "2026-07-01T12:30:05.120Z"),
        ("2026-07-01T14:30:05.120+0200", "2026-07-01T12:30:05.120Z"),
        ("2026-07-01T22:30:05-05:30", "2026-07-02T04:00:05Z"),
        ("2026-07-01T14:30:05\u{2212}02:00", "2026-07-01T16:30:05Z"),
        ("2026-07-01 14:30:05 UTC", "2026-07-01T14:30:05Z"),
        ("2026-07-01 14:30:05 +02:00", "2026-07-01T12:30:05Z"),
        // Numbers without their leading zeros, and spaces around parts.
        ("2026-7-1T4:3:5Z", "2026-07-01T04:03:05Z"),
        ("\" 2026 - 07 - 01 14 : 30 : 05 Z\"", "2026-07-01T14:30:05Z"),
        // The fraction.
        ("2026-07-01T14:30:05.000Z", "2026-07-01T14:30:05Z"),
        ("2026-07-01T14:30:05.1Z", "2026-07-01T14:30:05.100Z"),
        ("2026-07-01T14:30:05.1234Z", "2026-07-01T14:30:05.123400Z"),
        (
            "2026-07-01T14:30:05.1234567Z",
            "2026-07-01T14:30:05.123456700Z",
        ),
        (
            "2026-07-01T14:30:05.1234567899Z",
            "2026-07-01T14:30:05.123456789Z",
        ),
    ] {
        match run_started(hand_written) {
            Ok(written) => assert_eq!(written, rewritten, "{hand_written}"),
            Err(err) => panic!("{hand_written}: {err}"),
        }
    }

    for refused in [
        "yesterday",
        "2026-07-01",
        // No offset, or half of one, or one too large.
        "2026-07-01T14:30:05",
        "2026-07-01T14:30:05+02",
        "2026-07-01T14:30:05+24:00",
        // A part missing, out of range or of another form.
        "2026-07-01T14:30Z",
        "2026-02-30T14:30:05Z",
        "2026-07-01T24:00:00Z",
        "2026-07-01T14:30:61Z",
        "20260701T143005Z",
        "2026-07-01T14:30:05,12Z",
        "2026-07-01T14:30:05.Z",
        "2026-07-01T14:30:05Z[UTC]",
        "2026-07-01T14:30:05Z tomorrow",
    ] {
        if let Ok(written) = run_started(refused) {
            panic!("{refused:?} was read as {written}");
        }
    }
}

#[test]
fn a_rewrite_keeps_every_field_the_tags_and_undeclared_keys() {
    let text = format!("---\n{FULL}{UNDECLARED}---\n\nBody.\n");
    let mut doc = parse(&text);
    assert_eq!(doc.render().unwrap(), text);
    assert_eq!(
        Document::<Run>::from_doc(doc.to_doc().unwrap()).unwrap(),
        doc
    );

    for (target, key) in [
        (RunTarget::Roadmap("s".to_string()), "roadmap: s"),
        (RunTarget::Task("s".to_string()), "task: s"),
    ] {
        doc.frontmatter.target = target;
        doc.frontmatter.status = RunStatus::Closed;
        let rewritten = doc.render().unwrap();
        assert_eq!(
            rewritten,
            text.replacen("roadmap: s", key, 1)
                .replacen("status: open", "status: closed", 1)
        );
        assert_eq!(
            tags::read(&Doc::parse(&rewritten).unwrap()).unwrap(),
            Some(vec!["k".to_string(), "x".to_string()])
        );
    }
}

#[test]
fn a_string_that_looks_like_another_yaml_type_stays_a_string() {
    // Left bare, as an older writer or another tool leaves them.
    for word in [
        "yes", "no", "on", "0755", "1_000", "0X1F", "+.nan", "1e999", "-1e309",
    ] {
        let run = parse(&format!(
            "---\nid: {word}\nproject: rdm\ndriver: autopilot\nroadmap: {word}\nargs: {word}\nstatus: open\nstarted: 2026-09-24T15:30:12.345Z\nstop_reason: {word}\nunits: []\n---\n"
        ))
        .frontmatter;
        assert_eq!(run.id, word);
        assert_eq!(run.target, RunTarget::Roadmap(word.to_string()));
        assert_eq!(run.args.as_deref(), Some(word));
        assert_eq!(run.stop_reason.as_deref(), Some(word));
    }

    // In every string position, the last one included, written and read
    // back, twice the same.
    let started = "2026-09-24T15:30:12Z".parse().unwrap();
    for word in [
        "yes",
        "null",
        "~",
        "",
        "1",
        "0123",
        "1.10",
        "1e3",
        "1e999",
        "0x1F",
        ".nan",
        "2026-03-14",
        "a: b",
        "# a",
        "- a",
        "[a]",
        "{a: 1}",
        "'",
        "\"",
        "\\",
        " a",
        "a ",
        "a\n",
        "a\nb\n\n",
        "\n",
        "a\u{2028}b",
        "---",
        "rdm:task/x",
    ] {
        let s = || word.to_string();
        let run = Run {
            id: s(),
            project: "rdm".to_string(),
            driver: RunDriver::DispatchPhase,
            target: RunTarget::Task(s()),
            session_uuid: Some(s()),
            session_uuids: vec![s()],
            args: Some(s()),
            status: RunStatus::Closed,
            started,
            ended: Some(started),
            stop_reason: Some(s()),
            units: vec![RunUnit {
                unit: s(),
                attempt: 1,
                started,
                ended: Some(started),
                outcome: Some(s()),
                rounds: vec![RunRound {
                    step: s(),
                    model: s(),
                    effort: rdm_core::model::Effort::High,
                    round: 1,
                    provider: Some(s()),
                }],
            }],
        };
        let doc = Document {
            frontmatter: run,
            body: String::new(),
            unknown: UnknownKeys::default(),
        };
        let written = doc.render().unwrap();
        let read = parse(&written);
        assert_eq!(read, doc, "{word:?}\n{written}");
        assert_eq!(read.render().unwrap(), written, "{word:?}");
    }
}

/// A host over the base registry and the tasks and runs extensions.
fn host() -> ExtensionHost<'static> {
    let host = ExtensionHost::builder(base_registry())
        .extension(Box::new(rdm_ext_tasks::TasksExtension::new()))
        .extension(Box::new(RunsExtension::new()))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    host
}

/// Project `p` holding one run of status `status`, tagged `lane`, whose body
/// links a task.
fn store_with_run(status: &str) -> MemoryStore {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "p", "P").unwrap();
    store
        .write(
            &RelPath::new(RUN_PATH).unwrap(),
            format!(
                "---\nid: {RUN_ID}\nproject: p\ndriver: autopilot\nroadmap: live\nstatus: {status}\nstarted: 2026-09-24T15:30:12Z\nunits: []\ntags:\n- lane\n---\n\nSee [x](rdm:task/fix-it).\n"
            ),
        )
        .unwrap();
    store.commit().unwrap();
    store
}

/// The host's `doc.tags` over project `p` of `store`.
fn tag_counts(store: &mut MemoryStore) -> Result<Value, ExtensionError> {
    host()
        .call(
            Ports::new(store, &CallContext::new(None)),
            "doc.tags",
            json!({ "project": "p" }),
        )
        .map(|outcome| outcome.output)
        .map_err(ExtensionError::from)
}

#[test]
fn the_run_kind_is_registered_by_its_extension() {
    assert!(base_registry().kind(RUN).is_none());

    let kinds = host().into_kinds();
    assert!(kinds.kind(RUN).is_some());
    assert_eq!(kinds.label_path(RUN_PATH), format!("run/{RUN_ID}"));
    assert_eq!(rdm_ext_runs::ops::run_path("p", RUN_ID).as_str(), RUN_PATH);
}

#[test]
fn the_extension_registers_the_run_kind_after_cores() {
    let kinds = host().into_kinds();
    let names: Vec<&str> = kinds.kinds().map(|kind| kind.name()).collect();
    assert_eq!(names.last(), Some(&RUN));
    // The base registry's kinds (it declares none), then the tasks
    // extension's `task`, then `run`.
    assert_eq!(
        names.len(),
        base_registry().kinds().count() + 2,
        "{names:?}"
    );
    assert_eq!(kinds.label_path(RUN_PATH), format!("run/{RUN_ID}"));

    let store = store_with_run("open");
    let found = kinds
        .enumerate(&store, RUN, None, &[("project", "p")])
        .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].path.as_str(), RUN_PATH);
    assert_eq!(
        found[0].path,
        rdm_ext_runs::ops::run_path("p", RUN_ID),
        "the extension writes a run where its kind says it is"
    );
}

#[test]
fn a_runs_tags_are_counted_and_a_malformed_run_is_refused_by_path() {
    let counts = tag_counts(&mut store_with_run("open")).unwrap();
    assert_eq!(counts[0]["tag"], "lane", "{counts}");
    assert_eq!(counts[0]["kinds"][RUN], 1, "{counts}");

    let error = tag_counts(&mut store_with_run("sideways")).unwrap_err();
    assert!(
        error.message.contains(RUN_PATH) && error.message.contains("sideways"),
        "{error}"
    );
}

#[test]
fn a_run_is_listed_among_the_backlinks_of_what_it_links() {
    let kinds = host().into_kinds();
    let target = BacklinkTarget::Item(DocRef::new("task", "fix-it"));
    let store = store_with_run("open");
    let table = project_edges(&kinds, &store, "p").unwrap();
    let found = backlinks(&kinds, &store, &table, "p", &target).unwrap();
    let citing: Vec<String> = found
        .iter()
        .map(|entry| entry.document.doc().label())
        .collect();
    assert_eq!(citing, [format!("run/{RUN_ID}")]);
}
