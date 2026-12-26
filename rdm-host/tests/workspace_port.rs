//! The workspace ports: each role's `changes` facet (`repo_*`) and
//! `worktrees` facet (`worktree_*`) reach what the top-level call was given,
//! from nested calls too, and are refused as `NoRepository` when it was
//! given none; the recorded facts answer as attached; and the bridges
//! answer the kernel's traits, so a worktree probe runs over the host (that
//! probe's own test is `rdm-ext-worktrees`' `host_probe.rs`).

mod support;

use std::cell::RefCell;
use std::sync::{Arc, Mutex};

use std::path::Path;

use rdm_host::{
    Error, ErrorClass, ExtensionError, ExtensionHost, FindWorkspace, Host, Ports, RepoFacet,
    RepoLocation, RepoPorts, RepoRole, Workspace,
};
use rdm_kernel::source::{
    ChangeSource, ListedFile, ListedKind, SourceCommit, SourceEntry, SourceHistory, SourceListing,
    SourceRepo,
};
use rdm_kernel::store::MemoryStore;
use serde_json::{Value, json};
use support::ScriptedExtension;

/// A source repository that records every call and answers each method
/// with a value naming the method and its arguments.
#[derive(Default)]
struct RecordingSource {
    calls: Mutex<Vec<String>>,
}

impl RecordingSource {
    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}

impl SourceRepo for RecordingSource {
    fn rev_parse(&self, rev: &str) -> rdm_kernel::Result<Option<String>> {
        self.calls.lock().unwrap().push(format!("rev_parse {rev}"));
        Ok(Some(format!("sha-of-{rev}")))
    }

    fn read_at(&self, rev: &str, path: &str) -> rdm_kernel::Result<SourceEntry> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("read_at {rev} {path}"));
        Ok(SourceEntry::Blob(format!("blob {rev}:{path}").into_bytes()))
    }

    fn list_at(&self, rev: &str, dir: &str) -> rdm_kernel::Result<SourceListing> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("list_at {rev} {dir}"));
        Ok(SourceListing::Files(vec![ListedFile {
            path: format!("{dir}/{rev}.rs"),
            kind: ListedKind::File,
            id: Some(format!("id-of-{rev}")),
        }]))
    }

    fn read_object(&self, id: &str) -> rdm_kernel::Result<Option<Vec<u8>>> {
        self.calls.lock().unwrap().push(format!("read_object {id}"));
        Ok(Some(format!("object {id}").into_bytes()))
    }

    fn unified_diff(
        &self,
        base: &str,
        head: &str,
        path: &str,
    ) -> rdm_kernel::Result<Option<String>> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("unified_diff {base} {head} {path}"));
        Ok(Some(format!("diff {base}..{head} {path}")))
    }

    fn history_at(&self, rev: &str, days: u32) -> rdm_kernel::Result<SourceHistory> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("history_at {rev} {days}"));
        Ok(SourceHistory::Commits(vec![SourceCommit {
            id: format!("commit-of-{rev}"),
            paths: vec![format!("{days}.rs")],
        }]))
    }
}

impl ChangeSource for RecordingSource {
    fn merge_base(&self, a: &str, b: &str) -> rdm_kernel::Result<Option<String>> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("merge_base {a} {b}"));
        Ok(Some(format!("base-of-{a}-{b}")))
    }

    fn current_branch(&self) -> rdm_kernel::Result<Option<String>> {
        self.calls
            .lock()
            .unwrap()
            .push("current_branch".to_string());
        Ok(Some("feature".to_string()))
    }

    fn is_reachable(&self, commit: &str) -> rdm_kernel::Result<bool> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("is_reachable {commit}"));
        Ok(commit.ends_with("top"))
    }
}

/// The role `input.role` names (`source` unless it says `checkout`).
fn role_of(input: &Value) -> RepoRole {
    if input["role"] == "checkout" {
        RepoRole::Checkout
    } else {
        RepoRole::Source
    }
}

