//! [`tour`]: the changes of one range in the order of the documents they
//! belong to.
//!
//! The changed files are read one at a time and only the places of their
//! changed lines kept ([`Gathered`]). What the output limit has room for is
//! read again at the end, so a tour never holds more source text than it
//! shows. What else it says of a change is limited too, to what
//! [`room`](crate::room) there is, but for the names of what changed.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

use rdm_kernel::source::SourceRepo;

use crate::changed::{ChangedFile, changed_files};
use crate::diff::{BUDGET, Side, beyond};
use crate::error::Result;
use crate::gather::{Gathered, Held, Place, Section, Shown, Unexplained};
use crate::json::PartlyParsedJson;
use crate::outline::{Covered, LineRange};
use crate::room::{
    LIST, MARKUP, NUMBERS, Room, TEXT, Undiffed, broken_size, citing_size, listed, spelled,
};
use crate::scan::{Findings, Scan};
use crate::tour_json::{
    BrokenJson, CitingJson, CodeJson, FileCitationJson, LinesJson, MoreBrokenJson,
    MoreSectionsJson, NotExplainedJson, OmittedJson, SectionRefJson, StopJson, TourJson,
    UncodedJson, UnexplainedItemJson, UnexplainedJson,
};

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
    let mut gathered = Gathered::new(base, head, &whole_files);
    for (at, file) in files.iter().enumerate() {
        gathered.add(at, file, undiffed.binary_search(&at).is_err())?;
    }

    let (texts, mut omitted) = texts(&mut gathered, &files)?;
    omitted.files = gathered.unplaced;
    let (mut sections, more_sections) = uncoded(&mut gathered)?;
    let Cited {
        broken,
        more_broken,
        citing,
        findings,
    } = cited(&mut gathered, &sections)?;
    for (section, Citing { shown, more }) in sections.iter_mut().zip(citing) {
        section.citations = shown;
        section.more_citations = more;
    }
    let file_citations = file_citations(&mut gathered, &files)?;
    let stops = stops(&mut gathered, &files, texts)?;

    let Gathered {
        mut runs,
        unexplained,
        not_analysed,
        partly_parsed: mut read_in_part,
        ..
    } = gathered;
    let skipped = findings.not_analysed(false);
    let searched = findings.partly_parsed.into_iter();
    read_in_part.extend(searched.map(|file| (file.path, file.line)));

    let unlisted = &mut omitted.unlisted;
    let read_in_part = read_in_part.into_iter();
    let partly_parsed = listed(
        read_in_part.map(|(path, line)| PartlyParsedJson { path, line }),
        unlisted,
    );
    let skipped = listed(skipped, unlisted);
    let undiffed = undiffed.iter().map(|&at| files[at].path.to_string());
    let undiffed = listed(undiffed.map(Undiffed), unlisted);
    omitted.undiffed = undiffed.into_iter().map(|Undiffed(path)| path).collect();

    let mut taken =
        |ids: Vec<usize>| -> Vec<_> { ids.into_iter().map(|run| runs[run].take()).collect() };
    let code = unexplained
        .into_iter()
        .map(|(file, items)| UnexplainedJson {
            path: files[file].path.to_string(),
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
            more_broken,
            sections,
            more_sections,
            file_citations,
            partly_parsed,
            skipped,
        },
        omitted,
    })
}

/// Reads the text a tour has room for, in its order: that of a section, its
/// changes, those of the code, and at last what nothing explains. Returns the
/// sections', without the lines that changed, and how much was left out.
fn texts<S: SourceRepo>(
    gathered: &mut Gathered<'_, '_, S>,
    files: &[ChangedFile<'_>],
) -> Result<(HashMap<Place, Vec<LinesJson>>, OmittedJson)> {
    let mut omitted = OmittedJson::default();
    let mut room = Room::new(TEXT);
    let mut fits = |bytes: usize| room.take(bytes);

    // By document and side.
    let mut sections = BTreeMap::new();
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
        // docs/tours.md#bounds
        // "Text": a changed line takes its room once, with its run.
        let runs = gathered.shown[&place].runs.iter();
        let runs = runs.map(|&run| &gathered.runs[run]);
        let changed = runs.filter(|run| run.side == side).map(Held::text_bytes);
        let own = own.map_or(0, |own| own.bytes);
        let own = own.saturating_sub(changed.sum());
        let beneath = gathered.subsections(side, &place.document, number)?;
        let names = beneath
            .iter()
            .map(|section| NUMBERS + 2 * spelled(&section.heading) + spelled(&section.title));
        if fits(own + names.sum::<usize>()) {
            let of = (Rc::clone(&place.document), side);
            let wanted = sections.entry(of).or_insert_with(Vec::new);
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
        let runs = wanted.iter().flat_map(|(_, of)| &gathered.shown[of].runs);
        let runs = runs.map(|&run| &gathered.runs[run]);
        let changed = runs.filter(|run| run.side == side).map(|run| run.lines);
        let mut changed: Vec<LineRange> = changed.collect();
        changed.sort_unstable_by_key(|lines| lines.start);
        let mut found = gathered.section_texts(side, &document, &numbers, &changed)?;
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
        gathered.run_texts(side, files[file].path, &chosen[start..end])?;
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
            document: place.document.to_string(),
            heading: heading.map(|heading| heading.slug.clone()),
        },
        heading.map(|heading| heading.text.clone()),
    ))
}

