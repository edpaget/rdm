//! [`CitationsExtension`]: the citation lookups and the tour of a change as
//! host operations.

use std::collections::HashMap;

use rdm_core::config::resolve_citations_documents;
use rdm_core::paths::project_md_path;
use rdm_extkit::glob::Pattern;
use rdm_extkit::schema::{
    array_of, described, enum_of, integer, object, object_with, project, string, strings,
};
use rdm_extkit::source::{attached, resolve};
use rdm_extkit::status::{global_config, repo_config};
use rdm_extkit::text::visible;
use rdm_host::http::{RouteRequest, request_schema, response_schema};
use rdm_host::semver::VersionReq;
use rdm_host::{
    AdapterHints, CommandHint, EdgeQuery, Extension, ExtensionError, Host, HostStore, Manifest,
    NoSpell, OperationSpec, RenderFormat, RenderRequest, View, ViewRequest,
};
use rdm_kernel::edge::EdgeFilter;
use rdm_kernel::kind::SRC;
use rdm_kernel::link::{CodeFragment, Link};
use rdm_kernel::source::ChangeSource;
use rdm_kernel::store::Store;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::error::{Error, Result};
use crate::json::{Broken, TargetJson};
use crate::language::Languages;
use crate::lookup::{self, Target};
use crate::range::{self, Asked, Range};
use crate::scan::Scan;
use crate::tour_json::{LinkedFromJson, TourJson};
use crate::{KIT, display, page, present, tour, tour_display};

/// The built-in `citations` extension, over the languages it reads.
#[derive(Debug)]
pub struct CitationsExtension {
    languages: Languages,
}

impl CitationsExtension {
    /// The extension's name.
    pub const NAME: &'static str = "citations";

    /// The extension, reading the languages rdm ships.
    #[must_use]
    pub fn new() -> CitationsExtension {
        CitationsExtension::with_languages(Languages::shipped())
    }

    /// The extension, reading `languages`.
    #[must_use]
    pub fn with_languages(languages: Languages) -> CitationsExtension {
        CitationsExtension { languages }
    }
}

impl Default for CitationsExtension {
    fn default() -> CitationsExtension {
        CitationsExtension::new()
    }
}

/// `rdm citation`'s help line.
const CITATION_ABOUT: &str = "Find which code comments cite which sections of the documents";

/// What every command's help says of the revision it reads.
const COMMITTED: &str = "Reads the project's source repository at one committed revision, its \
     HEAD unless `--at` names another: inside a worktree of the project, that is the worktree's \
     own commit. Uncommitted changes are not seen.";

/// The output's schema for a citation.
fn citation_schema() -> Value {
    object_with(&[
        "path", "line", "document", "heading", "title", "text", "covers", "broken",
    ])
}

/// The output's schema for a group of files not analysed.
fn skipped_schema() -> Value {
    json!({
        "type": "object",
        "required": ["reason", "extension", "count"],
        "properties": {
            "reason": enum_of(&[
                "no-language", "not-text", "name-not-text", "too-large", "too-complex",
                "too-many-citations",
            ]),
            "extension": { "type": ["string", "null"] },
            "count": integer(1),
            "paths": strings()
        }
    })
}

/// Operation `name` with `own`, its input beside the project and the
/// revision, given as the command's positional; `output` is what it returns
/// beside the revision and the glob.
fn operation(
    name: &str,
    summary: &str,
    about: &str,
    own: Option<(&str, &str)>,
    output: Value,
) -> OperationSpec {
    let mut input = json!({
        "project": described(project(), "Project whose source repository holds the code"),
        "at": described(
            string(),
            "The source revision to read; the source repository's HEAD when absent"
        ),
    });
    let mut required = vec!["project"];
    let mut positional = Vec::new();
    if let Some((property, help)) = own {
        input[property] = described(string(), help);
        required.push(property);
        positional.push(property);
    }
    let mut properties = output;
    properties["revision"] = string();
    properties["documents"] = string();
    let returned: Vec<&str> = properties
        .as_object()
        .into_iter()
        .flat_map(|properties| properties.keys().map(String::as_str))
        .collect();
    let output = json!({ "type": "object", "required": returned, "properties": properties });
    OperationSpec {
        name: name.to_string(),
        summary: summary.to_string(),
        input: object(&required, input),
        output,
        mutates: false,
        hints: AdapterHints::default()
            .project("project")
            .positional(&positional)
            .command(
                CommandHint::default()
                    .about(format!("{about} {COMMITTED}"))
                    .group_about(CITATION_ABOUT)
                    .warnings_on_stderr(),
            ),
        renders: vec![RenderFormat::Table],
        view: true,
    }
}

