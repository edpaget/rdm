//! [`tour`]: the changes of one range in the order of the documents they
//! belong to.
//!
//! The changed files are read one at a time and only the places of their
//! changed lines kept ([`Gathered`]). What the output limit has room for is
//! read again at the end, so a tour never holds more source text than it
//! shows.

use std::collections::{BTreeMap, HashMap, HashSet};

use rdm_kernel::source::SourceRepo;

use crate::changed::{ChangedFile, changed_files};
use crate::diff::{BUDGET, Side, beyond};
use crate::error::Result;
use crate::gather::{Gathered, Place, Section, Shown, Unexplained};
use crate::json::{CitationJson, PartlyParsedJson};
use crate::outline::{Covered, LineRange};
use crate::scan::Scan;
use crate::tour_json::{
    BrokenJson, CitingJson, CodeJson, FileCitationJson, NotAnalysedJson, NotExplainedJson,
    OmittedJson, SectionRefJson, StopJson, SubsectionJson, TourJson, UncodedJson,
    UnexplainedItemJson, UnexplainedJson,
};

/// The most section and changed text one tour has, in bytes.
const OUTPUT: usize = 4 * 1024 * 1024;

/// The changes from `base` to `head`, without the plan documents that link
/// the sections: `linked_from` is `null` everywhere.
pub(crate) fn tour<S: SourceRepo>(
    base: &Scan<'_, S>,
    head: &Scan<'_, S>,
    documents: &str,
    note: Option<String>,
) -> Result<TourJson> {
    let (files, whole_files) = changed_files(base, head)?;
    let costs: Vec<u64> = files.iter().map(|file| file.cost).collect();
    let undiffed = beyond(&costs, BUDGET);
    let mut gathered = Gathered::new(base, head);
    for (at, file) in files.iter().enumerate() {
        gathered.add(at, file, undiffed.binary_search(&at).is_err())?;
    }

    let mut findings = head.all(|_| true)?;
    let citations: Vec<CitationJson> = std::mem::take(&mut findings.citations)
        .into_iter()
        .map(|found| gathered.head_sections.resolve(found))
        .collect::<Result<_>>()?;
    let mut partly_parsed = std::mem::take(&mut gathered.partly_parsed);
    let searched = std::mem::take(&mut findings.partly_parsed);
    partly_parsed.extend(searched.into_iter().map(|file| (file.path, file.line)));

    let (texts, mut omitted) = texts(&mut gathered, &files)?;
    omitted.undiffed = undiffed.iter().map(|&at| files[at].path.clone()).collect();
    let sections = uncoded(&mut gathered, &citations)?;
    let file_citations = file_citations(&mut gathered, &files)?;
    let stops = stops(&mut gathered, &files, texts)?;
    let mut broken = Vec::new();
    for citation in citations {
        if citation.broken.is_some() {
            let was = gathered.document(Side::Base, &citation.document)?;
            let was = was.and_then(|document| document.find(&citation.heading));
            broken.push(BrokenJson {
                by_this_range: was.is_some(),
                citation,
            });
        }
    }

    let Gathered {
        mut runs,
        unexplained,
        not_analysed,
        ..
    } = gathered;
    let mut taken =
        |ids: Vec<usize>| -> Vec<_> { ids.into_iter().map(|run| runs[run].take()).collect() };
    let code = unexplained
        .into_iter()
        .map(|(file, items)| UnexplainedJson {
            path: files[file].path.clone(),
            items: items
                .into_iter()
                .map(|Unexplained { item, side, runs }| UnexplainedItemJson {
                    item,
                    side,
                    changes: taken(runs),
                })
                .collect(),
        })
        .collect();
    let not_analysed = not_analysed
        .into_iter()
        .map(|((file, reason), runs)| NotAnalysedJson {
            path: files[file].path.clone(),
            reason,
            changes: taken(runs),
        })
        .collect();
    Ok(TourJson {
        base: base.revision().to_string(),
        head: head.revision().to_string(),
        note,
        documents: documents.to_string(),
        links_note: None,
        stops,
        not_explained: NotExplainedJson {
            code,
            not_analysed,
            whole_files,
            broken,
            sections,
            file_citations,
            partly_parsed: partly_parsed
                .into_iter()
                .map(|(path, line)| PartlyParsedJson { path, line })
                .collect(),
            skipped: findings.not_analysed(false),
        },
        omitted,
    })
}

