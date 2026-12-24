#![warn(missing_docs)]
//! rdm-ext-web: rdm's built-in `web` extension, the project pages and the
//! resource routes behind them.
//!
//! [`WebExtension`] declares every route and asset of the first-party web
//! UI: the project, roadmap, phase and task pages and the forms on them,
//! search, the code-location annotations page and the review resources. The
//! host mounts them, and the server serves them as it does any extension's
//! ([`rdm_host::http`]). Each route is one operation, `web.<page>`, whose
//! input is the HTTP request and whose output is the response.
//!
//! Everything a page shows or changes goes through the operations of other
//! extensions, called through the host: the extension reads no document
//! itself and writes none. A page whose own extension is missing is the 404
//! of an unknown operation; an optional part of a page — a task page's
//! reviews — is left out when its extension is.
//!
//! **Links.** A page links a document where the host says the document's
//! page is ([`rdm_host::Pages`]), so a kind another extension contributes a
//! page for is linked there, and one without any at its generic document
//! page. The links to the extension's own pages and assets start at the
//! root: it is written to be mounted at `/`.
//!
//! **Other extensions' parts.** An HTML page asks the host what the other
//! extensions put in its slots ([`rdm_host::ui`]) and shows it, and lists the
//! pages of their own. A JSON or HAL answer asks nobody.
//! [`WebExtension::LAYOUT`] puts such a page in the same layout, for the
//! server that serves it.
//!
//! **Uncommitted changes.** Over a git plan repo every HTML page starts with
//! what the server has staged and not committed, when there is any
//! ([`rdm_host::adapter::uncommitted`]), and, for a request that may commit
//! ([`rdm_host::adapter::access`]), controls that commit or discard it through
//! the server's `/ops`.
//!
//! **The remote.** From a server that lets requests sync, every HTML page also
//! says how far the plan repo is from its default remote
//! ([`rdm_host::adapter::sync`]), with controls that fetch, pull and push it
//! for a request that may.
//!
//! The crate depends on `rdm-host`, `rdm-kernel`, `rdm-core`, the shared
//! `rdm-extkit` and `rdm-html`, and on no other extension crate. The `rdm`
//! binary compiles it in behind its default `ext-web` cargo feature.
//!
//! # Examples
//!
//! ```
//! use rdm_ext_web::WebExtension;
//! use rdm_host::{ExtensionHost, HttpMounts, Resolved};
//!
//! let host = ExtensionHost::builder(rdm_core::vocabulary::base_registry())
//!     .http(HttpMounts::new("/x", "/projects/{project}/docs/{kind}/{id}").mount("web", "/"))
//!     .extension(Box::new(WebExtension::new()))
//!     .build();
//! assert!(host.refusals().is_empty());
//! assert!(matches!(
//!     host.resolve("GET", "/projects/demo/tasks"),
//!     Resolved::Route { .. }
//! ));
//! ```

mod annotation_views;
mod chrome;
mod documents;
mod pages;
mod quick_filters;
mod reads;
mod request;
mod respond;
mod review_views;
mod routes;
mod sync;
mod templates;
mod uncommitted;

use rdm_core::config::QuickFilter;
use rdm_extkit::Kit;
use rdm_host::semver::VersionReq;
use rdm_host::ui::LayoutRequest;
use rdm_host::{Extension, ExtensionError, Host, Manifest};
use serde_json::Value;

/// The extension's error codes and manifest.
const KIT: Kit = Kit::new(WebExtension::NAME);

/// The `web` extension.
#[derive(Debug, Default)]
pub struct WebExtension {
    quick_filters: Option<Vec<QuickFilter>>,
}

impl WebExtension {
    /// The extension's name.
    pub const NAME: &'static str = "web";

    /// The operation that puts another extension's page in the layout of the
    /// extension's own: a [`LayoutRequest`]
    /// answered with a [`LayoutAnswer`](rdm_host::ui::LayoutAnswer). The one
    /// operation no route has.
    pub const LAYOUT: &'static str = "web.layout";

    /// The extension, whose list pages show the quick filters of the plan
    /// repo's `[server] quick_filters`, read on each request.
    #[must_use]
    pub fn new() -> WebExtension {
        WebExtension::default()
    }

    /// The extension, whose list pages show `quick_filters` whatever the
    /// plan repo configures: an operator's own, given when the server
    /// starts.
    #[must_use]
    pub fn with_quick_filters(mut self, quick_filters: Vec<QuickFilter>) -> WebExtension {
        self.quick_filters = Some(quick_filters);
        self
    }
}

impl Extension for WebExtension {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        let mut operations = routes::operations();
        operations.push(pages::layout::operation());
        let mut manifest = KIT.manifest(env!("CARGO_PKG_VERSION"), operations)?;
        manifest.api = VersionReq::parse("^0.1.11")
            .map_err(|err| KIT.internal("manifest", err.to_string()))?;
        manifest.routes = routes::routes();
        manifest.assets = routes::assets();
        Ok(manifest)
    }

    fn call(
        &mut self,
        op: &str,
        input: Value,
        host: &mut dyn Host,
    ) -> Result<Value, ExtensionError> {
        if op == WebExtension::LAYOUT {
            let page: LayoutRequest = KIT.input(input)?;
            let pages = page.pages.clone();
            let mut reads = reads::Reads::new(host, &pages, self.quick_filters.as_deref());
            return KIT.output(pages::layout::lay_out(&mut reads, page)?);
        }
        let answer = routes::handler(op).ok_or_else(|| KIT.unknown_operation(op))?;
        let request = request::Request::new(KIT.input(input)?);
        let mut reads = reads::Reads::new(host, request.pages(), self.quick_filters.as_deref());
        match answer(&mut reads, &request) {
            Ok(response) => KIT.output(response),
            Err(respond::Stop::Answer(response)) => KIT.output(*response),
            Err(respond::Stop::Failed(err)) => Err(err),
        }
    }
}
