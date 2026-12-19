#![warn(missing_docs)]
//! rdm-ext-links: rdm's built-in `links` extension.
//!
//! It offers the link commands as host operations — `link.check`,
//! `link.list`, `link.resolve` (`rdm link …`), `link.backlinks` (`rdm
//! backlinks`) and `migrate.links` (`rdm migrate links`) — each generated
//! as that command from its hints, by wrapping `rdm_core`'s link
//! functions. Each returns what its command prints with `--format json`,
//! and describes it for a person through [`display::view`]: a finding or
//! backlink carries its document's label (`document`), which the view
//! prints. Documents are read and written through a
//! [`HostStore`]; a source-repository backlinks target reads the source the
//! caller attached through a [`HostChangeSource`], and asks the host's
//! `review.annotations` operation for the review comments anchored on it
//! (none when no extension offers it).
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
//! The crate depends on `rdm-host`, `rdm-core` and the shared `rdm-extkit`,
//! and on no other extension crate. The `rdm` binary compiles it in behind
//! its default `ext-links` cargo feature.

use rdm_core::json;
use rdm_core::json::MigrateLinksJson;
use rdm_core::ops::links::BacklinkTarget;
use rdm_core::source_select::{ConfiguredSource, SourceEnvironment};
use rdm_extkit::Kit;
use rdm_extkit::schema::{array_of, boolean, described, object, object_with, project, slug};
use rdm_host::{
    AdapterHints, CommandHint, Extension, ExtensionError, Host, HostChangeSource, HostStore,
    Manifest, OperationSpec, RepoFacet, RepoRole, View, ViewRequest,
};
use serde::Deserialize;
use serde_json::{Value, json};

