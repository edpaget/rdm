//! The three lookups, over one revision of a source repository.

use std::collections::{BTreeMap, BTreeSet};

use rdm_extkit::glob::{Pattern, queried_path};
use rdm_kernel::heading::is_markdown_path;
use rdm_kernel::source::SourceRepo;

use crate::document::Document;
use crate::error::{Error, Result};
use crate::json::{Broken, CitationJson, FromJson, ListJson, SectionJson, TargetJson, ToJson};
use crate::outline::LineRange;
use crate::scan::{Found, Scan};

/// A document, or one section of it, as `citation.to` is asked about it.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Target {
    document: String,
    heading: Option<String>,
}

impl Target {
    /// Reads `<document>[#<heading>]`, a document `documents` matches.
    pub(crate) fn parse(raw: &str, documents: &Pattern) -> Result<Target> {
        let (path, heading) = match raw.split_once('#') {
            Some((_, "")) => {
                return Err(Error::InvalidPath {
                    path: raw.to_string(),
                    reason: "names no heading after its `#`".to_string(),
                });
            }
            Some((path, heading)) => (path, Some(heading.to_string())),
            None => (raw, None),
        };
        let document = queried_path(path)?;
        let names_a_file = is_markdown_path(&document) && !document.ends_with('/');
        if !names_a_file || !documents.matches(&document) {
            return Err(Error::NotADocument {
                path: document,
                documents: documents.as_str().to_string(),
            });
        }
        Ok(Target { document, heading })
    }
}

/// The documents looked up so far.
pub(crate) struct Sections<'s, 'a, S> {
    scan: &'s Scan<'a, S>,
    documents: BTreeMap<String, Option<Document>>,
}

impl<'s, 'a, S: SourceRepo> Sections<'s, 'a, S> {
    pub(crate) fn new(scan: &'s Scan<'a, S>) -> Sections<'s, 'a, S> {
        Sections {
            scan,
            documents: BTreeMap::new(),
        }
    }

    /// The document at `path`; `None` when there is no such document.
    pub(crate) fn of(&mut self, path: &str) -> Result<Option<&Document>> {
        if !self.documents.contains_key(path) {
            let document = self.scan.document(path)?;
            self.documents.insert(path.to_string(), document);
        }
        Ok(self.documents[path].as_ref())
    }

    /// `found` with the section it names.
    pub(crate) fn resolve(&mut self, found: Found) -> Result<CitationJson> {
        let document = self.of(&found.citation.document)?;
        Ok(resolved(found, document))
    }
}

/// The text of `heading` in `document`, or why there is none.
fn title(document: Option<&Document>, heading: &str) -> std::result::Result<String, Broken> {
    let document = document.ok_or(Broken::DocumentMissing)?;
    document
        .find(heading)
        .and_then(|section| document.heading(section))
        .map(|found| found.text.clone())
        .ok_or(Broken::HeadingMissing)
}

/// `found` with the section it names in `document`, the one it cites; `None`
/// when there is no such document.
pub(crate) fn resolved(found: Found, document: Option<&Document>) -> CitationJson {
    let Found {
        path,
        citation,
        covers,
        ..
    } = found;
    let title = title(document, &citation.heading);
    CitationJson {
        path,
        line: citation.line,
        broken: title.as_ref().err().copied(),
        title: title.ok(),
        document: citation.document,
        heading: citation.heading,
        text: citation.text.to_string(),
        covers,
    }
}

/// The citations of `target`.
pub(crate) fn to<S: SourceRepo>(
    scan: &Scan<'_, S>,
    documents: &Pattern,
    target: Target,
) -> Result<ToJson> {
    let mut sections = Sections::new(scan);
    let Target { document, heading } = target;
    let title = match &heading {
        Some(heading) => title(sections.of(&document)?, heading).map(Some),
        None => sections
            .of(&document)?
            .map(|_| None)
            .ok_or(Broken::DocumentMissing),
    };
    let mut findings = scan.all(|citation| {
        citation.document == document
            && heading
                .as_ref()
                .is_none_or(|heading| *heading == citation.heading)
    })?;
    let citations = std::mem::take(&mut findings.citations)
        .into_iter()
        .map(|found| sections.resolve(found))
        .collect::<Result<_>>()?;
    Ok(ToJson {
        revision: scan.revision().to_string(),
        documents: documents.as_str().to_string(),
        target: TargetJson {
            document,
            heading,
            broken: title.as_ref().err().copied(),
            title: title.ok().flatten(),
        },
        citations,
        not_analysed: findings.not_analysed(false),
        partly_parsed: findings.read_in_part(),
    })
}

/// What the source file `path` cites.
pub(crate) fn from<S: SourceRepo>(
    scan: &Scan<'_, S>,
    documents: &Pattern,
    path: &str,
) -> Result<FromJson> {
    let path = queried_path(path)?;
    scan.check_file(&path)?;
    let (findings, not_analysed) = scan.one(&path)?;
    let partly_parsed = findings.read_in_part();
    let mut sections = Sections::new(scan);
    let citations = findings
        .citations
        .into_iter()
        .map(|found| sections.resolve(found))
        .collect::<Result<_>>()?;
    Ok(FromJson {
        revision: scan.revision().to_string(),
        documents: documents.as_str().to_string(),
        path,
        not_analysed,
        citations,
        partly_parsed,
    })
}

/// Every citation, and the sections none names.
pub(crate) fn list<S: SourceRepo>(scan: &Scan<'_, S>, documents: &Pattern) -> Result<ListJson> {
    let mut findings = scan.all(|_| true)?;
    let mut sections = Sections::new(scan);
    let citations: Vec<CitationJson> = std::mem::take(&mut findings.citations)
        .into_iter()
        .map(|found| sections.resolve(found))
        .collect::<Result<_>>()?;
    let cited: BTreeSet<(&str, &str)> = citations
        .iter()
        .map(|citation| (citation.document.as_str(), citation.heading.as_str()))
        .collect();
    let mut uncited = Vec::new();
    for document in scan.documents() {
        for heading in sections.of(document)?.map_or(&[][..], Document::headings) {
            // No citation can name a heading without a slug.
            if heading.slug.is_empty() || cited.contains(&(document, heading.slug.as_str())) {
                continue;
            }
            uncited.push(SectionJson {
                document: document.to_string(),
                heading: heading.slug.clone(),
                title: heading.text.clone(),
                lines: LineRange {
                    start: heading.lines.0,
                    end: heading.lines.1,
                },
            });
        }
    }
    Ok(ListJson {
        revision: scan.revision().to_string(),
        documents: documents.as_str().to_string(),
        uncited,
        citations,
        not_analysed: findings.not_analysed(true),
        partly_parsed: findings.read_in_part(),
    })
}
