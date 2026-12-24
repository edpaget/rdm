//! The host's own `repo` operations: served by the host at top level only,
//! over the plan repo the call's store offers, refused from inside another
//! call and over a store that keeps no version-control state.

mod support;

use std::sync::{Arc, Mutex};

use rdm_host::view::NoSpell;
use rdm_host::{
    CallContext, Error, EventDetail, EventName, ExtensionHost, Ports, RefusalReason, Verdict,
};
use rdm_kernel::session::journal::{self, JournalEntry, JournalKind};
use rdm_kernel::session::{ResolvedSession, Rung, SessionId, SessionPaths};
use rdm_kernel::store::repo::{
    CommitTarget, FileChange, FileStatus, MergeConflictResult, PlanRepo, PullOutcome, PullResult,
    PushResult, RemoteInfo, ResolveResult, ScopedCommit, ScopedDiscard, StatusReport, SyncStatus,
    Unattended,
};
use rdm_kernel::store::{DirEntry, MemoryStore, RelPath, Revision};
use rdm_kernel::{Store, VersionedStore};
use serde_json::{Value, json};
use support::{ScriptedExtension, widget, widget_doc};
use tempfile::TempDir;

/// A plan repo that records each call it is asked and answers from canned
/// results.
struct FakeRepo {
    calls: Vec<String>,
    paths: SessionPaths,
    session: ResolvedSession,
    report: StatusReport,
    merge: bool,
    unmerged: Vec<String>,
    commit: ScopedCommit,
    advisory: Option<String>,
    fetch_fails: bool,
    sync: Result<Option<SyncStatus>, String>,
    pull: PullOutcome,
}

fn fs(path: &str, change: FileChange) -> FileStatus {
    FileStatus {
        path: path.to_string(),
        change,
    }
}

fn kernel(message: &str) -> rdm_kernel::Error {
    rdm_kernel::Error::Git(message.to_string())
}

impl FakeRepo {
    fn new(state: &TempDir) -> FakeRepo {
        FakeRepo {
            calls: Vec::new(),
            paths: SessionPaths::new(state.path()),
            session: ResolvedSession {
                id: SessionId::new("me").unwrap(),
                rung: Rung::Explicit,
                resolve_micros: 7,
                lease_bootstrapped: false,
            },
            report: StatusReport {
                user: vec![
                    fs("a.md", FileChange::Added),
                    fs("m.md", FileChange::Modified),
                ],
                others: vec![fs("o.md", FileChange::Modified)],
                unattributed: Vec::new(),
            },
            merge: false,
            unmerged: Vec::new(),
            commit: ScopedCommit {
                changeset: Some("me".to_string()),
                sha: Some("0123456789abcdef".to_string()),
                committed: vec!["projects/p/widgets/a.md".to_string()],
                skipped_missing: Vec::new(),
                report: StatusReport::default(),
            },
            advisory: None,
            fetch_fails: false,
            sync: Ok(Some(SyncStatus {
                remote: "origin".to_string(),
                branch: "main".to_string(),
                ahead: 1,
                behind: 0,
            })),
            pull: PullOutcome::Success(PullResult {
                remote: "origin".to_string(),
                branch: "main".to_string(),
                commits_merged: 2,
                changed: true,
            }),
        }
    }
}

impl PlanRepo for FakeRepo {
    fn session_paths(&self) -> Option<&SessionPaths> {
        Some(&self.paths)
    }

    fn session(&self) -> Option<&ResolvedSession> {
        Some(&self.session)
    }

    fn continuity_advisory(&self) -> Option<String> {
        self.advisory.clone()
    }

    fn status_report(&self, all: bool) -> rdm_kernel::Result<StatusReport> {
        Ok(if all {
            StatusReport {
                user: self.report.all(),
                ..StatusReport::default()
            }
        } else {
            self.report.clone()
        })
    }

    fn merge_in_progress(&self) -> rdm_kernel::Result<bool> {
        Ok(self.merge)
    }

    fn unmerged(&self) -> rdm_kernel::Result<Vec<String>> {
        Ok(self.unmerged.clone())
    }

