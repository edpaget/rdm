//! The JSON `rdm tour` prints with `--format json`, and the operation
//! `tour.show` and its page return.

use serde::{Deserialize, Serialize};

use crate::diff::Side;
use crate::json::{CitationJson, CoversJson, PartlyParsedJson, Reason, SkippedJson};
use crate::outline::LineRange;

/// A tour of the changes of one range.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TourJson {
    /// The full SHA of the revision the range starts from.
    pub base: String,
    /// The full SHA of the one it ends at.
    pub head: String,
    /// What a reader of the range should know of it; always serialized,
    /// `null` when that is nothing.
    pub note: Option<String>,
    /// The glob matching the documents that can be cited, as
    /// `citations.documents` configures it.
    pub documents: String,
    /// Why the plan documents linking the sections could not be read; always
    /// serialized, `null` when they were.
    pub links_note: Option<String>,
    /// The sections with a change to show, in document order.
    pub stops: Vec<StopJson>,
    /// What no citation explains.
    pub not_explained: NotExplainedJson,
    /// What the tour's bounds left out.
    pub omitted: OmittedJson,
}

/// One section of a document, with what changed in it and in the code that
/// cites it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StopJson {
    /// The document.
    pub document: String,
    /// The heading a citation names; always serialized, `null` for the text
    /// above the first heading, and empty for a heading none can name.
    pub heading: Option<String>,
    /// The heading's text; always serialized, `null` for the text above the
    /// first heading and when the document was not read.
    pub title: Option<String>,
    /// What the range did to the section's own text.
    pub status: Status,
    /// The first and last line of its own text: at the head, or at the base
    /// when the section was removed. Both are 0 when the document was not
    /// read.
    pub lines: LineRange,
    /// The lines of its own text, without its subsections, that are not in
    /// [`text_changes`](Self::text_changes): every line, the changed ones too,
    /// when that is `null`. Always serialized, `null` when the output limit
    /// left them out and when the document was not read.
    pub text: Option<Vec<LinesJson>>,
    /// The sections directly beneath it.
    pub subsections: Vec<SubsectionJson>,
    /// The changed lines of its own text; always serialized, `null` when it
    /// changed and there is no room for them: then the document is one of
    /// those [not analysed](NotExplainedJson::not_analysed). Also `null` when
    /// the document was not read.
    pub text_changes: Option<Vec<RunJson>>,
    /// The changed code citing it.
    pub code: Vec<CodeJson>,
    /// The plan documents that link it, an entry for each and each of its
    /// parts; always serialized, `null` when they could not be read.
    pub linked_from: Option<Vec<LinkedFromJson>>,
}

/// Consecutive lines of a section's own text that are not in its
/// [`text_changes`](StopJson::text_changes). They did not change, unless that
/// is `null` or the section's status is [`Unknown`](Status::Unknown): then it
/// is not said which of them did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinesJson {
    /// The first line.
    pub start: u32,
    /// The last line.
    pub end: u32,
    /// The lines, each with its line feed, but for a last line of the file
    /// that has none.
    pub text: String,
}

/// What a range did to a section's own text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Status {
    /// Nothing.
    Unchanged,
    /// It cannot be told: where the document changed is not known.
    Unknown,
    /// It cannot be told whether there is such a section: the document was not
    /// read, on neither side. [`NotExplainedJson::unread`] says why when the
    /// head has a citation of it.
    NotRead,
    /// Changed some of its lines.
    Changed,
    /// Added the section.
    Added,
    /// Removed the section.
    Removed,
}

/// A section named, not shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubsectionJson {
    /// The heading a citation names.
    pub heading: String,
    /// The heading's text.
    pub title: String,
}

/// Changed code and its citations of one section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodeJson {
    /// The source file.
    pub path: String,
    /// The side `covers`, the citations' lines and their text are of: the
    /// head when the code is there, else the base.
    pub side: Side,
    /// Whether the head has the code.
    pub at_head: AtHead,
    /// The code the citations' comments cover.
    pub covers: CoversJson,
    /// The citations of the section.
    pub citations: Vec<CitedJson>,
    /// The changed lines no nearer citation explains; empty where
    /// [`shown_at`](Self::shown_at) names another stop.
    pub changes: Vec<RunJson>,
    /// The stop that shows the changed lines; always serialized, `null` for
    /// this one.
    pub shown_at: Option<SectionRefJson>,
    /// How many changed lines in the code have a nearer citation, and are
    /// shown with that.
    pub narrower_lines: u32,
}

