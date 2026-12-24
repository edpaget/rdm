//! How a page reaches the plan repo: the operations of the other
//! extensions, called through the host.

use rdm_core::config::QuickFilter;
use rdm_host::{CallContext, Error, ExtensionError, Fragment, Host, HostStore, Pages, SlotQuery};
use rdm_kernel::kind::{DocRef, KindRegistry};
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::KIT;
use crate::quick_filters::{QuickFilterView, configured, quick_filter_views};

/// One page's calls, all of them in the changeset of its route.
pub(crate) struct Reads<'h> {
    host: &'h mut dyn Host,
    pages: &'h Pages,
    quick_filters: Option<&'h [QuickFilter]>,
}

impl<'h> Reads<'h> {
    /// The calls of a page through `host`, which links documents to `pages`
    /// and shows `quick_filters` rather than the plan repo's when given.
    pub(crate) fn new(
        host: &'h mut dyn Host,
        pages: &'h Pages,
        quick_filters: Option<&'h [QuickFilter]>,
    ) -> Reads<'h> {
        Reads {
            host,
            pages,
            quick_filters,
        }
    }

    /// Operation `op`'s output on `input`.
    ///
    /// # Errors
    ///
    /// The call's failure; an operation no extension offers is not found.
    pub(crate) fn call(&mut self, op: &str, input: Value) -> Result<Value, ExtensionError> {
        self.host.call(op, input).map_err(ExtensionError::from)
    }

    /// [`call`](Self::call)'s output, deserialized into `T`.
    ///
    /// # Errors
    ///
    /// The call's failure, or an internal error when its output is not a
    /// `T`.
    pub(crate) fn read<T: DeserializeOwned>(
        &mut self,
        op: &str,
        input: Value,
    ) -> Result<T, ExtensionError> {
        read_output(op, self.call(op, input)?)
    }

    /// [`call`](Self::call)'s output, or `None` when no extension offers
    /// `op`: for a part of a page that an extension the host lacks leaves
    /// out.
    ///
    /// # Errors
    ///
    /// The call's failure.
    pub(crate) fn optional(
        &mut self,
        op: &str,
        input: Value,
    ) -> Result<Option<Value>, ExtensionError> {
        match self.host.call(op, input) {
            Ok(output) => Ok(Some(output)),
            Err(Error::UnknownOperation { op: missing }) if missing == op => Ok(None),
            Err(err) => Err(err.into()),
        }
    }

    /// What the extensions put in the slot `query` names
    /// ([`Host::fragments`]).
    ///
    /// # Errors
    ///
    /// The host's, when it could not be asked: an extension that fails is a
    /// fragment that says so.
    pub(crate) fn fragments(&mut self, query: &SlotQuery) -> Result<Vec<Fragment>, ExtensionError> {
        self.host.fragments(query).map_err(ExtensionError::from)
    }

    /// The context of the page's call.
    pub(crate) fn context(&self) -> &CallContext {
        self.host.context()
    }

    /// The kinds of document the host registers.
    pub(crate) fn kinds(&self) -> &KindRegistry {
        self.host.kinds()
    }

    /// The pages to link documents to.
    pub(crate) fn pages(&self) -> &'h Pages {
        self.pages
    }

    /// The page of the history of document `doc` of project `project`, or
    /// `None` when the plan repo has no history to read: the page then has no
    /// link to it.
    pub(crate) fn history(&self, project: &str, doc: &DocRef) -> Option<String> {
        self.host.head().ok()?;
        Some(self.pages.history(project, doc))
    }

    /// The statuses a document of kind `kind` may have, in the order the
    /// kind declares them; none when the host registers no such kind.
    pub(crate) fn statuses(&self, kind: &str) -> Vec<String> {
        let kind = self.kinds().kind(kind);
        kind.map(|kind| kind.status_values())
            .unwrap_or_default()
            .iter()
            .map(|status| status.value.to_string())
            .collect()
    }

    /// The quick-filter chips of the page at `path`, `active_tag`'s one
    /// marked: the operator's, else the plan repo's.
    pub(crate) fn quick_filter_views(
        &mut self,
        path: &str,
        active_tag: Option<&str>,
    ) -> Vec<QuickFilterView> {
        match self.quick_filters {
            Some(given) => quick_filter_views(given, path, active_tag),
            None => {
                let configured = configured(&HostStore::new(&mut *self.host));
                quick_filter_views(&configured, path, active_tag)
            }
        }
    }
}

impl rdm_html::links::Reads for Reads<'_> {
    fn optional(&mut self, op: &str, input: Value) -> Result<Option<Value>, ExtensionError> {
        Reads::optional(self, op, input)
    }

    fn kinds(&self) -> &KindRegistry {
        Reads::kinds(self)
    }
}

/// `value`, `op`'s output, read as `T`.
///
/// # Errors
///
/// An internal error when `value` is not a `T`.
pub(crate) fn read_output<T: DeserializeOwned>(
    op: &str,
    value: Value,
) -> Result<T, ExtensionError> {
    serde_json::from_value(value).map_err(|err| {
        KIT.internal(
            "unexpected-output",
            format!("operation `{op}` answered output the page cannot read: {err}"),
        )
    })
}