    fn abort_merge(&mut self) -> rdm_kernel::Result<()> {
        self.calls.push("abort_merge".to_string());
        self.merge = false;
        Ok(())
    }

    fn resolve(&mut self, path: &str) -> rdm_kernel::Result<ResolveResult> {
        self.calls.push(format!("resolve {path}"));
        Ok(ResolveResult {
            path: path.to_string(),
            remaining: 0,
            merge_completed: true,
        })
    }

    fn commit(
        &mut self,
        target: CommitTarget<'_>,
        message: Option<&str>,
    ) -> rdm_kernel::Result<ScopedCommit> {
        let target = match target {
            CommitTarget::Session => "session".to_string(),
            CommitTarget::Changeset(id) => format!("changeset {id}"),
            CommitTarget::WholeTree => "whole-tree".to_string(),
        };
        self.calls
            .push(format!("commit {target} {}", message.unwrap_or("-")));
        Ok(self.commit.clone())
    }

    fn discard(&mut self, all: bool) -> rdm_kernel::Result<ScopedDiscard> {
        self.calls.push(format!("discard all={all}"));
        Ok(ScopedDiscard {
            restored: vec!["a.md".to_string()],
            skipped_overwritten: vec!["m.md".to_string()],
            report: self.report.clone(),
        })
    }

    fn remotes(&self) -> rdm_kernel::Result<Vec<RemoteInfo>> {
        Ok(vec![RemoteInfo {
            name: "origin".to_string(),
            url: "https://example.com/plan.git".to_string(),
        }])
    }

    fn set_unattended(&mut self, _unattended: Unattended) {}

    /// The URL it returns is not the one it was given, as a store's is not
    /// when that holds a credential.
    fn add_remote(&mut self, name: &str, url: &str) -> rdm_kernel::Result<RemoteInfo> {
        self.calls.push(format!("add_remote {name} {url}"));
        Ok(RemoteInfo {
            name: name.to_string(),
            url: "https://shown.example/plan.git".to_string(),
        })
    }

    fn remove_remote(&mut self, name: &str) -> rdm_kernel::Result<()> {
        self.calls.push(format!("remove_remote {name}"));
        Ok(())
    }

    fn fetch(&mut self, remote: &str) -> rdm_kernel::Result<()> {
        self.calls.push(format!("fetch {remote}"));
        if self.fetch_fails {
            return Err(kernel("network is down"));
        }
        Ok(())
    }

    fn sync_status(&self, remote: &str) -> rdm_kernel::Result<Option<SyncStatus>> {
        let _ = remote;
        self.sync.clone().map_err(|message| kernel(&message))
    }

    fn push(&mut self, remote: &str, force: bool) -> rdm_kernel::Result<PushResult> {
        self.calls.push(format!("push {remote} force={force}"));
        Ok(PushResult {
            remote: remote.to_string(),
            branch: "main".to_string(),
            commits_pushed: 3,
            changed: true,
        })
    }

    fn pull(&mut self, remote: &str) -> rdm_kernel::Result<PullOutcome> {
        self.calls.push(format!("pull {remote}"));
        Ok(self.pull.clone())
    }
}

/// A memory store that offers [`FakeRepo`] as its plan repo.
struct RepoStore {
    inner: MemoryStore,
    repo: FakeRepo,
}

impl RepoStore {
    fn new(state: &TempDir) -> RepoStore {
        RepoStore {
            inner: MemoryStore::new(),
            repo: FakeRepo::new(state),
        }
    }
}

impl Store for RepoStore {
    fn read(&self, path: &RelPath) -> rdm_kernel::Result<String> {
        self.inner.read(path)
    }

    fn exists(&self, path: &RelPath) -> bool {
        self.inner.exists(path)
    }

    fn list(&self, path: &RelPath) -> rdm_kernel::Result<Vec<DirEntry>> {
        self.inner.list(path)
    }

    fn write(&mut self, path: &RelPath, content: String) -> rdm_kernel::Result<()> {
        self.inner.write(path, content)
    }

    fn delete(&mut self, path: &RelPath) -> rdm_kernel::Result<()> {
        self.inner.delete(path)
    }

    fn commit(&mut self) -> rdm_kernel::Result<()> {
        self.inner.commit()
    }

