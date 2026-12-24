//! [`Scan`]: the citations and documents of one revision of a source
//! repository.
//!
//! The revision's files are listed once and read one by one, and only a file
//! that may hold a citation is parsed: reading is cheap next to parsing.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::path::Path;

use rdm_extkit::glob::Pattern;
use rdm_extkit::source::{RevisionError, location};
use rdm_kernel::heading::is_markdown_path;
use rdm_kernel::source::{ListedFile, ListedKind, SourceEntry, SourceListing, SourceRepo};

use crate::citation::{Citation, find, may_cite};
use crate::document::Document;
use crate::error::{Error, Result};
use crate::json::{CoversJson, PartlyParsedJson, Reason, SkippedJson};
use crate::language::{Language, Languages, ParseError};
use crate::outline::{Covered, LineRange, Outline};

/// The largest file a parser is given, in bytes. Source text is not trusted,
/// and a syntax tree takes several hundred times the memory its file does.
pub(crate) const LARGEST: usize = 1024 * 1024;

/// The most that the citations of one file come to in an answer, in bytes.
/// Source text is not trusted, and each of thousands of citations repeats the
/// text it shares with the others and the name of the code around it.
const MOST_CITED: usize = 1024 * 1024;

/// What a citation comes to in an answer beside its own text and names, about.
const ENTRY: usize = 200;

/// One revision of a source repository, as the citations of its code are
/// looked up in it.
pub(crate) struct Scan<'a, S> {
    source: &'a S,
    languages: &'a Languages,
    /// What matches the documents that can be cited.
    documents: &'a Pattern,
    revision: String,
    files: BTreeMap<String, Listed>,
}

/// One file of a revision, as listed.
pub(crate) struct Listed {
    pub(crate) kind: ListedKind,
    /// What names its content, when the repository says.
    pub(crate) id: Option<String>,
    /// The others at its path: names that are not UTF-8 can read the same.
    also: Vec<Listed>,
}

impl Listed {
    /// Every file at the path, this one first.
    pub(crate) fn all(&self) -> impl Iterator<Item = &Listed> {
        std::iter::once(self).chain(&self.also)
    }
}

/// The bytes of a listed file.
pub(crate) struct Content {
    pub(crate) bytes: Vec<u8>,
    /// Whether they were read by the path, so that it is the file's name.
    pub(crate) named: bool,
}

/// One citation with the code its comment covers.
pub(crate) struct Found {
    pub(crate) path: String,
    pub(crate) citation: Citation,
    /// That code in the file's outline.
    pub(crate) covered: Covered,
    pub(crate) covers: CoversJson,
}

/// An analysed file: its outline, and its citations by line.
pub(crate) struct Code {
    pub(crate) outline: Outline,
    pub(crate) found: Vec<Found>,
}

/// What reading one file gave.
enum Read {
    /// Nothing: it was not analysed.
    Skipped(Reason),
    /// Its citations, and the first line the parser could not read.
    Analysed(Vec<Found>, Option<u32>),
}

/// Everything found in one or more files. Their paths are borrowed: a revision
/// may have any number of files that are only counted.
#[derive(Default)]
pub(crate) struct Findings<'s> {
    /// The citations, by path and line.
    pub(crate) citations: Vec<Found>,
    /// The files read in part, with the first line not understood.
    pub(crate) partly_parsed: Vec<(&'s str, u32)>,
    skipped: BTreeMap<(Reason, Option<String>), Vec<&'s str>>,
}

