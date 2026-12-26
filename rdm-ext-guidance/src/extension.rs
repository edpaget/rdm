//! [`GuidanceExtension`]: selecting a project's guidance documents, and ranking
//! the units of a sweep, as host operations.

use std::collections::BTreeSet;
use std::path::Path;

use rdm_core::config::resolve_guidance_documents;
use rdm_core::item_ref::ItemRef;
use rdm_core::model::ReviewTarget;
use rdm_core::paths::project_md_path;
use rdm_extkit::glob::{Pattern, queried_path};
use rdm_extkit::items::{Calls, PlanItems};
use rdm_extkit::schema::{
    array_of, boolean, described, enum_of, integer, object, object_with, project, slug, string,
    strings,
};
use rdm_extkit::source::{CallerSource, attached, location};
use rdm_extkit::status::{default_branch, global_config, repo_config, source_default_branch};
use rdm_host::semver::VersionReq;
use rdm_host::{
    AdapterHints, CommandHint, Extension, ExtensionError, FlagHint, Host, HostStore,
    HostWorktreeRepo, Manifest, OperationSpec, RepoFacet, RepoRole, View, ViewRequest, Warning,
};
use rdm_kernel::source::{SourceListing, SourceRepo, WorktreeRepo};
use rdm_kernel::store::Store;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::citations::cited_paths;
use crate::document::{
    GuidanceDocument, Problem, Reviewer, Stage, decode, duplicate_anchors, fallback, parse,
};
use crate::error::{Error, RevisionRole};
use crate::json::{DocumentJson, SelectionJson, SweepJson};
use crate::select::{Filter, directory_scopes, select};
use crate::tree::Tree;
use crate::units::{Query, Sweep, plan};
use crate::{KIT, display};

/// The built-in `guidance` extension.
#[derive(Debug, Default)]
pub struct GuidanceExtension;

impl GuidanceExtension {
    /// The extension's name.
    pub const NAME: &'static str = "guidance";
}

/// The files a project's rules are read from, first found, when no file is
/// at its guidance location.
const FALLBACKS: [&str; 3] = ["docs/principles.md", "CLAUDE.md", "AGENTS.md"];

/// `rdm guidance`'s help line.
const GUIDANCE_ABOUT: &str = "Select the project's guidance documents";

/// What `guidance.list` and `guidance.show` select on.
fn selection_properties() -> Value {
    let stages: Vec<&str> = Stage::ALL.iter().map(|stage| stage.as_str()).collect();
    let reviewers: Vec<&str> = Reviewer::ALL
        .iter()
        .map(|reviewer| reviewer.as_str())
        .collect();
    json!({
        "project": described(project(), "Project whose source repository holds the guidance"),
        "stage": described(enum_of(&stages), "Only documents for this stage"),
        "reviewers": described(
            array_of(enum_of(&reviewers)),
            "Only documents routed to this reviewer (repeatable: to any of them)"
        ),
        "paths": described(
            strings(),
            "Only documents that apply to this source path, a file or a directory from the \
             repository root that need not exist (repeatable)"
        ),
        "base": described(
            string(),
            "Only documents that apply to a path changed since this revision; the documents \
             are read there too, unless `--at` or `--at-review` names another"
        ),
        "head": described(string(), "The end of the range `--base` starts"),
        "on": described(
            slug(),
            "Only documents that apply to a source path this item's body cites: \
             `roadmap/<slug>`, `phase/<roadmap-slug>/<stem-or-number>`, `task/<slug>` or \
             `plan/<slug>`"
        ),
        "at": described(
            string(),
            "The source revision to read the documents at; `--base`, else the head of the \
             project's default branch, when absent"
        ),
        "at_review": described(
            string(),
            "Read the documents at the revision this review was judged by, so that a review \
             following it is judged by the same text"
        ),
    })
}

