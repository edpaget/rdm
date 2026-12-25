//! The JSON `rdm citation to`, `rdm citation from` and `rdm citation list`
//! print with `--format json`, and the `citation.*` operations return.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::outline::LineRange;

/// One citation: the same in every lookup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CitationJson {
    /// The source file it is in, from the repository's root.
    pub path: String,
    /// The line it is on.
    pub line: u32,
    /// The document it cites.
    pub document: String,
    /// The heading it cites, as written.
    pub heading: String,
    /// The heading's text; always serialized, `null` when the citation is
    /// broken.
    pub title: Option<String>,
    /// What the comment says of the section.
    pub text: String,
    /// The code its comment covers.
    pub covers: CoversJson,
    /// Why it names no section; always serialized, `null` when it names one.
    pub broken: Option<Broken>,
}

/// The code a citation's comment covers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoversJson {
    /// What it is, such as `function`; `file` for a whole file.
    pub kind: String,
    /// Its qualified name; a file's is its path.
    pub name: String,
    /// Its lines, with the comments and attributes attached to it.
    pub lines: LineRange,
}

/// Why a citation or a target names no section.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Broken {
    /// The revision has no such document.
    DocumentMissing,
    /// The document has no such heading.
    HeadingMissing,
}

/// What `citation.to` was asked about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TargetJson {
    /// The document.
    pub document: String,
    /// The heading; always serialized, `null` for the whole document.
    pub heading: Option<String>,
    /// The heading's text; always serialized, `null` for the whole document
    /// or one that does not exist.
    pub title: Option<String>,
    /// Why it names no section or document; always serialized, `null` when it
    /// names one.
    pub broken: Option<Broken>,
}

/// Why a file was not analysed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reason {
    /// No language definition reads it.
    NoLanguage,
    /// It is not UTF-8.
    NotText,
    /// Its name is not UTF-8, or reads like that of a file whose name is not.
    NameNotText,
    /// It may hold a citation and is over the size a parser is given.
    TooLarge,
    /// It may hold a citation and takes more steps to parse than a file of its
    /// size is given.
    TooComplex,
    /// Its citations, each with its text and the name of the code it covers,
    /// come to more than an answer takes from one file.
    TooManyCitations,
    /// It is a markdown file, which is never searched for citations. Only
    /// `citation.from` and a tour, for one that is no document, say so.
    Markdown,
    /// It is a symlink, whose target is not its text. Only a tour says so.
    Symlink,
    /// It was analysed, and has more changes than a tour has room for. Only a
    /// tour says so.
    TooManyChanges,
    /// It is a document, and there is no room for the headings of its two
    /// sides. Only a tour says so.
    TooManyHeadings,
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Reason::NoLanguage => "no language definition",
            Reason::NotText => "not UTF-8 text",
            Reason::NameNotText => "a name that is not UTF-8",
            Reason::TooLarge => "over 1 MiB",
            Reason::TooComplex => "too many steps to parse",
            Reason::TooManyCitations => "over 1 MiB of citations",
            Reason::Markdown => "a markdown file, which is not searched",
            Reason::Symlink => "a symlink",
            Reason::TooManyChanges => "too many changes to show",
            Reason::TooManyHeadings => "no room for its headings",
        })
    }
}

/// The files of one extension not analysed for one reason.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkippedJson {
    /// Why.
    pub reason: Reason,
    /// Their extension, in lower case; always serialized, `null` for files
    /// without one.
    pub extension: Option<String>,
    /// How many there are.
    pub count: usize,
    /// Their paths; `citation.list` only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paths: Option<Vec<String>>,
}

/// A file the parser could not read all of.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartlyParsedJson {
    /// The file.
    pub path: String,
    /// The first line it could not read.
    pub line: u32,
}

/// A section no citation names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SectionJson {
    /// The document it is in.
    pub document: String,
    /// The heading a citation would name.
    pub heading: String,
    /// The heading's text.
    pub title: String,
    /// The section's lines, its subsections included.
    pub lines: LineRange,
}

/// The citations of one document or section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToJson {
    /// The full SHA of the revision read.
    pub revision: String,
    /// The glob matching the documents that can be cited, as
    /// `citations.documents` configures it.
    pub documents: String,
    /// What was asked about.
    pub target: TargetJson,
    /// The citations of it, by path and line.
    pub citations: Vec<CitationJson>,
    /// The files not analysed.
    pub not_analysed: Vec<SkippedJson>,
    /// The files read in part.
    pub partly_parsed: Vec<PartlyParsedJson>,
}

/// What one source file cites.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FromJson {
    /// The full SHA of the revision read.
    pub revision: String,
    /// The glob matching the documents that can be cited, as
    /// `citations.documents` configures it.
    pub documents: String,
    /// The source file.
    pub path: String,
    /// Why it was not analysed; always serialized, `null` when it was.
    pub not_analysed: Option<Reason>,
    /// Its citations, by line.
    pub citations: Vec<CitationJson>,
    /// The file itself, when it was read in part.
    pub partly_parsed: Vec<PartlyParsedJson>,
}

/// Every citation of a revision, and what none names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListJson {
    /// The full SHA of the revision read.
    pub revision: String,
    /// The glob matching the documents that can be cited, as
    /// `citations.documents` configures it.
    pub documents: String,
    /// The citations by path and line, the broken ones too.
    pub citations: Vec<CitationJson>,
    /// The sections no citation names, in document order.
    pub uncited: Vec<SectionJson>,
    /// The files not analysed.
    pub not_analysed: Vec<SkippedJson>,
    /// The files read in part.
    pub partly_parsed: Vec<PartlyParsedJson>,
}