/// Whether the head of a range has code that changed in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AtHead {
    /// It does.
    There,
    /// It does not.
    Gone,
    /// It cannot be told: the head's file was not analysed, or only in part.
    Unknown,
}

/// One citation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CitedJson {
    /// The line it is on.
    pub line: u32,
    /// What the comment says of the section.
    pub text: String,
}

/// A section, by its name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SectionRefJson {
    /// The document.
    pub document: String,
    /// The heading; always serialized, `null` for the text above the first.
    pub heading: Option<String>,
}

/// A plan document linking a section, from one of its parts or from outside
/// them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkedFromJson {
    /// The document, as `<kind>/<id>`.
    pub document: String,
    /// The number of the part the links are in; always serialized, `null` when
    /// they are in none.
    pub part: Option<u32>,
    /// The links as written, each once, in the order of the document.
    pub links: Vec<String>,
}

/// Consecutive changed lines of one side that belong together.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunJson {
    /// `base` for deleted lines, `head` for added ones.
    pub side: Side,
    /// The first line.
    pub start: u32,
    /// The last line.
    pub end: u32,
    /// The item they are in, where only a citation of the whole file explains
    /// them; always serialized, `null` elsewhere, between items and when the
    /// lines are not shown.
    pub item: Option<String>,
    /// The lines, each with its line feed; always serialized, `null` when
    /// they are not shown.
    pub text: Option<String>,
    /// Whether the last line is the file's last and has no line feed.
    pub no_newline: bool,
}

/// What a tour cannot explain.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotExplainedJson {
    /// The changed lines of code no citation explains, by file.
    pub code: Vec<UnexplainedJson>,
    /// The changed files, or sides of one, that are not analysed.
    pub not_analysed: Vec<NotAnalysedJson>,
    /// The files that changed in another way than by lines.
    pub whole_files: Vec<WholeFileJson>,
    /// The citations at the head that name no section.
    pub broken: Vec<BrokenJson>,
    /// The others of them, which there is no room to show, by file.
    pub more_broken: Vec<MoreBrokenJson>,
    /// The documents the code of the head cites that were not read, changed or
    /// not.
    pub unread: Vec<UnreadJson>,
    /// The sections whose own text changed while no code citing them did.
    pub sections: Vec<UncodedJson>,
    /// The others of them, which there is no room to show, by document.
    pub more_sections: Vec<MoreSectionsJson>,
    /// The files with changed lines only a citation of the whole file
    /// explains.
    pub file_citations: Vec<FileCitationJson>,
    /// The files read in part.
    pub partly_parsed: Vec<PartlyParsedJson>,
    /// The files of the head not searched for citations.
    pub skipped: Vec<SkippedJson>,
}

/// The changed lines of one file no citation explains.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnexplainedJson {
    /// The file.
    pub path: String,
    /// The changed lines, by the innermost item holding them; those of an
    /// added or deleted file as one.
    pub items: Vec<UnexplainedItemJson>,
}

/// The changed lines of one item, or of an added or deleted file, no citation
/// explains.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnexplainedItemJson {
    /// The item, or the file, of kind `file`, when only one side has it;
    /// always serialized, `null` between items.
    pub item: Option<CoversJson>,
    /// The side it is on.
    pub side: Side,
    /// The lines.
    pub changes: Vec<RunJson>,
}

/// The changed lines of a file, or of a side of it, that is not analysed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotAnalysedJson {
    /// The file.
    pub path: String,
    /// Why.
    pub reason: Reason,
    /// How many lines changed.
    pub lines: u32,
    /// The lines, without their text; empty when there is no room to say where
    /// they are.
    pub changes: Vec<RunJson>,
}

/// A file that changed as a whole.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WholeFileJson {
    /// The file.
    pub path: String,
    /// What happened to it.
    pub change: WholeChange,
    /// Where a moved file was; always serialized, `null` for the others.
    pub from: Option<String>,
    /// The object it was at the base, a submodule's commit; always
    /// serialized, `null` when there is none or it is not known.
    pub base: Option<String>,
    /// The object it is at the head; always serialized, `null` when there is
    /// none or it is not known.
    pub head: Option<String>,
}

/// How a file changed as a whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WholeChange {
    /// It has another path and the same content.
    Moved,
    /// It is not text.
    Binary,
    /// It is a submodule.
    Submodule,
    /// An empty file, added or removed.
    Empty,
    /// It may have changed, and cannot be compared.
    Unknown,
}

