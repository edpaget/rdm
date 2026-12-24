#![warn(missing_docs)]
//! rdm-ext-links: rdm's built-in `links` extension.
//!
//! It offers the link commands as host operations — `link.check`,
//! `link.list`, `link.resolve` (`rdm link …`), `link.backlinks` (`rdm
//! backlinks`) and `migrate.links` (`rdm migrate links`) — each generated
//! as that command from its hints, over the crate's own link resolution,
//! backlinks, link check ([`ops`]) and link migration ([`migrate`]). Each
//! returns what its command prints with `--format json`,
//! and describes it for a person through [`display::view`]: a finding or
//! backlink carries its document's label (`document`), which the view
//! prints. Documents are read and written through a
//! [`HostStore`]; a source-repository backlinks target reads the source the
//! caller attached through a [`HostChangeSource`], and asks the host's
//! `review.annotations` operation for the review comments anchored on it
//! (none when no extension offers it).
//!
//! `link.resolve-text` (every link of a set of texts, resolved in order,
//! with each document link's target and status) and `link.annotations`
//! (what annotates a code location, each with its permalink, or the
//! attached source location's note when no source is attached) are no
//! command: an adapter's pages read them.
//!
//! `link.resolve` describes a link to a review, or to one of its comments,
//! further than any other: it adds what is reviewed and where the comment
//! is, from the host's `review.show` operation (see [`review_link`]), and
//! nothing when no extension offers that.
//!
//! `link.check` returns its report whatever it finds, with `broken` saying
//! whether anything is; the command's nonzero exit on a broken link is the
//! adapter's, named by its `fails_when` hint. Its code-link verification reads
//! the invoking checkout (the workspace's `checkout` role) only when that
//! checkout is the project's configured source (the `source` role was
//! selected as it); otherwise it records why verification was skipped, as
//! the command does.
//!
//! The crate depends on `rdm-host`, `rdm-kernel`, `rdm-core` and the shared `rdm-extkit`,
//! and on no other extension crate. The `rdm` binary compiles it in behind
//! its default `ext-links` cargo feature.

use crate::json::MigrateLinksJson;
use crate::ops::BacklinkTarget;
use rdm_core::source_select::{ConfiguredSource, SourceEnvironment};
use rdm_extkit::Kit;
use rdm_extkit::schema::{
    array_of, boolean, described, object, object_with, project, slug, string,
};
use rdm_extkit::source::refuse_unreachable;
use rdm_host::semver::VersionReq;
use rdm_host::{
    AdapterHints, CommandHint, EdgeQuery, Extension, ExtensionError, Host, HostChangeSource,
    HostStore, Manifest, OperationSpec, RepoFacet, RepoRole, View, ViewRequest,
};
use serde::Deserialize;
use serde_json::{Value, json};

pub mod display;
pub mod error;
pub mod json;
pub mod migrate;
pub mod ops;
pub mod review_link;

pub use error::{Error, Result};

/// The built-in `links` extension.
#[derive(Debug, Default)]
pub struct LinksExtension;

impl LinksExtension {
    /// The extension's name.
    pub const NAME: &'static str = "links";

    /// The extension.
    #[must_use]
    pub fn new() -> LinksExtension {
        LinksExtension
    }
}

const KIT: Kit = Kit::new(LinksExtension::NAME);

/// `name`'s spec, a command described in the shared rendering vocabulary
/// ([`LinksExtension::view`]).
fn spec(
    name: &str,
    summary: &str,
    input: Value,
    output: Value,
    mutates: bool,
    hints: AdapterHints,
) -> OperationSpec {
    OperationSpec {
        name: name.to_string(),
        summary: summary.to_string(),
        input,
        output,
        mutates,
        view: hints.command.is_some(),
        hints,
        renders: Vec::new(),
    }
}

/// The hints of a link command: its `project` resolved as every command
/// resolves one, `positional` in order, and `command` placing it.
fn command(positional: &[&str], command: CommandHint) -> AdapterHints {
    AdapterHints::default()
        .positional(positional)
        .project("project")
        .command(command)
}

/// The document forms `--on` names.
const ON_FORMS: &str = "`roadmap/<slug>`, `phase/<roadmap-slug>/<stem-or-number>`, \
`task/<slug>`, or `plan/<slug>`";

