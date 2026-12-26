//! Fixtures for the executable-extension tests: the kinds and the seeded
//! store a host runs over, a store that counts its flushes, a fake
//! workspace, copies of the fixture executable with their scenarios, and a
//! built-in `helper` extension.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use rdm_devtools::ext_fixture::{Scenario, ScenarioExtension};
use rdm_host::semver::{Version, VersionReq};
use rdm_host::{
    AdapterHints, CallContext, CallOutcome, CommitInfo, ErrorClass, EventDetail, EventName,
    ExecutableExtension, Extension, ExtensionError, ExtensionHost, Host, Manifest, ManifestCache,
    OperationSpec, Ports, RepoLocation, RepoPorts, Subscription, Workspace,
};
use rdm_kernel::kind::{
    Backlink, DocRef, KindHooks, KindRegistry, KindSpec, Layout, ReferenceField, Roles,
};
use rdm_kernel::source::{
    ChangeSource, LinkedWorktree, ListedFile, ListedKind, SourceCommit, SourceEntry, SourceHistory,
    SourceListing, SourceRepo, WorktreeRepo,
};
use rdm_kernel::store::{DirEntry, DirEntryKind, MemoryStore, RelPath, Revision};
use rdm_kernel::{Store, VersionedStore};
use serde_json::{Value, json};

/// `widget` (active and archive layouts, a `parent` reference field) and
/// `gadget`.
pub fn kinds() -> KindRegistry {
    let mut registry = KindRegistry::new();
    registry
        .register(KindSpec {
            name: "widget",
            id: "{widget}",
            layouts: &[
                Layout {
                    name: "active",
                    template: "projects/{project}/widgets/{widget}.md",
                },
                Layout {
                    name: "archive",
                    template: "projects/{project}/archive/widgets/{widget}.md",
                },
            ],
            aliases: &[],
            roles: Roles {
                title: Some("title"),
                status: None,
                searchable: true,
                ref_keys: &[],
                commit: None,
                statuses: &[],
            },
            references: &[ReferenceField {
                field: "parent",
                rel: "child-of",
                relative: "widget/{value}",
                backlinks: Backlink::Hidden,
                link_floor: false,
            }],
            view_check: None,
            hooks: KindHooks::default(),
            parts: None,
        })
        .unwrap();
    registry
        .register(KindSpec {
            name: "gadget",
            id: "{gadget}",
            layouts: &[Layout {
                name: "active",
                template: "projects/{project}/gadgets/{gadget}.md",
            }],
            aliases: &[],
            roles: Roles::default(),
            references: &[],
            view_check: None,
            hooks: KindHooks::default(),
            parts: None,
        })
        .unwrap();
    registry
        .reserve("change", "a change under review, not a document")
        .unwrap();
    registry
}

/// The seeded documents: widgets `a` (tagged `x`, parent `b`, linking
/// `rdm:widget/b` and `rdm:src/lib.rs`), `b`, archived `c`, and gadget `g`,
/// over two commits (`mem-1`, `mem-2`).
pub fn store() -> MemoryStore {
    let mut store = MemoryStore::new();
    let write = |store: &mut MemoryStore, path: &str, text: &str| {
        store
            .write(&RelPath::new(path).unwrap(), text.to_string())
            .unwrap();
    };
    write(
        &mut store,
        "projects/p/widgets/a.md",
        "---\ntitle: A\ntags: [x]\n---\nFirst.\n",
    );
    write(
        &mut store,
        "projects/p/widgets/b.md",
        "---\ntitle: B\n---\n",
    );
    store.commit().unwrap();
    write(
        &mut store,
        "projects/p/widgets/a.md",
        "---\ntitle: A\ntags: [x, y]\nparent: b\n---\nSee [b](rdm:widget/b) and \
         [code](rdm:src/lib.rs#L3).\n",
    );
    write(
        &mut store,
        "projects/p/archive/widgets/c.md",
        "---\ntitle: C\ntags: [x]\n---\n",
    );
    write(
        &mut store,
        "projects/p/gadgets/g.md",
        "---\ntags: [y]\n---\n",
    );
    store.commit().unwrap();
    store
}