/// Reads the text a tour has room for, in its order: that of a section, its
/// changes, those of the code, and at last what nothing explains. Returns the
/// sections', and how much was left out.
fn texts<S: SourceRepo>(
    gathered: &mut Gathered<'_, '_, S>,
    files: &[ChangedFile],
) -> Result<(HashMap<Place, String>, OmittedJson)> {
    let mut omitted = OmittedJson::default();
    let mut room = OUTPUT;
    let mut fits = |bytes: usize| {
        let rest = room.checked_sub(bytes);
        room = rest.unwrap_or(room);
        rest.is_some()
    };

    let mut sections: BTreeMap<(String, Side), Vec<(usize, Place)>> = BTreeMap::new();
    let mut chosen: Vec<usize> = Vec::new();
    let mut choose = |runs: &[usize],
                      gathered: &Gathered<'_, '_, S>,
                      fits: &mut dyn FnMut(usize) -> bool,
                      omitted: &mut OmittedJson| {
        for &run in runs {
            if fits(gathered.runs[run].bytes) {
                chosen.push(run);
            } else {
                omitted.lines += gathered.runs[run].count();
            }
        }
    };
    let mut seen: HashSet<usize> = HashSet::new();
    let places: Vec<Place> = gathered.shown.keys().cloned().collect();
    for place in places {
        let Section { side, number, .. } = gathered.section(&place)?;
        let own = gathered
            .document(side, &place.document)?
            .and_then(|document| document.own_text(number));
        if fits(own.map_or(0, |own| own.bytes)) {
            let of = (place.document.clone(), side);
            let wanted = sections.entry(of).or_default();
            wanted.push((number, place.clone()));
        } else {
            omitted.sections += 1;
        }
        let Shown { runs, entries } = &gathered.shown[&place];
        choose(runs, gathered, &mut fits, &mut omitted);
        for &entry in entries {
            if seen.insert(entry) {
                let runs = &gathered.entries[entry].runs;
                choose(runs, gathered, &mut fits, &mut omitted);
            }
        }
    }
    for (_, items) in &gathered.unexplained {
        for item in items {
            choose(&item.runs, gathered, &mut fits, &mut omitted);
        }
    }

    let mut texts = HashMap::new();
    for ((document, side), wanted) in sections {
        let numbers = wanted.iter().map(|(number, _)| *number).collect();
        let mut found = gathered.section_texts(side, &document, &numbers)?;
        for (number, place) in wanted {
            texts.insert(place, found.remove(&number).unwrap_or_default());
        }
    }
    let of = |run: usize, gathered: &Gathered<'_, '_, S>| {
        let run = &gathered.runs[run];
        (run.file, run.side)
    };
    chosen.sort_unstable_by_key(|&run| (of(run, gathered), run));
    for start in 0..chosen.len() {
        let (file, side) = of(chosen[start], gathered);
        if start > 0 && of(chosen[start - 1], gathered) == (file, side) {
            continue;
        }
        let end = chosen.partition_point(|&run| of(run, gathered) <= (file, side));
        gathered.run_texts(side, &files[file].path, &chosen[start..end])?;
    }
    Ok((texts, omitted))
}

/// The name of the section at `place`, and its heading's text.
fn name<S: SourceRepo>(
    gathered: &mut Gathered<'_, '_, S>,
    place: &Place,
) -> Result<(SectionRefJson, Option<String>)> {
    let Section { side, number, .. } = gathered.section(place)?;
    let heading = gathered
        .document(side, &place.document)?
        .and_then(|document| document.heading(number));
    Ok((
        SectionRefJson {
            document: place.document.clone(),
            heading: heading.map(|heading| heading.slug.clone()),
        },
        heading.map(|heading| heading.text.clone()),
    ))
}