/// Calls each `changes`-facet method of `input.role` with revisions named
/// after `input.rev`, and returns what each answered.
fn use_source(input: Value, host: &mut dyn Host) -> Result<Value, ExtensionError> {
    let role = role_of(&input);
    let rev = input["rev"].as_str().unwrap_or("HEAD").to_string();
    let parsed = host.repo_rev_parse(role, &rev)?;
    let read = match host.repo_read(role, &rev, "src/lib.rs")? {
        SourceEntry::Blob(bytes) => String::from_utf8(bytes).unwrap(),
        other => panic!("expected a blob, got {other:?}"),
    };
    let list: Vec<String> = match host.repo_list(role, &rev, "src")? {
        SourceListing::Files(files) => files
            .into_iter()
            .map(|file| format!("{} {}", file.path, file.id.unwrap_or_default()))
            .collect(),
        other => panic!("expected files, got {other:?}"),
    };
    let object = host.repo_read_object(role, &format!("id-of-{rev}"))?;
    let object = String::from_utf8(object.unwrap()).unwrap();
    let diff = host.repo_diff(role, &format!("{rev}~1"), &rev, "src/lib.rs")?;
    let history: Vec<String> = match host.repo_history(role, &rev, 7)? {
        SourceHistory::Commits(commits) => commits
            .into_iter()
            .map(|commit| format!("{} {}", commit.id, commit.paths.join(" ")))
            .collect(),
        other => panic!("expected commits, got {other:?}"),
    };
    let reachable = host.repo_reachable(role, &rev)?;
    Ok(json!({
        "rev_parse": parsed, "read": read, "list": list, "object": object, "diff": diff,
        "history": history, "reachable": reachable,
    }))
}

/// A workspace with `source` attached as role `role`'s `changes` facet.
fn with_changes(role: RepoRole, source: &RecordingSource) -> Workspace<'_> {
    let ports = RepoPorts {
        changes: Some(source),
        ..RepoPorts::default()
    };
    match role {
        RepoRole::Source => Workspace {
            source: ports,
            ..Workspace::default()
        },
        RepoRole::Checkout => Workspace {
            checkout: ports,
            ..Workspace::default()
        },
    }
}

/// A host with `alpha.src`, which uses the source port, and `beta.outer`,
/// which calls `alpha.src` nested.
fn host(kinds: &rdm_kernel::KindRegistry) -> ExtensionHost<'_> {
    let alpha = ScriptedExtension::new("alpha").op("alpha.src", false, use_source);
    let beta = ScriptedExtension::new("beta").op("beta.outer", false, |input, host| {
        Ok(host.call("alpha.src", input)?)
    });
    ExtensionHost::builder(kinds)
        .extension(alpha.boxed())
        .extension(beta.boxed())
        .build()
}

fn answers(rev: &str) -> Value {
    json!({
        "rev_parse": format!("sha-of-{rev}"),
        "read": format!("blob {rev}:src/lib.rs"),
        "list": [format!("src/{rev}.rs id-of-{rev}")],
        "object": format!("object id-of-{rev}"),
        "diff": format!("diff {rev}~1..{rev} src/lib.rs"),
        "history": [format!("commit-of-{rev} 7.rs")],
        "reachable": rev == "top",
    })
}

fn calls_for(rev: &str) -> Vec<String> {
    vec![
        format!("rev_parse {rev}"),
        format!("read_at {rev} src/lib.rs"),
        format!("list_at {rev} src"),
        format!("read_object id-of-{rev}"),
        format!("unified_diff {rev}~1 {rev} src/lib.rs"),
        format!("history_at {rev} 7"),
        format!("is_reachable {rev}"),
    ]
}

#[test]
fn a_top_level_call_reaches_the_attached_source() {
    let kinds = support::kinds();
    let mut host = host(&kinds);
    let source = RecordingSource::default();
    let mut store = MemoryStore::new();

    let output = host
        .call(
            Ports::new(&mut store, support::context())
                .with_workspace(with_changes(RepoRole::Source, &source)),
            "alpha.src",
            json!({ "rev": "top" }),
        )
        .unwrap()
        .output;

    assert_eq!(output, answers("top"));
    assert_eq!(source.calls(), calls_for("top"));
}

#[test]
fn a_nested_call_reaches_the_attached_source() {
    let kinds = support::kinds();
    let mut host = host(&kinds);
    let source = RecordingSource::default();
    let mut store = MemoryStore::new();

    let output = host
        .call(
            Ports::new(&mut store, support::context())
                .with_workspace(with_changes(RepoRole::Source, &source)),
            "beta.outer",
            json!({ "rev": "nested" }),
        )
        .unwrap()
        .output;

    assert_eq!(output, answers("nested"));
    assert_eq!(source.calls(), calls_for("nested"));
}

/// What each workspace method answered, when no repository was given:
/// whether it was `NoRepository` for the role and facet read, and its class.
type Refusals = Arc<Mutex<Vec<(String, bool, ErrorClass)>>>;