    fn discard(&mut self) {
        self.inner.discard();
    }
}

impl VersionedStore for RepoStore {
    fn head_sha(&self) -> rdm_kernel::Result<String> {
        self.inner.head_sha()
    }

    fn fetch_body_at(&self, path: &RelPath, sha: &str) -> rdm_kernel::Result<String> {
        self.inner.fetch_body_at(path, sha)
    }

    fn revisions_of(&self, path: &RelPath) -> rdm_kernel::Result<Vec<Revision>> {
        self.inner.revisions_of(path)
    }

    fn plan_repo(&mut self) -> Option<&mut dyn PlanRepo> {
        Some(&mut self.repo)
    }
}

fn host(kinds: &rdm_kernel::KindRegistry) -> ExtensionHost<'_> {
    ExtensionHost::builder(kinds).repo_operations().build()
}

fn call(
    host: &mut ExtensionHost<'_>,
    store: &mut RepoStore,
    context: &CallContext,
    op: &str,
    input: Value,
) -> rdm_host::Result<rdm_host::CallOutcome> {
    host.call(Ports::new(store, context), op, input)
}

/// `err`'s extension error code, for a failure the operation raised.
fn code(err: &Error) -> &str {
    match err {
        Error::Extension { error, .. } => &error.code,
        other => panic!("not the operation's own failure: {other}"),
    }
}

fn remotes() -> CallContext {
    CallContext::new(None)
        .with_entry("repo.status-remote", json!("origin"))
        .unwrap()
        .with_entry("repo.default-remote", json!("origin"))
        .unwrap()
}

#[test]
fn every_operation_answers_within_its_schema() {
    let kinds = support::kinds();
    let mut host = host(&kinds);
    let state = TempDir::new().unwrap();
    let mut store = RepoStore::new(&state);
    let context = remotes();
    let calls = [
        ("repo.status", json!({ "fetch": true })),
        ("repo.status", json!({ "all": true })),
        ("repo.commit", json!({ "message": "m" })),
        ("repo.discard", json!({ "force": true })),
        ("repo.conflicts", json!({})),
        ("repo.resolve", json!({ "file": "a.md" })),
        ("session.id", json!({})),
        ("session.journal", json!({})),
        ("session.list", json!({})),
        ("session.discard", json!({ "id": "gone", "force": true })),
        ("session.gc", json!({})),
        ("remote.add", json!({ "name": "up", "url": "https://x" })),
        ("remote.remove", json!({ "name": "up" })),
        ("remote.list", json!({})),
        ("remote.fetch", json!({})),
        ("remote.push", json!({ "force": true })),
        ("remote.pull", json!({})),
    ];
    for (op, input) in calls {
        let outcome = call(&mut host, &mut store, &context, op, input.clone())
            .unwrap_or_else(|err| panic!("{op} {input}: {err}"));
        assert!(
            host.view(op, &outcome.output).unwrap().is_some(),
            "{op} describes its output"
        );
    }
    // `session.adopt` re-points the process's lease, so it is checked for
    // its refusal of a bad id only, never run.
    let err = call(
        &mut host,
        &mut store,
        &context,
        "session.adopt",
        json!({ "id": "!!!" }),
    )
    .unwrap_err();
    assert_eq!(code(&err), "repo.invalid-changeset-id");

    // Each is a host operation: 17, all read-only, of the `repo` extension.
    let ops: Vec<_> = host
        .operations()
        .into_iter()
        .filter(|(extension, _)| *extension == "repo")
        .collect();
    assert_eq!(ops.len(), 17);
    assert!(ops.iter().all(|(_, spec)| !spec.mutates && spec.view));
}

#[test]
fn an_output_the_schema_does_not_allow_would_be_refused() {
    let kinds = support::kinds();
    let host = host(&kinds);
    let (_, spec) = host.operation("repo.status").unwrap();
    let (_, output) = spec.compile().unwrap();
    assert!(
        !output
            .validate(&json!({ "changes": { "user": [] }, "merge": null }))
            .is_empty()
    );
    let (_, spec) = host.operation("session.list").unwrap();
    let (_, output) = spec.compile().unwrap();
    assert!(
        !output
            .validate(&json!([{ "id": "a", "paths": 1, "liveness": "zombie" }]))
            .is_empty()
    );
}

