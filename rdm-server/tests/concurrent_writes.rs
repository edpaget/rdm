//! Requests that overlap on one plan repo: what a reader sees of a call that
//! fails, and what becomes of writes, commits and discards that meet. Where
//! the requests must overlap, they stop at a latch the test opens
//! ([`Gate`]).

mod support;

use std::collections::BTreeMap;
use std::sync::Arc;

use rdm_kernel::store::{RelPath, VersionedStore};
use rdm_server::state::{AppState, MutationPolicy};
use rdm_store_git::GitStore;
use serde_json::{Value, json};

use support::ext::{Gate, Latch};
use support::host_with;
use support::server::{SERVER_CS, Server};

/// A server with the `gate` extension, and its latch.
async fn gated() -> (Server, Arc<Latch>) {
    let latch = Arc::new(Latch::default());
    let gate = latch.clone();
    let host = host_with(move || vec![Box::new(Gate(gate.clone()))]);
    (Server::start(host).await, latch)
}

/// The status and body of `GET` of note `slug`.
async fn note(server: &Server, slug: &str) -> (u16, String) {
    let path = format!("/projects/demo/docs/note/{slug}");
    let response = server.get(&path, "application/json").await;
    (response.status().as_u16(), response.text().await.unwrap())
}

/// Sends `POST` of `body` to `path` and does not wait for the answer.
fn send(server: &Server, path: &str, body: Value) -> tokio::task::JoinHandle<(u16, String)> {
    let request = server
        .request(reqwest::Method::POST, path)
        .header("accept", "application/json")
        .json(&body);
    tokio::spawn(async move {
        let response = request.send().await.unwrap();
        (response.status().as_u16(), response.text().await.unwrap())
    })
}

/// Creates each of the notes `slugs` and commits them.
async fn committed_notes(server: &Server, slugs: &[&str]) {
    for slug in slugs {
        let note = json!({ "project": "demo", "slug": slug, "title": slug });
        assert_eq!(server.post("/ops/note.create", &note).await.status(), 200);
    }
    let landed = server.post("/ops/repo.commit", &json!({})).await;
    assert_eq!(landed.status(), 200);
}

/// Asks for `line` to be added to note `slug`; the call stops at the latch
/// once it has read the note.
fn add(server: &Server, slug: &str, line: &str) -> tokio::task::JoinHandle<(u16, String)> {
    let input = json!({ "project": "demo", "slug": slug, "line": line });
    send(server, "/ops/gate.update", input)
}

/// The text of note `slug` on disk.
fn on_disk(server: &Server, slug: &str) -> String {
    let path = format!("projects/demo/notes/{slug}.md");
    std::fs::read_to_string(server.dir.path().join(path)).unwrap()
}

/// The text of note `slug` at HEAD.
fn at_head(server: &Server, slug: &str) -> String {
    let store = GitStore::new(server.dir.path()).unwrap();
    let path = RelPath::new(&format!("projects/demo/notes/{slug}.md")).unwrap();
    let head = store.head_sha().unwrap();
    store.fetch_body_at(&path, &head).unwrap()
}

/// The call writes two documents in one flush and the second cannot be
/// written: its directory is a file.
#[tokio::test]
async fn a_reader_never_sees_a_note_whose_call_failed_in_the_flush() {
    let (server, _latch) = gated().await;
    let in_the_way = server.dir.path().join("projects/demo/sections/x");
    std::fs::create_dir_all(in_the_way.parent().unwrap()).unwrap();
    std::fs::write(&in_the_way, "in the way").unwrap();

    let create = json!({ "slug": "x", "title": "X" });
    let created = server.post("/x/notes/projects/demo/notes", &create).await;
    assert!(created.status().is_server_error(), "{created:?}");
    let (status, body) = note(&server, "x").await;
    assert_eq!(status, 404, "{body}");
    assert_eq!(server.staged(), Vec::<String>::new());
    assert_eq!(server.dirty(), ["projects/demo/sections/x"]);

    // It is safe to repeat once the cause is gone.
    std::fs::remove_file(&in_the_way).unwrap();
    let created = server.post("/x/notes/projects/demo/notes", &create).await;
    assert_eq!(created.status(), 201);
    assert_eq!(note(&server, "x").await.0, 200);
}

/// What a call stages is its own until it is committed, and gone when it
/// fails.
#[tokio::test]
async fn a_reader_never_sees_a_note_whose_call_is_then_refused() {
    let (server, latch) = gated().await;
    let call = send(
        &server,
        "/ops/gate.put-then-fail",
        json!({ "project": "demo", "slug": "x" }),
    );
    latch.parked(1).await;
    assert_eq!(note(&server, "x").await.0, 404, "staged, not committed");
    latch.open();
    let (status, body) = call.await.unwrap();
    assert_eq!(status, 400, "{body}");
    assert_eq!(note(&server, "x").await.0, 404);
    assert_eq!(server.dirty(), Vec::<String>::new());
}