fn record_refusals(refusals: &Refusals, host: &mut dyn Host) {
    let mut seen = refusals.lock().unwrap();
    let here = Path::new(".");
    for role in [RepoRole::Source, RepoRole::Checkout] {
        for (method, facet, result) in [
            (
                "repo_rev_parse",
                RepoFacet::Changes,
                host.repo_rev_parse(role, "HEAD").map(|_| ()),
            ),
            (
                "repo_read",
                RepoFacet::Changes,
                host.repo_read(role, "HEAD", "a").map(|_| ()),
            ),
            (
                "repo_list",
                RepoFacet::Changes,
                host.repo_list(role, "HEAD", "a").map(|_| ()),
            ),
            (
                "repo_read_object",
                RepoFacet::Changes,
                host.repo_read_object(role, "a").map(|_| ()),
            ),
            (
                "repo_diff",
                RepoFacet::Changes,
                host.repo_diff(role, "a", "b", "c").map(|_| ()),
            ),
            (
                "repo_history",
                RepoFacet::Changes,
                host.repo_history(role, "HEAD", 7).map(|_| ()),
            ),
            (
                "repo_merge_base",
                RepoFacet::Changes,
                host.repo_merge_base(role, "a", "b").map(|_| ()),
            ),
            (
                "repo_current_branch",
                RepoFacet::Changes,
                host.repo_current_branch(role).map(|_| ()),
            ),
            (
                "repo_reachable",
                RepoFacet::Changes,
                host.repo_reachable(role, "a").map(|_| ()),
            ),
            (
                "worktree_list",
                RepoFacet::Worktrees,
                host.worktree_list(role).map(|_| ()),
            ),
            (
                "worktree_status",
                RepoFacet::Worktrees,
                host.worktree_status(role, here).map(|_| ()),
            ),
            (
                "worktree_head",
                RepoFacet::Worktrees,
                host.worktree_head(role, here).map(|_| ()),
            ),
        ] {
            let err = result.expect_err(method);
            seen.push((
                format!("{role} {method}"),
                matches!(err, Error::NoRepository { role: r, facet: f } if r == role && f == facet),
                err.class(),
            ));
        }
    }
}

#[test]
fn without_a_source_every_method_is_refused_top_level_and_nested() {
    let kinds = support::kinds();
    let top: Refusals = Arc::default();
    let nested: Refusals = Arc::default();
    let (top_seen, nested_seen) = (Arc::clone(&top), Arc::clone(&nested));
    let alpha = ScriptedExtension::new("alpha").op("alpha.src", false, move |_, host| {
        record_refusals(&nested_seen, host);
        Ok(json!(null))
    });
    let beta = ScriptedExtension::new("beta").op("beta.outer", false, move |input, host| {
        record_refusals(&top_seen, host);
        Ok(host.call("alpha.src", input)?)
    });
    let mut host = ExtensionHost::builder(&kinds)
        .extension(alpha.boxed())
        .extension(beta.boxed())
        .build();
    let mut store = MemoryStore::new();

    host.call(
        Ports {
            store: &mut store,
            workspace: Default::default(),
            context: support::context(),
            edge_cache: None,
            history: None,
            writes_refused: None,
        },
        "beta.outer",
        json!({}),
    )
    .unwrap();

    let methods = [
        "repo_rev_parse",
        "repo_read",
        "repo_list",
        "repo_read_object",
        "repo_diff",
        "repo_history",
        "repo_merge_base",
        "repo_current_branch",
        "repo_reachable",
        "worktree_list",
        "worktree_status",
        "worktree_head",
    ];
    let expected: Vec<(String, bool, ErrorClass)> = ["source", "checkout"]
        .into_iter()
        .flat_map(|role| {
            methods
                .iter()
                .map(move |method| (format!("{role} {method}"), true, ErrorClass::Refused))
        })
        .collect();
    assert_eq!(*top.lock().unwrap(), expected);
    assert_eq!(*nested.lock().unwrap(), expected);
}

#[test]
fn a_refused_source_read_fails_the_call_as_refused() {
    let kinds = support::kinds();
    let mut host = host(&kinds);
    let mut store = MemoryStore::new();

    let err = host
        .call(
            Ports {
                store: &mut store,
                workspace: Default::default(),
                context: support::context(),
                edge_cache: None,
                history: None,
                writes_refused: None,
            },
            "alpha.src",
            json!({}),
        )
        .unwrap_err();

    let Error::Extension { error, .. } = &err else {
        panic!("expected the extension's failure, got {err}");
    };
    assert_eq!(error.code, "host.no-repository");
    assert_eq!(error.class, ErrorClass::Refused);
}

#[test]
fn each_role_reads_only_its_own_changes_facet() {
    let kinds = support::kinds();
    let mut host = host(&kinds);
    let source = RecordingSource::default();
    let mut store = MemoryStore::new();

    let output = host
        .call(
            Ports::new(&mut store, support::context())
                .with_workspace(with_changes(RepoRole::Checkout, &source)),
            "alpha.src",
            json!({ "rev": "cwd", "role": "checkout" }),
        )
        .unwrap()
        .output;
    assert_eq!(output, answers("cwd"));

    let err = host
        .call(
            Ports::new(&mut store, support::context())
                .with_workspace(with_changes(RepoRole::Checkout, &source)),
            "alpha.src",
            json!({ "rev": "cwd", "role": "source" }),
        )
        .unwrap_err();
    assert!(
        matches!(&err, Error::Extension { error, .. } if error.code == "host.no-repository"),
        "{err}"
    );
}

