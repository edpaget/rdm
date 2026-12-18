#![warn(missing_docs)]
//! rdm-ext-links: rdm's built-in `links` extension.
//!
//! It offers the link commands as host operations — `link.check`,
//! `link.list`, `link.resolve` (`rdm link …`), `link.backlinks` (`rdm
//! backlinks`) and `migrate.links` (`rdm migrate links`) — by wrapping the
//! same `rdm_core` functions the commands call, and returns what each
//! prints with `--format json`. Documents are read and written through a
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
//! `link.check` returns its report whatever it finds; the command's nonzero
//! exit on a broken link is the adapter's. Its code-link verification reads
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
use rdm_extkit::schema::{array_of, boolean, object, object_with, project, slug};
use rdm_host::{
    Extension, ExtensionError, Host, HostChangeSource, HostStore, Manifest, OperationSpec,
    RepoFacet, RepoRole,
};
use serde::Deserialize;
use serde_json::{Value, json};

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

fn operations() -> Vec<OperationSpec> {
    vec![
        OperationSpec {
            name: "link.check".to_string(),
            summary: "Check a project's (or one document's) links for dangling targets".to_string(),
            input: object(&["project"], json!({ "project": project(), "on": slug() })),
            output: object_with(&["dangling", "diagnostics"]),
            mutates: false,
            hints: rdm_extkit::hints(&[], None),
            renders: Vec::new(),
            view: false,
        },
        OperationSpec {
            name: "link.list".to_string(),
            summary: "List a document's outgoing links, each resolved".to_string(),
            input: object(
                &["project", "on"],
                json!({ "project": project(), "on": slug() }),
            ),
            output: array_of(object_with(&["uri"])),
            mutates: false,
            hints: rdm_extkit::hints(&[], None),
            renders: Vec::new(),
            view: false,
        },
        OperationSpec {
            name: "link.resolve".to_string(),
            summary: "Resolve one rdm: link".to_string(),
            input: object(
                &["project", "uri"],
                json!({ "project": project(), "uri": slug() }),
            ),
            output: object_with(&["kind"]),
            mutates: false,
            hints: rdm_extkit::hints(&["uri"], None),
            renders: Vec::new(),
            view: false,
        },
        OperationSpec {
            name: "link.backlinks".to_string(),
            summary: "List what references a plan item, or annotates a source commit or path"
                .to_string(),
            input: object(
                &["project", "reference"],
                json!({ "project": project(), "reference": slug() }),
            ),
            output: array_of(json!({ "type": "object" })),
            mutates: false,
            hints: rdm_extkit::hints(&["reference"], None),
            renders: Vec::new(),
            view: false,
        },
        OperationSpec {
            name: "migrate.links".to_string(),
            summary: "Respell the plan repo's bare references as rdm: links".to_string(),
            input: object(&[], json!({ "dry_run": boolean() })),
            output: object_with(&["dry_run"]),
            mutates: true,
            hints: rdm_host::AdapterHints::default(),
            renders: Vec::new(),
            view: false,
        },
    ]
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
                KIT.output(json::link_check_report_to_json(
                    &report,
                    on_label.as_deref(),
                ))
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
                    return KIT.output(
                        entries
                            .iter()
                            .map(json::backlink_entry_to_json)
                            .collect::<Vec<_>>(),
                    );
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
                KIT.output(
                    annotations
                        .iter()
                        .map(json::code_annotation_to_json)
                        .collect::<Vec<_>>(),
                )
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
    }
}
