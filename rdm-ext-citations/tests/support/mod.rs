//! Support shared by the tests that run the citation operations: a host over
//! a source repository held in memory.

#![allow(dead_code)]

use rdm_ext_citations::CitationsExtension;
use rdm_ext_citations::language::Languages;
use rdm_host::{
    CallContext, ExtensionError, ExtensionHost, Ports, RepoLocation, RepoPorts, Workspace,
};
use rdm_kernel::source::{ChangeSource, MemorySourceRepo, SourceEntry, SourceListing, SourceRepo};
use rdm_kernel::store::{MemoryStore, RelPath, Store};
use serde_json::{Value, json};

pub const PROJECT: &str = "demo";

/// The commit `HEAD` is at.
pub const HEAD: &str = "1111111111111111111111111111111111111111";

/// A source repository at [`HEAD`] holding `files`.
pub fn repo(files: &[(&str, &str)]) -> MemorySourceRepo {
    let empty = MemorySourceRepo::new().with_rev(HEAD, HEAD).with_head(HEAD);
    files.iter().fold(empty, |repo, (path, content)| {
        repo.with_file(HEAD, path, content)
    })
}

/// A plan repo of one project, with `config` its `rdm.toml`.
pub fn store(config: &str) -> MemoryStore {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, PROJECT, "Demo").unwrap();
    store
        .write(&RelPath::new("rdm.toml").unwrap(), config.to_string())
        .unwrap();
    store.commit().unwrap();
    store
}

/// What an operation answered: its output and its warnings' messages.
#[derive(Debug)]
pub struct Answer {
    pub output: Value,
    pub warnings: Vec<String>,
}

/// Calls `op` of the extension reading `languages`, with `input` beside the
/// project, over `store` and the source `workspace` attaches.
pub fn call_over(
    store: &mut MemoryStore,
    languages: Languages,
    workspace: Workspace<'_>,
    op: &str,
    mut input: Value,
) -> Result<Answer, ExtensionError> {
    let mut host = ExtensionHost::builder(rdm_core::vocabulary::base_registry())
        .extension(Box::new(CitationsExtension::with_languages(languages)))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    if input.get("project").is_none() {
        input["project"] = json!(PROJECT);
    }
    let context = CallContext::new(None);
    let ports = Ports::new(store, &context).with_workspace(workspace);
    host.call(ports, op, input)
        .map(|outcome| Answer {
            output: outcome.output,
            warnings: outcome
                .warnings
                .into_iter()
                .map(|warning| warning.message)
                .collect(),
        })
        .map_err(ExtensionError::from)
}

/// Calls `op` over `repo` in a project configured by `config`.
pub fn call_with(
    config: &str,
    languages: Languages,
    repo: &MemorySourceRepo,
    op: &str,
    input: Value,
) -> Result<Answer, ExtensionError> {
    let source = Source(repo.clone());
    let location = Ok(RepoLocation {
        path: "/src/demo".to_string(),
        git_checkout: true,
    });
    let workspace = Workspace {
        source: RepoPorts {
            changes: Some(&source),
            location: Some(&location),
            ..RepoPorts::default()
        },
        ..Workspace::default()
    };
    call_over(&mut store(config), languages, workspace, op, input)
}

/// The output of `op` over `repo`, with the languages rdm ships and no
/// configuration.
pub fn call(repo: &MemorySourceRepo, op: &str, input: Value) -> Value {
    call_with("", Languages::shipped(), repo, op, input)
        .unwrap()
        .output
}

/// One line per citation of `output`:
/// `<path>:<line> <document>#<heading> <kind> <name> <first>-<last>: <text>`.
pub fn told(output: &Value) -> Vec<String> {
    let citations = output["citations"].as_array().unwrap();
    citations
        .iter()
        .map(|citation| {
            let covers = &citation["covers"];
            let text = |value: &Value| value.as_str().unwrap().to_string();
            format!(
                "{}:{} {}#{} {} {} {}-{}: {}",
                text(&citation["path"]),
                citation["line"],
                text(&citation["document"]),
                text(&citation["heading"]),
                text(&covers["kind"]),
                text(&covers["name"]),
                covers["lines"]["start"],
                covers["lines"]["end"],
                text(&citation["text"]),
            )
        })
        .collect()
}

/// A [`ChangeSource`] over a [`MemorySourceRepo`] with no merge bases and no
/// branch.
struct Source(MemorySourceRepo);

impl SourceRepo for Source {
    fn rev_parse(&self, rev: &str) -> rdm_kernel::Result<Option<String>> {
        self.0.rev_parse(rev)
    }

    fn read_at(&self, rev: &str, path: &str) -> rdm_kernel::Result<SourceEntry> {
        self.0.read_at(rev, path)
    }

    fn list_at(&self, rev: &str, dir: &str) -> rdm_kernel::Result<SourceListing> {
        self.0.list_at(rev, dir)
    }

    fn unified_diff(
        &self,
        base: &str,
        head: &str,
        path: &str,
    ) -> rdm_kernel::Result<Option<String>> {
        self.0.unified_diff(base, head, path)
    }
}

impl ChangeSource for Source {
    fn merge_base(&self, _a: &str, _b: &str) -> rdm_kernel::Result<Option<String>> {
        Ok(None)
    }

    fn current_branch(&self) -> rdm_kernel::Result<Option<String>> {
        Ok(None)
    }
}