/// Every fact recorded about the workspace.
fn facts(_: Value, host: &mut dyn Host) -> Result<Value, ExtensionError> {
    Ok(json!({
        "attached": [
            host.repo_attached(RepoRole::Source, RepoFacet::Changes),
            host.repo_attached(RepoRole::Source, RepoFacet::Worktrees),
            host.repo_attached(RepoRole::Checkout, RepoFacet::Changes),
        ],
        "source": host.repo_location(RepoRole::Source).map(|l| match l {
            Ok(location) => json!({ "path": location.path, "git": location.git_checkout }),
            Err(reason) => json!({ "error": reason }),
        }),
        "checkout": host.repo_location(RepoRole::Checkout).is_none(),
        "distinct": host.repo_distinct_error(RepoRole::Source),
        "plan": host.plan_location().map(|l| l.path),
    }))
}

#[test]
fn the_recorded_facts_answer_as_attached() {
    let kinds = support::kinds();
    let facts = ScriptedExtension::new("alpha").op("alpha.facts", false, facts);
    let mut host = ExtensionHost::builder(&kinds)
        .extension(facts.boxed())
        .build();
    let source = RecordingSource::default();
    let location = Err("no source configured".to_string());
    let plan = RepoLocation {
        path: "/plan".to_string(),
        git_checkout: true,
    };
    let workspace = Workspace {
        source: RepoPorts {
            changes: Some(&source),
            location: Some(&location),
            distinct_error: Some("it is the plan repo"),
            ..RepoPorts::default()
        },
        plan: Some(&plan),
        ..Workspace::default()
    };
    let mut store = MemoryStore::new();

    let output = host
        .call(
            Ports::new(&mut store, support::context()).with_workspace(workspace),
            "alpha.facts",
            json!({}),
        )
        .unwrap()
        .output;

    assert_eq!(
        output,
        json!({
            "attached": [true, false, false],
            "source": { "error": "no source configured" },
            "checkout": true,
            "distinct": "it is the plan repo",
            "plan": "/plan",
        })
    );
}

/// Hands out `workspace`, recording each thing it was asked for.
struct Finder<'a> {
    workspace: Workspace<'a>,
    asked: RefCell<Vec<String>>,
}

impl FindWorkspace for Finder<'_> {
    fn role(&self, role: RepoRole) -> RepoPorts<'_> {
        self.asked.borrow_mut().push(role.to_string());
        *self.workspace.role(role)
    }

    fn plan(&self) -> Option<&RepoLocation> {
        self.asked.borrow_mut().push("plan".to_string());
        self.workspace.plan
    }
}

#[test]
fn a_workspace_on_demand_is_found_only_by_a_call_that_reads_it() {
    let kinds = support::kinds();
    let alpha = ScriptedExtension::new("alpha")
        .op("alpha.facts", false, facts)
        .op("alpha.src", false, use_source)
        .op("alpha.idle", false, |input, _| Ok(input));
    let mut host = ExtensionHost::builder(&kinds)
        .extension(alpha.boxed())
        .build();
    let source = RecordingSource::default();
    let location = Ok(RepoLocation {
        path: "/source".to_string(),
        git_checkout: true,
    });
    let plan = RepoLocation {
        path: "/plan".to_string(),
        git_checkout: true,
    };
    let workspace = Workspace {
        source: RepoPorts {
            changes: Some(&source),
            location: Some(&location),
            distinct_error: Some("it is the plan repo"),
            ..RepoPorts::default()
        },
        plan: Some(&plan),
        ..Workspace::default()
    };
    let finder = Finder {
        workspace,
        asked: RefCell::default(),
    };
    let mut store = MemoryStore::new();
    let mut on_demand = |op: &str, input: Value| {
        host.call(
            Ports::new(&mut store, support::context()).with_workspace_on_demand(&finder),
            op,
            input,
        )
        .unwrap()
        .output
    };

    on_demand("alpha.idle", json!({}));
    assert!(
        finder.asked.borrow().is_empty(),
        "{:?}",
        finder.asked.borrow()
    );

    // One role is read without the other, or the plan repo, being found.
    assert_eq!(
        on_demand("alpha.src", json!({ "rev": "now" })),
        answers("now")
    );
    assert!(finder.asked.borrow().iter().all(|asked| asked == "source"));

    let found = on_demand("alpha.facts", json!({}));
    let attached = host
        .call(
            Ports::new(&mut store, support::context()).with_workspace(workspace),
            "alpha.facts",
            json!({}),
        )
        .unwrap()
        .output;
    assert_eq!(found, attached);
    assert_eq!(found["source"]["path"], "/source");
}
