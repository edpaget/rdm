/// Terminal and Markdown formatting helpers every kind's renderer shares.
///
/// Pure functions — no I/O. Each view has a single `build_<view>` builder that
/// constructs an [`ast::Document`], parameterized by a [`RenderFlavor`]; the
/// public `format_<view>` / `format_<view>_md` entry points are thin wrappers
/// that pick the flavor and render to a string.
use crate::ast;

/// Which output dialect a builder renders.
///
/// The two flavors differ in metadata style (combined paragraphs vs.
/// `- **bold:**` bullets), section headers (absent vs. `## Section`), table
/// alignment (plain vs. right-aligned `#` column), and the roadmap-list
/// progress wording.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderFlavor {
    /// Human-readable terminal output.
    Terminal,
    /// Markdown output.
    Markdown,
}

/// Builds a `- **Label:** value` bullet item for a Markdown metadata list.
///
/// Shared with renderers outside `rdm-core` so their metadata lists read
/// exactly like core's.
#[must_use]
pub fn meta_bullet(label: &str, value: &str) -> Vec<ast::Inline> {
    vec![
        ast::Inline::bold(&format!("{label}:")),
        ast::Inline::text(&format!(" {value}")),
    ]
}

/// Builds header cells from plain-text column labels.
///
/// Shared with renderers outside `rdm-core` so their tables read exactly like
/// core's.
#[must_use]
pub fn header_cells(labels: &[&str]) -> Vec<Vec<ast::Inline>> {
    labels.iter().map(|h| vec![ast::Inline::text(h)]).collect()
}

/// Right-align the first (`#`) column in Markdown; plain in the terminal.
///
/// Shared with renderers outside `rdm-core` so their ranked tables align
/// exactly like core's.
///
/// # Examples
///
/// ```
/// use rdm_core::ast::Alignment;
/// use rdm_core::display::{RenderFlavor, first_col_right};
///
/// assert_eq!(first_col_right(RenderFlavor::Markdown), vec![Alignment::Right]);
/// assert!(first_col_right(RenderFlavor::Terminal).is_empty());
/// ```
#[must_use]
pub fn first_col_right(flavor: RenderFlavor) -> Vec<ast::Alignment> {
    match flavor {
        RenderFlavor::Markdown => vec![ast::Alignment::Right],
        RenderFlavor::Terminal => vec![],
    }
}

/// Renders a recorded gate override as the single line both the phase and task
/// detail views show: `<reason> (by <actor>, <date>)`.
///
/// Kept as one function so the two views (and the markdown/terminal flavors of
/// each) can never drift into describing an audited bypass differently.
/// Public because the task detail view lives in the tasks extension
/// (`rdm_ext_tasks::display`).
#[must_use]
pub fn gate_override_label(o: &crate::model::GateOverride) -> String {
    format!("{} (by {}, {})", o.reason, o.actor, o.at)
}

/// Renders a `Plans:` metadata value — `slug (status)`, comma-joined — or
/// `None` when nothing implements the item, so the line is omitted entirely
/// rather than rendered empty.
///
/// Shared by the phase detail view here and the task detail view in the
/// tasks extension (`rdm_ext_tasks::display`).
#[must_use]
pub fn plans_label(plans: &[crate::json::PlanRefJson]) -> Option<String> {
    if plans.is_empty() {
        return None;
    }
    Some(
        plans
            .iter()
            .map(|plan| format!("{} ({})", plan.slug, plan.status))
            .collect::<Vec<_>>()
            .join(", "),
    )
}

/// Returns whether `tags` holds at least one tag.
///
/// Used to decide whether a list view gains a `Tags` column at all: the column
/// is omitted entirely when no listed item is tagged, so untagged plan repos
/// keep their existing output shape. Shared with the task and roadmap list
/// views (`rdm_ext_tasks::display`, `rdm_ext_roadmaps::display`).
#[must_use]
pub fn has_tags(tags: &Option<Vec<String>>) -> bool {
    tags.as_ref().is_some_and(|t| !t.is_empty())
}