/// Every file `store` holds, by path, staged content first.
pub fn dump(store: &impl Store) -> BTreeMap<String, String> {
    fn walk(store: &impl Store, dir: &str, out: &mut BTreeMap<String, String>) {
        let Ok(path) = RelPath::new(dir) else {
            return;
        };
        for DirEntry { name, kind } in store.list(&path).unwrap_or_default() {
            let child = format!("{dir}/{name}");
            match kind {
                DirEntryKind::Dir => walk(store, &child, out),
                DirEntryKind::File => {
                    let text = store.read(&RelPath::new(&child).unwrap()).unwrap();
                    out.insert(child, text);
                }
            }
        }
    }
    let mut out = BTreeMap::new();
    for root in ["projects", "notes"] {
        walk(store, root, &mut out);
    }
    out
}

/// A store that counts its commits and discards.
pub struct CountingStore {
    pub inner: MemoryStore,
    pub commits: usize,
    pub discards: usize,
}

impl CountingStore {
    pub fn new(inner: MemoryStore) -> CountingStore {
        CountingStore {
            inner,
            commits: 0,
            discards: 0,
        }
    }

    /// Commits nothing staged leaves the head where it is.
    pub fn assert_nothing_staged(&mut self) {
        let head = self.inner.head_sha().unwrap();
        self.inner.commit().unwrap();
        assert_eq!(self.inner.head_sha().unwrap(), head, "something was staged");
    }
}

impl Store for CountingStore {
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
        self.commits += 1;
        self.inner.commit()
    }
    fn discard(&mut self) {
        self.discards += 1;
        self.inner.discard();
    }
}

impl VersionedStore for CountingStore {
    fn head_sha(&self) -> rdm_kernel::Result<String> {
        self.inner.head_sha()
    }
    fn fetch_body_at(&self, path: &RelPath, sha: &str) -> rdm_kernel::Result<String> {
        self.inner.fetch_body_at(path, sha)
    }
    fn revisions_of(&self, path: &RelPath) -> rdm_kernel::Result<Vec<Revision>> {
        self.inner.revisions_of(path)
    }
    fn resolve_revision(&self, rev: &str) -> rdm_kernel::Result<Option<String>> {
        self.inner.resolve_revision(rev)
    }
}

/// The context every call is made with: actor `tester`, entry
/// `test.flag = "on"`.
pub fn context() -> &'static CallContext {
    static CONTEXT: LazyLock<CallContext> = LazyLock::new(|| {
        CallContext::new(Some("tester".to_string()))
            .with_entry("test.flag", json!("on"))
            .unwrap()
    });
    &CONTEXT
}

/// A deterministic fake repository: both facets, every answer fixed, a
/// revision `broken` that fails, and a binary file.
pub struct FakeRepo;

const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

impl SourceRepo for FakeRepo {
    fn rev_parse(&self, rev: &str) -> rdm_kernel::Result<Option<String>> {
        match rev {
            "broken" => Err(rdm_kernel::Error::Git("fatal: broken revision".to_string())),
            "missing" => Ok(None),
            _ => Ok(Some(SHA.to_string())),
        }
    }
    fn read_at(&self, rev: &str, path: &str) -> rdm_kernel::Result<SourceEntry> {
        Ok(match (rev, path) {
            ("missing", _) => SourceEntry::RevMissing,
            (_, "src/lib.rs") => SourceEntry::Blob(b"fn main() {}\n".to_vec()),
            (_, "logo.png") => SourceEntry::Blob(vec![0x89, b'P', b'N', b'G', 0xff, 0x00]),
            (_, "src") => SourceEntry::Tree,
            _ => SourceEntry::PathMissing,
        })
    }
    fn list_at(&self, rev: &str, dir: &str) -> rdm_kernel::Result<SourceListing> {
        let file = |path: &str, kind| ListedFile {
            path: path.to_string(),
            kind,
            id: (kind != ListedKind::Symlink).then(|| format!("id of {path}")),
        };
        Ok(match (rev, dir) {
            ("broken", _) => {
                return Err(rdm_kernel::Error::Git("fatal: broken revision".to_string()));
            }
            ("missing", _) => SourceListing::RevMissing,
            (_, "src") => SourceListing::Files(vec![
                file("src/lib.rs", ListedKind::File),
                file("src/link.rs", ListedKind::Symlink),
                file("src/vendor", ListedKind::Gitlink),
            ]),
            (_, "src/lib.rs") => SourceListing::NotADirectory,
            _ => SourceListing::PathMissing,
        })
    }
    fn read_object(&self, id: &str) -> rdm_kernel::Result<Option<Vec<u8>>> {
        match id {
            "broken" => Err(rdm_kernel::Error::Git("fatal: bad object".to_string())),
            "unknown" => Ok(None),
            _ => Ok(Some(vec![0xff, 0x00])),
        }
    }
    fn unified_diff(
        &self,
        base: &str,
        head: &str,
        path: &str,
    ) -> rdm_kernel::Result<Option<String>> {
        Ok(Some(format!("--- {base}:{path}\n+++ {head}:{path}\n")))
    }
    /// The history is cut after seven days.
    fn history_at(&self, rev: &str, days: u32) -> rdm_kernel::Result<SourceHistory> {
        match (rev, days) {
            ("broken", _) => Err(rdm_kernel::Error::Git("fatal: broken revision".to_string())),
            ("missing", _) => Ok(SourceHistory::RevMissing),
            (_, 0..=7) => Ok(SourceHistory::Commits(vec![SourceCommit {
                id: SHA.to_string(),
                paths: vec!["src/lib.rs".to_string(), "src/link.rs".to_string()],
            }])),
            _ => Ok(SourceHistory::Incomplete),
        }
    }
}