/// The stops, whose sections' text is in `texts`.
fn stops<S: SourceRepo>(
    gathered: &mut Gathered<'_, '_, S>,
    files: &[ChangedFile],
    mut texts: HashMap<Place, String>,
) -> Result<Vec<StopJson>> {
    let mut stops = Vec::with_capacity(gathered.shown.len());
    // The sections beneath each one of the last document, by side.
    let mut beneath: HashMap<Side, Vec<Vec<usize>>> = HashMap::new();
    let mut last = String::new();
    // Where the changes of the code that has some are shown.
    let mut shown_at: HashMap<usize, SectionRefJson> = HashMap::new();
    let places: Vec<Place> = gathered.shown.keys().cloned().collect();
    for place in places {
        if last != place.document {
            beneath.clear();
            last.clone_from(&place.document);
        }
        let Section {
            status,
            side,
            number,
        } = gathered.section(&place)?;
        let (name, title) = name(gathered, &place)?;
        let Shown { runs, entries } = gathered.shown.remove(&place).unwrap_or_default();
        let mut code = Vec::with_capacity(entries.len());
        for at in entries {
            let entry = &mut gathered.entries[at];
            let changes = std::mem::take(&mut entry.runs);
            code.push(CodeJson {
                path: files[entry.file].path.clone(),
                side: entry.side,
                at_head: entry.at_head,
                covers: entry.covers.clone(),
                citations: entry.cited.remove(&place).unwrap_or_default(),
                shown_at: shown_at.get(&at).cloned(),
                narrower_lines: entry.narrower,
                changes: changes
                    .iter()
                    .map(|&run| gathered.runs[run].take())
                    .collect(),
            });
            if !changes.is_empty() {
                shown_at.insert(at, name.clone());
            }
        }
        let text_changes = runs.iter().map(|&run| gathered.runs[run].take()).collect();
        let Some(document) = gathered.document(side, &place.document)? else {
            continue;
        };
        let beneath = beneath
            .entry(side)
            .or_insert_with(|| document.subsections());
        stops.push(StopJson {
            document: name.document,
            heading: name.heading,
            title,
            status,
            lines: document
                .own_text(number)
                .map_or(LineRange { start: 0, end: 0 }, |own| own.lines),
            text: texts.remove(&place),
            subsections: beneath[number]
                .iter()
                .filter_map(|&number| document.heading(number))
                .map(|heading| SubsectionJson {
                    heading: heading.slug.clone(),
                    title: heading.text.clone(),
                })
                .collect(),
            text_changes,
            code,
            linked_from: None,
        });
    }
    Ok(stops)
}

/// The sections whose own text changed while no code citing them did, with
/// their citations among those of the head.
fn uncoded<S: SourceRepo>(
    gathered: &mut Gathered<'_, '_, S>,
    citations: &[CitationJson],
) -> Result<Vec<UncodedJson>> {
    let mut citing: HashMap<(&str, &str), Vec<&CitationJson>> = HashMap::new();
    for citation in citations {
        let section = (citation.document.as_str(), citation.heading.as_str());
        citing.entry(section).or_default().push(citation);
    }
    let places: Vec<Place> = gathered
        .shown
        .iter()
        .filter(|(_, shown)| shown.entries.is_empty())
        .map(|(place, _)| place.clone())
        .collect();
    places
        .iter()
        .map(|place| {
            let (SectionRefJson { document, heading }, title) = name(gathered, place)?;
            let citations = heading
                .as_deref()
                .and_then(|heading| citing.get(&(document.as_str(), heading)))
                .into_iter()
                .flatten()
                .map(|citation| CitingJson {
                    path: citation.path.clone(),
                    line: citation.line,
                    covers: citation.covers.clone(),
                })
                .collect();
            Ok(UncodedJson {
                document,
                heading,
                title,
                citations,
            })
        })
        .collect()
}

/// The files with lines only a citation of the whole file explains.
fn file_citations<S: SourceRepo>(
    gathered: &mut Gathered<'_, '_, S>,
    files: &[ChangedFile],
) -> Result<Vec<FileCitationJson>> {
    let mut found = Vec::new();
    for entry in &gathered.entries {
        if entry.covered == Covered::File && !entry.runs.is_empty() {
            let lines = entry.runs.iter().map(|&run| gathered.runs[run].count());
            let places: Vec<Place> = entry.cited.keys().cloned().collect();
            found.push((entry.file, lines.sum(), places));
        }
    }
    found
        .into_iter()
        .map(|(file, lines, places)| {
            Ok(FileCitationJson {
                path: files[file].path.clone(),
                lines,
                sections: places
                    .iter()
                    .map(|place| Ok(name(gathered, place)?.0))
                    .collect::<Result<_>>()?,
            })
        })
        .collect()
}