#[test]
fn a_store_without_a_plan_repo_is_refused() {
    let kinds = support::kinds();
    let mut host = host(&kinds);
    let mut store = MemoryStore::new();
    let context = CallContext::new(None);
    let err = host
        .call(Ports::new(&mut store, &context), "repo.status", json!({}))
        .unwrap_err();
    assert!(matches!(err, Error::NoPlanRepo { ref op } if op == "repo.status"));
    assert_eq!(err.code(), "no-plan-repo");
    assert_eq!(err.class(), rdm_host::ErrorClass::Refused);
}

#[test]
fn a_nested_or_event_call_is_refused_and_poisons_nothing() {
    let kinds = support::kinds();
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    let nested = Arc::clone(&seen);
    let in_event = Arc::clone(&seen);
    let mut host = ExtensionHost::builder(&kinds)
        .repo_operations()
        .extension(
            ScriptedExtension::new("alpha")
                .op("alpha.write", true, move |_, host| {
                    host.put("p", &widget("a"), &widget_doc("A"))?;
                    let err = host.call("repo.commit", json!({})).unwrap_err();
                    nested.lock().unwrap().push(err.code().to_string());
                    Ok(json!(null))
                })
                .boxed(),
        )
        .extension(
            ScriptedExtension::new("guard")
                .subscribe(EventName::Validate, &["widget"], EventDetail::Refs)
                .on_event(move |_, host| {
                    let err = host.call("repo.status", json!({})).unwrap_err();
                    in_event.lock().unwrap().push(err.code().to_string());
                    Ok(Verdict::Accept)
                })
                .boxed(),
        )
        .build();
    let state = TempDir::new().unwrap();
    let mut store = RepoStore::new(&state);
    let context = CallContext::new(None);

    call(&mut host, &mut store, &context, "alpha.write", json!({})).unwrap();

    assert_eq!(*seen.lock().unwrap(), ["top-level-only", "top-level-only"]);
    assert!(store.repo.calls.is_empty(), "neither ran");
    let path = RelPath::new("projects/p/widgets/a.md").unwrap();
    assert!(
        store.inner.exists(&path),
        "the caller's write was committed"
    );
}

#[test]
fn a_commit_delivers_post_commit_and_reports_its_failures() {
    let kinds = support::kinds();
    let subscriber = ScriptedExtension::new("indexer")
        .subscribe(EventName::PostCommit, &["widget"], EventDetail::Refs)
        .on_event(|_, _| Ok(support::refuse("too late")));
    let events = subscriber.events();
    let mut host = ExtensionHost::builder(&kinds)
        .repo_operations()
        .extension(subscriber.boxed())
        .build();
    let state = TempDir::new().unwrap();
    let mut store = RepoStore::new(&state);
    let context = CallContext::new(None);

    let outcome = call(&mut host, &mut store, &context, "repo.commit", json!({})).unwrap();

    assert_eq!(outcome.output["commit"], json!("0123456789abcdef"));
    assert_eq!(outcome.reports.len(), 1, "a failure is a report");
    assert_eq!(outcome.reports[0].extension, "indexer");
    let events = events.lock().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event, EventName::PostCommit);
    assert_eq!(events[0].commit.as_deref(), Some("0123456789abcdef"));
    assert_eq!(events[0].changes[0].id, "a");

    // Nothing landed: nothing is delivered.
    drop(events);
    store.repo.commit.sha = None;
    let outcome = call(&mut host, &mut store, &context, "repo.commit", json!({})).unwrap();
    assert!(outcome.reports.is_empty());
}

