//! Support shared by the tests that run the citation operations: a host over
//! a source repository held in memory.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rdm_ext_citations::CitationsExtension;
use rdm_ext_citations::language::Languages;
use rdm_ext_citations::tree_sitter::{Definition, Grammar};
use rdm_host::http::{HttpBody, PageOf, Pages, RouteResponse};
use rdm_host::semver::{Version, VersionReq};
use rdm_host::{
    AdapterHints, CallContext, Extension, ExtensionError, ExtensionHost, Host, Manifest,
    OperationSpec, Ports, RepoLocation, RepoPorts, Workspace,
};
use rdm_kernel::kind::{KindHooks, KindSpec, Layout, Parts, Roles};
use rdm_kernel::source::{
    ChangeSource, LinkedWorktree, MemorySourceRepo, SourceEntry, SourceHistory, SourceListing,
    SourceRepo, WorktreeRepo,
};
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
    input: Value,
) -> Result<Answer, ExtensionError> {
    let extension = Box::new(CitationsExtension::with_languages(languages));
    call_beside(store, vec![extension], None, workspace, op, input)
}

/// Calls `op` of one of `extensions`, or of the one that answers
/// `review.source` with `review_source`.
fn call_beside(
    store: &mut MemoryStore,
    extensions: Vec<Box<dyn Extension>>,
    review_source: Option<Result<Value, ExtensionError>>,
    workspace: Workspace<'_>,
    op: &str,
    mut input: Value,
) -> Result<Answer, ExtensionError> {
    let reviews = review_source.map(|answer| Box::new(Reviews(answer)) as Box<dyn Extension>);
    let builder = ExtensionHost::builder(rdm_core::vocabulary::base_registry());
    let mut host = extensions
        .into_iter()
        .chain(reviews)
        .fold(builder, |builder, extension| builder.extension(extension))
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
    let source = Source {
        repo: repo.clone(),
        merge_bases: Vec::new(),
        unreachable: Vec::new(),
        without_ids: false,
    };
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

/// Python, which rdm does not ship.
pub fn python() -> Grammar {
    Grammar::new(Definition {
        name: "Python",
        extensions: &["py"],
        grammar: tree_sitter_python::LANGUAGE,
        query: "
            (comment) @comment
            (decorator) @attached
            (function_definition name: (_) @name) @item.function
            (class_definition name: (_) @name) @item.class
        ",
        line_comments: &["#"],
        block_comments: &[],
        separator: ".",
    })
}

/// What stands in a path for bytes that are not UTF-8, two that differ. A
/// listing has U+FFFD in their place, by which the file is not found.
pub const NOT_UTF8: [char; 2] = ['\u{e0fe}', '\u{e0ff}'];

/// `path` as a listing has it.
pub fn listed(path: &str) -> String {
    path.replace(NOT_UTF8, "\u{fffd}")
}

/// A [`ChangeSource`] over a [`MemorySourceRepo`], on no branch.
struct Source {
    repo: MemorySourceRepo,
    /// The two revisions asked about, and their merge base; other pairs have
    /// none.
    merge_bases: Vec<[&'static str; 3]>,
    /// The commits on no branch or tag.
    unreachable: Vec<&'static str>,
    /// Whether a listing has no object IDs.
    without_ids: bool,
}

impl SourceRepo for Source {
    fn rev_parse(&self, rev: &str) -> rdm_kernel::Result<Option<String>> {
        self.repo.rev_parse(rev)
    }

    fn read_at(&self, rev: &str, path: &str) -> rdm_kernel::Result<SourceEntry> {
        self.repo.read_at(rev, path)
    }

    fn list_at(&self, rev: &str, dir: &str) -> rdm_kernel::Result<SourceListing> {
        let mut listing = self.repo.list_at(rev, dir)?;
        if let SourceListing::Files(files) = &mut listing {
            for file in files {
                file.path = listed(&file.path);
                file.id = file.id.take().filter(|_| !self.without_ids);
            }
        }
        Ok(listing)
    }

    fn read_object(&self, id: &str) -> rdm_kernel::Result<Option<Vec<u8>>> {
        self.repo.read_object(id)
    }

    fn unified_diff(
        &self,
        base: &str,
        head: &str,
        path: &str,
    ) -> rdm_kernel::Result<Option<String>> {
        self.repo.unified_diff(base, head, path)
    }

    fn history_at(&self, rev: &str, days: u32) -> rdm_kernel::Result<SourceHistory> {
        self.repo.history_at(rev, days)
    }

    fn location(&self) -> Option<String> {
        self.repo.location()
    }
}

impl ChangeSource for Source {
    fn merge_base(&self, a: &str, b: &str) -> rdm_kernel::Result<Option<String>> {
        let found = self
            .merge_bases
            .iter()
            .find(|[one, other, _]| [a, b] == [*one, *other]);
        Ok(found.map(|[_, _, base]| base.to_string()))
    }

    fn current_branch(&self) -> rdm_kernel::Result<Option<String>> {
        Ok(None)
    }

    fn is_reachable(&self, commit: &str) -> rdm_kernel::Result<bool> {
        Ok(!self.unreachable.contains(&commit))
    }
}

/// The commit a tour starts from.
pub const BASE: &str = "2222222222222222222222222222222222222222";

/// What a tour is asked of, over the change of a source repository from
/// [`BASE`] to [`HEAD`], which has it as its ancestor and is one commit ahead
/// of the branch `main`.
pub struct Tour {
    pub config: &'static str,
    pub languages: fn() -> Languages,
    pub repo: MemorySourceRepo,
    pub merge_bases: Vec<[&'static str; 3]>,
    /// The commits on no branch or tag.
    pub unreachable: Vec<&'static str>,
    /// Whether the source lists its files without their object IDs.
    pub without_ids: bool,
    /// What `review.source` answers, over a source with worktrees; no
    /// extension offers it when absent.
    pub review_source: Option<Result<Value, ExtensionError>>,
    pub worktrees: bool,
    /// Whether the project has the source repository here.
    pub source: bool,
    /// Plan documents of the kind `note`, by their name.
    pub notes: Vec<(&'static str, String)>,
}

impl Tour {
    /// The change from the files `base` to the files `head`.
    pub fn new(base: &[(&str, &str)], head: &[(&str, &str)]) -> Tour {
        let repo = base
            .iter()
            .fold(repo(head).with_rev(BASE, BASE), |repo, (path, content)| {
                repo.with_file(BASE, path, content)
            });
        Tour::of(repo)
    }

    /// The change in `repo`.
    pub fn of(repo: MemorySourceRepo) -> Tour {
        Tour {
            config: "",
            languages: Languages::shipped,
            repo: repo.with_rev("main", BASE),
            merge_bases: vec![["main", HEAD, BASE], [BASE, HEAD, BASE]],
            unreachable: Vec::new(),
            without_ids: false,
            review_source: None,
            worktrees: true,
            source: true,
            notes: Vec::new(),
        }
    }

    /// Calls `op` with `input`.
    pub fn call(&self, op: &str, input: Value) -> Result<Answer, ExtensionError> {
        let source = Source {
            repo: self.repo.clone(),
            merge_bases: self.merge_bases.clone(),
            unreachable: self.unreachable.clone(),
            without_ids: self.without_ids,
        };
        let location = Ok(RepoLocation {
            path: "/src/demo".to_string(),
            git_checkout: true,
        });
        let mut workspace = Workspace::default();
        if self.source {
            workspace.source = RepoPorts {
                changes: Some(&source),
                worktrees: self.worktrees.then_some(&NoWorktrees),
                location: Some(&location),
                ..RepoPorts::default()
            };
        }
        let mut store = store(self.config);
        for (name, text) in &self.notes {
            let path = RelPath::new(&format!("projects/{PROJECT}/notes/{name}.md")).unwrap();
            store.write(&path, text.clone()).unwrap();
        }
        store.commit().unwrap();
        let languages = (self.languages)();
        call_beside(
            &mut store,
            vec![
                Box::new(Notes),
                Box::new(CitationsExtension::with_languages(languages)),
            ],
            self.review_source.clone(),
            workspace,
            op,
            input,
        )
    }

    /// The tour `input` asks for.
    pub fn answer(&self, input: Value) -> Answer {
        self.call("tour.show", input).unwrap()
    }

    /// The output for the whole change.
    pub fn show(&self) -> Value {
        self.answer(json!({})).output
    }

    /// The refusal of `input`.
    pub fn refusal(&self, input: Value) -> ExtensionError {
        self.call("tour.show", input).unwrap_err()
    }
}

/// A change with all that a stop and the lists after them can have, from a base
/// the head does not contain.
pub fn rich() -> Tour {
    const DOCUMENT: &str = "\
# Shared

One.

## Gone

Two.

# Nearer

Three.

# Alone

Four.
";
    let shared = |body: &str| {
        format!("// docs/a.md#shared\n// docs/a.md#nearer\n// Both.\nfn shared() {{ {body} }}\n")
    };
    let nested = |body: &str| {
        format!(
            "// docs/a.md#shared\nmod outer {{\n    // docs/a.md#nearer\n    \
             fn inner() {{ {body} }}\n    fn other() {{ {body} }}\n}}\n"
        )
    };
    let whole = |body: &str| format!("//! docs/a.md#nearer\n\nfn within() {{ {body} }}\n");
    let gone = "// docs/a.md#gone\n// Goes with it.\nfn gone() {}\n";
    let citing = "// docs/a.md#alone\nfn alone() {}\n// docs/a.md#never\nfn never() {}\n";
    let head = DOCUMENT
        .replace("## Gone\n\nTwo.\n\n", "")
        .replace("Four", "4");
    let part = "fn a() {}\nfn (\n";
    let mut tour = Tour::new(
        &[
            ("docs/a.md", DOCUMENT),
            ("src/citing.rs", citing),
            ("src/gone.rs", gone),
            ("src/nested.rs", &nested("1")),
            ("src/old.rs", "fn moved() {}\n"),
            ("src/part.rs", part),
            ("src/shared.rs", &shared("1")),
            ("src/whole.rs", &whole("1")),
        ],
        &[
            ("docs/a.md", &head),
            ("notes.txt", "a\n"),
            ("src/citing.rs", citing),
            ("src/nested.rs", &nested("2")),
            ("src/new.rs", "fn moved() {}\n"),
            ("src/part.rs", &part.replace("{}", "{ 1 }")),
            ("src/shared.rs", &shared("2")),
            ("src/whole.rs", &whole("2")),
        ],
    );
    tour.merge_bases = vec![["main", HEAD, BASE], [BASE, HEAD, FORK]];
    let note = "---\ntitle: A\n---\n\n[one](rdm:src/docs/a.md#shared)\n";
    tour.notes = vec![("a", note.to_string())];
    tour
}

/// The commit the head of [`rich`] left the base at.
pub const FORK: &str = "3333333333333333333333333333333333333333";

/// The request for the page with `query`, answered in `media_type`.
pub fn request(media_type: &str, query: &[(&str, &str)]) -> Value {
    json!({
        // The support would add it: every other operation takes one.
        "project": null,
        "method": "GET",
        "path": "/x/citations/projects/demo/tour",
        "mount": "/x/citations",
        "params": { "project": PROJECT },
        "query": query,
        "media_type": media_type,
        "pages": pages(),
    })
}

/// The pages of a server with one for the source.
pub fn pages() -> Pages {
    Pages::fallback("/docs/{project}/{kind}/{id}")
        .page(&PageOf::Source, "/projects/{project}/source")
}

/// The status and the text of the answer to `request`.
pub fn answered(tour: &Tour, request: Value) -> (u16, String) {
    let output = tour.call("tour.page", request).unwrap().output;
    let answer: RouteResponse = serde_json::from_value(output).unwrap();
    let HttpBody { text, .. } = answer.body.unwrap();
    (answer.status, text.unwrap())
}

/// [`answered`] for the page.
pub fn html(tour: &Tour, query: &[(&str, &str)]) -> (u16, String) {
    answered(tour, request("text/html", query))
}

/// The page of the whole change.
pub fn page(tour: &Tour) -> String {
    let (status, page) = html(tour, &[("base", ""), ("head", "")]);
    assert_eq!(status, 200, "{page}");
    page
}

/// `html` without its tags.
pub fn plain(html: &str) -> String {
    let mut parts = html.split('<');
    let mut text = parts.next().unwrap_or_default().to_string();
    for part in parts {
        text += part.split_once('>').map_or("", |(_, text)| text);
    }
    text
}

/// The words of `html`, with a space between each two.
pub fn words(html: &str) -> String {
    let text = plain(html);
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// An extension with the kind `note`, whose parts are comments, and no
/// operation.
struct Notes;

impl Extension for Notes {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        Ok(bare_manifest("notes", Vec::new()))
    }

    fn kinds(&self) -> Vec<KindSpec> {
        vec![KindSpec {
            name: "note",
            id: "{note}",
            layouts: &[Layout {
                name: "active",
                template: "projects/{project}/notes/{note}.md",
            }],
            aliases: &[],
            roles: Roles::default(),
            references: &[],
            view_check: None,
            hooks: KindHooks::default(),
            parts: Some(Parts {
                field: "comments",
                name: "comment",
                number: "id",
                body: "body",
                fragment: None,
            }),
        }]
    }

    fn call(&mut self, _: &str, _: Value, _: &mut dyn Host) -> Result<Value, ExtensionError> {
        unreachable!("it has no operation")
    }
}

/// An extension that answers `review.source`.
struct Reviews(Result<Value, ExtensionError>);

impl Extension for Reviews {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        let operation = OperationSpec {
            name: "review.source".to_string(),
            summary: "answers what the test says".to_string(),
            input: json!({
                "type": "object",
                "required": ["project", "on", "no_code"],
                "additionalProperties": false,
                "properties": { "project": {}, "on": {}, "no_code": { "const": true } }
            }),
            output: json!({}),
            mutates: false,
            hints: AdapterHints::default(),
            renders: Vec::new(),
            view: false,
        };
        Ok(bare_manifest("reviews", vec![operation]))
    }

    fn call(&mut self, _: &str, _: Value, _: &mut dyn Host) -> Result<Value, ExtensionError> {
        self.0.clone()
    }
}

fn bare_manifest(name: &str, operations: Vec<OperationSpec>) -> Manifest {
    Manifest {
        name: name.to_string(),
        version: Version::new(1, 0, 0),
        api: VersionReq::parse("^0.1").unwrap(),
        requires: BTreeMap::new(),
        operations,
        subscriptions: Vec::new(),
        routes: Vec::new(),
        assets: Vec::new(),
        slots: Vec::new(),
        fields: Vec::new(),
    }
}

/// A repository whose worktrees nothing reads.
struct NoWorktrees;

impl WorktreeRepo for NoWorktrees {
    fn linked_worktrees(&self) -> rdm_kernel::Result<Vec<LinkedWorktree>> {
        unreachable!()
    }

    fn status_porcelain(&self, _: &Path) -> rdm_kernel::Result<String> {
        unreachable!()
    }

    fn current_branch(&self, _: &Path) -> rdm_kernel::Result<Option<String>> {
        unreachable!()
    }

    fn head(&self, _: &Path) -> rdm_kernel::Result<String> {
        unreachable!()
    }

    fn resolve_commit(&self, _: &Path, _: &str) -> rdm_kernel::Result<String> {
        unreachable!()
    }

    fn is_ancestor(&self, _: &Path, _: &str, _: &str) -> rdm_kernel::Result<bool> {
        unreachable!()
    }

    fn merge_base(&self, _: &Path, _: &str, _: &str) -> rdm_kernel::Result<String> {
        unreachable!()
    }

    fn changed_paths(&self, _: &Path, _: &str, _: &str) -> rdm_kernel::Result<Vec<String>> {
        unreachable!()
    }

    fn diff(&self, _: &Path, _: &str, _: &str) -> rdm_kernel::Result<String> {
        unreachable!()
    }

    fn common_dir(&self, _: &Path) -> rdm_kernel::Result<PathBuf> {
        unreachable!()
    }

    fn canonical_path(&self, _: &Path) -> std::io::Result<PathBuf> {
        unreachable!()
    }
}
