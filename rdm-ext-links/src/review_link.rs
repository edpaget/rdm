//! What a link to a review, or to one of its comments, points at: the
//! document reviewed, and where in it the comment is.
//!
//! The detail is read from the review as `review show --format json`
//! reports it (the `review.show` operation's output), never from a review
//! type, so this crate needs no part of the extension that owns reviews.

use rdm_core::json::ResolvedLinkJson;
use rdm_core::kind::KindRegistry;
use rdm_core::link::Link;
use rdm_core::ops::links::{Resolved, resolve_item_link};
use rdm_core::store::Store;
use rdm_core::vocabulary::REVIEW;
use serde::Serialize;
use serde_json::Value;

/// A resolved review link: the link as every other one resolves, and what
/// the review says it points at.
#[derive(Debug, Clone, Serialize)]
pub struct ReviewLinkJson {
    /// The resolved link, `exists` being the comment's when it names one.
    #[serde(flatten)]
    pub resolved: ResolvedLinkJson,
    /// The reviewed document or change, as `rdm review --on` takes it
    /// (`task/fix-login`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reviewed: Option<String>,
    /// The comment the link names; absent when it names none, or one the
    /// review does not have.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comment: Option<ReviewLinkCommentJson>,
}

/// The comment a review link names.
#[derive(Debug, Clone, Serialize)]
pub struct ReviewLinkCommentJson {
    /// The comment's number in its review.
    pub id: u32,
    /// Where the comment's anchor is, exactly as `review show --format
    /// json` reports it: its `state`, and a byte range when it has one.
    pub resolution: Value,
}

/// The ID of the review `link` names, itself or through one of its
/// comments, and that comment's number; `None` for any other link and for
/// a review that does not exist.
///
/// # Errors
///
/// As [`resolve_item_link`].
///
/// # Examples
///
/// ```
/// use rdm_core::vocabulary::base_registry;
/// use rdm_core::store::{MemoryStore, RelPath, Store};
/// use rdm_ext_links::review_link::named_review;
///
/// // The reviews extension declares the review kind, and the roadmaps
/// // extension the roadmap kind the last link names.
/// let kinds = rdm_host::ExtensionHost::builder(base_registry())
///     .extension(Box::new(rdm_ext_roadmaps::RoadmapsExtension::new()))
///     .extension(Box::new(rdm_ext_reviews::ReviewsExtension::new()))
///     .build()
///     .into_kinds();
/// let mut store = MemoryStore::new();
/// let path = RelPath::new("projects/demo/reviews/r1.md").unwrap();
/// store.write(&path, "---\nid: r1\n---\n".to_string()).unwrap();
/// let named = |uri: &str| {
///     let link = rdm_core::link::parse_in(&kinds, uri).unwrap();
///     named_review(&kinds, &store, "demo", &link).unwrap()
/// };
/// assert_eq!(named("rdm:review/r1"), Some(("r1".to_string(), None)));
/// assert_eq!(named("rdm:review/r1#c2"), Some(("r1".to_string(), Some(2))));
/// assert_eq!(named("rdm:review/r2#c2"), None);
/// assert_eq!(named("rdm:roadmap/r1"), None);
/// ```
pub fn named_review(
    kinds: &KindRegistry,
    store: &impl Store,
    project: &str,
    link: &Link,
) -> rdm_core::error::Result<Option<(String, Option<u32>)>> {
    let Some(doc) = link.doc().filter(|doc| doc.kind() == REVIEW) else {
        return Ok(None);
    };
    let Resolved::Item { exists: true, .. } = resolve_item_link(kinds, store, project, doc)? else {
        return Ok(None);
    };
    let part = match link {
        Link::Part { part, .. } => Some(*part),
        _ => None,
    };
    Ok(Some((doc.id().to_string(), part)))
}

/// What a link to a review points at: `resolved`, the link as every other
/// one resolves, with the review's target and, when the link names comment
/// `part`, that comment, both read from `review_show`, the review as
/// `review show --format json` reports it.
///
/// A comment the review does not have is left out.
#[must_use]
pub fn describe(
    resolved: ResolvedLinkJson,
    review_show: &Value,
    part: Option<u32>,
) -> ReviewLinkJson {
    let comment = part.and_then(|number| {
        let comments = review_show["comments"].as_array()?;
        let comment = comments
            .iter()
            .find(|comment| comment["id"].as_u64() == Some(u64::from(number)))?;
        Some(ReviewLinkCommentJson {
            id: number,
            resolution: comment["resolution"].clone(),
        })
    });
    ReviewLinkJson {
        resolved,
        reviewed: review_show["target"]["ref"].as_str().map(str::to_string),
        comment,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rdm_core::json::resolved_to_json;
    use rdm_core::kind::DocRef;
    use rdm_host::NoSpell;
    use serde_json::json;

    /// `link` as `rdm link resolve` prints it: its view, as text.
    fn text(link: &ReviewLinkJson) -> String {
        crate::display::view::resolve(&serde_json::to_value(link).unwrap())
            .unwrap()
            .text(&NoSpell)
    }

    fn resolved(exists: bool) -> ResolvedLinkJson {
        resolved_to_json(
            &Resolved::Item {
                target: DocRef::new("review", "r1"),
                exists,
            },
            Some("projects/demo/reviews/r1.md"),
        )
    }

    fn review() -> Value {
        json!({
            "id": "r1",
            "target": { "kind": "task", "ref": "task/t" },
            "comments": [
                { "id": 1, "resolution": {
                    "state": "drifted", "quote": "q", "range_start": 3, "range_end": 9,
                    "body": "original", "current": null } },
                { "id": 3, "resolution": { "state": "unresolved", "current": null } },
            ],
        })
    }

    #[test]
    fn a_review_link_names_what_is_reviewed_and_no_comment() {
        let link = describe(resolved(true), &review(), None);
        assert_eq!(
            serde_json::to_value(&link).unwrap(),
            json!({
                "kind": "item", "path": "projects/demo/reviews/r1.md", "exists": true,
                "reviewed": "task/t",
            })
        );
        assert_eq!(
            text(&link),
            "Kind: item\nPath: projects/demo/reviews/r1.md\nExists: yes\nReviews: task/t\n"
        );
    }

    #[test]
    fn a_comment_link_carries_its_resolution_verbatim() {
        let link = describe(resolved(true), &review(), Some(1));
        let value = serde_json::to_value(&link).unwrap();
        assert_eq!(value["comment"]["id"], 1);
        assert_eq!(
            value["comment"]["resolution"],
            review()["comments"][0]["resolution"]
        );
        assert!(
            text(&link).ends_with("Reviews: task/t\nComment: 1: drifted 3..9\n"),
            "{}",
            text(&link)
        );
        // Comments are found by number, not position, and need no range.
        let link = describe(resolved(true), &review(), Some(3));
        assert!(
            text(&link).ends_with("Reviews: task/t\nComment: 3: unresolved\n"),
            "{}",
            text(&link)
        );
    }

    #[test]
    fn a_missing_comment_still_names_what_is_reviewed() {
        let link = describe(resolved(false), &review(), Some(2));
        assert_eq!(
            serde_json::to_value(&link).unwrap(),
            json!({
                "kind": "item", "path": "projects/demo/reviews/r1.md", "exists": false,
                "reviewed": "task/t",
            })
        );
        assert_eq!(
            text(&link),
            "Kind: item\nPath: projects/demo/reviews/r1.md\nExists: no\nReviews: task/t\n"
        );
    }
}