impl ChangeSource for FakeRepo {
    fn merge_base(&self, _: &str, _: &str) -> rdm_kernel::Result<Option<String>> {
        Ok(Some(SHA.to_string()))
    }
    fn current_branch(&self) -> rdm_kernel::Result<Option<String>> {
        Ok(Some("main".to_string()))
    }
    fn is_reachable(&self, commit: &str) -> rdm_kernel::Result<bool> {
        Ok(commit == "HEAD")
    }
}

impl WorktreeRepo for FakeRepo {
    fn linked_worktrees(&self) -> rdm_kernel::Result<Vec<LinkedWorktree>> {
        Ok(vec![LinkedWorktree {
            key: "task/t".to_string(),
            branch: "task/t".to_string(),
            path: PathBuf::from("/worktrees/t"),
        }])
    }
    fn status_porcelain(&self, _: &Path) -> rdm_kernel::Result<String> {
        Ok(" M src/lib.rs\n".to_string())
    }
    fn current_branch(&self, _: &Path) -> rdm_kernel::Result<Option<String>> {
        Ok(None)
    }
    fn head(&self, _: &Path) -> rdm_kernel::Result<String> {
        Ok(SHA.to_string())
    }
    fn resolve_commit(&self, _: &Path, rev: &str) -> rdm_kernel::Result<String> {
        Err(rdm_kernel::Error::Git(format!("cannot resolve {rev}")))
    }
    fn is_ancestor(&self, _: &Path, _: &str, _: &str) -> rdm_kernel::Result<bool> {
        Ok(true)
    }
    fn merge_base(&self, _: &Path, _: &str, _: &str) -> rdm_kernel::Result<String> {
        Ok(SHA.to_string())
    }
    fn changed_paths(&self, _: &Path, _: &str, _: &str) -> rdm_kernel::Result<Vec<String>> {
        Ok(vec!["src/lib.rs".to_string(), "README.md".to_string()])
    }
    fn diff(&self, _: &Path, base: &str, head: &str) -> rdm_kernel::Result<String> {
        Ok(format!("diff {base}..{head}\n"))
    }
    fn common_dir(&self, checkout: &Path) -> rdm_kernel::Result<PathBuf> {
        Ok(checkout.join(".git"))
    }
    fn canonical_path(&self, path: &Path) -> std::io::Result<PathBuf> {
        Ok(path.join("canonical"))
    }
}

/// The facts a fake workspace records.
pub struct Facts {
    pub location: Result<RepoLocation, String>,
    pub checkout_location: Result<RepoLocation, String>,
    pub item: Result<DocRef, String>,
    pub plan: RepoLocation,
}

impl Facts {
    pub fn new() -> Facts {
        Facts {
            location: Ok(RepoLocation {
                path: "/src/project".to_string(),
                git_checkout: true,
            }),
            checkout_location: Err("not inside a git checkout".to_string()),
            item: Ok(DocRef::new("widget", "a")),
            plan: RepoLocation {
                path: "/plans".to_string(),
                git_checkout: true,
            },
        }
    }

    /// A workspace with both facets of the source role attached, the
    /// checkout role's location and item recorded, and the plan's.
    pub fn workspace<'a>(&'a self, repo: &'a FakeRepo) -> Workspace<'a> {
        Workspace {
            source: RepoPorts {
                changes: Some(repo),
                worktrees: Some(repo),
                location: Some(&self.location),
                distinct_error: Some("it is the plan repo"),
                item: None,
            },
            checkout: RepoPorts {
                changes: None,
                worktrees: None,
                location: Some(&self.checkout_location),
                distinct_error: None,
                item: Some(&self.item),
            },
            plan: Some(&self.plan),
        }
    }
}