/// Renders a tag list as a comma-space joined cell (`bug, ui`); absent or
/// empty tags render as the empty string. Shared with the task and roadmap
/// list views (`rdm_ext_tasks::display`, `rdm_ext_roadmaps::display`).
#[must_use]
pub fn join_tags(tags: Option<&[String]>) -> String {
    tags.map(|t| t.join(", ")).unwrap_or_default()
}

/// Splits `body` into its lines, as 1-based-in-order byte ranges.
///
/// Numbering matches [`str::lines`]: lines end at `\n` or `\r\n`, the
/// terminator is excluded from each range, and a trailing terminator does
/// not open an extra empty line (so `"a\n"` has one line and `""` has
/// none). Element `i` of the result is line `i + 1`.
///
/// This is the single line model behind line-range anchors: capture and
/// resolution (`rdm_ext_reviews::anchor`) and the numbered body rendering
/// ([`render_numbered_body`], behind every `show --numbered`) all call it,
/// so "line N" means the same text everywhere.
///
/// # Examples
///
/// ```
/// use rdm_core::display::body_lines;
///
/// let body = "first\r\n\nthird\n";
/// let lines: Vec<&str> = body_lines(body).into_iter().map(|r| &body[r]).collect();
/// assert_eq!(lines, body.lines().collect::<Vec<_>>());
/// assert_eq!(lines, ["first", "", "third"]);
/// ```
#[must_use]
pub fn body_lines(body: &str) -> Vec<std::ops::Range<usize>> {
    let mut lines = Vec::new();
    let mut start = 0;
    while start < body.len() {
        let (end, next) = match body[start..].find('\n') {
            Some(rel) => {
                let nl = start + rel;
                // Only a `\r` that precedes a `\n` is part of the terminator.
                let end = if body[start..nl].ends_with('\r') {
                    nl - 1
                } else {
                    nl
                };
                (end, nl + 1)
            }
            None => (body.len(), body.len()),
        };
        lines.push(start..end);
        start = next;
    }
    lines
}

/// Renders a document body with each line prefixed by its 1-based number —
/// the numbering `rdm review comment --line` resolves against.
///
/// Lines come from [`body_lines`], so line `N` here is
/// exactly the text a `--line N` anchor captures as its snippet. The format
/// mirrors `cat -n`: the number right-aligned in a 6-column field, a tab,
/// then the line's text (its terminator dropped); every rendered line ends
/// in `\n`. An empty body renders as the empty string.
///
/// # Examples
///
/// ```
/// use rdm_core::display::render_numbered_body;
///
/// assert_eq!(
///     render_numbered_body("first\n\nthird"),
///     "     1\tfirst\n     2\t\n     3\tthird\n"
/// );
/// ```
#[must_use]
pub fn render_numbered_body(body: &str) -> String {
    let mut out = String::with_capacity(body.len() + body.len() / 8);
    for (i, range) in body_lines(body).into_iter().enumerate() {
        out.push_str(&format!("{:>6}\t{}\n", i + 1, &body[range]));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbered_body_numbers_every_body_line() {
        let body = "one\n\nthree\r\nfour\n";
        let rendered = render_numbered_body(body);
        let lines: Vec<&str> = rendered.lines().collect();
        assert_eq!(
            lines,
            ["     1\tone", "     2\t", "     3\tthree", "     4\tfour"]
        );
        assert_eq!(render_numbered_body(""), "");
        // Line N of the rendering is line N of the body.
        for (n, line) in body.lines().enumerate() {
            assert_eq!(lines[n].split_once('\t').unwrap().1, line);
        }
    }

    #[test]
    fn body_lines_matches_str_lines() {
        for body in [
            "",
            "one",
            "one\n",
            "one\ntwo",
            "one\n\nthree\n",
            "\n",
            "\n\n",
            "crlf\r\nline\r\n",
            "bare\rcr\n",
            "trailing cr\r",
            "Café\nrésumé — naïve\n",
        ] {
            let ours: Vec<&str> = body_lines(body).into_iter().map(|r| &body[r]).collect();
            let std: Vec<&str> = body.lines().collect();
            assert_eq!(ours, std, "{body:?}");
        }
    }
}