#[test]
fn a_commit_lands_the_target_its_input_names() {
    let kinds = support::kinds();
    let mut host = host(&kinds);
    let state = TempDir::new().unwrap();
    let mut store = RepoStore::new(&state);
    let context = CallContext::new(None);
    for input in [
        json!({}),
        json!({ "message": "named", "changeset": "other" }),
        json!({ "all": true }),
    ] {
        call(&mut host, &mut store, &context, "repo.commit", input).unwrap();
    }
    assert_eq!(
        store.repo.calls,
        [
            "commit session -",
            "commit changeset other named",
            "commit whole-tree -"
        ]
    );

    let err = call(
        &mut host,
        &mut store,
        &context,
        "repo.commit",
        json!({ "changeset": "///" }),
    )
    .unwrap_err();
    assert_eq!(code(&err), "repo.invalid-changeset-id");
    assert!(err.to_string().contains("rdm session list"), "{err}");
    assert_eq!(err.class(), rdm_host::ErrorClass::InvalidInput);
    let err = call(
        &mut host,
        &mut store,
        &context,
        "repo.commit",
        json!({ "all": true, "changeset": "other" }),
    )
    .unwrap_err();
    assert_eq!(err.class(), rdm_host::ErrorClass::InvalidInput);
    assert_eq!(store.repo.calls.len(), 3, "neither refusal committed");
}

#[test]
fn the_advisory_is_given_only_for_a_scoped_commit_that_landed_nothing_over_dirt() {
    let kinds = support::kinds();
    let mut host = host(&kinds);
    let state = TempDir::new().unwrap();
    let mut store = RepoStore::new(&state);
    store.repo.advisory = Some("pin RDM_SESSION".to_string());
    store.repo.commit.sha = None;
    store.repo.commit.report = store.repo.report.clone();
    let context = CallContext::new(None);

    let scoped = call(&mut host, &mut store, &context, "repo.commit", json!({})).unwrap();
    assert_eq!(scoped.output["advisory"], json!("pin RDM_SESSION"));
    let all = call(
        &mut host,
        &mut store,
        &context,
        "repo.commit",
        json!({ "all": true }),
    )
    .unwrap();
    assert_eq!(all.output["advisory"], Value::Null);
}

#[test]
fn a_discard_needs_force_and_a_whole_tree_one_names_what_it_destroys() {
    let kinds = support::kinds();
    let mut host = host(&kinds);
    let state = TempDir::new().unwrap();
    let mut store = RepoStore::new(&state);
    let context = CallContext::new(None);

    for (op, input) in [
        ("repo.discard", json!({})),
        ("repo.discard", json!({ "all": true })),
        ("session.discard", json!({ "id": "other" })),
    ] {
        let err = call(&mut host, &mut store, &context, op, input).unwrap_err();
        assert_eq!(code(&err), "repo.force-required", "{op}");
        assert_eq!(err.class(), rdm_host::ErrorClass::Refused);
    }
    assert!(store.repo.calls.is_empty());

    let other = SessionId::new("other").unwrap();
    journal::record(
        &store.repo.paths,
        &other,
        &[JournalEntry {
            path: "o.md".to_string(),
            kind: JournalKind::Write,
            digest: None,
        }],
    )
    .unwrap();
    store.repo.merge = true;
    let outcome = call(
        &mut host,
        &mut store,
        &context,
        "repo.discard",
        json!({ "force": true, "all": true }),
    )
    .unwrap();
    assert_eq!(store.repo.calls, ["abort_merge", "discard all=true"]);
    assert_eq!(outcome.warnings.len(), 1);
    assert_eq!(outcome.warnings[0].code, "repo.destroys-changesets");
    assert!(
        outcome.warnings[0].message.contains("other — 1 path(s)"),
        "{}",
        outcome.warnings[0].message
    );
    assert_eq!(outcome.output["merge_aborted"], json!(true));

    let scoped = call(
        &mut host,
        &mut store,
        &context,
        "repo.discard",
        json!({ "force": true }),
    )
    .unwrap();
    assert!(
        scoped.warnings.is_empty(),
        "a scoped discard destroys no one"
    );
}

