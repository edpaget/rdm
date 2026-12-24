//! Review rendering: the views of the `rdm review` commands ([`view`]),
//! and the line-range label rdm-server's Reviews section shares.

use crate::model::Anchor;

/// The human label for a line-range anchor's range — `line 3` or
/// `lines 3-5` — or `None` for any other anchor kind.
///
/// Shared by the review views and rdm-server's Reviews section so a
/// line-anchored comment reads the same everywhere.
///
/// # Examples
///
/// ```
/// use rdm_ext_reviews::display::anchor_line_label;
/// use rdm_ext_reviews::model::Anchor;
///
/// let anchor = Anchor::LineRange {
///     start_line: 3,
///     end_line: 5,
///     snippet: "c\nd\ne".to_string(),
/// };
/// assert_eq!(anchor_line_label(&anchor).as_deref(), Some("lines 3-5"));
/// ```
#[must_use]
pub fn anchor_line_label(anchor: &Anchor) -> Option<String> {
    let Anchor::LineRange {
        start_line,
        end_line,
        ..
    } = anchor
    else {
        return None;
    };
    Some(if start_line == end_line {
        format!("line {start_line}")
    } else {
        format!("lines {start_line}-{end_line}")
    })
}

/// The views of the review commands: each operation's output described in
/// the shared rendering vocabulary ([`rdm_host::View`]), which the adapter
/// renders as text or markdown.
pub mod view {
    use rdm_core::model::ReviewGuidance;
    use rdm_extkit::with_contributed_fields;
    use rdm_host::View;
    use serde::Deserialize;
    use serde_json::Value;

    /// A review's target, as far as a view reads it.
    #[derive(Deserialize)]
    struct Target {
        #[serde(rename = "ref")]
        reference: String,
        #[serde(default)]
        base: Option<String>,
    }

    /// A comment's document scope on a roadmap review.
    #[derive(Deserialize)]
    struct Doc {
        stem: String,
    }

    /// A comment's stored anchor, as far as a view reads it: a line range's
    /// lines and snippet.
    #[derive(Deserialize)]
    struct Anchor {
        anchor_type: String,
        #[serde(default)]
        start_line: Option<u32>,
        #[serde(default)]
        end_line: Option<u32>,
        #[serde(default)]
        snippet: Option<String>,
    }

    /// Where a comment's anchor resolves.
    #[derive(Deserialize)]
    struct Resolution {
        state: String,
        #[serde(default)]
        quote: Option<String>,
    }

    /// One comment of a review's output.
    #[derive(Deserialize)]
    struct Comment {
        id: u32,
        #[serde(default)]
        doc: Option<Doc>,
        status: String,
        #[serde(default)]
        applied_commit: Option<String>,
        #[serde(default)]
        applied_commit_repo: Option<String>,
        #[serde(default)]
        anchor: Option<Anchor>,
        #[serde(default)]
        document: Option<String>,
        #[serde(default)]
        gating: bool,
        #[serde(default)]
        body: String,
        #[serde(default)]
        reply: Option<String>,
        resolution: Resolution,
        #[serde(default)]
        source_link: Option<String>,
        #[serde(default)]
        unresolved_reason: Option<String>,
        #[serde(default)]
        closed: bool,
    }

    /// What `review.show` returns — and every operation that returns the
    /// review it wrote — as far as a view reads it.
    #[derive(Deserialize)]
    struct Review {
        id: String,
        author: String,
        target: Target,
        state: String,
        #[serde(default)]
        verdict: Option<String>,
        created: String,
        #[serde(default)]
        submitted: Option<String>,
        #[serde(default)]
        created_commit: Option<String>,
        #[serde(default)]
        implements: Option<String>,
        #[serde(default)]
        change_branch: Option<String>,
        #[serde(default)]
        follows: Option<String>,
        #[serde(default)]
        rechecked: Vec<String>,
        #[serde(default)]
        guidance: Option<ReviewGuidance>,
        #[serde(default)]
        source_verification_skipped: Option<String>,
        #[serde(default)]
        anchors_degraded: usize,
        #[serde(default)]
        body: String,
        #[serde(default)]
        comments: Vec<Comment>,
    }

