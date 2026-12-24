//! What every page has above its own content: the banner of uncommitted
//! changes ([`crate::uncommitted`]), the line of the remote
//! ([`crate::sync`]), and what the extensions add — their pages in its
//! navigation, and the fragments they fill its slots with
//! ([`rdm_host::ui`]).
//!
//! Every extension's fragment is wrapped in an element that names it. One
//! that failed leaves a notice in its place, which says what went wrong but
//! not the error, since that may name files of the server's: the server
//! prints it for the operator.

use std::collections::BTreeMap;

use askama::Template;
use rdm_host::adapter::Sync;
use rdm_host::{
    ExtensionError, FailureKind, Fragment, FragmentContent, FragmentFailure, NavLink, SlotQuery,
};

use crate::reads::Reads;
use crate::sync::SyncLine;
use crate::uncommitted::Banner;

/// The banner of uncommitted changes, when there are any, and the line of the
/// remote, from a server that lets requests sync; then the extensions' navigation of a page: links to the pages that list themselves
/// and the fragments of slot `nav`. It renders to nothing when there is none
/// of these.
#[derive(Default, Template)]
#[template(path = "_extension_nav.html")]
pub(crate) struct Chrome {
    banner: Option<Banner>,
    sync: Option<SyncLine>,
    links: Vec<NavLink>,
    /// The path of the page itself, when it is an extension's.
    here: String,
    fragments: Fragments,
}

/// What the extensions put in one place, in order. It renders to nothing
/// when that is nothing.
#[derive(Default, Template)]
#[template(path = "_fragments.html")]
pub(crate) struct Fragments {
    views: Vec<FragmentView>,
}

/// One extension's fragment, or the notice in its place.
struct FragmentView {
    extension: String,
    shown: Shown,
}

/// What stands where an extension's fragment goes.
enum Shown {
    /// The extension's HTML, as it is.
    Html(String),
    /// Why there is none.
    Notice(String),
}

/// What the extensions add to a search's hits.
#[derive(Default)]
pub(crate) struct Hits {
    /// The fragments of each document that has any, by its label.
    pub(crate) by_doc: BTreeMap<String, Fragments>,
    /// The notices of the extensions that failed, once for the page.
    pub(crate) notices: Fragments,
}

/// What the page says when `extension` did not fill a slot.
fn notice(extension: &str, failure: &FragmentFailure) -> String {
    let what = match failure.kind {
        FailureKind::Deadline => "did not answer in time",
        FailureKind::Busy => "is busy with other requests — reload the page to ask it again",
        FailureKind::Crashed => "stopped working when this page asked it",
        FailureKind::Unavailable => "was not asked, because it failed earlier on this page",
        FailureKind::Failed => "answered with an error",
        FailureKind::TimeSpent => "was not asked, because other extensions used up the time",
    };
    format!("{extension} {what}.")
}

impl Chrome {
    /// The navigation of the extension page at `path`, whose link says it is
    /// the current one.
    pub(crate) fn at(mut self, path: &str) -> Chrome {
        self.here = path.to_string();
        self
    }
}

impl Fragments {
    fn push(&mut self, extension: String, shown: Shown) {
        self.views.push(FragmentView { extension, shown });
    }
}

impl Reads<'_> {
    /// The banner, the line of the remote and the extensions' navigation of a
    /// page of `project`, or of none. Asked for last, so that the page's own slots have the time first.
    ///
    /// # Errors
    ///
    /// The host's, when it could not be asked.
    pub(crate) fn chrome(&mut self, project: Option<&str>) -> Result<Chrome, ExtensionError> {
        let query = SlotQuery {
            project: project.map(str::to_string),
            ..SlotQuery::new("nav")
        };
        Ok(Chrome {
            banner: self.uncommitted(),
            sync: self.sync(),
            links: self.pages().navigation(project),
            here: String::new(),
            fragments: self.slot(&query)?,
        })
    }

    /// What goes in `slot` of the page of document `doc` (`<kind>/<id>`) of
    /// `project`, shown at revision `at` when it is given.
    ///
    /// # Errors
    ///
    /// The host's, when it could not be asked.
    pub(crate) fn document_slot(
        &mut self,
        slot: &str,
        project: &str,
        doc: String,
        at: Option<&str>,
    ) -> Result<Fragments, ExtensionError> {
        self.slot(&SlotQuery {
            project: Some(project.to_string()),
            doc: Some(doc),
            at: at.map(str::to_string),
            ..SlotQuery::new(slot)
        })
    }

    /// What goes with each of `docs`, the hits of a search of `project`.
    ///
    /// # Errors
    ///
    /// The host's, when it could not be asked.
    pub(crate) fn hits(
        &mut self,
        project: &str,
        docs: Vec<String>,
    ) -> Result<Hits, ExtensionError> {
        let query = SlotQuery {
            project: Some(project.to_string()),
            docs,
            ..SlotQuery::new("search.result")
        };
        let mut hits = Hits::default();
        for Fragment { extension, content } in self.fragments(&query)? {
            match content {
                FragmentContent::Docs(docs) => {
                    for (doc, html) in docs {
                        let hit = hits.by_doc.entry(doc).or_default();
                        hit.push(extension.clone(), Shown::Html(html));
                    }
                }
                FragmentContent::Failed(failure) => {
                    let notice = Shown::Notice(notice(&extension, &failure));
                    hits.notices.push(extension, notice);
                }
                // The host lets no other answer fill this slot.
                FragmentContent::Html(_) => {}
            }
        }
        Ok(hits)
    }

    /// What goes in the slot `query` names, which holds one fragment of each
    /// extension.
    fn slot(&mut self, query: &SlotQuery) -> Result<Fragments, ExtensionError> {
        let mut fragments = Fragments::default();
        for Fragment { extension, content } in self.fragments(query)? {
            let shown = match content {
                FragmentContent::Html(html) => Shown::Html(html),
                FragmentContent::Failed(failure) => Shown::Notice(notice(&extension, &failure)),
                // The host lets `docs` fill no slot but `search.result`.
                FragmentContent::Docs(_) => continue,
            };
            fragments.push(extension, shown);
        }
        Ok(fragments)
    }
}