/// The fixture executable, as Cargo built it.
pub fn fixture_exe() -> &'static str {
    env!("CARGO_BIN_EXE_rdm-devtools-ext-fixture")
}

/// Copies the fixture executable into `dir` as `name` — a copy, not a
/// symlink, so it has its own canonical path and cache stamp — and writes
/// `scenario` next to it.
pub fn fixture_copy(dir: &Path, name: &str, scenario: &Scenario) -> PathBuf {
    let exe = dir.join(name);
    fs::copy(fixture_exe(), &exe).unwrap();
    write_scenario(&exe, scenario);
    exe
}

/// Writes `scenario` as the copy `exe`'s sidecar.
pub fn write_scenario(exe: &Path, scenario: &Scenario) {
    fs::write(
        Scenario::sidecar(exe),
        serde_json::to_string_pretty(scenario).unwrap(),
    )
    .unwrap();
}

/// A scenario of extension `name`, logging its starts to `log`.
pub fn scenario(name: &str, log: &Path) -> Scenario {
    Scenario {
        start_log: Some(log.to_path_buf()),
        ..Scenario::new(name)
    }
}

/// A subscription to `event` for widgets.
pub fn widgets(event: EventName, detail: EventDetail) -> Subscription {
    Subscription {
        event,
        kinds: vec!["widget".to_string()],
        detail,
    }
}

/// The lines of start log `log`: `start <pid>`, `exit <pid>` and
/// `call wait`.
pub fn log_lines(log: &Path) -> Vec<String> {
    fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect()
}

/// The pids the fixture logged starting with.
pub fn starts(log: &Path) -> Vec<u32> {
    log_lines(log)
        .iter()
        .filter_map(|line| line.strip_prefix("start "))
        .map(|pid| pid.parse().unwrap())
        .collect()
}

/// Whether process `pid` is gone: killed and reaped.
pub fn gone(pid: u32) -> bool {
    let pid = rustix::process::Pid::from_raw(i32::try_from(pid).unwrap()).unwrap();
    rustix::process::test_kill_process(pid) == Err(rustix::io::Errno::SRCH)
}

/// The pids the fixture logged a clean exit for.
pub fn exits(log: &Path) -> Vec<u32> {
    log_lines(log)
        .iter()
        .filter_map(|line| line.strip_prefix("exit "))
        .map(|pid| pid.parse().unwrap())
        .collect()
}

/// A call's result, normalised for comparison: `{ok, reports}`, or
/// `{err}` with the error as an extension reports it.
pub fn outcome(result: &rdm_host::Result<CallOutcome>) -> Value {
    match result {
        Ok(outcome) => json!({
            "ok": outcome.output,
            "reports": serde_json::to_value(&outcome.reports).unwrap(),
        }),
        Err(err) => json!({ "err": ExtensionError::from(err) }),
    }
}

/// A built-in extension, `helper`: `helper.call {op, input}` calls `op`
/// through the host and returns its output, failing as it fails;
/// `helper.read` is read-only and returns `{}`; `helper.write-then-fail`
/// writes widget `helped` and then fails.
pub struct Helper;

impl Extension for Helper {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        let op = |name: &str, mutates: bool| OperationSpec {
            name: name.to_string(),
            summary: name.to_string(),
            input: json!({ "type": "object" }),
            output: json!({}),
            mutates,
            hints: AdapterHints::default(),
            renders: Vec::new(),
            view: false,
        };
        Ok(Manifest {
            name: "helper".to_string(),
            version: Version::new(1, 0, 0),
            api: VersionReq::parse("^0.1").unwrap(),
            requires: BTreeMap::new(),
            operations: vec![
                op("helper.call", true),
                op("helper.read", false),
                op("helper.write-then-fail", true),
            ],
            subscriptions: Vec::new(),
            routes: Vec::new(),
            assets: Vec::new(),
            slots: Vec::new(),
            fields: Vec::new(),
        })
    }

    fn call(
        &mut self,
        op: &str,
        input: Value,
        host: &mut dyn Host,
    ) -> Result<Value, ExtensionError> {
        match op {
            "helper.call" => {
                let nested = input["op"].as_str().unwrap_or_default().to_string();
                Ok(host.call(&nested, input["input"].clone())?)
            }
            "helper.read" => Ok(json!({})),
            "helper.write-then-fail" => {
                host.put(
                    "p",
                    &DocRef::new("widget", "helped"),
                    &rdm_kernel::Doc::parse("---\ntitle: Helped\n---\n").unwrap(),
                )?;
                Err(ExtensionError::new(
                    "helper.failed",
                    "the helper fails after writing",
                    ErrorClass::Conflict,
                ))
            }
            other => Err(ExtensionError::new(
                "helper.unknown",
                format!("no operation {other}"),
                ErrorClass::NotFound,
            )),
        }
    }
}

