//! The quick-filter chips of the list pages: links applying one tag each.

use rdm_core::config::QuickFilter;
use rdm_host::{HostStore, http};

/// The quick filters the plan repo configures (`[server] quick_filters`);
/// none when `rdm.toml` is missing or does not read.
pub(crate) fn configured(store: &HostStore<'_>) -> Vec<QuickFilter> {
    rdm_core::io::load_config(store)
        .ok()
        .and_then(|config| config.server)
        .map(|server| server.quick_filters)
        .unwrap_or_default()
}

/// A rendered quick-filter chip, paired with the URL it should navigate to.
pub(crate) struct QuickFilterView {
    /// User-facing label.
    pub(crate) label: String,
    /// Pre-built `?tag=<tag>` href targeting the page the chip is rendered on.
    pub(crate) href: String,
    /// `true` when the page's currently active tag equals this chip's `tag`.
    pub(crate) is_active: bool,
}

/// Build a [`QuickFilterView`] list for a given page path and active tag.
pub(crate) fn quick_filter_views(
    quick_filters: &[QuickFilter],
    page_path: &str,
    active_tag: Option<&str>,
) -> Vec<QuickFilterView> {
    quick_filters
        .iter()
        .map(|qf| QuickFilterView {
            label: qf.label.clone(),
            href: format!("{page_path}?tag={}", http::encode(&qf.tag)),
            is_active: active_tag == Some(qf.tag.as_str()),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_filter_views_marks_active_chip() {
        let filters = vec![
            QuickFilter {
                label: "Bugs".into(),
                tag: "bug".into(),
            },
            QuickFilter {
                label: "UI".into(),
                tag: "ui".into(),
            },
        ];
        let views = quick_filter_views(&filters, "/projects/p/tasks", Some("ui"));
        assert_eq!(views.len(), 2);
        assert!(!views[0].is_active);
        assert_eq!(views[0].href, "/projects/p/tasks?tag=bug");
        assert!(views[1].is_active);
        assert_eq!(views[1].href, "/projects/p/tasks?tag=ui");
    }

    #[test]
    fn quick_filter_views_no_active_when_tag_unmatched() {
        let filters = vec![QuickFilter {
            label: "Bugs".into(),
            tag: "bug".into(),
        }];
        let views = quick_filter_views(&filters, "/x", Some("other"));
        assert!(!views[0].is_active);
    }
}
