//! The JSON form of a search hit: what `rdm search --format json` prints
//! and the `search.query` operation returns.

use rdm_core::item_ref::ItemRef;
use serde::Serialize;

use crate::search::SearchResult;

/// A single search result in JSON format.
#[derive(Debug, Clone, Serialize)]
pub struct SearchResultJson {
    /// The name the matched item's kind is registered under.
    pub kind: String,
    /// Identifier for the item.
    pub identifier: String,
    /// The project this item belongs to.
    pub project: String,
    /// The item's title.
    pub title: String,
    /// A short text snippet showing the match context.
    pub snippet: String,
    /// Match score (higher is better).
    pub score: u32,
    /// Tags carried by the matched item, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    /// The item's status, for a phase or task hit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    /// The roadmap slug, for a roadmap or phase hit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub roadmap: Option<String>,
    /// The phase stem, for a phase hit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stem: Option<String>,
    /// The task slug, for a task hit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slug: Option<String>,
    /// The item reference (`<roadmap>`, `<roadmap>/<stem>`, or
    /// `task/<slug>`), for a roadmap, phase, or task hit.
    #[serde(rename = "ref", skip_serializing_if = "Option::is_none")]
    pub item_ref: Option<String>,
    /// The review-target reference `rdm review --on` accepts, for a
    /// roadmap, phase, or task hit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub review_ref: Option<String>,
}

/// Build a [`SearchResultJson`] from a [`SearchResult`].
///
/// The structured `roadmap`/`stem`/`slug` fields and the `ref`/`review_ref`
/// pair come from [`SearchResult::item`]; a review hit carries none of them.
#[must_use]
pub fn search_result_to_json(result: &SearchResult) -> SearchResultJson {
    let (roadmap, stem, slug) = match &result.item {
        Some(ItemRef::Roadmap { roadmap }) => (Some(roadmap.clone()), None, None),
        Some(ItemRef::Phase { roadmap, stem }) => (Some(roadmap.clone()), Some(stem.clone()), None),
        Some(ItemRef::Task { slug }) => (None, None, Some(slug.clone())),
        _ => (None, None, None),
    };
    SearchResultJson {
        kind: result.kind.clone(),
        identifier: result.identifier.clone(),
        project: result.project.clone(),
        title: result.title.clone(),
        snippet: result.snippet.clone(),
        score: result.score,
        tags: result.tags.clone(),
        status: result.status.clone(),
        roadmap,
        stem,
        slug,
        item_ref: result.item.as_ref().and_then(ItemRef::item_ref),
        review_ref: result.item.as_ref().map(ItemRef::label),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_result_to_json_fields() {
        let result = SearchResult {
            kind: "task".to_string(),
            identifier: "fix-bug".to_string(),
            project: "acme".to_string(),
            title: "Fix Bug".to_string(),
            snippet: "...fix the bug...".to_string(),
            score: 42,
            tags: Some(vec!["bug".to_string()]),
            status: Some("open".to_string()),
            item: Some(ItemRef::Task {
                slug: "fix-bug".to_string(),
            }),
        };
        let json = search_result_to_json(&result);
        assert_eq!(json.kind, "task");
        assert_eq!(json.identifier, "fix-bug");
        assert_eq!(json.project, "acme");
        assert_eq!(json.title, "Fix Bug");
        assert_eq!(json.snippet, "...fix the bug...");
        assert_eq!(json.tags, Some(vec!["bug".to_string()]));
        assert_eq!(json.status.as_deref(), Some("open"));
        assert_eq!(json.slug.as_deref(), Some("fix-bug"));
        assert_eq!(json.roadmap, None);
        assert_eq!(json.stem, None);
        assert_eq!(json.item_ref.as_deref(), Some("task/fix-bug"));
        assert_eq!(json.review_ref.as_deref(), Some("task/fix-bug"));
    }

    #[test]
    fn search_result_to_json_structures_a_phase_hit_and_leaves_a_review_bare() {
        let phase = SearchResult {
            kind: "phase".to_string(),
            identifier: "alpha/phase-1-setup".to_string(),
            project: "acme".to_string(),
            title: "Setup".to_string(),
            snippet: "Setup".to_string(),
            score: 1,
            tags: None,
            status: Some("in-progress".to_string()),
            item: Some(ItemRef::Phase {
                roadmap: "alpha".to_string(),
                stem: "phase-1-setup".to_string(),
            }),
        };
        let json = search_result_to_json(&phase);
        assert_eq!(json.roadmap.as_deref(), Some("alpha"));
        assert_eq!(json.stem.as_deref(), Some("phase-1-setup"));
        assert_eq!(json.slug, None);
        assert_eq!(json.item_ref.as_deref(), Some("alpha/phase-1-setup"));
        assert_eq!(
            json.review_ref.as_deref(),
            Some("phase/alpha/phase-1-setup")
        );

        let review = SearchResult {
            kind: "review".to_string(),
            identifier: "r1".to_string(),
            item: None,
            status: None,
            ..phase
        };
        let value = serde_json::to_value(search_result_to_json(&review)).unwrap();
        for key in ["status", "roadmap", "stem", "slug", "ref", "review_ref"] {
            assert!(value.get(key).is_none(), "review hit carries {key}");
        }
    }
}