/// Every write that was answered 200 can be committed, and is by the end;
/// every other one was refused and can be sent again.
#[tokio::test]
async fn overlapping_mutations_and_a_commit_all_land_or_conflict() {
    let (server, latch) = gated().await;
    committed_notes(&server, &["shared", "one", "two"]).await;
    let mut accepted: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for round in 0..10 {
        let asked: Vec<(&str, String)> =
            [("shared", "a"), ("shared", "b"), ("one", ""), ("two", "")]
                .into_iter()
                .map(|(slug, which)| (slug, format!("round {round}{which}")))
                .collect();
        let calls: Vec<_> = asked
            .iter()
            .map(|(slug, line)| add(&server, slug, line))
            .collect();
        latch.parked(4).await;
        latch.open();
        let commit = send(
            &server,
            "/ops/repo.commit",
            json!({ "message": "meanwhile" }),
        );

        let mut refused = Vec::new();
        for ((slug, line), call) in asked.into_iter().zip(calls) {
            match call.await.unwrap() {
                (200, _) => accepted.entry(slug).or_default().push(line),
                (409, _) if slug == "shared" => refused.push(line),
                (status, body) => panic!("round {round}, {slug}: {status} {body}"),
            }
        }
        assert_eq!(refused.len(), 1, "one of two writes of one note is refused");
        let (status, body) = commit.await.unwrap();
        assert!(
            [200, 409].contains(&status),
            "round {round}: {status} {body}"
        );

        let again = add(&server, "shared", &refused[0]);
        latch.parked(1).await;
        latch.open();
        let (status, body) = again.await.unwrap();
        assert_eq!(status, 200, "{body}");
        accepted
            .entry("shared")
            .or_default()
            .push(refused.remove(0));
    }

    let landed = server.post("/ops/repo.commit", &json!({})).await;
    let status = landed.status();
    assert_eq!(status, 200, "{}", landed.text().await.unwrap());
    assert_eq!(server.staged(), Vec::<String>::new());
    assert_eq!(server.dirty(), Vec::<String>::new());
    for (slug, lines) in accepted {
        let note = at_head(&server, slug);
        for line in lines {
            assert!(
                note.lines().any(|found| found == line),
                "{slug} lost {line}: {note}"
            );
        }
    }
}

/// A discard that lands between a call's read and its write leaves no
/// document that is changed and claimed by no changeset.
#[tokio::test]
async fn a_discard_racing_a_mutation_leaves_every_dirty_path_claimed() {
    let (server, latch) = gated().await;
    committed_notes(&server, &["same", "undone"]).await;
    let changed = add(&server, "undone", "to be discarded");
    latch.parked(1).await;
    latch.open();
    assert_eq!(changed.await.unwrap().0, 200);

    let same = add(&server, "same", "kept");
    let undone = add(&server, "undone", "refused");
    latch.parked(2).await;
    let discard = server
        .post("/ops/repo.discard", &json!({ "force": true }))
        .await;
    assert_eq!(discard.status(), 200);
    latch.open();

    let (status, body) = same.await.unwrap();
    assert_eq!(status, 200, "{body}");
    assert!(on_disk(&server, "same").contains("kept"));
    let (status, body) = undone.await.unwrap();
    assert_eq!(status, 409, "what it read was discarded: {body}");
    assert_eq!(on_disk(&server, "undone"), at_head(&server, "undone"));
    assert_eq!(server.staged(), ["projects/demo/notes/same.md"]);
    assert_eq!(server.dirty(), server.staged());
}

/// Two mutations whose writes are both on disk when the first of them is
/// committed: that commit lands both, and the second has nothing to land and
/// nothing to complain of.
#[tokio::test]
async fn overlapping_autocommits_report_no_false_failure() {
    let (server, latch) = gated().await;
    committed_notes(&server, &["one", "two"]).await;
    let calls = [add(&server, "one", "1"), add(&server, "two", "2")];
    latch.parked(2).await;
    latch.open();
    for call in calls {
        assert_eq!(call.await.unwrap().0, 200);
    }

    let state = AppState {
        host: support::host(),
        plan_root: server.dir.path().to_path_buf(),
        mutation_policy: MutationPolicy::Autocommit,
        ..Default::default()
    }
    .with_resolved_changeset(Some(SERVER_CS.to_string()));
    assert_eq!(state.post_mutate_notices(), Vec::<String>::new());
    assert_eq!(server.dirty(), Vec::<String>::new());
    assert_eq!(state.post_mutate_notices(), Vec::<String>::new());
}
