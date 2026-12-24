//! The pages the server renders itself: the operations, the generic
//! document pages and the error page. Each extends the frame every page of
//! rdm has, `rdm-html`'s `base.html`, and links home to where the server's
//! host has a home page ([`crate::host::home`]).

use askama::Template;

/// Error page with status code and message.
#[derive(Template)]
#[template(path = "error.html")]
pub struct ErrorPage {
    /// Where the page links home.
    pub home: &'static str,
    /// HTTP status code.
    pub status: u16,
    /// Error title.
    pub title: String,
    /// Optional detail message.
    pub detail: Option<String>,
}

/// An extension's own page, when no layout is named or the one named failed.
#[derive(Template)]
#[template(path = "extension_page.html")]
pub struct ExtensionPage {
    /// Where the page links home.
    pub home: &'static str,
    /// The page's title.
    pub title: String,
    /// The extension whose page it is.
    pub extension: String,
    /// The page's HTML, as the extension gave it.
    pub content: String,
}

/// One row of the operations page.
pub struct OpRow {
    /// The operation's name.
    pub name: String,
    /// The extension that registers it.
    pub extension: String,
    /// `mutates` or `read-only`.
    pub access: &'static str,
    /// Whether it acts on the adapter's machine, so is not served over HTTP.
    pub local: bool,
    /// Its summary.
    pub summary: String,
}

/// `GET /ops`: every registered operation, and the refused extensions.
#[derive(Template)]
#[template(path = "ops.html")]
pub struct OpsPage {
    /// Where the page links home.
    pub home: &'static str,
    /// The operations, in registration order.
    pub operations: Vec<OpRow>,
    /// Why each refused extension was refused.
    pub refused: Vec<String>,
}

/// `GET /ops/{name}`: one operation's spec.
#[derive(Template)]
#[template(path = "op_detail.html")]
pub struct OpDetailPage {
    /// Where the page links home.
    pub home: &'static str,
    /// The operation's name.
    pub name: String,
    /// The extension that registers it.
    pub extension: String,
    /// Its summary.
    pub summary: String,
    /// `mutates` or `read-only`.
    pub access: &'static str,
    /// Whether it acts on the adapter's machine.
    pub local: bool,
    /// Its input schema, pretty-printed.
    pub input: String,
    /// Its output schema, pretty-printed.
    pub output: String,
}

/// A link on a generic document page: where it goes and what it says.
pub struct DocLinkView {
    /// The target page.
    pub href: String,
    /// The link text.
    pub label: String,
}

/// One frontmatter entry of a document, as `doc.get` gives it.
pub struct DocEntryView {
    /// The key.
    pub key: String,
    /// The value, decoded, when it is a single scalar; else its source
    /// after the key.
    pub text: String,
}

/// `GET /projects/{project}/docs`: the registered kinds, each linking its
/// collection.
#[derive(Template)]
#[template(path = "docs_index.html")]
pub struct DocsIndexPage {
    /// Where the page links home.
    pub home: &'static str,
    /// Project name.
    pub project: String,
    /// One link per kind.
    pub kinds: Vec<DocLinkView>,
}

/// `GET /projects/{project}/docs/{kind}`: a kind's documents.
#[derive(Template)]
#[template(path = "doc_list.html")]
pub struct DocListPage {
    /// Where the page links home.
    pub home: &'static str,
    /// Project name.
    pub project: String,
    /// The kind.
    pub kind: String,
    /// One link per document.
    pub docs: Vec<DocLinkView>,
}

/// `GET /projects/{project}/docs/{kind}/{id}`: one document.
#[derive(Template)]
#[template(path = "doc_detail.html")]
pub struct DocDetailPage {
    /// Where the page links home.
    pub home: &'static str,
    /// Project name.
    pub project: String,
    /// The document's kind.
    pub kind: String,
    /// The document's id.
    pub id: String,
    /// Its title: the kind's title field, else its id.
    pub title: String,
    /// The revision read, when one was asked for.
    pub at: Option<String>,
    /// The page contributed for its kind, when it has one.
    pub canonical: Option<String>,
    /// The page of its history, when the plan repo has any.
    pub history: Option<String>,
    /// Its frontmatter entries.
    pub entries: Vec<DocEntryView>,
    /// Its body, rendered.
    pub body_html: String,
    /// The documents that link to it.
    pub backlinks: Vec<DocLinkView>,
}

/// Consecutive lines of a diff that are of one sort.
#[derive(Debug, PartialEq, Eq)]
pub struct DiffRun {
    /// Their CSS class.
    pub class: &'static str,
    /// The lines, each with its sign.
    pub text: String,
}

/// One revision of a document's history.
pub struct RevisionView {
    /// The commit's id.
    pub sha: String,
    /// Its id, shortened to be read.
    pub short_sha: String,
    /// The document's page at the revision, when it has one.
    pub href: Option<String>,
    /// When it was committed, in RFC 3339.
    pub committed_at: String,
    /// The same, to be read.
    pub date: String,
    /// The commit's summary.
    pub summary: String,
    /// Whether the commit removed the document.
    pub removed: bool,
    /// Where the commit moved the document from and to, if it did.
    pub moved: Option<(String, String)>,
    /// Why the document cannot be read at the revision.
    pub problem: Option<String>,
    /// The change to the document's text; empty when there was none.
    pub diff: Vec<DiffRun>,
}

/// `GET /projects/{project}/docs/{kind}/{id}?view=history`: the commits that
/// changed a document, newest first.
#[derive(Template)]
#[template(path = "doc_history.html")]
pub struct DocHistoryPage {
    /// Where the page links home.
    pub home: &'static str,
    /// Project name.
    pub project: String,
    /// The document's kind.
    pub kind: String,
    /// The document's id.
    pub id: String,
    /// The document's page, when it still exists.
    pub document: Option<String>,
    /// Whether the document has changes that are not committed.
    pub uncommitted: bool,
    /// Whether this is another page than the first.
    pub later_page: bool,
    /// The revisions on this page.
    pub revisions: Vec<RevisionView>,
    /// The page of the older ones, when there are any.
    pub next: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_history_page_escapes_every_text() {
        let hostile = |what: &str| format!("<i>{what}</i>\"");
        let page = DocHistoryPage {
            home: "/",
            project: hostile("project"),
            kind: hostile("kind"),
            id: hostile("id"),
            document: Some(hostile("document")),
            uncommitted: true,
            later_page: false,
            revisions: vec![RevisionView {
                sha: hostile("sha"),
                short_sha: hostile("short"),
                href: Some(hostile("href")),
                committed_at: hostile("time"),
                date: hostile("date"),
                summary: hostile("summary"),
                removed: false,
                moved: Some((hostile("from"), hostile("to"))),
                problem: Some(hostile("problem")),
                diff: vec![DiffRun {
                    class: "diff-added",
                    text: hostile("diff"),
                }],
            }],
            next: Some(hostile("next")),
        };
        let html = page.render().unwrap();
        assert!(!html.contains("<i>"), "{html}");
        for what in [
            "project", "kind", "id", "document", "sha", "short", "href", "time", "date", "summary",
            "from", "to", "problem", "diff", "next",
        ] {
            let escaped = format!("&#60;i&#62;{what}&#60;/i&#62;&#34;");
            assert!(html.contains(&escaped), "{what}: {html}");
        }
    }
}