/// The stops, whose sections' text is in `texts`.
fn stops<S: SourceRepo>(
    gathered: &mut Gathered<'_, '_, S>,
    files: &[ChangedFile<'_>],
    mut texts: HashMap<Place, Vec<LinesJson>>,
) -> Result<Vec<StopJson>> {
    let mut stops = Vec::with_capacity(gathered.shown.len());
    // Where the changes of the code that has some are shown.
    let mut shown_at: HashMap<usize, SectionRefJson> = HashMap::new();
    let places: Vec<Place> = gathered.shown.keys().cloned().collect();
    for place in places {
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
                path: files[entry.file].path.to_string(),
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
        let text_changes = match gathered.is_unplaced(&place) {
            true => None,
            false => Some(runs.iter().map(|&run| gathered.runs[run].take()).collect()),
        };
        let own = gathered
            .document(side, &place.document)?
            .and_then(|document| document.own_text(number));
        let text = texts.remove(&place);
        let subsections = match &text {
            Some(_) => gathered.subsections(side, &place.document, number)?,
            None => Vec::new(),
        };
        stops.push(StopJson {
            document: name.document,
            heading: name.heading,
            title,
            status,
            lines: own.map_or(LineRange { start: 0, end: 0 }, |own| own.lines),
            text,
            subsections,
            text_changes,
            code,
            linked_from: None,
        });
    }
    Ok(stops)
}

/// The sections whose own text changed while no code citing them did, still
/// without their citations, and the names of those there is no room for. The
/// ones that are stops had their room as such.
fn uncoded<S: SourceRepo>(
    gathered: &mut Gathered<'_, '_, S>,
) -> Result<(Vec<UncodedJson>, Vec<MoreSectionsJson>)> {
    let (mut sections, mut more) = (Vec::new(), Vec::<MoreSectionsJson>::new());
    let mut room = Room::new(LIST);
    for place in gathered.uncoded() {
        let there =
            !gathered.is_unplaced(&place) || room.take(MARKUP + 2 * gathered.name_size(&place)?);
        let (SectionRefJson { document, heading }, title) = name(gathered, &place)?;
        if there {
            sections.push(UncodedJson {
                document,
                heading,
                title,
                citations: Vec::new(),
                more_citations: 0,
            });
            continue;
        }
        match more.last_mut() {
            Some(last) if last.document == document => last.headings.push(heading),
            _ => more.push(MoreSectionsJson {
                document,
                headings: vec![heading],
            }),
        }
    }
    Ok((sections, more))
}

/// What the citations of the head say of a change.
struct Cited {
    broken: Vec<BrokenJson>,
    /// The lines of the broken ones there is no room for.
    more_broken: Vec<MoreBrokenJson>,
    /// Those of each section that changed without the code citing it.
    citing: Vec<Citing>,
    /// What the search for them found beside them.
    findings: Findings,
}

/// The citations of one section.
#[derive(Clone, Default)]
struct Citing {
    /// Those there is room for.
    shown: Vec<CitingJson>,
    /// How many others there are.
    more: u32,
}

/// Searches the head for citations that are broken and for those of `sections`.
/// The others are not kept: a file may hold a megabyte of them.
fn cited<S: SourceRepo>(
    gathered: &mut Gathered<'_, '_, S>,
    sections: &[UncodedJson],
) -> Result<Cited> {
    let mut wanted: HashMap<&str, HashMap<&str, usize>> = HashMap::new();
    for (at, section) in sections.iter().enumerate() {
        if let Some(heading) = &section.heading {
            let of = wanted.entry(&section.document).or_default();
            of.insert(heading, at);
        }
    }
    let (mut broken, mut more_broken) = (Vec::new(), Vec::<MoreBrokenJson>::new());
    let mut citing = vec![Citing::default(); sections.len()];
    let (mut broken_room, mut citing_room) = (Room::new(LIST), Room::new(LIST));
    let head = gathered.head;
    let findings = head.search(
        |_| true,
        |found| {
            let citation = gathered.head_sections.resolve(found)?;
            let headings = wanted.get(citation.document.as_str());
            if let Some(&section) = headings.and_then(|of| of.get(citation.heading.as_str())) {
                let found = CitingJson {
                    path: citation.path.clone(),
                    line: citation.line,
                    covers: citation.covers.clone(),
                };
                let citing = &mut citing[section];
                if citing_room.take(citing_size(&found)) {
                    citing.shown.push(found);
                } else {
                    citing.more = citing.more.saturating_add(1);
                }
            }
            if citation.broken.is_none() {
                return Ok(());
            }
            if broken_room.take(broken_size(&citation)) {
                let was = gathered.document(Side::Base, &citation.document)?;
                let was = was.and_then(|document| document.find(&citation.heading));
                broken.push(BrokenJson {
                    by_this_range: was.is_some(),
                    citation,
                });
                return Ok(());
            }
            let line = citation.line;
            match more_broken.last_mut() {
                Some(last) if last.path == citation.path => {
                    // One line may hold several.
                    if last.lines.last() != Some(&line) {
                        last.lines.push(line);
                    }
                }
                _ => more_broken.push(MoreBrokenJson {
                    path: citation.path,
                    lines: vec![line],
                }),
            }
            Ok(())
        },
    )?;
    Ok(Cited {
        broken,
        more_broken,
        citing,
        findings,
    })
}

/// The files with lines only a citation of the whole file explains.
fn file_citations<S: SourceRepo>(
    gathered: &mut Gathered<'_, '_, S>,
    files: &[ChangedFile<'_>],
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
                path: files[file].path.to_string(),
                lines,
                sections: places
                    .iter()
                    .map(|place| Ok(name(gathered, place)?.0))
                    .collect::<Result<_>>()?,
            })
        })
        .collect()
}