fn operations() -> Vec<OperationSpec> {
    let partly_parsed = || array_of(object_with(&["path", "line"]));
    vec![
        operation(
            "citation.to",
            "List the code comments citing a document or one of its sections",
            "A citation is `<path>.md#<heading>` in a code comment. Each is listed with its file \
             and line, the function or type its comment covers, and the comment's text.",
            Some((
                "target",
                "The document, `<path>[#<heading>]` from the source repository's root, among \
                 those `citations.documents` matches",
            )),
            json!({
                "target": object_with(&["document", "heading", "title", "broken"]),
                "citations": array_of(citation_schema()),
                "not_analysed": array_of(skipped_schema()),
                "partly_parsed": partly_parsed()
            }),
        ),
        operation(
            "citation.from",
            "List the document sections a source file cites",
            "Lists the citations in the file's comments, or says why the file was not analysed.",
            Some(("path", "The source file, from the source repository's root")),
            json!({
                "path": string(),
                "not_analysed": {
                    "enum": [
                        "no-language", "not-text", "name-not-text", "too-large", "too-complex",
                        "too-many-citations", "markdown", null
                    ]
                },
                "citations": array_of(citation_schema()),
                "partly_parsed": partly_parsed()
            }),
        ),
        operation(
            "citation.list",
            "List every citation, the broken ones, and the sections nothing cites",
            "Also lists the files that were not analysed. It exits zero whatever it finds: a \
             broken citation is one whose document or heading does not exist.",
            None,
            json!({
                "citations": array_of(citation_schema()),
                "uncited": array_of(object_with(&["document", "heading", "title", "lines"])),
                "not_analysed": array_of(skipped_schema()),
                "partly_parsed": partly_parsed()
            }),
        ),
        tour_operation(),
        OperationSpec {
            name: page::OPERATION.to_string(),
            summary: "Answer the page of a tour".to_string(),
            input: request_schema(),
            output: response_schema(),
            mutates: false,
            hints: AdapterHints::default(),
            renders: Vec::new(),
            view: false,
        },
    ]
}