/// The operation `name` that selects documents, with `about` as the longer
/// help of its command.
fn operation(name: &str, summary: &str, about: &str) -> OperationSpec {
    OperationSpec {
        name: name.to_string(),
        summary: summary.to_string(),
        input: object(&["project"], selection_properties()),
        output: json!({
            "type": "object",
            "required": ["revision", "location", "fallback", "documents"],
            "properties": {
                "documents": array_of(object_with(&[
                    "path",
                    "title",
                    "kind",
                    "trust_model",
                    "stages",
                    "scope",
                    "reviewers",
                    "anchors",
                ]))
            }
        }),
        mutates: false,
        hints: AdapterHints::default()
            .project("project")
            .flag(
                "paths",
                FlagHint::default().long("path").comma_separated(false),
            )
            .flag(
                "reviewers",
                FlagHint::default().long("reviewer").comma_separated(false),
            )
            .flag("at_review", FlagHint::default().value_name("REVIEW_ID"))
            .conflict("at", "at_review")
            .requires("base", "head")
            .requires("head", "base")
            .command(command(about)),
        renders: Vec::new(),
        view: true,
    }
}

/// How an operation is a command, with `about` as its longer help.
fn command(about: &str) -> CommandHint {
    CommandHint::default()
        .about(about)
        .group_about(GUIDANCE_ABOUT)
        .warnings_on_stderr()
}

/// The directories that name a module when nothing else is asked for.
const DEFAULT_DEPTH: usize = 1;

/// The days in which commits count when nothing else is asked for.
const DEFAULT_DAYS: u32 = 180;

/// `guidance.units`.
fn units_operation() -> OperationSpec {
    let days = json!({ "type": "integer", "minimum": 1, "maximum": u32::MAX });
    OperationSpec {
        name: "guidance.units".to_string(),
        summary: "Rank which rule to look for in which module, for a sweep for violations"
            .to_string(),
        input: object(
            &["project"],
            json!({
                "project": described(
                    project(),
                    "Project whose source repository holds the guidance"
                ),
                "rules": described(
                    strings(),
                    "Only this rule, by its anchor, such as `TDD-1` (repeatable). A rule whose \
                     document names no scope is looked for in every file"
                ),
                "top": described(integer(1), "Only the first <TOP> units; all when absent"),
                "spread": described(
                    boolean(),
                    "With `--top`, take units of different modules and different rules instead \
                     of the first"
                ),
                "max_lines": described(
                    integer(1),
                    "Cut the files of a module into parts of at most <MAX_LINES> lines, each a \
                     unit of its own. A longer file is a part by itself"
                ),
                "depth": described(
                    integer(1),
                    &format!(
                        "How many directories of a path name its module; {DEFAULT_DEPTH} when \
                         absent"
                    )
                ),
                "days": described(
                    days,
                    &format!(
                        "Count the commits of this many days before the revision; \
                         {DEFAULT_DAYS} when absent"
                    )
                ),
                "at": described(
                    string(),
                    "The source revision to read; the head of the project's default branch when \
                     absent"
                ),
            }),
        ),
        output: json!({
            "type": "object",
            "required": [
                "revision", "location", "fallback", "days", "depth", "max_lines", "spread",
                "total", "units", "left_out",
            ],
            "properties": {
                "units": array_of(object_with(&[
                    "rank", "rule", "document", "module", "part", "parts", "files", "commits",
                    "lines", "score",
                ])),
                "left_out": array_of(object_with(&["rule", "document", "reason"])),
            }
        }),
        mutates: false,
        hints: AdapterHints::default()
            .project("project")
            .flag(
                "rules",
                FlagHint::default().long("rule").comma_separated(false),
            )
            .command(command(
                "Pairs each rule of the architecture and practice documents for reviews with the \
                 modules that its document covers. A pair ranks by the commits that changed its \
                 files in the last days before the revision, times the lines of the files. The \
                 rules of a document without a scope are left out and named, unless `--rule` \
                 names them. Nothing is changed.",
            )),
        renders: Vec::new(),
        view: true,
    }
}