fn operations() -> Vec<OperationSpec> {
    let mut check_output = object_with(&["dangling", "diagnostics", "broken"]);
    check_output["properties"] = json!({ "broken": boolean() });
    vec![
        spec(
            "link.check",
            "Validate every `rdm:` link in a project (or one document)",
            object(
                &["project"],
                json!({
                    "project": described(project(), "Project to check"),
                    "on": described(slug(), &format!(
                        "Scope the check to one document: {ON_FORMS}. A roadmap scope checks \
                         only the roadmap's own body, not its phases. Omit to check the whole \
                         project"
                    )),
                }),
            ),
            check_output,
            false,
            command(
                &[],
                CommandHint::default()
                    .fails_when("broken")
                    .group_about("Validate `rdm:` links and inspect how one resolves")
                    .about(
                        "Reports dangling item links (a target that doesn't exist) and parse \
                         diagnostics (a malformed `rdm:` destination). Inside a source-repo \
                         checkout, also verifies each code link's path exists at its pinned \
                         revision, reported as a distinct \"missing at rev\" finding, and that \
                         a markdown file has the heading a link names there; outside \
                         a checkout, path verification is skipped and the report says so. \
                         Exits nonzero when anything is broken — CI-friendly.",
                    ),
            ),
        ),
        spec(
            "link.list",
            "List one document's outgoing links, resolved",
            object(
                &["project", "on"],
                json!({
                    "project": described(project(), "Project the document belongs to"),
                    "on": described(
                        slug(),
                        &format!("The document to list outgoing links for: {ON_FORMS}")
                    ),
                }),
            ),
            array_of(object_with(&["uri"])),
            false,
            command(&[], CommandHint::default()),
        ),
        spec(
            "link.resolve",
            "Resolve a single `rdm:` URI given on the command line",
            object(
                &["project", "uri"],
                json!({
                    "project": described(project(), "Project to resolve item references against"),
                    "uri": described(slug(), "The `rdm:` URI to resolve"),
                }),
            ),
            object_with(&["kind"]),
            false,
            command(
                &["uri"],
                CommandHint::default().about(
                    "A URI resolved this way has no containing document, so a code link's \
                     revision resolves only as far as an explicit `@rev` on the URI itself — \
                     it cannot fall back to a phase or task's stamped commit the way a link \
                     found inside a real document body can (see `link list`). A non-existent \
                     item reference resolves successfully with `exists: false`, never as an \
                     error; only a malformed URI is an error.",
                ),
            ),
        ),
        spec(
            "link.backlinks",
            "List documents and review comments that reference a plan item, a review, a run, \
             a source-repo commit, or a source path",
            object(
                &["project", "reference"],
                json!({
                    "project": described(project(), "Project the referenced item belongs to"),
                    "reference": described(slug(),
                        "The referenced item: `roadmap/<slug>`, \
                         `phase/<roadmap-slug>/<stem-or-number>`, `task/<slug>`, `plan/<slug>`, \
                         `review/<id>`, or `run/<id>` — or a source-repo commit as \
                         `rdm:src@<sha>`, abbreviated or full, or a source path as \
                         `rdm:src/<path>[@<rev>][#L<a>[-L<b>]]`, or a heading of a markdown \
                         file as `rdm:src/<path>.md[@<rev>]#<heading>` (the `rdm:` prefix is \
                         optional). A path without `@<rev>` matches annotations at any revision"),
                }),
            ),
            array_of(json!({ "type": "object" })),
            false,
            command(
                &["reference"],
                CommandHint::default().path(&["backlinks"]).about(
                    "Source-side targets (a commit or a path) read the project's source \
                     checkout, so run them from inside it (or configure a local \
                     `source.repo`).",
                ),
            ),
        ),
        spec(
            "link.resolve-text",
            "Resolve every `rdm:` link in each of a set of texts, in order",
            object(
                &["project", "texts"],
                json!({
                    "project": described(project(), "Project to resolve references against"),
                    "texts": described(
                        array_of(object(
                            &["text"],
                            json!({
                                "text": described(string(), "Markdown to find links in"),
                                "commit": described(
                                    slug(),
                                    "The commit the text's document stamps: a code link's \
                                     default revision"
                                ),
                            }),
                        )),
                        "The texts, each answered by one entry of the output, in order"
                    ),
                }),
            ),
            array_of(object_with(&["links"])),
            false,
            rdm_extkit::hints(&[], None),
        ),
        spec(
            "link.annotations",
            "The documents and review comments annotating a code location, each with its \
             permalink, or why no source repository was read",
            object(
                &["project", "reference"],
                json!({
                    "project": described(project(), "Project the location belongs to"),
                    "reference": described(slug(),
                        "The code location: `rdm:src@<sha>`, \
                         `rdm:src/<path>[@<rev>][#L<a>[-L<b>]]` or \
                         `rdm:src/<path>.md[@<rev>]#<heading>` (the `rdm:` prefix is optional)"),
                }),
            ),
            object_with(&["target"]),
            false,
            rdm_extkit::hints(&[], None),
        ),
        spec(
            "migrate.links",
            "Respell every bare reference in the plan repo as an `rdm:` link",
            object(
                &[],
                json!({
                    "dry_run": described(
                        boolean(),
                        "Report the documents that would change, staging nothing"
                    ),
                }),
            ),
            object_with(&["dry_run"]),
            true,
            AdapterHints::default().command(
                CommandHint::default()
                    .group_about("Migrate a whole plan repo's documents to the current file format")
                    .about(
                        "Rewrites roadmap `phases` and `dependencies` (archived roadmaps \
                         included), plan `implements` and `supersedes`, and review \
                         `implements`, across every project, in one changeset. Only those \
                         entries change: key order, quoting, comments, unknown keys and bodies \
                         are kept byte for byte. Entries no link can spell, and entries already \
                         written as links, are left as they are, so a second run stages \
                         nothing. A bare entry that is anchored (or in an anchored list) or is \
                         an alias is left as written and listed, to respell by hand, since \
                         respelling it would change its aliases too. Respelling a roadmap \
                         raises `min_rdm_version` in `rdm.toml` like any roadmap write.",
                    ),
            ),
        ),
    ]
}

