//! [`GuidanceExtension`]: selecting a project's guidance documents as host
//! operations.

use std::collections::BTreeSet;
use std::path::Path;

use rdm_core::config::resolve_guidance_documents;
use rdm_core::item_ref::ItemRef;
use rdm_core::model::ReviewTarget;
use rdm_core::paths::project_md_path;
use rdm_extkit::items::{Calls, PlanItems};
use rdm_extkit::schema::{
    array_of, described, enum_of, object, object_with, project, slug, string, strings,
};
use rdm_extkit::status::{default_branch, global_config, repo_config, source_default_branch};
use rdm_host::semver::VersionReq;
use rdm_host::{
    AdapterHints, CommandHint, Extension, ExtensionError, FlagHint, Host, HostChangeSource,
    HostStore, HostWorktreeRepo, Manifest, OperationSpec, RepoFacet, RepoRole, View, ViewRequest,
    Warning,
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
use crate::json::{DocumentJson, SelectionJson};
use crate::scope::Pattern;
use crate::select::{Filter, directory_scopes, select};
use crate::tree::Tree;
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

/// What both commands select on.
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

/// `summary` as the operation `name`, `about` its command's longer help.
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
                    "path", "title", "kind", "stages", "scope", "reviewers", "anchors",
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
            .command(
                CommandHint::default()
                    .about(about)
                    .group_about(GUIDANCE_ABOUT)
                    .warnings_on_stderr(),
            ),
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

/// The project's source repository, or why there is none to read.
fn source(host: &dyn Host) -> Result<HostChangeSource<'_>, Error> {
    if host.repo_attached(RepoRole::Source, RepoFacet::Changes) {
        return Ok(HostChangeSource::new(host, RepoRole::Source));
    }
    Err(Error::NoSourceRepo {
        reason: match host.repo_location(RepoRole::Source) {
            Some(Err(reason)) => reason,
            Some(Ok(location)) => format!("{} is not a git checkout", location.path),
            None => "no source repository is attached to this call".to_string(),
        },
    })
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
        location: source
            .location()
            .unwrap_or_else(|| "the source repository".to_string()),
    }
}

/// A `--path` value as a path of the repository.
fn queried_path(raw: &str) -> Result<String, Error> {
    let refused = |reason: &str| Error::InvalidPath {
        path: raw.to_string(),
        reason: reason.to_string(),
    };
    let path = raw.strip_prefix("./").unwrap_or(raw);
    if path.is_empty() {
        return Err(refused("names no path"));
    }
    if path.starts_with('/') {
        return Err(refused("is absolute"));
    }
    let named = path.strip_suffix('/').unwrap_or(path);
    if named
        .split('/')
        .any(|segment| matches!(segment, "" | "." | ".."))
    {
        return Err(refused("has an empty, `.` or `..` segment"));
    }
    Ok(path.to_string())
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

/// The documents `input` selects, with their text under `with_body`, and
/// what to warn about.
fn selection(
    store: &mut HostStore<'_>,
    input: SelectionInput,
    with_body: bool,
) -> Result<(SelectionJson, Vec<Warning>), ExtensionError> {
    let project = input.project;
    // Checked first: the source repository falls back to the checkout the
    // command runs in, which would answer for any name.
    if !store.exists(&project_md_path(&project)) {
        return Err(KIT.core(rdm_core::error::Error::ProjectNotFound(project)));
    }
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
        .transpose()?;

    let location = resolve_guidance_documents(
        Some(&project),
        &repo_config(store),
        &global_config(),
        |key| std::env::var(key).ok(),
    )
    .map_err(Error::from)?
    .value;
    let pattern = Pattern::new(&location).map_err(|err| Error::InvalidLocation {
        pattern: err.pattern,
        reason: err.reason,
    })?;

    let (tree, changed) = {
        let source = source(store.host_ref())?;
        let range = range
            .map(|(base, head)| {
                Ok::<_, Error>((
                    resolve_revision(&source, &base, RevisionRole::Base)?,
                    resolve_revision(&source, &head, RevisionRole::Head)?,
                ))
            })
            .transpose()?;
        let (rev, role) = match (at, &range) {
            (Some(at), _) => at,
            (None, Some((base, _))) => (base.clone(), RevisionRole::Base),
            (None, None) => {
                let configured = default_branch(KIT, store, &project)?;
                (
                    source_default_branch(store, &project, Some(&configured)),
                    RevisionRole::DefaultBranch,
                )
            }
        };
        let revision = resolve_revision(&source, &rev, role)?;
        let tree = match source.list_at(&revision, "").map_err(Error::from)? {
            SourceListing::Files(files) => Tree::new(revision, files),
            SourceListing::RevMissing => return Err(missing(&source, &rev, role).into()),
            // The root is always a directory; an empty commit may be
            // reported as having none.
            SourceListing::PathMissing | SourceListing::NotADirectory => {
                Tree::new(revision, Vec::new())
            }
        };
        let changed = range
            .map(|(base, head)| changed_paths(store.host_ref(), &base, &head))
            .transpose()?;
        (tree, changed)
    };
    if let Some(changed) = changed {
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
    } = match located(&source, &tree, &pattern)? {
        Some(located) => located,
        None => fallen_back(&source, &tree)?,
    };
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
        // Listing a source revision's files is new in 0.1.9.
        manifest.api =
            VersionReq::parse("^0.1.9").map_err(|err| KIT.internal("manifest", err.to_string()))?;
        Ok(manifest)
    }

    fn call(&mut self, op: &str, raw: Value, host: &mut dyn Host) -> Result<Value, ExtensionError> {
        let with_body = match op {
            "guidance.list" => false,
            "guidance.show" => true,
            other => return Err(KIT.unknown_operation(other)),
        };
        let input: SelectionInput = KIT.input(raw)?;
        let mut store = HostStore::new(host);
        let (selection, warnings) = selection(&mut store, input, with_body)?;
        for warning in warnings {
            store.host().warn(warning);
        }
        KIT.output(selection)
    }

    fn view(&mut self, request: &ViewRequest<'_>) -> Result<View, ExtensionError> {
        let built = match request.op {
            "guidance.list" => display::list(request.output),
            "guidance.show" => display::show(request.output),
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