#[test]
fn status_reads_the_status_remote_and_warns_of_what_it_could_not_learn() {
    let kinds = support::kinds();
    let mut host = host(&kinds);
    let state = TempDir::new().unwrap();
    let mut store = RepoStore::new(&state);

    // No status remote: no fetch, no sync.
    let none = CallContext::new(None)
        .with_entry("repo.default-remote", json!("origin"))
        .unwrap();
    let outcome = call(
        &mut host,
        &mut store,
        &none,
        "repo.status",
        json!({ "fetch": true }),
    )
    .unwrap();
    assert_eq!(outcome.output["sync"], Value::Null);
    assert!(store.repo.calls.is_empty(), "nothing fetched");

    let outcome = call(&mut host, &mut store, &remotes(), "repo.status", json!({})).unwrap();
    assert_eq!(outcome.output["sync"]["ahead"], json!(1));
    assert!(outcome.warnings.is_empty());

    store.repo.fetch_fails = true;
    store.repo.sync = Err("no tracking ref".to_string());
    let outcome = call(
        &mut host,
        &mut store,
        &remotes(),
        "repo.status",
        json!({ "fetch": true }),
    )
    .unwrap();
    let codes: Vec<&str> = outcome.warnings.iter().map(|w| w.code.as_str()).collect();
    assert_eq!(codes, ["repo.fetch-failed", "repo.sync-unknown"]);
    assert_eq!(outcome.output["sync"], Value::Null);
    assert_eq!(
        outcome.output["changes"]["user"][0],
        json!({ "path": "a.md", "change": "added" })
    );
}

#[test]
fn a_remote_operation_uses_its_name_else_the_default_remote_else_refuses() {
    let kinds = support::kinds();
    let mut host = host(&kinds);
    let state = TempDir::new().unwrap();
    let mut store = RepoStore::new(&state);
    let default = CallContext::new(None)
        .with_entry("repo.default-remote", json!("upstream"))
        .unwrap();

    call(&mut host, &mut store, &default, "remote.fetch", json!({})).unwrap();
    call(
        &mut host,
        &mut store,
        &default,
        "remote.push",
        json!({ "name": "mine" }),
    )
    .unwrap();
    assert_eq!(
        store.repo.calls,
        ["fetch upstream", "push mine force=false"]
    );

    // The status remote is not the default one.
    let status_only = CallContext::new(None)
        .with_entry("repo.status-remote", json!("origin"))
        .unwrap();
    for op in ["remote.fetch", "remote.push", "remote.pull"] {
        let err = call(&mut host, &mut store, &status_only, op, json!({})).unwrap_err();
        assert_eq!(code(&err), "repo.no-remote", "{op}");
        assert_eq!(err.class(), rdm_host::ErrorClass::InvalidInput);
        assert!(err.to_string().contains("remote.default"), "{err}");
    }
    assert_eq!(store.repo.calls.len(), 2);
}

#[test]
fn the_session_operations_run_the_kernel_over_the_stores_session_state() {
    let kinds = support::kinds();
    let mut host = host(&kinds);
    let state = TempDir::new().unwrap();
    let mut store = RepoStore::new(&state);
    let context = CallContext::new(None);

    let id = call(&mut host, &mut store, &context, "session.id", json!({})).unwrap();
    assert_eq!(
        id.output,
        json!({ "id": "me", "rung": 1, "resolve_micros": 7, "lease_bootstrapped": false })
    );
    let empty = call(
        &mut host,
        &mut store,
        &context,
        "session.journal",
        json!({}),
    )
    .unwrap();
    assert_eq!(empty.output, json!({ "id": "me", "paths": [] }));
    assert_eq!(
        call(&mut host, &mut store, &context, "session.list", json!({}))
            .unwrap()
            .output,
        json!([])
    );

    let me = SessionId::new("me").unwrap();
    journal::record(
        &store.repo.paths,
        &me,
        &[JournalEntry {
            path: "a.md".to_string(),
            kind: JournalKind::Delete,
            digest: None,
        }],
    )
    .unwrap();
    let journaled = call(
        &mut host,
        &mut store,
        &context,
        "session.journal",
        json!({ "id": "me" }),
    )
    .unwrap();
    assert_eq!(
        journaled.output["paths"],
        json!([{ "path": "a.md", "kind": "delete" }])
    );
    let listed = call(&mut host, &mut store, &context, "session.list", json!({})).unwrap();
    assert_eq!(
        listed.output,
        json!([{ "id": "me", "paths": 1, "liveness": "current" }])
    );

    let discarded = call(
        &mut host,
        &mut store,
        &context,
        "session.discard",
        json!({ "id": "me", "force": true }),
    )
    .unwrap();
    assert_eq!(discarded.output, json!({ "id": "me", "discarded": true }));
    let again = call(
        &mut host,
        &mut store,
        &context,
        "session.discard",
        json!({ "id": "me", "force": true }),
    )
    .unwrap();
    assert_eq!(again.output["discarded"], json!(false));

    let err = call(
        &mut host,
        &mut store,
        &context,
        "session.journal",
        json!({ "id": "..." }),
    )
    .unwrap_err();
    assert_eq!(code(&err), "repo.invalid-changeset-id");
}