/// One step of a scenario.
pub enum Step {
    /// A top-level call.
    Call(&'static str, Value),
    /// `post-commit` for these paths, through `ExtensionHost::committed`.
    Committed(&'static [&'static str]),
}

pub fn call(op: &'static str, input: Value) -> Step {
    Step::Call(op, input)
}

/// What one host produced: each step's outcome, and the store's contents
/// after the last.
#[derive(Debug, PartialEq)]
pub struct Run {
    pub outcomes: Vec<Value>,
    pub files: BTreeMap<String, String>,
}

/// Runs `steps` on `host`, over a freshly seeded store, with or without
/// the fake workspace attached.
pub fn drive(host: &mut ExtensionHost<'_>, steps: &[Step], workspace: bool) -> Run {
    let repo = FakeRepo;
    let facts = Facts::new();
    let mut store = CountingStore::new(store());
    let mut outcomes = Vec::new();
    for step in steps {
        let mut ports = Ports::new(&mut store, context());
        if workspace {
            ports = ports.with_workspace(facts.workspace(&repo));
        }
        outcomes.push(match step {
            Step::Call(op, input) => outcome(&host.call(ports, op, input.clone())),
            Step::Committed(paths) => {
                let failures = host.committed(
                    ports,
                    &CommitInfo {
                        id: "c0ffee".to_string(),
                        paths: paths.iter().map(ToString::to_string).collect(),
                    },
                );
                json!({ "committed": serde_json::to_value(failures).unwrap() })
            }
        });
    }
    store.assert_nothing_staged();
    Run {
        outcomes,
        files: dump(&store.inner),
    }
}

/// Runs `steps` with `scenario` as a built-in and as an executable, beside
/// the built-in `others`, and asserts the two runs are equal. Returns the
/// built-in run's outcomes.
pub fn same(
    dir: &Path,
    scenario: &Scenario,
    others: impl Fn() -> Vec<Box<dyn Extension>>,
    steps: &[Step],
    workspace: bool,
) -> Vec<Value> {
    let kinds: KindRegistry = kinds();
    let exe = fixture_copy(dir, &scenario.name, scenario);
    let build = |fixture: Box<dyn Extension>| {
        let mut builder = ExtensionHost::builder(&kinds).extension(fixture);
        for other in others() {
            builder = builder.extension(other);
        }
        builder.build()
    };
    let mut builtin = build(Box::new(ScenarioExtension::new(scenario.clone())));
    let mut executable = build(Box::new(
        ExecutableExtension::new(&exe).with_cache(ManifestCache::new(dir.join("cache"))),
    ));
    assert!(builtin.refusals().is_empty(), "{:?}", builtin.refusals());
    assert!(
        executable.refusals().is_empty(),
        "{:?}",
        executable.refusals()
    );
    assert_eq!(builtin.extensions(), executable.extensions());
    assert_eq!(builtin.subscriptions(), executable.subscriptions());

    let expected = drive(&mut builtin, steps, workspace);
    let actual = drive(&mut executable, steps, workspace);
    for (index, (expected, actual)) in expected.outcomes.iter().zip(&actual.outcomes).enumerate() {
        assert_eq!(actual, expected, "step {index} differs");
    }
    assert_eq!(actual, expected);
    drop(executable);
    if let Some(log) = &scenario.start_log {
        assert_eq!(starts(log).len(), 1, "one child served the whole run");
        assert_eq!(exits(log), starts(log), "and exited cleanly at the end");
    }
    expected.outcomes
}

/// No other extensions.
pub fn none() -> Vec<Box<dyn Extension>> {
    Vec::new()
}

/// The error code of a normalised outcome, or `<ok>`.
pub fn err_code(outcome: &Value) -> &str {
    outcome["err"]["code"].as_str().unwrap_or("<ok>")
}
