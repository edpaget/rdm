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
    /// Its frontmatter entries.
    pub entries: Vec<DocEntryView>,
    /// Its body, rendered.
    pub body_html: String,
    /// The documents that link to it.
    pub backlinks: Vec<DocLinkView>,
}