impl<'a, S: SourceRepo> Scan<'a, S> {
    /// The files of `source` at the commit `revision`, which `input` names.
    pub(crate) fn open(
        source: &'a S,
        languages: &'a Languages,
        documents: &'a Pattern,
        revision: String,
        input: &'static str,
    ) -> Result<Scan<'a, S>> {
        let files = match source.list_at(&revision, "")? {
            SourceListing::Files(files) => files,
            SourceListing::RevMissing => {
                return Err(RevisionError::Missing {
                    rev: revision,
                    location: location(source),
                    input,
                }
                .into());
            }
            // The root is always a directory; an empty commit may be
            // reported as having none.
            SourceListing::PathMissing | SourceListing::NotADirectory => Vec::new(),
        };
        let mut listed: BTreeMap<String, Listed> = BTreeMap::new();
        for ListedFile { path, kind, id } in files {
            let also = Vec::new();
            let file = Listed { kind, id, also };
            match listed.entry(path) {
                Entry::Vacant(entry) => {
                    entry.insert(file);
                }
                Entry::Occupied(mut entry) => entry.get_mut().also.push(file),
            }
        }
        Ok(Scan {
            source,
            languages,
            documents,
            revision,
            files: listed,
        })
    }

    /// The full SHA of the revision.
    pub(crate) fn revision(&self) -> &str {
        &self.revision
    }

    /// Refuses `path` unless it names a file of the revision.
    pub(crate) fn check_file(&self, path: &str) -> Result<()> {
        let named = path.strip_suffix('/').unwrap_or(path);
        let beneath = format!("{named}/");
        let what = match self.files.get(named).map(|file| file.kind) {
            Some(ListedKind::File) if named == path => return Ok(()),
            Some(ListedKind::Symlink) => "a symlink",
            Some(ListedKind::Gitlink) => "a submodule",
            _ if self
                .files
                .range(beneath.clone()..)
                .next()
                .is_some_and(|(file, _)| file.starts_with(&beneath)) =>
            {
                "a directory"
            }
            _ => {
                return Err(Error::FileMissing {
                    path: path.to_string(),
                    revision: self.revision.clone(),
                });
            }
        };
        Err(Error::NotAFile {
            path: path.to_string(),
            what,
        })
    }

    /// The paths of the documents that can be cited, in order.
    pub(crate) fn documents(&self) -> impl Iterator<Item = &str> {
        self.files
            .iter()
            .filter(|(path, file)| self.is_document(path, file.kind))
            .map(|(path, _)| path.as_str())
    }

    fn is_document(&self, path: &str, kind: ListedKind) -> bool {
        kind == ListedKind::File && is_markdown_path(path) && self.documents.matches(path)
    }

    /// The document at `path`; `None` when the revision has no such document.
    pub(crate) fn document(&self, path: &str) -> Result<Option<Document>> {
        let content = self.document_content(path)?;
        Ok(content.map(|content| Document::new(&String::from_utf8_lossy(&content))))
    }

    /// The bytes of the document at `path`; `None` when the revision has no
    /// such document.
    pub(crate) fn document_content(&self, path: &str) -> Result<Option<Vec<u8>>> {
        match self.document_name(path) {
            Some(path) => self.content(path),
            None => Ok(None),
        }
    }

    /// `path` as the listing has it, when a document that can be cited is
    /// there.
    pub(crate) fn document_name(&self, path: &str) -> Option<&str> {
        let (name, file) = self.files.get_key_value(path)?;
        self.is_document(name, file.kind).then_some(name)
    }

    /// The files, submodules and symlinks of the revision, by path.
    pub(crate) fn files(&self) -> &BTreeMap<String, Listed> {
        &self.files
    }

    /// What every source file of the revision holds, of its citations the
    /// `wanted` ones.
    pub(crate) fn all(&self, wanted: impl Fn(&Citation) -> bool) -> Result<Findings<'_>> {
        let mut citations = Vec::new();
        let findings = self.search(wanted, |found| {
            citations.push(found);
            Ok(())
        })?;
        Ok(Findings {
            citations,
            ..findings
        })
    }

    /// [`Scan::all`], but each citation is given to `each`, and not kept.
    pub(crate) fn search(
        &self,
        wanted: impl Fn(&Citation) -> bool,
        mut each: impl FnMut(Found) -> Result<()>,
    ) -> Result<Findings<'_>> {
        let mut findings = Findings::default();
        for (path, file) in &self.files {
            // docs/specs/plan-data/citations.md#which-files-are-read
            // A link's target is read under its own path, and a submodule is
            // another repository.
            let files = file.all().filter(|file| file.kind == ListedKind::File);
            let files = files.count();
            if files > 0 && !is_markdown_path(path) {
                let mut read = self.read(path, &wanted)?;
                if let Read::Analysed(found, _) = &mut read {
                    std::mem::take(found).into_iter().try_for_each(&mut each)?;
                }
                findings.add(path, read);
                // No more than one of them has the path as its name.
                for _ in 1..files {
                    findings.add(path, Read::Skipped(Reason::NameNotText));
                }
            }
        }
        Ok(findings)
    }

    /// What the file at `path` holds, and why it was not analysed when it was
    /// not.
    pub(crate) fn one<'p>(&self, path: &'p str) -> Result<(Findings<'p>, Option<Reason>)> {
        let mut findings = Findings::default();
        if is_markdown_path(path) {
            return Ok((findings, Some(Reason::Markdown)));
        }
        let read = self.read(path, |_| true)?;
        let skipped = match &read {
            Read::Skipped(reason) => Some(*reason),
            Read::Analysed(..) => None,
        };
        findings.add(path, read);
        Ok((findings, skipped))
    }

    fn read(&self, path: &str, wanted: impl Fn(&Citation) -> bool) -> Result<Read> {
        let Some(language) = self.languages.for_path(path) else {
            return Ok(Read::Skipped(Reason::NoLanguage));
        };
        let Some(content) = self.content(path)? else {
            return Ok(Read::Skipped(Reason::NameNotText));
        };
        let Ok(text) = String::from_utf8(content) else {
            return Ok(Read::Skipped(Reason::NotText));
        };
        if !may_cite(&text, self.documents) {
            return Ok(Read::Analysed(Vec::new(), None));
        }
        Ok(match self.analyse(path, language, &text, wanted)? {
            Ok(Code { outline, found }) => Read::Analysed(found, outline.first_error()),
            Err(reason) => Read::Skipped(reason),
        })
    }

    /// The outline of the file `text` at `path` and all its citations, or why
    /// it is not analysed. It is even when nothing in it is a citation.
    pub(crate) fn code(
        &self,
        path: &str,
        text: &[u8],
    ) -> Result<std::result::Result<Code, Reason>> {
        let Some(language) = self.languages.for_path(path) else {
            return Ok(Err(Reason::NoLanguage));
        };
        match std::str::from_utf8(text) {
            Ok(text) => self.analyse(path, language, text, |_| true),
            Err(_) => Ok(Err(Reason::NotText)),
        }
    }

    fn analyse(
        &self,
        path: &str,
        language: &dyn Language,
        text: &str,
        wanted: impl Fn(&Citation) -> bool,
    ) -> Result<std::result::Result<Code, Reason>> {
        if text.len() > LARGEST {
            return Ok(Err(Reason::TooLarge));
        }
        let parsed = match language.parse(text) {
            Err(ParseError::TooComplex) => return Ok(Err(Reason::TooComplex)),
            parsed => parsed?,
        };
        let outline = Outline::new(text, parsed, language.separator());
        Ok(match self.cited(path, &outline, wanted) {
            Some(found) => Ok(Code { outline, found }),
            None => Err(Reason::TooManyCitations),
        })
    }

    /// The `wanted` citations in the comments of `outline`, that of the file
    /// at `path`; `None` when all of the file's citations, wanted or not, come
    /// to more than [`MOST_CITED`].
    fn cited(
        &self,
        path: &str,
        outline: &Outline,
        wanted: impl Fn(&Citation) -> bool,
    ) -> Option<Vec<Found>> {
        let mut found = Vec::new();
        let mut room = MOST_CITED;
        for placed in outline.comments() {
            let (kind, name, lines) = match placed.covers {
                Covered::File => (
                    "file",
                    path,
                    LineRange {
                        start: 1,
                        end: outline.line_count(),
                    },
                ),
                Covered::Item(index) => {
                    let item = &outline.items()[index];
                    (item.kind.as_str(), item.name.as_str(), item.lines)
                }
            };
            for citation in find(&placed.comment.lines, self.documents) {
                let Citation {
                    document,
                    heading,
                    text,
                    ..
                } = &citation;
                let size = [path, document, heading, text, name].map(str::len);
                room = room.checked_sub(ENTRY + size.iter().sum::<usize>())?;
                if wanted(&citation) {
                    found.push(Found {
                        path: path.to_string(),
                        citation,
                        covered: placed.covers,
                        covers: CoversJson {
                            kind: kind.to_string(),
                            name: name.to_string(),
                            lines,
                        },
                    });
                }
            }
        }
        Some(found)
    }

    /// The bytes of the file or symlink at `path`, one the listing names;
    /// `None` when it cannot be read under that name, which is so for one
    /// whose name is not UTF-8.
    pub(crate) fn content(&self, path: &str) -> Result<Option<Vec<u8>>> {
        Ok(match self.source.read_at(&self.revision, path)? {
            SourceEntry::Blob(bytes) => Some(bytes),
            _ => None,
        })
    }

    /// The bytes of `file`, one the listing has at `path`: by that name when it
    /// is its own and of no other, else by what names its content. `None` when
    /// the repository cannot read it so either.
    pub(crate) fn content_of(&self, path: &str, file: &Listed) -> Result<Option<Content>> {
        let alone = self.files.get(path).is_some_and(|at| at.also.is_empty());
        let by_name = if alone { self.content(path)? } else { None };
        let named = by_name.is_some();
        let bytes = match (by_name, &file.id) {
            (Some(bytes), _) => Some(bytes),
            (None, Some(id)) => self.source.read_object(id)?,
            (None, None) => None,
        };
        Ok(bytes.map(|bytes| Content { bytes, named }))
    }
}