fn operations() -> Vec<OperationSpec> {
    vec![
        operation(
            "guidance.list",
            "List the guidance documents that apply, with what each is for",
            "The documents are read from the project's source repository, at one committed \
             revision. A filter that is left out does not filter, and the paths of `--path`, \
             `--base`/`--head` and `--on` are taken together. A document that names no scope \
             applies to every path. When the project has no guidance document, its \
             docs/principles.md, CLAUDE.md or AGENTS.md is used instead.",
        ),
        operation(
            "guidance.show",
            "Print the guidance documents that apply, with their text",
            "Selects as `rdm guidance list` does, and prints each document's text as committed \
             at the revision read.",
        ),
        units_operation(),
    ]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SelectionInput {
    project: String,
    stage: Option<String>,
    reviewers: Option<Vec<String>>,
    paths: Option<Vec<String>>,
    base: Option<String>,
    head: Option<String>,
    on: Option<String>,
    at: Option<String>,
    at_review: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UnitsInput {
    project: String,
    rules: Option<Vec<String>>,
    top: Option<usize>,
    spread: Option<bool>,
    max_lines: Option<u64>,
    depth: Option<usize>,
    days: Option<u32>,
    at: Option<String>,
}

/// The project's source repository, or why there is none to read.
// docs/specs/server/source-revisions.md#where-a-revision-is-read
// Every revision an operation reads is resolved in it, so the rule for who is
// told of which commit holds for one a review recorded too, as `review.start`
// records any commit its guidance names, and for the project's default branch.
fn source(host: &dyn Host) -> Result<CallerSource<'_>, Error> {
    attached(host).map_err(|reason| Error::NoSourceRepo { reason })
}

/// `rev`'s full SHA in `source`.
fn resolve_revision(
    source: &impl SourceRepo,
    rev: &str,
    role: RevisionRole,
) -> Result<String, Error> {
    source
        .rev_parse(rev)?
        .ok_or_else(|| missing(source, rev, role))
}

/// The refusal of a revision `source` does not hold.
fn missing(source: &impl SourceRepo, rev: &str, role: RevisionRole) -> Error {
    Error::RevisionMissing {
        rev: rev.to_string(),
        role,
        location: location(source),
    }
}

/// The body of the plan item `reference` names, as recorded.
fn item_body(
    store: &mut HostStore<'_>,
    project: &str,
    reference: &str,
) -> Result<String, ExtensionError> {
    let target: ReviewTarget = reference
        .parse()
        .map_err(|err| KIT.invalid_input(format!("{err}")))?;
    let ReviewTarget::Item(item) = target else {
        return Err(Error::InvalidItem {
            reference: reference.to_string(),
        }
        .into());
    };
    let output = match PlanItems::new(&mut *store).get(project, &item) {
        Some(output) => output?,
        None => {
            let ItemRef::Plan { slug } = &item else {
                return Err(KIT.internal(
                    "unreadable-item",
                    format!("no operation reads `{reference}`"),
                ));
            };
            store.call("plan.show", json!({ "project": project, "slug": slug }))?
        }
    };
    output["body"].as_str().map(str::to_string).ok_or_else(|| {
        KIT.internal(
            "unreadable-item",
            format!("`{reference}` was read without its body"),
        )
    })
}

/// The revision the guidance of review `id` was read at: the one it
/// recorded, else the one the nearest review it follows recorded, else the
/// base of the first review of that chain, which is where that one's guidance
/// was read. `None` when none of them says.
fn reviewed_revision(
    store: &mut HostStore<'_>,
    project: &str,
    id: &str,
) -> Result<Option<String>, ExtensionError> {
    let reviews = PlanItems::new(store).reviews(project, false)?;
    let find = |id: &str| reviews.iter().find(|review| review.id == id);
    let mut review = find(id).ok_or_else(|| Error::ReviewNotFound { id: id.to_string() })?;
    // A followed review that is gone, or was seen already, ends the chain.
    let mut seen = BTreeSet::from([review.id.as_str()]);
    loop {
        if let Some(guidance) = &review.guidance {
            return Ok(Some(guidance.revision.clone()));
        }
        match review.follows.as_deref().and_then(find) {
            Some(followed) if seen.insert(&followed.id) => review = followed,
            _ => break,
        }
    }
    Ok(match &review.target {
        ReviewTarget::Change { base, .. } => base.clone(),
        ReviewTarget::Item(_) => None,
    })
}

/// The documents a selection is made from.
struct Documents {
    documents: Vec<GuidanceDocument>,
    warnings: Vec<Warning>,
    /// Whether they are the fallback.
    fallback: bool,
}

/// The documents of `tree` at `location`, all of them valid; `None` when no
/// file is there.
fn located(
    source: &impl SourceRepo,
    tree: &Tree,
    location: &Pattern,
) -> Result<Option<Documents>, Error> {
    let mut documents = Vec::new();
    let mut warnings = Vec::new();
    let mut problems = Vec::new();
    let mut found = false;
    for path in tree.files().filter(|path| location.matches(path)) {
        found = true;
        let Some(bytes) = tree.resolve(source, path)? else {
            problems.push(Problem::new(
                path,
                "is a symlink that leads to no file in the repository",
            ));
            continue;
        };
        match decode(path, bytes)
            .map_err(|problem| vec![problem])
            .and_then(|text| parse(path, &text))
        {
            Ok(parsed) => {
                documents.push(parsed.document);
                warnings.extend(parsed.warnings);
            }
            Err(found) => problems.extend(found),
        }
    }
    problems.extend(duplicate_anchors(&documents));
    if !problems.is_empty() {
        problems.sort_by(|a, b| a.path.cmp(&b.path));
        return Err(Error::InvalidDocuments(problems));
    }
    warnings.extend(directory_scopes(&documents, tree));
    Ok(found.then_some(Documents {
        documents,
        warnings,
        fallback: false,
    }))
}

/// The one document of a repository with none at its guidance location.
fn fallen_back(source: &impl SourceRepo, tree: &Tree) -> Result<Documents, Error> {
    let mut documents = Vec::new();
    for path in FALLBACKS {
        if let Some(bytes) = tree.resolve(source, path)? {
            let text =
                decode(path, bytes).map_err(|problem| Error::InvalidDocuments(vec![problem]))?;
            documents.push(fallback(path, text));
            break;
        }
    }
    Ok(Documents {
        documents,
        warnings: Vec::new(),
        fallback: true,
    })
}

/// Refuses a `project` the plan repo does not have. An operation asks this
/// first: the source repository falls back to the checkout the command runs
/// in, which would answer for any name.
fn known_project(store: &HostStore<'_>, project: &str) -> Result<(), ExtensionError> {
    if store.exists(&project_md_path(project)) {
        return Ok(());
    }
    let unknown = rdm_core::error::Error::ProjectNotFound(project.to_string());
    Err(KIT.core(unknown))
}

/// Where the guidance documents of `project` are: the pattern as configured,
/// and compiled.
fn guidance_location(store: &HostStore<'_>, project: &str) -> Result<(String, Pattern), Error> {
    let location = resolve_guidance_documents(
        Some(project),
        &repo_config(store),
        &global_config(),
        |key| std::env::var(key).ok(),
    )?
    .value;
    let pattern = Pattern::new(&location).map_err(|err| Error::InvalidLocation {
        pattern: err.pattern,
        reason: err.reason,
    })?;
    Ok((location, pattern))
}

/// The files of the source repository of `project` at the revision `at`, or
/// without one at the head of the project's default branch.
fn tree_at(
    store: &HostStore<'_>,
    project: &str,
    at: Option<(String, RevisionRole)>,
) -> Result<Tree, ExtensionError> {
    let source = source(store.host_ref())?;
    let (rev, role) = match at {
        Some(at) => at,
        None => {
            let configured = default_branch(KIT, store, project)?;
            (
                source_default_branch(store, project, Some(&configured)),
                RevisionRole::DefaultBranch,
            )
        }
    };
    let revision = resolve_revision(&source, &rev, role)?;
    match source.list_at(&revision, "").map_err(Error::from)? {
        SourceListing::Files(files) => Ok(Tree::new(revision, files)),
        SourceListing::RevMissing => Err(missing(&source, &rev, role).into()),
        // The root is always a directory; an empty commit may be reported as
        // having none.
        SourceListing::PathMissing | SourceListing::NotADirectory => {
            Ok(Tree::new(revision, Vec::new()))
        }
    }
}

/// The documents of `tree` at `location`, or the one that stands in for them.
fn documents_of(
    source: &impl SourceRepo,
    tree: &Tree,
    location: &Pattern,
) -> Result<Documents, Error> {
    match located(source, tree, location)? {
        Some(located) => Ok(located),
        None => fallen_back(source, tree),
    }
}

/// The documents `input` selects, with their text under `with_body`, and
/// what to warn about.
fn selection(
    store: &mut HostStore<'_>,
    input: SelectionInput,
    with_body: bool,
) -> Result<(SelectionJson, Vec<Warning>), ExtensionError> {
    let project = input.project;
    known_project(store, &project)?;
    let stage = KIT.parse::<Stage>(input.stage)?;
    let reviewers = input
        .reviewers
        .map(|reviewers| {
            reviewers
                .into_iter()
                .filter_map(|reviewer| KIT.parse::<Reviewer>(Some(reviewer)).transpose())
                .collect::<Result<Vec<_>, _>>()
        })
        .transpose()?;
    let range = match (input.base, input.head) {
        (Some(base), Some(head)) => Some((base, head)),
        (None, None) => None,
        (Some(_), None) => return Err(KIT.invalid_input("`base` needs `head`")),
        (None, Some(_)) => return Err(KIT.invalid_input("`head` needs `base`")),
    };
    let at = match (input.at, input.at_review) {
        (Some(_), Some(_)) => {
            return Err(KIT.invalid_input("`at` and `at_review` are not used together"));
        }
        (Some(at), None) => Some((at, RevisionRole::At)),
        (None, Some(id)) => {
            reviewed_revision(store, &project, &id)?.map(|rev| (rev, RevisionRole::AtReview))
        }
        (None, None) => None,
    };
    let mut paths: Option<BTreeSet<String>> = input
        .paths
        .map(|paths| paths.iter().map(|path| queried_path(path)).collect())
        .transpose()
        .map_err(Error::from)?;

    let (location, pattern) = guidance_location(store, &project)?;
    let range = range
        .map(|(base, head)| {
            let source = source(store.host_ref())?;
            Ok::<_, Error>((
                resolve_revision(&source, &base, RevisionRole::Base)?,
                resolve_revision(&source, &head, RevisionRole::Head)?,
            ))
        })
        .transpose()?;
    let base = range.as_ref().map(|(base, _)| base.clone());
    let at = at.or(base.map(|base| (base, RevisionRole::Base)));
    let tree = tree_at(store, &project, at)?;
    if let Some((base, head)) = range {
        let changed = changed_paths(store.host_ref(), &base, &head)?;
        paths.get_or_insert_default().extend(changed);
    }
    if let Some(on) = &input.on {
        let body = item_body(store, &project, on)?;
        let cited = cited_paths(store.host_ref().kinds(), &body, &tree);
        paths.get_or_insert_default().extend(cited);
    }

    let source = source(store.host_ref())?;
    let Documents {
        documents,
        warnings,
        fallback,
    } = documents_of(&source, &tree, &pattern)?;
    let filter = Filter {
        stage,
        reviewers,
        paths,
    };
    let documents = select(documents, &filter, &tree)
        .into_iter()
        .map(|document| DocumentJson::new(document, with_body))
        .collect();
    Ok((
        SelectionJson {
            revision: tree.revision().to_string(),
            location,
            fallback,
            documents,
        },
        warnings,
    ))
}

/// The units `input` asks for, and what to warn about.
fn units(
    store: &HostStore<'_>,
    input: UnitsInput,
) -> Result<(SweepJson, Vec<Warning>), ExtensionError> {
    let project = input.project;
    known_project(store, &project)?;
    let (location, pattern) = guidance_location(store, &project)?;
    let tree = tree_at(store, &project, input.at.map(|at| (at, RevisionRole::At)))?;
    let source = source(store.host_ref())?;
    let Documents {
        documents,
        warnings,
        fallback,
    } = documents_of(&source, &tree, &pattern)?;
    let query = Query {
        rules: input.rules.unwrap_or_default(),
        depth: input.depth.unwrap_or(DEFAULT_DEPTH),
        days: input.days.unwrap_or(DEFAULT_DAYS),
        top: input.top,
        max_lines: input.max_lines,
        spread: input.spread.unwrap_or(false),
    };
    let Sweep {
        units,
        total,
        left_out,
    } = plan(&documents, &tree, &source, &query)?;
    let sweep = SweepJson {
        revision: tree.revision().to_string(),
        location,
        fallback,
        days: query.days,
        depth: query.depth,
        max_lines: query.max_lines,
        spread: query.spread,
        total,
        units,
        left_out,
    };
    Ok((sweep, warnings))
}

/// The paths that differ between the commits `base` and `head`.
fn changed_paths(host: &dyn Host, base: &str, head: &str) -> Result<Vec<String>, Error> {
    let location = match host.repo_location(RepoRole::Source) {
        Some(Ok(location)) => location.path,
        Some(Err(reason)) => return Err(Error::NoSourceRepo { reason }),
        None => {
            return Err(Error::NoSourceRepo {
                reason: "where the source repository is was not recorded".to_string(),
            });
        }
    };
    if !host.repo_attached(RepoRole::Source, RepoFacet::Worktrees) {
        return Err(Error::RangeUnavailable);
    }
    Ok(HostWorktreeRepo::new(host, RepoRole::Source).changed_paths(
        Path::new(&location),
        base,
        head,
    )?)
}

impl Extension for GuidanceExtension {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        let mut manifest = KIT.manifest(env!("CARGO_PKG_VERSION"), operations())?;
        // Asking what the commits before a source revision changed is new in
        // 0.1.16.
        manifest.api = VersionReq::parse("^0.1.16")
            .map_err(|err| KIT.internal("manifest", err.to_string()))?;
        Ok(manifest)
    }

    fn call(&mut self, op: &str, raw: Value, host: &mut dyn Host) -> Result<Value, ExtensionError> {
        let mut store = HostStore::new(host);
        let (output, warnings) = match op {
            "guidance.list" | "guidance.show" => {
                let with_body = op == "guidance.show";
                let (selection, warnings) = selection(&mut store, KIT.input(raw)?, with_body)?;
                (KIT.output(selection)?, warnings)
            }
            "guidance.units" => {
                let (sweep, warnings) = units(&store, KIT.input(raw)?)?;
                (KIT.output(sweep)?, warnings)
            }
            other => return Err(KIT.unknown_operation(other)),
        };
        for warning in warnings {
            store.host().warn(warning);
        }
        Ok(output)
    }

    fn view(&mut self, request: &ViewRequest<'_>) -> Result<View, ExtensionError> {
        let built = match request.op {
            "guidance.list" => display::list(request.output),
            "guidance.show" => display::show(request.output),
            "guidance.units" => display::units(request.output),
            other => return Err(KIT.unknown_operation(other)),
        };
        built.map_err(|err| {
            KIT.internal(
                "unreadable-output",
                format!(
                    "`{}` returned output its view cannot read: {err}",
                    request.op
                ),
            )
        })
    }
}