pub mod display;
pub mod review_link;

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
                         revision, reported as a distinct \"missing at rev\" finding; outside \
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
                         `rdm:src/<path>[@<rev>][#L<a>[-L<b>]]` (the `rdm:` prefix is \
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
/// is missing at its revision. A commit link that does not resolve is
/// reported, never broken.
fn check_output(
    report: &rdm_core::ops::links::LinkCheckReport,
    on: Option<&str>,
) -> Result<Value, ExtensionError> {
    let label = |doc: &rdm_core::ops::links::ReferringDoc| doc.label();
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
            || !report.missing_at_rev.is_empty(),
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
) -> Result<Option<Value>, ExtensionError> {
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
    kinds: &rdm_core::kind::KindRegistry,
    store: &mut HostStore<'_>,
    project: &str,
    query: &rdm_core::kind_links::AnnotationQuery,
) -> Result<Vec<rdm_core::kind_links::PartAnnotation>, ExtensionError> {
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
            let Ok(rdm_core::link::Link::Doc(document)) =
                rdm_core::link::parse_in(kinds, &format!("rdm:{document}"))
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

impl Extension for LinksExtension {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        KIT.manifest(env!("CARGO_PKG_VERSION"), operations())
    }

    fn call(&mut self, op: &str, raw: Value, host: &mut dyn Host) -> Result<Value, ExtensionError> {
        let mut store = HostStore::new(host);
        let core = |e| KIT.core(e);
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
                        .and_then(|item| {
                            rdm_core::ops::links::check_document(
                                kinds,
                                &store,
                                &project,
                                &item.doc_ref(),
                            )
                        })
                        .map_err(core)?,
                    None => rdm_core::ops::links::check_project(kinds, &store, &project)
                        .map_err(core)?,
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
                        .and_then(Result::ok)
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
                rdm_core::ops::links::verify_links_in_environment(
                    &mut report,
                    &env,
                    in_checkout.then_some(&checkout as &dyn rdm_core::source::SourceRepo),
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
                    .and_then(|item| {
                        rdm_core::ops::links::document_links(
                            kinds,
                            &store,
                            &project,
                            &item.doc_ref(),
                        )
                    })
                    .map_err(core)?;
                let mut out = Vec::with_capacity(edges.len());
                for edge in &edges {
                    let link = &edge.target;
                    let resolved = rdm_core::ops::links::resolve_link(
                        kinds,
                        &store,
                        &project,
                        containing_commit.as_deref(),
                        link,
                    )
                    .map_err(core)?;
                    let item_path =
                        rdm_core::ops::links::item_path_for(kinds, &store, &project, link)
                            .map_err(core)?;
                    out.push(json::outgoing_link_to_json(
                        &link.to_string(),
                        json::resolved_to_json(&resolved, item_path.as_deref()),
                    ));
                }
                KIT.output(out)
            }
            "link.resolve" => {
                let ResolveInput { project, uri } = KIT.input(raw)?;
                let link = rdm_core::link::parse_in(kinds, &uri).map_err(|e| {
                    KIT.invalid_input(format!("'{uri}' is not a valid rdm: link: {e}"))
                })?;
                let resolved =
                    rdm_core::ops::links::resolve_link(kinds, &store, &project, None, &link)
                        .map_err(core)?;
                let item_path = rdm_core::ops::links::item_path_for(kinds, &store, &project, &link)
                    .map_err(core)?;
                let resolved = json::resolved_to_json(&resolved, item_path.as_deref());
                if let Some((review, part)) =
                    review_link::named_review(kinds, &store, &project, &link).map_err(core)?
                    && let Some(show) = review_show(&mut store, &project, &review)?
                {
                    return KIT.output(review_link::describe(resolved, &show, part));
                }
                KIT.output(resolved)
            }
            "link.backlinks" => {
                let BacklinksInput { project, reference } = KIT.input(raw)?;
                let target =
                    rdm_core::ops::links::parse_backlink_target(kinds, &reference, |item| {
                        Ok(
                            rdm_core::model::parse_review_target_ref(
                                kinds, &store, &project, item,
                            )?
                            .document()?
                            .doc_ref(),
                        )
                    })
                    .map_err(core)?;
                if matches!(target, BacklinkTarget::Item(_)) {
                    let entries = rdm_core::ops::links::backlinks(kinds, &store, &project, &target)
                        .map_err(core)?;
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
                let query = rdm_core::ops::links::annotation_query(
                    &HostChangeSource::new(store.host_ref(), RepoRole::Source),
                    &target,
                )
                .map_err(core)?;
                let parts = part_annotations(kinds, &mut store, &project, &query)?;
                let source = HostChangeSource::new(store.host_ref(), RepoRole::Source);
                let annotations = rdm_core::ops::links::code_annotations(
                    kinds, &store, &source, &project, &target, parts,
                )
                .map_err(core)?;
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
            "migrate.links" => {
                let MigrateInput { dry_run } = KIT.input(raw)?;
                let planned =
                    rdm_core::ops::migrate::plan_link_migration(kinds, &store).map_err(core)?;
                let migration = if dry_run || planned.is_empty() {
                    planned
                } else {
                    rdm_core::ops::migrate::migrate_links(kinds, &mut store).map_err(core)?
                };
                KIT.output(MigrateLinksJson::new(&migration, dry_run))
            }
            other => Err(KIT.unknown_operation(other)),
        }
    }

    fn view(&mut self, request: &ViewRequest<'_>) -> Result<View, ExtensionError> {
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
        let (_, check) = host.operation("link.check").unwrap();
        let shape = rdm_host::adapter::CommandShape::new(check, &reserved).unwrap();
        assert_eq!(shape.fails_when.as_deref(), Some("broken"));
    }

    /// The kinds the roadmaps extension declares.
    fn kinds() -> rdm_core::kind::KindRegistry {
        rdm_host::ExtensionHost::builder(rdm_core::vocabulary::base_registry())
            .extension(Box::new(rdm_ext_roadmaps::RoadmapsExtension::new()))
            .build()
            .into_kinds()
    }

    /// The document a finding is in: roadmap `r`.
    fn referring() -> rdm_core::ops::links::ReferringDoc {
        rdm_core::ops::links::ReferringDoc::new(
            &kinds(),
            &rdm_core::kind::DocRef::new("roadmap", "r"),
            None,
        )
        .unwrap()
    }

    #[test]
    fn a_report_is_broken_by_a_dangling_unparsable_or_missing_link_never_by_a_commit() {
        use rdm_core::ops::links::{
            BacklinkRef, CommitLinkFinding, DanglingLink, LinkCheckReport, MissingAtRevFinding,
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
        let (_, found) = rdm_core::link::extract_links_in(&kinds(), "See [bad](rdm:nope/x).");
        let diagnostics = LinkCheckReport {
            diagnostics: found
                .into_iter()
                .map(|diagnostic| rdm_core::ops::links::CheckDiagnostic {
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