/// `op`'s view of `output`, as text.
fn text(host: &mut ExtensionHost<'_>, op: &str, output: Value) -> String {
    host.view(op, &output).unwrap().unwrap().text(&NoSpell)
}

#[test]
fn the_views_keep_the_commands_sentences() {
    let kinds = support::kinds();
    let mut host = host(&kinds);

    assert_eq!(
        text(
            &mut host,
            "session.id",
            json!({ "id": "abc", "rung": 2, "resolve_micros": 1, "lease_bootstrapped": true })
        ),
        "abc\n",
        "the bare id, for `$(rdm session id)`"
    );
    assert_eq!(
        text(
            &mut host,
            "session.journal",
            json!({ "id": "abc", "paths": [] })
        ),
        "Changeset abc has journaled no paths.\n"
    );
    assert_eq!(
        text(&mut host, "session.list", json!([])),
        "No changesets recorded.\n"
    );
    assert_eq!(
        text(&mut host, "remote.list", json!([])),
        "No remotes configured.\n"
    );
    assert_eq!(
        text(
            &mut host,
            "remote.list",
            json!([{ "name": "origin", "url": "https://x" }])
        ),
        "Name    Url\norigin  https://x\n"
    );

    let mut pulled = json!({
        "remote": "origin", "branch": "main", "changed": false, "commits_merged": 0,
        "conflict": true, "merge_started": true, "sync": null,
        "conflicted": [
            { "path": "projects/p/widgets/a.md", "kind": "widget", "id": "a", "project": "p" },
            { "path": "notes.txt" }
        ]
    });
    let conflict = text(&mut host, "remote.pull", pulled.clone());
    assert_eq!(
        conflict,
        "Merge conflict: 2 file(s) need resolution.\n\n  conflict: projects/p/widgets/a.md — \
         widget/a\n  conflict: notes.txt\n\nEdit the conflicted files, then run `rdm resolve \
         <file>` for each.\nRun `rdm conflicts` to see the full list.\nRun `rdm discard \
         --force` to abort the merge and discard changes.\n"
    );
    pulled["merge_started"] = json!(false);
    let conflict = text(&mut host, "remote.pull", pulled);
    assert!(conflict.contains("Nothing was changed."), "{conflict}");
    assert!(!conflict.contains("rdm resolve"), "{conflict}");

    let status = text(
        &mut host,
        "repo.status",
        json!({
            "changes": {
                "user": [{ "path": "a.md", "change": "added" }],
                "others": [{ "path": "o.md", "change": "modified" }],
                "unattributed": []
            },
            "merge": null,
            "sync": { "remote": "origin", "branch": "main", "ahead": 0, "behind": 0 }
        }),
    );
    assert!(
        status.starts_with(
            "Uncommitted changes:\n  added:    a.md\n\n1 file(s) changed. Run `rdm commit`"
        ),
        "{status}"
    );
    assert!(
        status.contains("\n  1 file(s) belong to other changesets"),
        "{status}"
    );
    assert!(
        status.ends_with("\n\nUp to date with 'origin/main'.\n"),
        "{status}"
    );

    let committed = text(
        &mut host,
        "repo.commit",
        json!({
            "commit": "0123456789abcdef", "changeset": "me", "skipped": [], "advisory": null,
            "changes": { "user": [{ "path": "a.md", "change": "added" }], "others": [], "unattributed": [] }
        }),
    );
    assert_eq!(
        committed,
        "Committed 1 file(s).\n  commit: 0123456789ab\n  changeset: me\n"
    );
    let stranded = text(
        &mut host,
        "repo.commit",
        json!({
            "commit": null, "changeset": "me", "skipped": [], "advisory": null,
            "changes": { "user": [], "others": [{ "path": "o.md", "change": "added" }], "unattributed": [] }
        }),
    );
    assert!(
        stranded.starts_with(
            "Nothing in this session's changeset to commit.\n\n1 uncommitted path(s) belong to \
             another changeset:\n  o.md\n\nRecover them with one of:\n  rdm session list   "
        ),
        "{stranded}"
    );
}