    fn review(output: &Value) -> Result<Review, serde_json::Error> {
        serde_json::from_value(output.clone())
    }

    fn columns(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_string()).collect()
    }

    /// A line-range anchor's lines — `line 3` or `lines 3-5` — or `None`
    /// for any other anchor.
    fn line_label(anchor: &Anchor) -> Option<String> {
        if anchor.anchor_type != "line-range" {
            return None;
        }
        let (start, end) = (anchor.start_line?, anchor.end_line?);
        Some(if start == end {
            format!("line {start}")
        } else {
            format!("lines {start}-{end}")
        })
    }

    /// The guidance a review was judged by, as `<revision>: <path>, <path>`.
    fn guidance_label(guidance: &ReviewGuidance) -> String {
        let documents = if guidance.documents.is_empty() {
            "no documents".to_string()
        } else {
            guidance.documents.join(", ")
        };
        format!("{}: {documents}", guidance.revision)
    }

    /// The heading of comment `comment`: its number, status and where its
    /// anchor resolves, then its document scope, the document it is about
    /// and its lines when it has them, and whether it is gating.
    fn comment_heading(comment: &Comment) -> String {
        let mut head = format!(
            "Comment {} — {} ({})",
            comment.id, comment.status, comment.resolution.state
        );
        if let Some(doc) = &comment.doc {
            head.push_str(&format!(" [doc: phase/{}]", doc.stem));
        }
        if let Some(document) = &comment.document {
            let document = document.strip_prefix("rdm:").unwrap_or(document);
            head.push_str(&format!(" [document: {document}]"));
        }
        if let Some(label) = comment.anchor.as_ref().and_then(line_label) {
            head.push_str(&format!(" [{label}]"));
        }
        if comment.gating {
            head.push_str(" [gating]");
        }
        head
    }

    /// `review.show`, and what `review.submit` and `review.update` return:
    /// the review's metadata, its summary, and each comment with the text
    /// it anchors to — the resolved quote, else a line range's snippet —
    /// its body, and its note, source link, applied commit and reply.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a review.
    pub fn show(output: &Value) -> Result<View, serde_json::Error> {
        let review = review(output)?;
        let mut fields = vec![
            ("Target", review.target.reference),
            ("State", review.state),
            ("Author", review.author),
            ("Created", review.created),
        ];
        let optional = [
            ("Verdict", review.verdict),
            ("Submitted", review.submitted),
            ("Created commit", review.created_commit),
            ("Base", review.target.base),
            ("Follows", review.follows),
            (
                "Rechecked",
                (!review.rechecked.is_empty()).then(|| review.rechecked.join(", ")),
            ),
            ("Guidance", review.guidance.as_ref().map(guidance_label)),
            ("Branch", review.change_branch),
            ("Implements", review.implements),
            (
                "Anchors degraded",
                (review.anchors_degraded > 0).then(|| review.anchors_degraded.to_string()),
            ),
            ("Note", review.source_verification_skipped),
        ];
        fields.extend(
            optional
                .into_iter()
                .filter_map(|(label, value)| value.map(|value| (label, value))),
        );
        let mut view = View::new()
            .heading(1, format!("Review {}", review.id))
            .fields(with_contributed_fields(fields, output));
        if !review.body.is_empty() {
            view = view.body(review.body);
        }
        if review.comments.is_empty() {
            return Ok(view);
        }
        view = view.heading(2, "Comments");
        for comment in review.comments {
            view = view.heading(3, comment_heading(&comment));
            let snippet = comment
                .anchor
                .as_ref()
                .filter(|anchor| anchor.anchor_type == "line-range")
                .and_then(|anchor| anchor.snippet.clone());
            if let Some(quote) = comment.resolution.quote.or(snippet) {
                view = view.quote(quote);
            }
            if !comment.body.is_empty() {
                view = view.body(comment.body);
            }
            let applied = comment
                .applied_commit
                .map(|sha| match comment.applied_commit_repo {
                    Some(repo) => format!("{sha} ({repo} repo)"),
                    None => sha,
                });
            let fields: Vec<(&str, String)> = [
                ("Note", comment.unresolved_reason),
                ("Source", comment.source_link),
                ("Applied commit", applied),
                ("Reply", comment.reply),
            ]
            .into_iter()
            .filter_map(|(label, value)| value.map(|value| (label, value)))
            .collect();
            if !fields.is_empty() {
                view = view.fields(fields);
            }
        }
        Ok(view)
    }

    /// `review.list` and `review.requests`: a table of each review's id,
    /// target, state, verdict, author and how many of its comments are
    /// open.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a list of reviews.
    pub fn list(output: &Value) -> Result<View, serde_json::Error> {
        let reviews: Vec<Review> = serde_json::from_value(output.clone())?;
        let rows = reviews
            .into_iter()
            .map(|review| {
                let open = review.comments.iter().filter(|c| !c.closed).count();
                vec![
                    review.id,
                    review.target.reference,
                    review.state,
                    review.verdict.unwrap_or_default(),
                    review.author,
                    format!("{open}/{} open", review.comments.len()),
                ]
            })
            .collect();
        Ok(View::new().table(
            columns(&["Id", "Target", "State", "Verdict", "Author", "Comments"]),
            rows,
            Some("No reviews found.".to_string()),
        ))
    }

    /// One comment `review.settled` or `review.gating` returns; only the
    /// second has a status.
    #[derive(Deserialize)]
    struct ItemComment {
        comment: String,
        change: String,
        #[serde(default)]
        status: Option<String>,
        #[serde(default)]
        body: Option<String>,
        #[serde(default)]
        reply: Option<String>,
    }

    /// `review.settled`: each settled comment under a heading that is its
    /// link alone, with the change it was made on, its body and its reply.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a list of settled comments.
    pub fn settled(output: &Value) -> Result<View, serde_json::Error> {
        item_comments(output, "No settled findings.")
    }

    /// `review.gating`: each gating comment under a heading that is its link
    /// alone, with the change it was made on, its status, its body and its
    /// reply.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a list of gating comments.
    pub fn gating(output: &Value) -> Result<View, serde_json::Error> {
        item_comments(output, "No gating comments.")
    }

    /// The comments `output` lists, one section each, or `none`.
    fn item_comments(output: &Value, none: &str) -> Result<View, serde_json::Error> {
        let comments: Vec<ItemComment> = serde_json::from_value(output.clone())?;
        if comments.is_empty() {
            return Ok(View::new().paragraph(none));
        }
        let mut view = View::new();
        for comment in comments {
            let mut fields = vec![("Reviewed", comment.change)];
            fields.extend(comment.status.map(|status| ("Status", status)));
            view = view.heading(2, comment.comment).fields(fields);
            if let Some(body) = comment.body {
                view = view.body(body);
            }
            if let Some(reply) = comment.reply {
                view = view.fields(vec![("Reply", reply)]);
            }
        }
        Ok(view)
    }

    /// `review.start`: the review started, and on what.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a review.
    pub fn start(output: &Value) -> Result<View, serde_json::Error> {
        let review = review(output)?;
        Ok(View::new().paragraph(format!(
            "Started review '{}' on {} ({})",
            review.id, review.target.reference, review.state
        )))
    }

    /// What `review.comment` returns.
    #[derive(Deserialize)]
    struct Added {
        review_id: String,
        comment_id: u32,
        #[serde(default)]
        anchor_state: Option<String>,
        #[serde(default)]
        intended_path: Option<String>,
    }

    /// `review.comment`: the comment added, and — when its anchor was lost
    /// — the state it records and the path it was about.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not an added comment.
    pub fn comment(output: &Value) -> Result<View, serde_json::Error> {
        let added: Added = serde_json::from_value(output.clone())?;
        let view = View::new().paragraph(format!(
            "Added comment {} to review '{}'",
            added.comment_id, added.review_id
        ));
        let Some(state) = added.anchor_state.filter(|state| state != "whole-document") else {
            return Ok(view);
        };
        let mut fields = vec![("Anchor state", state)];
        if let Some(path) = added.intended_path {
            fields.push(("Intended path", path));
        }
        Ok(view.fields(fields))
    }

    /// `review.submit`: the review submitted, and its verdict.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a review.
    pub fn submit(output: &Value) -> Result<View, serde_json::Error> {
        let review = review(output)?;
        Ok(View::new().paragraph(format!(
            "Submitted review '{}' with verdict {}",
            review.id,
            review.verdict.unwrap_or_default()
        )))
    }

    /// `review.update`: the review updated, and its state.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a review.
    pub fn update(output: &Value) -> Result<View, serde_json::Error> {
        let review = review(output)?;
        Ok(View::new().paragraph(format!(
            "Updated review '{}' → state: {}",
            review.id, review.state
        )))
    }

    /// `review.delete`: the review it names — `{deleted: "review/<id>"}`.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` names no deleted document.
    pub fn delete(output: &Value) -> Result<View, serde_json::Error> {
        let named: String = serde_json::from_value(output["deleted"].clone())?;
        let id = named.strip_prefix("review/").unwrap_or(&named);
        Ok(View::new().paragraph(format!("Deleted review '{id}'.")))
    }

    /// One item of `review.pending`, `review.restamp` or `review.blocked`.
    #[derive(Deserialize)]
    struct Item {
        #[serde(default)]
        kind: Option<String>,
        identifier: String,
        #[serde(default)]
        title: String,
        #[serde(default)]
        sha: Option<String>,
        #[serde(default)]
        reason: Option<String>,
    }

    fn items(output: &Value) -> Result<Vec<Item>, serde_json::Error> {
        serde_json::from_value(output.clone())
    }

    /// `review.pending`: the needs-review items in scope, by kind.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a list of items.
    pub fn pending(output: &Value) -> Result<View, serde_json::Error> {
        let rows = items(output)?
            .into_iter()
            .map(|item| vec![item.kind.unwrap_or_default(), item.identifier, item.title])
            .collect();
        Ok(View::new().table(
            columns(&["Kind", "Item", "Title"]),
            rows,
            Some("No items pending review.".to_string()),
        ))
    }

    /// `review.restamp`: each item restamped, and the head it now names.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a list of items.
    pub fn restamp(output: &Value) -> Result<View, serde_json::Error> {
        let rows = items(output)?
            .into_iter()
            .map(|item| {
                vec![
                    item.kind.unwrap_or_default(),
                    item.identifier,
                    item.sha.unwrap_or_else(|| "(unknown)".to_string()),
                ]
            })
            .collect();
        Ok(View::new().table(
            columns(&["Kind", "Item", "Head"]),
            rows,
            Some("Nothing to restamp.".to_string()),
        ))
    }

    /// `review.blocked`: each blocked phase, and why.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a list of phases.
    pub fn blocked(output: &Value) -> Result<View, serde_json::Error> {
        let rows = items(output)?
            .into_iter()
            .map(|item| {
                vec![
                    item.identifier,
                    item.title,
                    item.reason
                        .unwrap_or_else(|| "(no reason recorded)".to_string()),
                ]
            })
            .collect();
        Ok(View::new().table(
            columns(&["Phase", "Title", "Reason"]),
            rows,
            Some("No blocked phases.".to_string()),
        ))
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use rdm_host::view::NoSpell;
        use serde_json::json;

        /// A submitted roadmap review with an addressed, doc-scoped comment
        /// and an open one whose anchor drifted.
        fn reviewed() -> Value {
            json!({
                "id": "2026-07-01-1430-a1b2",
                "author": "ed",
                "target": { "kind": "roadmap", "roadmap": "alpha", "ref": "roadmap/alpha" },
                "state": "submitted",
                "verdict": "request-changes",
                "created": "2026-07-01T14:30:00Z",
                "submitted": "2026-07-01T14:55:00Z",
                "created_commit": "abc123",
                "anchors_degraded": 0,
                "body": "Overall summary.",
                "comments": [
                    {
                        "id": 1,
                        "doc": { "kind": "phase", "stem": "phase-2-ops" },
                        "status": "addressed",
                        "closed": true,
                        "applied_commit": "f00dfeed",
                        "applied_commit_repo": "plan",
                        "anchor": {
                            "anchor_type": "text-quote",
                            "quote": "the span", "prefix": "", "suffix": ""
                        },
                        "body": "Tighten this.",
                        "reply": "Done in f00dfeed.",
                        "resolution": { "state": "resolved", "quote": "the span" },
                        "target": {}
                    },
                    {
                        "id": 2,
                        "status": "open",
                        "closed": false,
                        "body": "Spans two lines.",
                        "resolution": { "state": "drifted", "quote": "line one\nline two" },
                        "target": {}
                    }
                ]
            })
        }

        #[test]
        fn show_lists_the_metadata_summary_and_each_comment() {
            assert_eq!(
                show(&reviewed()).unwrap().text(&NoSpell),
                "# Review 2026-07-01-1430-a1b2\n\n\
                 Target: roadmap/alpha\nState: submitted\nAuthor: ed\n\
                 Created: 2026-07-01T14:30:00Z\nVerdict: request-changes\n\
                 Submitted: 2026-07-01T14:55:00Z\nCreated commit: abc123\n\n\
                 Overall summary.\n\n\
                 ## Comments\n\n\
                 ### Comment 1 — addressed (resolved) [doc: phase/phase-2-ops]\n\n\
                 \x20 > the span\n\n\
                 Tighten this.\n\n\
                 Applied commit: f00dfeed (plan repo)\nReply: Done in f00dfeed.\n\n\
                 ### Comment 2 — open (drifted)\n\n\
                 \x20 > line one\n  > line two\n\n\
                 Spans two lines.\n"
            );
        }

        #[test]
        fn show_has_a_row_for_a_contributed_field() {
            let mut output = reviewed();
            output["contributed"] = json!([{ "extension": "acme-dag", "field": "acme_weight", "value": 3, "problems": [{ "pointer": "", "problem": "too light" }] }]);
            let shown = show(&output).unwrap().text(&rdm_host::NoSpell);
            assert!(
                shown.contains("\nacme_weight (acme-dag): 3 (invalid: too light)\n"),
                "{shown}"
            );
        }

        #[test]
        fn show_of_a_change_review_names_its_base_branch_plan_and_source_links() {
            let change = json!({
                "id": "c",
                "author": "ed",
                "target": { "kind": "change", "head": "aaa", "base": "bbb", "ref": "change/aaa" },
                "state": "draft",
                "created": "2026-09-01T09:00:00Z",
                "follows": "2026-08-31-1700-f00d",
                "change_branch": "topic",
                "implements": "rdm:plan/rename-fns",
                "source_verification_skipped": "no checkout",
                "anchors_degraded": 1,
                "body": "",
                "comments": [
                    {
                        "id": 1,
                        "status": "open",
                        "closed": false,
                        "anchor_state": "whole-document",
                        "document": "rdm:phase/alpha/phase-2-ops",
                        "body": "About the phase.",
                        "resolution": { "state": "unresolved" },
                        "source_link": "rdm:src/src/lib.rs@aaa#L2-L3",
                        "unresolved_reason": "'src' is a directory",
                        "target": {}
                    }
                ]
            });
            assert_eq!(
                show(&change).unwrap().markdown(&NoSpell),
                "# Review c\n\n\
                 - **Target:** change/aaa\n- **State:** draft\n- **Author:** ed\n\
                 - **Created:** 2026-09-01T09:00:00Z\n- **Base:** bbb\n\
                 - **Follows:** 2026-08-31-1700-f00d\n- **Branch:** topic\n\
                 - **Implements:** rdm:plan/rename-fns\n- **Anchors degraded:** 1\n\
                 - **Note:** no checkout\n\n\
                 ## Comments\n\n\
                 ### Comment 1 — open (unresolved) [document: phase/alpha/phase-2-ops]\n\n\
                 About the phase.\n\n\
                 - **Note:** 'src' is a directory\n\
                 - **Source:** rdm:src/src/lib.rs@aaa#L2-L3\n"
            );
        }

        #[test]
        fn an_unresolved_line_range_shows_its_snippet() {
            let mut review = reviewed();
            review["comments"] = json!([{
                "id": 1,
                "status": "open",
                "closed": false,
                "anchor": {
                    "anchor_type": "line-range",
                    "start_line": 3, "end_line": 4, "snippet": "third\nfourth"
                },
                "body": "",
                "resolution": { "state": "unresolved" },
                "target": {}
            }]);
            let text = show(&review).unwrap().text(&NoSpell);
            assert!(
                text.ends_with(
                    "### Comment 1 — open (unresolved) [lines 3-4]\n\n  > third\n  > fourth\n"
                ),
                "{text}"
            );
        }

        #[test]
        fn list_counts_each_reviews_open_comments_or_says_there_are_none() {
            assert_eq!(
                list(&json!([reviewed()])).unwrap().text(&NoSpell),
                "Id                    Target         State      Verdict          Author  Comments\n\
                 2026-07-01-1430-a1b2  roadmap/alpha  submitted  request-changes  ed      1/2 open\n"
            );
            assert_eq!(
                list(&json!([])).unwrap().text(&NoSpell),
                "No reviews found.\n"
            );
        }

        #[test]
        fn each_write_says_what_it_wrote() {
            let mut draft = reviewed();
            draft["state"] = json!("draft");
            assert_eq!(
                start(&draft).unwrap().text(&NoSpell),
                "Started review '2026-07-01-1430-a1b2' on roadmap/alpha (draft)\n"
            );
            assert_eq!(
                submit(&reviewed()).unwrap().text(&NoSpell),
                "Submitted review '2026-07-01-1430-a1b2' with verdict request-changes\n"
            );
            assert_eq!(
                update(&reviewed()).unwrap().text(&NoSpell),
                "Updated review '2026-07-01-1430-a1b2' → state: submitted\n"
            );
            assert_eq!(
                delete(&json!({ "deleted": "review/r1" }))
                    .unwrap()
                    .text(&NoSpell),
                "Deleted review 'r1'.\n"
            );
            assert!(delete(&json!({})).is_err());
        }

        #[test]
        fn a_comment_names_its_lost_anchor_and_nothing_else() {
            let added = |extra: Value| {
                let mut added = json!({ "review_id": "r", "comment_id": 2, "anchored": false });
                added
                    .as_object_mut()
                    .unwrap()
                    .extend(extra.as_object().unwrap().clone());
                comment(&added).unwrap().text(&NoSpell)
            };
            assert_eq!(added(json!({})), "Added comment 2 to review 'r'\n");
            assert_eq!(
                added(json!({ "anchor_state": "whole-document" })),
                "Added comment 2 to review 'r'\n"
            );
            assert_eq!(
                added(json!({ "anchor_state": "path-missing", "intended_path": "src/a.rs" })),
                "Added comment 2 to review 'r'\n\n\
                 Anchor state: path-missing\nIntended path: src/a.rs\n"
            );
        }

        #[test]
        fn the_queues_are_tables_or_say_they_are_empty() {
            let pending_items = json!([{
                "kind": "phase", "identifier": "alpha/phase-1", "project": "p",
                "title": "One", "branch": null, "review_sha": null
            }]);
            assert_eq!(
                pending(&pending_items).unwrap().text(&NoSpell),
                "Kind   Item           Title\nphase  alpha/phase-1  One\n"
            );
            assert_eq!(
                pending(&json!([])).unwrap().text(&NoSpell),
                "No items pending review.\n"
            );
            assert_eq!(
                restamp(&json!([{
                    "kind": "task", "identifier": "t", "project": "p", "sha": null,
                    "branch": null
                }]))
                .unwrap()
                .text(&NoSpell),
                "Kind  Item  Head\ntask  t     (unknown)\n"
            );
            assert_eq!(
                restamp(&json!([])).unwrap().text(&NoSpell),
                "Nothing to restamp.\n"
            );
            assert_eq!(
                blocked(&json!([{
                    "identifier": "alpha/phase-2", "project": "p", "title": "Two",
                    "reason": null
                }]))
                .unwrap()
                .text(&NoSpell),
                "Phase          Title  Reason\nalpha/phase-2  Two    (no reason recorded)\n"
            );
            assert_eq!(
                blocked(&json!([])).unwrap().text(&NoSpell),
                "No blocked phases.\n"
            );
        }
    }
}