/// A citation that names no section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrokenJson {
    /// The citation.
    #[serde(flatten)]
    pub citation: CitationJson,
    /// Whether the section was there at the base; always serialized, `null`
    /// when that is not known, as the base's document was not read.
    pub by_this_range: Option<bool>,
}

/// The citations of one file that name no section, by their lines alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MoreBrokenJson {
    /// The file.
    pub path: String,
    /// The lines with such a citation.
    pub lines: Vec<u32>,
}

/// A cited document that was not read. Nothing is known of its sections, so any
/// citation of it may be broken.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnreadJson {
    /// The document.
    pub document: String,
    /// Why: [`TooLarge`](Reason::TooLarge) or
    /// [`TooManyHeadings`](Reason::TooManyHeadings), of either side.
    pub reason: Reason,
    /// How many citations of it the head has.
    pub citations: u32,
}

/// A section whose own text changed, with the code citing it, which did not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UncodedJson {
    /// The document.
    pub document: String,
    /// The heading; always serialized, `null` for the text above the first.
    pub heading: Option<String>,
    /// The heading's text; always serialized, `null` for the text above the
    /// first.
    pub title: Option<String>,
    /// The citations of it at the head.
    pub citations: Vec<CitingJson>,
    /// How many more there are, which there is no room to show.
    pub more_citations: u32,
}

/// The sections of one document that changed without the code citing them, by
/// their names alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MoreSectionsJson {
    /// The document.
    pub document: String,
    /// The heading of each; `null` for the text above the first.
    pub headings: Vec<Option<String>>,
}

/// Code citing a section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CitingJson {
    /// The source file.
    pub path: String,
    /// The line of the citation.
    pub line: u32,
    /// The code its comment covers.
    pub covers: CoversJson,
}

/// A file with changed lines only a citation of the whole file explains.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileCitationJson {
    /// The file.
    pub path: String,
    /// How many lines.
    pub lines: u32,
    /// The sections the citations name.
    pub sections: Vec<SectionRefJson>,
}

/// What the bounds of a tour left out.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OmittedJson {
    /// How many changed files have too many changes to show where each one
    /// belongs, and are among those not analysed.
    pub files: u32,
    /// How many changed lines are without their text.
    pub lines: u32,
    /// How many sections are without their text and the names of those beneath
    /// them.
    pub sections: u32,
    /// How many documents, changed or cited, were not read because there is no
    /// room for their headings.
    pub documents: u32,
    /// The files whose lines were not compared one by one: all between the
    /// first and the last changed line is shown as changed.
    pub undiffed: Vec<String>,
    /// The lists that are cut, and what is not in them.
    pub unlisted: Vec<UnlistedJson>,
}

/// A list that ends where there is no more room for it, by its key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum List {
    /// [`NotExplainedJson::not_analysed`].
    NotAnalysed,
    /// [`NotExplainedJson::whole_files`].
    WholeFiles,
    /// [`NotExplainedJson::more_broken`].
    MoreBroken,
    /// [`NotExplainedJson::unread`].
    Unread,
    /// [`NotExplainedJson::more_sections`].
    MoreSections,
    /// [`NotExplainedJson::partly_parsed`].
    PartlyParsed,
    /// [`NotExplainedJson::skipped`].
    Skipped,
    /// [`OmittedJson::undiffed`].
    Undiffed,
}

/// The end of a list, which there was no room for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnlistedJson {
    /// The list.
    pub list: List,
    /// [`TooManyHeadings`](Reason::TooManyHeadings) for the documents without
    /// room for their headings that are not in
    /// [`not_analysed`](NotExplainedJson::not_analysed). They have a room of
    /// their own there, so they are counted apart from the other files, and
    /// these may be listed between the first and the last of them. Always
    /// serialized, `null` for those others and for every other list.
    pub reason: Option<Reason>,
    /// How many files are not in it: lines for
    /// [`more_broken`](NotExplainedJson::more_broken), and sections for
    /// [`more_sections`](NotExplainedJson::more_sections). A file with two
    /// reasons is one.
    pub count: u32,
    /// How many changed lines the files not in
    /// [`not_analysed`](NotExplainedJson::not_analysed) have; 0 for every
    /// other list.
    pub lines: u32,
    /// The first of them: a path, `<path>:<line>`, `<document>#<heading>`, or
    /// the document alone for the text above its first heading. Where files
    /// are only counted it is their extension. The end of a long one.
    pub first: String,
    /// The last.
    pub last: String,
}