#[test]
fn the_repo_extension_registers_second_and_keeps_its_name_and_operations() {
    let kinds = support::kinds();
    let host = ExtensionHost::builder(&kinds)
        .extension(ScriptedExtension::new("aardvark").boxed())
        .repo_operations()
        .extension(ScriptedExtension::new("repo").boxed())
        .extension(
            ScriptedExtension::new("squatter")
                .op("repo.status", false, |_, _| Ok(json!({})))
                .boxed(),
        )
        .build();
    let names: Vec<&str> = host
        .extensions()
        .iter()
        .map(|manifest| manifest.name.as_str())
        .collect();
    assert_eq!(names, ["kernel", "repo", "aardvark"]);
    let reasons: Vec<(&str, &RefusalReason)> = host
        .refusals()
        .iter()
        .map(|refusal| (refusal.extension.as_str(), &refusal.reason))
        .collect();
    assert_eq!(reasons.len(), 2);
    assert_eq!(reasons[0], ("repo", &RefusalReason::DuplicateExtension));
    assert_eq!(reasons[1].0, "squatter");
    assert!(matches!(
        reasons[1].1,
        RefusalReason::OperationConflict { op, owner } if op == "repo.status" && owner == "repo"
    ));

    // Without opting in, no host operation is registered.
    let plain = ExtensionHost::builder(&kinds).build();
    assert!(plain.operation("repo.status").is_none());
}

#[test]
fn a_synchronisation_says_how_far_the_branch_is_afterwards() {
    let kinds = support::kinds();
    let mut host = host(&kinds);
    let state = TempDir::new().unwrap();
    let mut store = RepoStore::new(&state);
    let counts = json!({ "branch": "main", "ahead": 1, "behind": 0 });
    for op in ["remote.fetch", "remote.push", "remote.pull"] {
        let done = call(&mut host, &mut store, &remotes(), op, json!({})).unwrap();
        assert_eq!(done.output["sync"], counts, "{op}");
    }
    // Not knowing is no failure of what was done.
    for unknown in [Ok(None), Err("gone".to_string())] {
        store.repo.sync = unknown;
        for op in ["remote.fetch", "remote.push", "remote.pull"] {
            let done = call(&mut host, &mut store, &remotes(), op, json!({})).unwrap();
            assert_eq!(done.output["sync"], Value::Null, "{op}");
        }
    }
}

#[test]
fn a_conflict_is_classified_through_the_kind_registry() {
    let kinds = support::kinds();
    let mut host = host(&kinds);
    let state = TempDir::new().unwrap();
    let mut store = RepoStore::new(&state);
    store.repo.merge = true;
    store.repo.unmerged = vec!["projects/p/widgets/a.md".to_string(), "x.txt".to_string()];
    store.repo.pull = PullOutcome::Conflict(MergeConflictResult {
        remote: "origin".to_string(),
        branch: "main".to_string(),
        conflicted_files: store.repo.unmerged.clone(),
        merge_started: true,
    });
    let context = remotes();

    let conflicts = call(&mut host, &mut store, &context, "repo.conflicts", json!({})).unwrap();
    assert_eq!(
        conflicts.output,
        json!({
            "merge": true,
            "unmerged": [
                { "path": "projects/p/widgets/a.md", "kind": "widget", "id": "a", "project": "p" },
                { "path": "x.txt" }
            ]
        })
    );
    let pulled = call(&mut host, &mut store, &context, "remote.pull", json!({})).unwrap();
    assert_eq!(pulled.output["conflict"], json!(true));
    assert_eq!(pulled.output["conflicted"], conflicts.output["unmerged"]);
    assert_eq!(pulled.output["merge_started"], json!(true));
}