/// `tour.show`: `rdm tour`.
fn tour_operation() -> OperationSpec {
    OperationSpec {
        name: "tour.show".to_string(),
        summary: "Show a change in the order of the documents its code cites".to_string(),
        input: object(
            &["project"],
            json!({
                "project": described(project(), "Project whose source repository was changed"),
                "base": described(
                    string(),
                    "The source revision the change starts from; where the head left the \
                     source's default branch when absent"
                ),
                "head": described(
                    string(),
                    "The source revision it ends at; the source repository's HEAD when absent"
                ),
                "on": described(
                    string(),
                    "The phase/<roadmap>/<stem> or task/<slug> whose change to show, as `rdm \
                     review source` finds it"
                ),
            }),
        ),
        output: object_with(&[
            "base",
            "head",
            "note",
            "documents",
            "links_note",
            "stops",
            "not_explained",
            "omitted",
        ]),
        mutates: false,
        hints: AdapterHints::default()
            .project("project")
            .conflict("on", "base")
            .conflict("on", "head")
            .command(
                CommandHint::default()
                    .path(&["tour"])
                    .about(
                        "Shows each cited section with the changed code whose comments cite it, \
                         and at the end every changed line no citation explains. Reads two \
                         committed revisions of the project's source repository, never \
                         uncommitted changes. It exits zero whatever it finds.",
                    )
                    .warnings_on_stderr(),
            ),
        renders: vec![RenderFormat::Table],
        view: true,
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ToInput {
    project: String,
    target: String,
    at: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FromInput {
    project: String,
    path: String,
    at: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListInput {
    project: String,
    at: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TourInput {
    project: String,
    base: Option<String>,
    head: Option<String>,
    on: Option<String>,
}

/// The plan documents linking each section, by the document and the heading
/// they name; at any revision, as each names one of its own.
type Links = HashMap<(String, String), Vec<LinkedFromJson>>;

/// The links of `project`'s plan documents to sections of source documents.
fn links(host: &dyn Host, project: &str) -> std::result::Result<Links, String> {
    let query = EdgeQuery {
        filter: EdgeFilter::new().target_kind(SRC),
        ..EdgeQuery::default()
    };
    let edges = host.edges(project, &query).map_err(|err| err.to_string())?;
    let mut links = Links::new();
    for edge in edges {
        let link = edge.target.to_string();
        let part = edge.part();
        if let Link::Code {
            path,
            fragment: Some(CodeFragment::Heading(heading)),
            ..
        } = edge.target
        {
            let document = edge.source.label();
            let known = links.entry((path, heading)).or_default();
            // docs/specs/plan-data/tour-output.md#a-stop
            // `linked_from` has one entry for each document and part. A
            // document's links are together, but those outside its parts can be
            // before and after those of a part.
            let same = known
                .iter_mut()
                .rev()
                .take_while(|from| from.document == document)
                .find(|from| from.part == part);
            match same {
                Some(from) if from.links.contains(&link) => {}
                Some(from) => from.links.push(link),
                None => known.push(LinkedFromJson {
                    document,
                    part,
                    links: vec![link],
                }),
            }
        }
    }
    Ok(links)
}

/// The documents the code of `project` can cite.
fn documents(store: &HostStore<'_>, project: &str) -> Result<Pattern> {
    // Checked first: the source repository falls back to the checkout the
    // command runs in, which would answer for any name.
    if !store.exists(&project_md_path(project)) {
        return Err(rdm_core::error::Error::ProjectNotFound(project.to_string()).into());
    }
    let configured = resolve_citations_documents(
        Some(project),
        &repo_config(store),
        &global_config(),
        |key| std::env::var(key).ok(),
    )?;
    Pattern::new(&configured.value).map_err(|err| Error::InvalidLocation {
        pattern: err.pattern,
        reason: err.reason,
    })
}

/// What `target` lacks, for the reader of a list of citations of it.
fn missing(target: &TargetJson, revision: &str) -> Option<(&'static str, String)> {
    let TargetJson {
        document, heading, ..
    } = target;
    let document = visible(document);
    Some(match target.broken? {
        Broken::DocumentMissing => (
            "document-missing",
            format!("`{document}` is not a document of revision {revision}"),
        ),
        Broken::HeadingMissing => (
            "heading-missing",
            format!(
                "`{document}` has no heading `{}` at revision {revision}",
                visible(heading.as_deref().unwrap_or_default())
            ),
        ),
    })
}

/// What `op` returned, `output`, for a reader.
fn view_of(op: &str, output: &Value) -> std::result::Result<View, ExtensionError> {
    let built = match op {
        "citation.to" => display::to(output),
        "citation.from" => display::from(output),
        "citation.list" => display::list(output),
        "tour.show" => tour_display::show(output),
        other => return Err(KIT.unknown_operation(other)),
    };
    built.map_err(|err| {
        KIT.internal(
            "unreadable-output",
            format!("`{op}` returned output its view cannot read: {err}"),
        )
    })
}

impl CitationsExtension {
    /// The revision `at` of `source`, or its `HEAD`, for a lookup.
    fn scan<'a, S: ChangeSource>(
        &'a self,
        source: &'a S,
        documents: &'a Pattern,
        at: Option<&str>,
    ) -> Result<Scan<'a, S>> {
        let revision = resolve(source, at, "at")?;
        Scan::open(source, &self.languages, documents, revision, "at")
    }

    fn to(
        &self,
        input: &ToInput,
        host: &mut dyn Host,
    ) -> std::result::Result<Value, ExtensionError> {
        let documents = documents(&HostStore::new(host), &input.project)?;
        let target = Target::parse(&input.target, &documents)?;
        let source = attached(host).map_err(|reason| Error::NoSourceRepo { reason })?;
        let scan = self.scan(&source, &documents, input.at.as_deref())?;
        let found = lookup::to(&scan, &documents, target)?;
        if let Some((code, message)) = missing(&found.target, &found.revision) {
            host.warn(KIT.warning(code, message));
        }
        KIT.output(found)
    }

    fn from(
        &self,
        input: &FromInput,
        host: &mut dyn Host,
    ) -> std::result::Result<Value, ExtensionError> {
        let documents = documents(&HostStore::new(host), &input.project)?;
        let source = attached(host).map_err(|reason| Error::NoSourceRepo { reason })?;
        let scan = self.scan(&source, &documents, input.at.as_deref())?;
        KIT.output(lookup::from(&scan, &documents, &input.path)?)
    }

    fn list(
        &self,
        input: &ListInput,
        host: &mut dyn Host,
    ) -> std::result::Result<Value, ExtensionError> {
        let documents = documents(&HostStore::new(host), &input.project)?;
        let source = attached(host).map_err(|reason| Error::NoSourceRepo { reason })?;
        let scan = self.scan(&source, &documents, input.at.as_deref())?;
        KIT.output(lookup::list(&scan, &documents)?)
    }

    /// The change `asked` names in `project`, with a warning for what the
    /// tour's bounds left out.
    fn tour(
        &self,
        project: &str,
        asked: &Asked,
        host: &mut dyn Host,
    ) -> std::result::Result<TourJson, ExtensionError> {
        let documents = documents(&HostStore::new(host), project)?;
        let Range { base, head, note } = range::resolve(host, project, asked)?;
        let mut tour = {
            let source = attached(host).map_err(|reason| Error::NoSourceRepo { reason })?;
            let open =
                |commit, input| Scan::open(&source, &self.languages, &documents, commit, input);
            let (base, head) = (open(base, "base")?, open(head, "head")?);
            tour::tour(&base, &head, documents.as_str(), note)?
        };
        match links(host, project) {
            Err(reason) => tour.links_note = Some(reason),
            Ok(mut links) => {
                for stop in &mut tour.stops {
                    let section = stop
                        .heading
                        .clone()
                        .map(|heading| (stop.document.clone(), heading));
                    let found = section.and_then(|section| links.remove(&section));
                    stop.linked_from = Some(found.unwrap_or_default());
                }
            }
        }
        for (code, said) in present::omitted(&tour.omitted) {
            host.warn(KIT.warning(code, said));
        }
        Ok(tour)
    }
}

impl Extension for CitationsExtension {
    fn manifest(&mut self) -> std::result::Result<Manifest, ExtensionError> {
        let mut manifest = KIT.manifest(env!("CARGO_PKG_VERSION"), operations())?;
        // A listing of a source revision names what each file holds since
        // 0.1.15.
        manifest.api = VersionReq::parse("^0.1.15")
            .map_err(|err| KIT.internal("manifest", err.to_string()))?;
        manifest.routes.push(page::route());
        Ok(manifest)
    }

    fn call(
        &mut self,
        op: &str,
        raw: Value,
        host: &mut dyn Host,
    ) -> std::result::Result<Value, ExtensionError> {
        match op {
            "citation.to" => self.to(&KIT.input(raw)?, host),
            "citation.from" => self.from(&KIT.input(raw)?, host),
            "citation.list" => self.list(&KIT.input(raw)?, host),
            "tour.show" => {
                let TourInput {
                    project,
                    base,
                    head,
                    on,
                } = KIT.input(raw)?;
                if on.is_some() && (base.is_some() || head.is_some()) {
                    return Err(KIT.invalid_input("on cannot be combined with base or head"));
                }
                KIT.output(self.tour(&project, &Asked { base, head, on }, host)?)
            }
            page::OPERATION => {
                let request: RouteRequest = KIT.input(raw)?;
                let (project, asked) = page::asked(&request)?;
                let tour = asked.as_ref().map(|asked| self.tour(&project, asked, host));
                KIT.output(page::answer(&request, &project, asked, tour)?)
            }
            other => Err(KIT.unknown_operation(other)),
        }
    }

    fn view(&mut self, request: &ViewRequest<'_>) -> std::result::Result<View, ExtensionError> {
        view_of(request.op, request.output)
    }

    // docs/specs/plan-data/citation-lookup.md#commands
    // `table` prints the text of the view, as `human` does. Other extensions leave
    // it to the adapter, which draws a view of one table; these are more than that,
    // and it would print its generic table, with the output's text as it is.
    fn render(
        &mut self,
        request: &RenderRequest<'_>,
    ) -> std::result::Result<String, ExtensionError> {
        Ok(view_of(request.op, request.output)?.text(&NoSpell))
    }
}