impl<'s> Findings<'s> {
    fn add(&mut self, path: &'s str, read: Read) {
        match read {
            Read::Skipped(reason) => {
                let extension = Path::new(path)
                    .extension()
                    .and_then(|extension| extension.to_str())
                    .map(str::to_ascii_lowercase);
                self.skipped
                    .entry((reason, extension))
                    .or_default()
                    .push(path);
            }
            Read::Analysed(citations, first_error) => {
                self.citations.extend(citations);
                self.partly_parsed
                    .extend(first_error.map(|line| (path, line)));
            }
        }
    }

    /// The files read in part, as JSON.
    pub(crate) fn read_in_part(&self) -> Vec<PartlyParsedJson> {
        let files = self.partly_parsed.iter();
        files
            .map(|&(path, line)| PartlyParsedJson {
                path: path.to_string(),
                line,
            })
            .collect()
    }

    /// The files not analysed, by reason and extension, with their paths
    /// under `with_paths`.
    pub(crate) fn not_analysed(&self, with_paths: bool) -> Vec<SkippedJson> {
        self.skipped
            .iter()
            .map(|((reason, extension), paths)| SkippedJson {
                reason: *reason,
                extension: extension.clone(),
                count: paths.len(),
                paths: with_paths.then(|| paths.iter().map(|path| path.to_string()).collect()),
            })
            .collect()
    }
}