/// `value`, an array of objects, with each object's `document` set to the
/// matching label of `labels`: how a person names the document a finding
/// or backlink is in, which its view prints.
fn labelled(mut value: Value, labels: impl IntoIterator<Item = String>) -> Value {
    if let Some(entries) = value.as_array_mut() {
        for (entry, label) in entries.iter_mut().zip(labels) {
            if let Some(entry) = entry.as_object_mut() {
                entry.insert("document".to_string(), Value::String(label));
            }
        }
    }
    value
}

/// `link.check`'s output: the report as JSON, each finding labelled with
/// its document, and `broken` — whether anything dangles, fails to parse or
/// is missing at its revision, a file or a heading. A commit link that does not resolve is
/// reported, never broken.
fn check_output(
    report: &crate::ops::LinkCheckReport,
    on: Option<&str>,
) -> std::result::Result<Value, ExtensionError> {
    let label = |doc: &crate::ops::ReferringDoc| doc.label();
    let mut output = KIT.output(json::link_check_report_to_json(report, on))?;
    for (key, labels) in [
        (
            "dangling",
            report
                .dangling
                .iter()
                .map(|d| label(&d.document))
                .collect::<Vec<_>>(),
        ),
        (
            "diagnostics",
            report
                .diagnostics
                .iter()
                .map(|d| label(&d.document))
                .collect(),
        ),
        (
            "missing_at_rev",
            report
                .missing_at_rev
                .iter()
                .map(|m| label(&m.document))
                .collect(),
        ),
        (
            "missing_headings",
            report
                .missing_headings
                .iter()
                .map(|m| label(&m.document))
                .collect(),
        ),
        (
            "unresolved_commits",
            report
                .unresolved_commits
                .iter()
                .map(|c| label(&c.document))
                .collect(),
        ),
    ] {
        output[key] = labelled(output[key].take(), labels);
    }
    output["broken"] = Value::Bool(
        !report.dangling.is_empty()
            || !report.diagnostics.is_empty()
            || !report.missing_at_rev.is_empty()
            || !report.missing_headings.is_empty(),
    );
    Ok(output)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CheckInput {
    project: String,
    on: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListInput {
    project: String,
    on: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ResolveInput {
    project: String,
    uri: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BacklinksInput {
    project: String,
    reference: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ResolveTextInput {
    project: String,
    texts: Vec<TextInput>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TextInput {
    text: String,
    commit: Option<String>,
}

/// One link of a text, resolved: what `link.resolve` reports of it (its
/// `kind`, `path`, `rev`, `exists`, …) as `resolved`, beside its place in
/// the text and, for a document link, the document it names (`target`,
/// `<kind>/<id>` as written), its path (`item_path`) and, when it exists
/// and its kind records one, its status.
fn resolved_link(
    kinds: &rdm_kernel::kind::KindRegistry,
    store: &HostStore<'_>,
    project: &str,
    commit: Option<&str>,
    link: &rdm_kernel::link::Link,
) -> Result<Value> {
    let resolved = crate::ops::resolve_link(kinds, store, project, commit, link)?;
    let item_path = crate::ops::item_path_for(kinds, store, project, link)
        .ok()
        .flatten();
    let mut entry = json!({
        "uri": link.to_string(),
        "resolved": json::resolved_to_json(&resolved, item_path.as_deref()),
    });
    if let crate::ops::Resolved::Item { target, exists } = &resolved {
        entry["target"] = json!(target.label());
        if let Some(path) = &item_path {
            entry["item_path"] = json!(path);
        }
        if *exists && let Some(status) = crate::ops::document_status(kinds, store, project, target)
        {
            entry["status"] = json!(status);
        }
    }
    Ok(entry)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MigrateInput {
    #[serde(default)]
    dry_run: bool,
}

/// The operation that reports one review, its comments' anchors resolved.
const REVIEW_SHOW: &str = "review.show";

/// The review `review_id`, as the [`REVIEW_SHOW`] operation reports it
/// through the host; `None` with no such operation registered — a build
/// without reviews. Any other failure of the call passes on unchanged.
fn review_show(
    store: &mut HostStore<'_>,
    project: &str,
    review_id: &str,
) -> std::result::Result<Option<Value>, ExtensionError> {
    match store.host().call(
        REVIEW_SHOW,
        json!({ "project": project, "review_id": review_id }),
    ) {
        Ok(output) => Ok(Some(output)),
        Err(rdm_host::Error::UnknownOperation { .. }) => Ok(None),
        Err(err) => Err(ExtensionError::from(err)),
    }
}

/// The operation that answers which document parts (review comments) are
/// anchored on a code location.
const ANNOTATIONS: &str = "review.annotations";

/// The parts anchored on the code location `query` names, as the
/// [`ANNOTATIONS`] operation reports them through the host. With no such
/// operation registered — a build without reviews — there are none. Any
/// other failure of the call passes on unchanged.
///
/// Each part's `document` label is read back with the host's kinds, so this
/// crate never names the kind that owns the parts.
fn part_annotations(
    kinds: &rdm_kernel::kind::KindRegistry,
    store: &mut HostStore<'_>,
    project: &str,
    query: &rdm_core::kind_links::AnnotationQuery,
) -> std::result::Result<Vec<rdm_core::kind_links::PartAnnotation>, ExtensionError> {
    let output = match store
        .host()
        .call(ANNOTATIONS, json!({ "project": project, "query": query }))
    {
        Ok(output) => output,
        Err(rdm_host::Error::UnknownOperation { .. }) => return Ok(Vec::new()),
        Err(err) => return Err(ExtensionError::from(err)),
    };
    let malformed = || KIT.internal("annotations", format!("{ANNOTATIONS} returned {output}"));
    let Some(parts) = output["parts"].as_array() else {
        return Err(malformed());
    };
    parts
        .iter()
        .map(|part| {
            let document = part["document"].as_str().ok_or_else(malformed)?;
            let Ok(rdm_kernel::link::Link::Doc(document)) =
                rdm_kernel::link::parse_in(kinds, &format!("rdm:{document}"))
            else {
                return Err(malformed());
            };
            let number = part["part"]
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .ok_or_else(malformed)?;
            let target = serde_json::from_value(part["target"].clone()).map_err(|_| malformed())?;
            Ok(rdm_core::kind_links::PartAnnotation {
                document,
                part: number,
                target,
            })
        })
        .collect()
}

/// Every edge of `project`, which must exist, as the host reads them: what
/// backlinks and annotations are answered from.
fn project_edges(
    store: &HostStore<'_>,
    project: &str,
) -> std::result::Result<rdm_kernel::edge::EdgeTable, ExtensionError> {
    crate::ops::ensure_project(store, project).map_err(Error::into_extension_error)?;
    let edges = store.host_ref().edges(project, &EdgeQuery::default());
    edges
        .map(rdm_kernel::edge::EdgeTable::from_edges)
        .map_err(|err| match err {
            rdm_host::Error::Kernel(err) => Error::from(err).into_extension_error(),
            err => ExtensionError::from(err),
        })
}

/// Refuses the source revision `target` names when the call answers somebody
/// else and nothing leads to it.
// docs/rest-api.md#policy
// The answer says whether the path is in the commit.
fn refuse_unreachable_target(
    host: &dyn Host,
    target: &BacklinkTarget,
) -> std::result::Result<(), ExtensionError> {
    let rev = match target {
        BacklinkTarget::Item(_) => None,
        BacklinkTarget::Commit { rev } => Some(rev),
        BacklinkTarget::Code { rev, .. } => rev.as_ref(),
    };
    match rev {
        Some(rev) => refuse_unreachable(host, rev, "reference").map_err(|err| KIT.revision(err)),
        None => Ok(()),
    }
}

impl Extension for LinksExtension {
    fn manifest(&mut self) -> std::result::Result<Manifest, ExtensionError> {
        let mut manifest = KIT.manifest(env!("CARGO_PKG_VERSION"), operations())?;
        // Asking whether anything leads to a source revision is new in 0.1.15.
        manifest.api = VersionReq::parse("^0.1.15")
            .map_err(|err| KIT.internal("manifest", err.to_string()))?;
        Ok(manifest)
    }

    fn call(
        &mut self,
        op: &str,
        raw: Value,
        host: &mut dyn Host,
    ) -> std::result::Result<Value, ExtensionError> {
        let mut store = HostStore::new(host);
        let core = |e| KIT.core(e);
        let links = Error::into_extension_error;
        // The link grammar and every link operation read the host's kind
        // registry; only the `on` input, and a `reference` that names a plan
        // item, are still parsed as a review target, which names its
        // accepted forms and errors.
        let kinds = store.host_ref().kinds().clone();
        let kinds = &kinds;
        match op {
            "link.check" => {
                let CheckInput { project, on } = KIT.input(raw)?;
                let target = on
                    .as_deref()
                    .map(|r| rdm_core::model::parse_review_target_ref(kinds, &store, &project, r))
                    .transpose()
                    .map_err(core)?;
                let mut report = match &target {
                    Some(t) => t
                        .document()
                        .map_err(Error::from)
                        .and_then(|item| {
                            crate::ops::check_document(kinds, &store, &project, &item.doc_ref())
                        })
                        .map_err(links)?,
                    None => crate::ops::check_project(kinds, &store, &project).map_err(links)?,
                };
                let source = rdm_core::io::load_project(&store, &project)
                    .ok()
                    .and_then(|doc| doc.frontmatter.source);
                // The invoking checkout, when the caller attached one, is the
                // configured source exactly when the source role was selected
                // as that same checkout.
                let host = store.host_ref();
                let in_checkout = host.repo_attached(RepoRole::Checkout, RepoFacet::Changes);
                let path = |role| {
                    host.repo_location(role)
                        .and_then(std::result::Result::ok)
                        .map(|l| l.path)
                };
                let checkout_matches_configured = in_checkout
                    && source.is_some()
                    && path(RepoRole::Checkout).is_some()
                    && path(RepoRole::Checkout) == path(RepoRole::Source);
                let env = SourceEnvironment {
                    in_checkout,
                    checkout_matches_configured,
                    // Never read under link check's `CwdOnly` selection.
                    checkout_is_plan_repo: false,
                    configured: source.as_ref().map(|src| ConfiguredSource {
                        locator: src.repo.as_str(),
                        is_local_dir: false,
                    }),
                };
                let checkout = HostChangeSource::new(host, RepoRole::Checkout);
                crate::ops::verify_links_in_environment(
                    &mut report,
                    &env,
                    in_checkout.then_some(&checkout as &dyn rdm_kernel::source::SourceRepo),
                    source.as_ref(),
                );
                let on_label = target.as_ref().map(rdm_core::model::ReviewTarget::label);
                check_output(&report, on_label.as_deref())
            }
            "link.list" => {
                let ListInput { project, on } = KIT.input(raw)?;
                let target = rdm_core::model::parse_review_target_ref(kinds, &store, &project, &on)
                    .map_err(core)?;
                let (_doc_ref, edges, containing_commit) = target
                    .document()
                    .map_err(Error::from)
                    .and_then(|item| {
                        crate::ops::document_links(kinds, &store, &project, &item.doc_ref())
                    })
                    .map_err(links)?;
                let mut out = Vec::with_capacity(edges.len());
                for edge in &edges {
                    let link = &edge.target;
                    let resolved = crate::ops::resolve_link(
                        kinds,
                        &store,
                        &project,
                        containing_commit.as_deref(),
                        link,
                    )
                    .map_err(links)?;
                    let item_path =
                        crate::ops::item_path_for(kinds, &store, &project, link).map_err(links)?;
                    out.push(json::outgoing_link_to_json(
                        &link.to_string(),
                        json::resolved_to_json(&resolved, item_path.as_deref()),
                    ));
                }
                KIT.output(out)
            }
            "link.resolve" => {
                let ResolveInput { project, uri } = KIT.input(raw)?;
                let link = rdm_kernel::link::parse_in(kinds, &uri).map_err(|e| {
                    KIT.invalid_input(format!("'{uri}' is not a valid rdm: link: {e}"))
                })?;
                let resolved = crate::ops::resolve_link(kinds, &store, &project, None, &link)
                    .map_err(links)?;
                let item_path =
                    crate::ops::item_path_for(kinds, &store, &project, &link).map_err(links)?;
                let resolved = json::resolved_to_json(&resolved, item_path.as_deref());
                if let Some((review, part)) =
                    review_link::named_review(kinds, &store, &project, &link).map_err(links)?
                    && let Some(show) = review_show(&mut store, &project, &review)?
                {
                    return KIT.output(review_link::describe(resolved, &show, part));
                }
                KIT.output(resolved)
            }
            "link.backlinks" => {
                let BacklinksInput { project, reference } = KIT.input(raw)?;
                let target = crate::ops::parse_backlink_target(kinds, &reference, |item| {
                    Ok(
                        rdm_core::model::parse_review_target_ref(kinds, &store, &project, item)?
                            .document()?
                            .doc_ref(),
                    )
                })
                .map_err(links)?;
                if matches!(target, BacklinkTarget::Item(_)) {
                    let table = project_edges(&store, &project)?;
                    let entries = crate::ops::backlinks(kinds, &store, &table, &project, &target)
                        .map_err(links)?;
                    let output = KIT.output(
                        entries
                            .iter()
                            .map(json::backlink_entry_to_json)
                            .collect::<Vec<_>>(),
                    )?;
                    return Ok(labelled(
                        output,
                        entries.iter().map(|entry| entry.document.label()),
                    ));
                }
                refuse_unreachable_target(store.host_ref(), &target)?;
                let query = crate::ops::annotation_query(
                    &HostChangeSource::new(store.host_ref(), RepoRole::Source),
                    &target,
                )
                .map_err(links)?;
                let parts = part_annotations(kinds, &mut store, &project, &query)?;
                let table = project_edges(&store, &project)?;
                let source = HostChangeSource::new(store.host_ref(), RepoRole::Source);
                let annotations = crate::ops::code_annotations(
                    kinds, &store, &table, &source, &project, &target, parts,
                )
                .map_err(links)?;
                let output = KIT.output(
                    annotations
                        .iter()
                        .map(json::code_annotation_to_json)
                        .collect::<Vec<_>>(),
                )?;
                Ok(labelled(
                    output,
                    annotations
                        .iter()
                        .map(|annotation| annotation.document.label()),
                ))
            }
            "link.resolve-text" => {
                let ResolveTextInput { project, texts } = KIT.input(raw)?;
                // A document link resolves the same wherever it is written,
                // so each is resolved once per call; a code link's revision
                // defaults to its text's commit, so it is resolved in place.
                let mut documents: std::collections::HashMap<String, Value> =
                    std::collections::HashMap::new();
                let mut out = Vec::with_capacity(texts.len());
                for TextInput { text, commit } in texts {
                    let (found, diagnostics) = rdm_kernel::link::extract_links_in(kinds, &text);
                    let mut resolved = Vec::with_capacity(found.len() + diagnostics.len());
                    for (range, link) in found {
                        let mut entry = if link.doc().is_some() {
                            let uri = link.to_string();
                            match documents.get(&uri) {
                                Some(entry) => entry.clone(),
                                None => {
                                    let entry = resolved_link(kinds, &store, &project, None, &link)
                                        .map_err(links)?;
                                    documents.insert(uri, entry.clone());
                                    entry
                                }
                            }
                        } else {
                            resolved_link(kinds, &store, &project, commit.as_deref(), &link)
                                .map_err(links)?
                        };
                        entry["start"] = json!(range.start);
                        entry["end"] = json!(range.end);
                        resolved.push(entry);
                    }
                    for diagnostic in diagnostics {
                        let reason = diagnostic.error.to_string();
                        resolved.push(json!({
                            "start": diagnostic.range.start,
                            "end": diagnostic.range.end,
                            "uri": diagnostic.uri,
                            "resolved": json::resolved_to_json(
                                &crate::ops::Resolved::Broken { reason },
                                None,
                            ),
                        }));
                    }
                    resolved.sort_by_key(|l| l["start"].as_u64());
                    out.push(json!({ "links": resolved }));
                }
                Ok(Value::Array(out))
            }
            "link.annotations" => {
                let BacklinksInput { project, reference } = KIT.input(raw)?;
                let target = crate::ops::parse_backlink_target(kinds, &reference, |item| {
                    Ok(
                        rdm_core::model::parse_review_target_ref(kinds, &store, &project, item)?
                            .document()?
                            .doc_ref(),
                    )
                })
                .map_err(links)?;
                // An unknown project is that error, never "no source".
                rdm_core::io::load_project(&store, &project).map_err(core)?;
                // A plan item is not a code location: refused before any
                // source is asked anything, so whether one is attached never
                // masks the refusal.
                if matches!(target, BacklinkTarget::Item(_))
                    && let Err(err) = crate::ops::annotation_query(
                        &rdm_kernel::source::MemorySourceRepo::new(),
                        &target,
                    )
                {
                    return Err(links(err));
                }
                let label = target.label();
                let host = store.host_ref();
                if !host.repo_attached(RepoRole::Source, RepoFacet::Changes) {
                    let note = match host.repo_location(RepoRole::Source) {
                        Some(Err(reason)) => reason,
                        _ => "no source repository is attached to this call".to_string(),
                    };
                    return Ok(json!({ "target": label, "source_note": note }));
                }
                refuse_unreachable_target(store.host_ref(), &target)?;
                let query = crate::ops::annotation_query(
                    &HostChangeSource::new(store.host_ref(), RepoRole::Source),
                    &target,
                )
                .map_err(links)?;
                let parts = part_annotations(kinds, &mut store, &project, &query)?;
                let table = project_edges(&store, &project)?;
                let source = HostChangeSource::new(store.host_ref(), RepoRole::Source);
                let annotations = crate::ops::code_annotations(
                    kinds, &store, &table, &source, &project, &target, parts,
                )
                .map_err(links)?;
                let mut entries = Vec::with_capacity(annotations.len());
                for annotation in &annotations {
                    let mut entry = KIT.output(json::code_annotation_to_json(annotation))?;
                    entry["document"] = json!(annotation.document.label());
                    let web_url = match crate::ops::resolve_link(
                        kinds,
                        &store,
                        &project,
                        None,
                        &annotation.link,
                    )
                    .map_err(links)?
                    {
                        crate::ops::Resolved::Code { web_url, .. }
                        | crate::ops::Resolved::Commit { web_url, .. } => web_url,
                        _ => None,
                    };
                    if let Some(url) = web_url {
                        entry["web_url"] = json!(url);
                    }
                    entries.push(entry);
                }
                Ok(json!({ "target": label, "annotations": entries }))
            }
            "migrate.links" => {
                let MigrateInput { dry_run } = KIT.input(raw)?;
                let planned = crate::migrate::plan_link_migration(kinds, &store).map_err(core)?;
                let migration = if dry_run || planned.is_empty() {
                    planned
                } else {
                    crate::migrate::migrate_links(kinds, &mut store).map_err(core)?
                };
                KIT.output(MigrateLinksJson::new(&migration, dry_run))
            }
            other => Err(KIT.unknown_operation(other)),
        }
    }

    fn view(&mut self, request: &ViewRequest<'_>) -> std::result::Result<View, ExtensionError> {
        use display::view;
        let output = request.output;
        let built = match request.op {
            "link.check" => view::check(output),
            "link.list" => view::list(output),
            "link.resolve" => view::resolve(output),
            "link.backlinks" => view::backlinks(output),
            "migrate.links" => view::migrate(output),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_manifest_registers() {
        let kinds = rdm_core::vocabulary::base_registry();
        let host = rdm_host::ExtensionHost::builder(kinds)
            .extension(Box::new(LinksExtension::new()))
            .build();
        assert!(host.refusals().is_empty(), "{:?}", host.refusals());
        for op in [
            "link.check",
            "link.list",
            "link.resolve",
            "link.backlinks",
            "migrate.links",
        ] {
            assert_eq!(host.operation(op).map(|(ext, _)| ext), Some("links"));
        }
        // Each is a command, described through the shared vocabulary; all
        // but `migrate links` resolve a project.
        let reserved = ["root", "format", "no-index", "help", "body"];
        for (op, words, project) in [
            ("link.check", &["link", "check"][..], true),
            ("link.list", &["link", "list"], true),
            ("link.resolve", &["link", "resolve"], true),
            ("link.backlinks", &["backlinks"], true),
            ("migrate.links", &["migrate", "links"], false),
        ] {
            let (_, spec) = host.operation(op).unwrap();
            let shape = rdm_host::adapter::CommandShape::new(spec, &reserved)
                .unwrap_or_else(|err| panic!("{op}: {err}"));
            assert_eq!(shape.path, words, "{op}");
            assert_eq!(shape.project.is_some(), project, "{op}");
            assert!(spec.view, "{op}");
        }
        // The operations an adapter's pages read are no command.
        for op in ["link.resolve-text", "link.annotations"] {
            let (ext, spec) = host.operation(op).unwrap();
            assert_eq!(ext, "links");
            assert!(spec.hints.command.is_none(), "{op}");
            assert!(!spec.view, "{op}");
        }
        let (_, check) = host.operation("link.check").unwrap();
        let shape = rdm_host::adapter::CommandShape::new(check, &reserved).unwrap();
        assert_eq!(shape.fails_when.as_deref(), Some("broken"));
    }

    /// The kinds the roadmaps extension declares.
    fn kinds() -> rdm_kernel::kind::KindRegistry {
        rdm_host::ExtensionHost::builder(rdm_core::vocabulary::base_registry())
            .extension(Box::new(rdm_ext_roadmaps::RoadmapsExtension::new()))
            .build()
            .into_kinds()
    }

    /// The document a finding is in: roadmap `r`.
    fn referring() -> crate::ops::ReferringDoc {
        crate::ops::ReferringDoc::new(
            &kinds(),
            &rdm_kernel::kind::DocRef::new("roadmap", "r"),
            None,
        )
        .unwrap()
    }

    #[test]
    fn a_report_is_broken_by_a_dangling_unparsable_or_missing_link_never_by_a_commit() {
        use crate::ops::{
            BacklinkRef, CommitLinkFinding, DanglingLink, LinkCheckReport, MissingAtRevFinding,
            MissingHeadingFinding,
        };
        let doc = referring;
        let commit = CommitLinkFinding {
            document: doc(),
            reference: BacklinkRef::Body { byte_range: 0..4 },
            uri: "rdm:src@dead".to_string(),
            rev: "dead".to_string(),
        };
        let clean = LinkCheckReport::default();
        assert_eq!(check_output(&clean, None).unwrap()["broken"], false);
        let unresolved = LinkCheckReport {
            unresolved_commits: vec![commit],
            ..LinkCheckReport::default()
        };
        let output = check_output(&unresolved, Some("roadmap/r")).unwrap();
        assert_eq!(output["broken"], false);
        assert_eq!(output["unresolved_commits"][0]["document"], "roadmap/r");
        let dangling = LinkCheckReport {
            dangling: vec![DanglingLink {
                document: doc(),
                byte_range: 0..4,
                uri: "rdm:task/x".to_string(),
                target: "task/x".to_string(),
            }],
            ..LinkCheckReport::default()
        };
        let output = check_output(&dangling, None).unwrap();
        assert_eq!(output["broken"], true);
        assert_eq!(output["dangling"][0]["document"], "roadmap/r");
        let missing = LinkCheckReport {
            missing_at_rev: vec![MissingAtRevFinding {
                document: doc(),
                byte_range: 0..4,
                path: "a.rs".to_string(),
                rev: "abc".to_string(),
            }],
            ..LinkCheckReport::default()
        };
        assert_eq!(check_output(&missing, None).unwrap()["broken"], true);
        let heading = LinkCheckReport {
            missing_headings: vec![MissingHeadingFinding {
                document: doc(),
                byte_range: 0..4,
                path: "docs/guide.md".to_string(),
                heading: "setup".to_string(),
                rev: "abc".to_string(),
            }],
            ..LinkCheckReport::default()
        };
        let output = check_output(&heading, None).unwrap();
        assert_eq!(output["broken"], true);
        assert_eq!(output["missing_headings"][0]["document"], "roadmap/r");
        assert_eq!(output["missing_headings"][0]["heading"], "setup");
        let (_, found) = rdm_kernel::link::extract_links_in(&kinds(), "See [bad](rdm:nope/x).");
        let diagnostics = LinkCheckReport {
            diagnostics: found
                .into_iter()
                .map(|diagnostic| crate::ops::CheckDiagnostic {
                    document: doc(),
                    diagnostic,
                })
                .collect(),
            ..LinkCheckReport::default()
        };
        assert_eq!(diagnostics.diagnostics.len(), 1);
        let output = check_output(&diagnostics, None).unwrap();
        assert_eq!(output["broken"], true);
        assert_eq!(output["diagnostics"][0]["document"], "roadmap/r");
    }
}
