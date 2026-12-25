//! [`Gathered`]: the changed lines of a range by the section that explains
//! them, without their text, as far as there is [`room`](crate::room) for
//! them.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;

use rdm_kernel::heading::is_markdown_path;
use rdm_kernel::source::SourceRepo;

use crate::changed::{ChangedFile, WholeFile};
use crate::diff::{Changes, Side, count, lines};
use crate::document::Document;
use crate::error::Result;
use crate::json::{CoversJson, Reason};
use crate::outline::{Covered, LineRange, Outline};
use crate::outlines::{Known, Outlines};
use crate::place::{Analysis, Home, Run, place};
use crate::room::{
    End, LIST, MARKUP, NAMES, NUMBER, NUMBERS, PLACES, Room, covers_size, shortened, spelled,
};
use crate::scan::{Code, Listed, Scan};
use crate::tour_json::{
    AtHead, CitedJson, LinesJson, List, NotAnalysedJson, RunJson, Status, SubsectionJson,
    WholeChange,
};

/// Where a section is in a tour: by document, then as the head has them, one
/// the head no longer has after the last one before it that it still has.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Place {
    pub(crate) document: Rc<str>,
    /// The section of the head, or the one a removed section comes after.
    at: usize,
    /// The section of the base when it was removed, else 0.
    removed: usize,
    /// The heading cited in a document that was not read: nobody knows whether
    /// it has such a section, or where.
    pub(crate) unread: Option<Rc<str>>,
}

/// What the documents say of the section at a [`Place`]. In one that was not
/// read it has no number of its own.
#[derive(Clone, Copy)]
pub(crate) struct Section {
    pub(crate) status: Status,
    /// The side to show it from.
    pub(crate) side: Side,
    /// It, among that side's sections.
    pub(crate) number: usize,
}

/// Consecutive changed lines that belong together.
pub(crate) struct Held {
    /// The file they are in, by its place among the changed ones.
    pub(crate) file: usize,
    pub(crate) side: Side,
    pub(crate) lines: LineRange,
    /// What their text comes to, with their numbers and the name of their
    /// item.
    pub(crate) bytes: usize,
    pub(crate) text: Option<String>,
    item: Option<Rc<str>>,
    no_newline: bool,
}

impl Held {
    /// How many lines they are.
    pub(crate) fn count(&self) -> u32 {
        self.lines.end - self.lines.start + 1
    }

    /// What its text alone comes to.
    pub(crate) fn text_bytes(&self) -> usize {
        let item = self.item.as_ref().map_or(0, |item| item.len());
        let numbers = usize::try_from(self.count()).map_or(usize::MAX, |count| count * NUMBER);
        self.bytes.saturating_sub(numbers.saturating_add(item))
    }

    /// The run as JSON, which its text moves to. A run without its text is
    /// without its item too: thousands of small ones in one item would each
    /// repeat the name.
    pub(crate) fn take(&mut self) -> RunJson {
        let text = self.text.take();
        let item = self.item.as_deref().filter(|_| text.is_some());
        RunJson {
            side: self.side,
            start: self.lines.start,
            end: self.lines.end,
            item: item.map(str::to_string),
            text,
            no_newline: self.no_newline,
        }
    }
}

/// Cited code with a changed line in it.
pub(crate) struct Entry {
    pub(crate) file: usize,
    pub(crate) side: Side,
    pub(crate) at_head: AtHead,
    pub(crate) covered: Covered,
    pub(crate) covers: CoversJson,
    pub(crate) runs: Vec<usize>,
    pub(crate) narrower: u32,
    /// The sections cited, with the citations of each.
    pub(crate) cited: BTreeMap<Place, Vec<CitedJson>>,
}

/// What a tour shows of one section.
#[derive(Default)]
pub(crate) struct Shown {
    /// The changed lines of its own text.
    pub(crate) runs: Vec<usize>,
    /// The changed code citing it, in file order.
    pub(crate) entries: Vec<usize>,
}

/// The changed lines of one item, or of a whole file, no citation explains.
pub(crate) struct Unexplained {
    pub(crate) item: Option<CoversJson>,
    pub(crate) side: Side,
    pub(crate) runs: Vec<usize>,
}

/// What one changed file adds to a tour. Its runs and entries are named by the
/// place they get among all.
#[derive(Default)]
struct Part {
    runs: Vec<Held>,
    entries: Vec<Entry>,
    /// The changed lines of the texts of sections.
    sections: BTreeMap<Place, Vec<usize>>,
    unexplained: Vec<Unexplained>,
    not_analysed: BTreeMap<Reason, Vec<Held>>,
}

/// Where the sections of a document's base are in a tour.
struct Places {
    /// [`Place::at`] and [`Place::removed`] of each section.
    of: Vec<(usize, usize)>,
    /// The sections of the head that the base has.
    kept: HashSet<usize>,
}

impl Places {
    fn new(base: &Document, head: Option<&Document>) -> Places {
        // Headings without a slug are the same when their text is, in order.
        let mut unnamed: HashMap<&str, Vec<usize>> = HashMap::new();
        let headings = head.map_or(&[][..], Document::headings);
        for (at, heading) in headings.iter().enumerate().rev() {
            if heading.slug.is_empty() {
                unnamed.entry(&heading.text).or_default().push(at + 1);
            }
        }
        let mut of = vec![(0, 0)];
        let mut last = 0;
        for (number, heading) in (1..).zip(base.headings()) {
            let same = if heading.slug.is_empty() {
                unnamed.get_mut(heading.text.as_str()).and_then(Vec::pop)
            } else {
                head.and_then(|head| head.find(&heading.slug))
            };
            last = same.unwrap_or(last);
            of.push((last, if same.is_some() { 0 } else { number }));
        }
        let kept = of
            .iter()
            .filter(|(_, removed)| *removed == 0)
            .map(|(at, _)| *at)
            .collect();
        Places { of, kept }
    }
}

/// The changed lines of a range, by the section that explains them.
pub(crate) struct Gathered<'s, 'a, S> {
    base: &'s Scan<'a, S>,
    pub(crate) head: &'s Scan<'a, S>,
    pub(crate) outlines: Outlines<'s, 'a, S>,
    places: HashMap<Rc<str>, Places>,
    pub(crate) runs: Vec<Held>,
    pub(crate) entries: Vec<Entry>,
    pub(crate) shown: BTreeMap<Place, Shown>,
    /// By file.
    pub(crate) unexplained: Vec<(usize, Vec<Unexplained>)>,
    pub(crate) not_analysed: Vec<NotAnalysedJson>,
    /// Where that list ends for the documents without room for their headings,
    /// and for all other files.
    pub(crate) documents_end: End,
    pub(crate) others_end: End,
    /// The files read in part, with the first line not understood.
    pub(crate) partly_parsed: BTreeMap<&'s str, u32>,
    /// What is left for the places of changed lines.
    room: Room,
    /// What is left for the line numbers of files not analysed.
    numbers: Room,
    /// How many files there was no room for.
    pub(crate) unplaced: u32,
    /// The sections the changed code of those cites.
    cited_by_unplaced: HashSet<Place>,
    /// The sections of those that changed.
    changed_unplaced: BTreeSet<Place>,
    /// The documents that changed where it is not known.
    in_doubt: HashSet<&'s str>,
    /// The sections beneath each one of the document last asked about, by
    /// side.
    beneath: HashMap<Side, (String, Vec<Vec<usize>>)>,
}

/// What reading one side of a changed file gave.
enum Read {
    Absent,
    Skipped(Reason),
    Document,
    Code(Box<Cited>),
}

/// An analysed file, with what each of its citations names.
struct Cited {
    code: Code,
    /// Where the section of each citation is; `None` for a broken one.
    places: Vec<Option<Place>>,
    /// What the others cover.
    covered: HashSet<Covered>,
}

/// The lines of one side of a changed file.
struct Lines {
    starts: Vec<usize>,
    /// Whether the last line has no line feed.
    open: bool,
}

impl Lines {
    fn new(content: &[u8]) -> Lines {
        Lines {
            starts: line_starts(content),
            open: content.last().is_some_and(|last| *last != b'\n'),
        }
    }
}

/// The byte each line of `content` starts at, and where the last one ends.
fn line_starts(content: &[u8]) -> Vec<usize> {
    let mut starts = vec![0];
    let mut at = 0;
    for line in lines(content) {
        at += line.len();
        starts.push(at);
    }
    starts
}

/// The bytes of `lines` in a file whose lines start at `starts`.
fn bytes(starts: &[usize], lines: LineRange) -> std::ops::Range<usize> {
    let at = |line: u32| starts[usize::try_from(line).unwrap_or(usize::MAX)];
    at(lines.start - 1)..at(lines.end)
}

/// The lines of what `covered` is in `outline`.
fn lines_of(outline: &Outline, covered: Covered) -> LineRange {
    match covered {
        Covered::File => LineRange {
            start: 1,
            end: outline.line_count(),
        },
        Covered::Item(item) => outline.items()[item].lines,
    }
}

/// What `covered` is in `outline`, that of the file at `path`.
fn covers(outline: &Outline, covered: Covered, path: &str) -> CoversJson {
    let (kind, name) = match covered {
        Covered::File => ("file", path),
        Covered::Item(item) => {
            let item = &outline.items()[item];
            (item.kind.as_str(), item.name.as_str())
        }
    };
    CoversJson {
        kind: kind.to_string(),
        name: name.to_string(),
        lines: lines_of(outline, covered),
    }
}

impl<'s, 'a, S: SourceRepo> Gathered<'s, 'a, S> {
    /// Nothing yet of the change from `base` to `head`, in which `whole_files`
    /// changed as a whole.
    pub(crate) fn new(
        base: &'s Scan<'a, S>,
        head: &'s Scan<'a, S>,
        whole_files: &[WholeFile<'s>],
    ) -> Gathered<'s, 'a, S> {
        // docs/specs/plan-data/tour-contents.md#the-stops
        // Nobody compared their lines, so any of their sections may be another.
        let in_doubt = whole_files
            .iter()
            .filter(|file| matches!(file.change, WholeChange::Binary | WholeChange::Unknown));
        Gathered {
            base,
            head,
            outlines: Outlines::new(base, head),
            places: HashMap::new(),
            runs: Vec::new(),
            entries: Vec::new(),
            shown: BTreeMap::new(),
            unexplained: Vec::new(),
            not_analysed: Vec::new(),
            documents_end: End::new(List::NotAnalysed, NAMES).only(Reason::TooManyHeadings),
            others_end: End::new(List::NotAnalysed, NAMES),
            partly_parsed: BTreeMap::new(),
            room: Room::new(PLACES),
            numbers: Room::new(LIST),
            unplaced: 0,
            cited_by_unplaced: HashSet::new(),
            changed_unplaced: BTreeSet::new(),
            in_doubt: in_doubt.map(|file| file.path).collect(),
            beneath: HashMap::new(),
        }
    }

    fn scan(&self, side: Side) -> &'s Scan<'a, S> {
        match side {
            Side::Base => self.base,
            Side::Head => self.head,
        }
    }

    /// The document at `path` on `side`, when it was read.
    pub(crate) fn document(&mut self, side: Side, path: &str) -> Result<Option<&Document>> {
        Ok(self.outlines.of(side, path)?.held())
    }

    /// Where the sections of the base's document at `path` are.
    fn places(&mut self, path: &str) -> Result<&Places> {
        if !self.places.contains_key(path) {
            self.outlines.of(Side::Base, path)?;
            let side = |side| self.outlines.known(side, path).held();
            let places = match side(Side::Base) {
                // Both sides of it were read, or the head has none.
                Some(base) => Places::new(base, side(Side::Head)),
                None => Places {
                    of: Vec::new(),
                    kept: HashSet::new(),
                },
            };
            self.places.insert(self.outlines.path(path), places);
        }
        Ok(&self.places[path])
    }

    /// Where section `number` of the document at `path` on `side` is.
    fn place(&mut self, side: Side, path: &Rc<str>, number: usize) -> Result<Place> {
        let (at, removed) = match side {
            Side::Base => self.places(path)?.of[number],
            Side::Head => (number, 0),
        };
        Ok(Place {
            document: Rc::clone(path),
            at,
            removed,
            unread: None,
        })
    }

    /// Where the section a citation names is: the head's, or for a citation
    /// at the base also one this range removed. In a document that was not read
    /// it has a place too, as it may be there.
    fn cited_place(&mut self, side: Side, path: &str, slug: &str) -> Result<Option<Place>> {
        for from in [Side::Head, Side::Base] {
            if from == Side::Base && side == Side::Head {
                break;
            }
            let found = match self.outlines.of(from, path)? {
                Known::Missing => None,
                Known::Held(document) => document.find(slug),
                Known::LeftOut(_) => {
                    return Ok(Some(Place {
                        document: self.outlines.path(path),
                        at: 0,
                        removed: 0,
                        unread: Some(slug.into()),
                    }));
                }
            };
            if let Some(number) = found {
                let path = self.outlines.path(path);
                return self.place(from, &path, number).map(Some);
            }
        }
        Ok(None)
    }

    /// The section at `place`.
    pub(crate) fn section(&mut self, place: &Place) -> Result<Section> {
        let Place {
            document,
            at,
            removed,
            unread,
        } = place;
        // docs/specs/plan-data/tour-contents.md#the-stops
        // Of a section in a document that was not read nothing is claimed, not
        // even that it is there.
        if unread.is_some() {
            return Ok(Section {
                status: Status::NotRead,
                side: Side::Head,
                number: 0,
            });
        }
        if *removed > 0 {
            return Ok(Section {
                status: Status::Removed,
                side: Side::Base,
                number: *removed,
            });
        }
        // The text above the first heading is there when it has a line.
        let there =
            |document: Option<&Document>| document.is_some_and(|it| it.own_text(*at).is_some());
        let is = there(self.document(Side::Head, document)?);
        let was = match at {
            0 => there(self.document(Side::Base, document)?),
            at => self.places(document)?.kept.contains(at),
        };
        let changed = || {
            let shown = self.shown.get(place);
            shown.is_some_and(|shown| !shown.runs.is_empty())
                || self.changed_unplaced.contains(place)
        };
        Ok(Section {
            status: match (was, is) {
                (_, false) => Status::Removed,
                (false, true) => Status::Added,
                (true, true) if changed() => Status::Changed,
                (true, true) if self.in_doubt.contains(&**document) => Status::Unknown,
                (true, true) => Status::Unchanged,
            },
            side: if is { Side::Head } else { Side::Base },
            number: *at,
        })
    }

    /// Whether the section at `place` changed and there is no room for where.
    pub(crate) fn is_unplaced(&self, place: &Place) -> bool {
        self.changed_unplaced.contains(place)
    }

    /// The sections that changed while no code citing them did, in order.
    pub(crate) fn uncoded(&self) -> Vec<Place> {
        let changed = |shown: &Shown| !shown.runs.is_empty();
        let coded = |place: &Place| {
            let shown = self.shown.get(place);
            shown.is_some_and(|shown| !shown.entries.is_empty())
                || self.cited_by_unplaced.contains(place)
        };
        let placed = self.shown.iter().filter(|(_, shown)| changed(shown));
        let mut places: Vec<Place> = placed
            .map(|(place, _)| place)
            .chain(&self.changed_unplaced)
            .filter(|place| !coded(place))
            .cloned()
            .collect();
        places.sort_unstable();
        places
    }

    /// Analyses one side of `file`, whose content is `content`.
    fn read(&mut self, side: Side, file: &ChangedFile, content: Option<&[u8]>) -> Result<Read> {
        let Some(content) = content else {
            return Ok(Read::Absent);
        };
        if !file.named {
            return Ok(Read::Skipped(Reason::NameNotText));
        }
        if file.symlink {
            return Ok(Read::Skipped(Reason::Symlink));
        }
        if is_markdown_path(file.path) {
            return Ok(match self.outlines.of(side, file.path)? {
                Known::Missing => Read::Skipped(Reason::Markdown),
                Known::LeftOut(reason) => Read::Skipped(reason),
                Known::Held(_) if std::str::from_utf8(content).is_err() => {
                    Read::Skipped(Reason::NotText)
                }
                Known::Held(_) => Read::Document,
            });
        }
        let code = match self.scan(side).code(file.path, content)? {
            Ok(code) => code,
            Err(reason) => return Ok(Read::Skipped(reason)),
        };
        let places: Vec<Option<Place>> = code
            .found
            .iter()
            .map(|found| {
                let citation = &found.citation;
                self.cited_place(side, &citation.document, &citation.heading)
            })
            .collect::<Result<_>>()?;
        let covered = code
            .found
            .iter()
            .zip(&places)
            .filter(|(_, place)| place.is_some())
            .map(|(found, _)| found.covered)
            .collect();
        Ok(Read::Code(Box::new(Cited {
            code,
            places,
            covered,
        })))
    }

    /// Adds every changed line of `file`, the one at `at`; those between its
    /// first and its last one too unless `exact`.
    pub(crate) fn add(&mut self, at: usize, file: &ChangedFile<'s>, exact: bool) -> Result<()> {
        let content = |side, listed: Option<&Listed>| -> Result<_> {
            let content = listed.map(|listed| self.scan(side).content_of(file.path, listed));
            let content = content.transpose()?.flatten();
            Ok(content.map(|content| content.bytes))
        };
        let base = content(Side::Base, file.base)?;
        let head = content(Side::Head, file.head)?;
        let changes = match (&base, &head) {
            (Some(base), Some(head)) => Changes::between(base, head, exact),
            (Some(base), None) => Changes::deletion(count(base)),
            (None, Some(head)) => Changes::addition(count(head)),
            (None, None) => return Ok(()),
        };
        let base_read = self.read(Side::Base, file, base.as_deref())?;
        let head_read = self.read(Side::Head, file, head.as_deref())?;
        let placement = place(
            &changes,
            &analysis(&base_read, self.outlines.known(Side::Base, file.path)),
            &analysis(&head_read, self.outlines.known(Side::Head, file.path)),
        );
        let lines = [&base, &head].map(|side| Lines::new(side.as_deref().unwrap_or_default()));
        let read = |side| match side {
            Side::Base => &base_read,
            Side::Head => &head_read,
        };
        let outline = |side| match read(side) {
            Read::Code(cited) => Some(&cited.code.outline),
            _ => None,
        };

        // The head's line, when both sides have one.
        for side in [Side::Base, Side::Head] {
            if let Some(line) = outline(side).and_then(Outline::first_error) {
                self.partly_parsed.insert(file.path, line);
            }
        }

        // docs/specs/plan-data/tour-contents.md#the-stops
        // Only a head that was read whole tells that an item is not in it.
        let not_at_head = match &head_read {
            Read::Absent => AtHead::Gone,
            Read::Code(cited) if cited.code.outline.first_error().is_none() => AtHead::Gone,
            _ => AtHead::Unknown,
        };
        let mut covering = placement.covering;
        covering.sort_by_key(|found| {
            let lines = outline(found.side).map(|outline| lines_of(outline, found.covers));
            (
                lines.map(|lines| (lines.start, Reverse(lines.end))),
                found.side,
            )
        });
        let mut part = Part::default();
        let mut entries: HashMap<(Side, Covered), usize> = HashMap::new();
        for found in covering {
            let Some(outline) = outline(found.side) else {
                continue;
            };
            entries.insert((found.side, found.covers), part.entries.len());
            part.entries.push(Entry {
                file: at,
                side: found.side,
                at_head: match found.side {
                    Side::Head => AtHead::There,
                    Side::Base => not_at_head,
                },
                covered: found.covers,
                covers: covers(outline, found.covers, file.path),
                runs: Vec::new(),
                narrower: found.narrower,
                cited: BTreeMap::new(),
            });
        }
        for side in [Side::Base, Side::Head] {
            let Read::Code(cited) = read(side) else {
                continue;
            };
            for (found, place) in cited.code.found.iter().zip(&cited.places) {
                let entry = entries.get(&(side, found.covered));
                if let (Some(place), Some(&entry)) = (place, entry) {
                    let cited = &mut part.entries[entry].cited;
                    cited.entry(place.clone()).or_default().push(CitedJson {
                        line: found.citation.line,
                        text: found.citation.text.to_string(),
                    });
                }
            }
        }

        // docs/specs/plan-data/tour-contents.md#added-and-deleted-files
        // A file only one side has is one entry there, named as the file. Its
        // lines come from `place` without their items, so they are one group.
        let whole = [&base_read, &head_read]
            .iter()
            .any(|read| matches!(read, Read::Absent));
        let mut items: HashMap<(Side, Option<usize>), usize> = HashMap::new();
        let mut names: HashMap<(Side, usize), Rc<str>> = HashMap::new();
        let document = self.outlines.path(file.path);
        for found in placement.runs {
            let Run {
                side, home, item, ..
            } = found;
            let of = &lines[usize::from(side == Side::Head)];
            let item_of = |item: usize| outline(side).map(|outline| &outline.items()[item]);
            let item_there = item.and_then(item_of);
            let name = match (home, item, item_there) {
                (Home::Cited(_, Covered::File), Some(number), Some(item)) => {
                    let name = names.entry((side, number));
                    Some(Rc::clone(
                        name.or_insert_with(|| shortened(&item.name).into()),
                    ))
                }
                _ => None,
            };
            let named = name.as_ref().map_or(0, |name| name.len());
            let mut held = Held {
                file: at,
                side,
                lines: found.lines,
                bytes: bytes(&of.starts, found.lines).len() + named,
                text: None,
                item: name,
                no_newline: of.open && usize::try_from(found.lines.end) == Ok(of.starts.len() - 1),
            };
            held.bytes += NUMBER * usize::try_from(held.count()).unwrap_or(usize::MAX / NUMBER);
            let run = self.runs.len() + part.runs.len();
            match home {
                Home::NotAnalysed(reason) => {
                    part.not_analysed.entry(reason).or_default().push(held);
                    continue;
                }
                Home::Section(number) => {
                    let place = self.place(side, &document, number)?;
                    part.sections.entry(place).or_default().push(run);
                }
                Home::Cited(side, covered) => {
                    part.entries[entries[&(side, covered)]].runs.push(run);
                }
                Home::Unexplained => {
                    let group = *items.entry((side, item)).or_insert_with(|| {
                        part.unexplained.push(Unexplained {
                            item: if whole {
                                outline(side)
                                    .map(|outline| covers(outline, Covered::File, file.path))
                            } else {
                                item_there.map(|item| CoversJson {
                                    kind: item.kind.clone(),
                                    name: shortened(&item.name),
                                    lines: item.lines,
                                })
                            },
                            side,
                            runs: Vec::new(),
                        });
                        part.unexplained.len() - 1
                    });
                    part.unexplained[group].runs.push(run);
                }
            }
            part.runs.push(held);
        }
        self.accept(at, file.path, part)
    }

    /// Adds `part`, that of the file at `path`. When there is no room for its
    /// places, the file is one of those not analysed: its lines are counted
    /// there, and nowhere else.
    fn accept(&mut self, at: usize, path: &'s str, mut part: Part) -> Result<()> {
        if !part.not_analysed.is_empty() && is_markdown_path(path) {
            self.in_doubt.insert(path);
        }
        let size = self.size(path, &part)?;
        if self.room.take(size) {
            for (entry, found) in (self.entries.len()..).zip(&part.entries) {
                for place in found.cited.keys() {
                    let shown = self.shown.entry(place.clone()).or_default();
                    shown.entries.push(entry);
                }
            }
            for (place, runs) in part.sections {
                self.shown.entry(place).or_default().runs.extend(runs);
            }
            if !part.unexplained.is_empty() {
                self.unexplained.push((at, part.unexplained));
            }
            self.entries.append(&mut part.entries);
            self.runs.append(&mut part.runs);
        } else {
            self.unplaced += 1;
            let entries = part.entries.into_iter();
            let cited = entries.flat_map(|entry| entry.cited.into_keys());
            self.cited_by_unplaced.extend(cited);
            self.changed_unplaced.extend(part.sections.into_keys());
            part.not_analysed.insert(Reason::TooManyChanges, part.runs);
        }
        // docs/specs/plan-data/tour-bounds.md#names
        // A file is listed with all its reasons or left out and
        // counted once, so that the number left out is one of files. The other
        // files cannot use up the room of the documents without room for their
        // headings. Such a document has no other reason, on neither side.
        let reasons = part.not_analysed.len();
        let end = match part.not_analysed.contains_key(&Reason::TooManyHeadings) {
            true => &mut self.documents_end,
            false => &mut self.others_end,
        };
        if reasons > 0 && !end.takes(reasons * (MARKUP + spelled(path))) {
            let lines = part.not_analysed.values().flatten().map(Held::count);
            end.leave_out(path, 1, lines.sum());
            return Ok(());
        }
        for (reason, mut runs) in part.not_analysed {
            self.not_analysed.push(NotAnalysedJson {
                path: path.to_string(),
                reason,
                lines: runs.iter().map(Held::count).sum(),
                changes: if self.numbers.take(NUMBERS * runs.len()) {
                    runs.iter_mut().map(Held::take).collect()
                } else {
                    Vec::new()
                },
            });
        }
        Ok(())
    }

    /// What `part`, that of the file at `path`, comes to without its text. The
    /// factors are how often a name is on the page or in JSON at most.
    fn size(&mut self, path: &str, part: &Part) -> Result<usize> {
        let path = spelled(path);
        let mut size = part.runs.len() * (MARKUP + path);
        for Unexplained { item, .. } in &part.unexplained {
            size += MARKUP + 2 * path + item.as_ref().map_or(0, covers_size);
        }
        let mut stops: BTreeSet<&Place> = part.sections.keys().collect();
        for entry in &part.entries {
            for (place, citations) in &entry.cited {
                stops.insert(place);
                let texts = citations.iter().map(|citation| spelled(&citation.text));
                size += citations.len() * (MARKUP + path) + texts.sum::<usize>();
                size += 2 * MARKUP + 3 * path + covers_size(&entry.covers);
                size += 2 * self.name_size(place)?;
            }
        }
        for place in stops {
            if !self.shown.contains_key(place) {
                size += 3 * MARKUP + 5 * self.name_size(place)?;
            }
        }
        Ok(size)
    }

    /// What the name of the section at `place` comes to, with its heading.
    pub(crate) fn name_size(&mut self, place: &Place) -> Result<usize> {
        let Section { side, number, .. } = self.section(place)?;
        let heading = self
            .document(side, &place.document)?
            .and_then(|document| document.heading(number));
        let heading = match &place.unread {
            Some(slug) => spelled(slug),
            None => heading.map_or(0, |heading| spelled(&heading.slug) + spelled(&heading.text)),
        };
        Ok(spelled(&place.document) + heading)
    }

    /// The sections directly beneath section `number` of the document at
    /// `path` on `side`.
    pub(crate) fn subsections(
        &mut self,
        side: Side,
        path: &str,
        number: usize,
    ) -> Result<Vec<SubsectionJson>> {
        let known = self.beneath.get(&side).is_some_and(|(of, _)| of == path);
        if !known {
            let document = self.document(side, path)?;
            let beneath = document.map_or(Vec::new(), Document::subsections);
            self.beneath.insert(side, (path.to_string(), beneath));
        }
        let numbers = self.beneath[&side].1.get(number).cloned();
        let Some(document) = self.document(side, path)? else {
            return Ok(Vec::new());
        };
        Ok(numbers
            .unwrap_or_default()
            .into_iter()
            .filter_map(|number| document.heading(number))
            .map(|heading| SubsectionJson {
                heading: heading.slug.clone(),
                title: heading.text.clone(),
            })
            .collect())
    }

    /// The text of the sections `wanted` of the document at `path` on `side`,
    /// without the lines `changed`, which are in the order of the file.
    pub(crate) fn section_texts(
        &mut self,
        side: Side,
        path: &str,
        wanted: &HashSet<usize>,
        changed: &[LineRange],
    ) -> Result<HashMap<usize, Vec<LinesJson>>> {
        let content = self.scan(side).content(path)?.unwrap_or_default();
        let by_line = match self.document(side, path)? {
            Some(document) => document.sections_by_line(),
            None => Vec::new(),
        };
        let mut texts: HashMap<usize, Vec<LinesJson>> = HashMap::new();
        let text = String::from_utf8_lossy(&content);
        let mut changed = changed.iter().peekable();
        for ((number, section), line) in (1..).zip(&by_line).zip(text.split_inclusive('\n')) {
            while changed.next_if(|lines| lines.end < number).is_some() {}
            // docs/specs/plan-data/tour-output.md#a-stop
            // A changed line is in its run and nowhere else.
            let is_changed = changed.peek().is_some_and(|lines| lines.start <= number);
            if is_changed || !wanted.contains(section) {
                continue;
            }
            let pieces = texts.entry(*section).or_default();
            match pieces.last_mut() {
                Some(last) if last.end + 1 == number => {
                    last.end = number;
                    last.text.push_str(line);
                }
                _ => pieces.push(LinesJson {
                    start: number,
                    end: number,
                    text: line.to_string(),
                }),
            }
        }
        Ok(texts)
    }

    /// Reads the text of `runs`, all of one side of the file at `path`.
    pub(crate) fn run_texts(&mut self, side: Side, path: &str, runs: &[usize]) -> Result<()> {
        let content = self.scan(side).content(path)?.unwrap_or_default();
        let starts = line_starts(&content);
        for &run in runs {
            let run = &mut self.runs[run];
            let text = &content[bytes(&starts, run.lines)];
            run.text = Some(String::from_utf8_lossy(text).into_owned());
        }
        Ok(())
    }
}

/// `read` for its lines to be placed; `document` is what is known of the file as
/// one.
fn analysis<'r>(read: &'r Read, document: Known<'r>) -> Analysis<'r> {
    match read {
        Read::Absent => Analysis::Absent,
        Read::Skipped(reason) => Analysis::NotAnalysed(*reason),
        Read::Document => document.held().map_or(Analysis::Absent, Analysis::Document),
        Read::Code(cited) => Analysis::Code(&cited.code.outline, &cited.covered),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_removed_section_comes_after_the_last_one_that_is_left() {
        let base = Document::new("# A\n# Gone\n# Gone too\n# !!!\n# B\n# ???\n");
        let head = Document::new("# New\n# A\n# B\n# !!!\n");
        let places = Places::new(&base, Some(&head));
        assert_eq!(
            places.of,
            [(0, 0), (2, 0), (2, 2), (2, 3), (4, 0), (3, 0), (3, 6)]
        );
        assert_eq!(places.kept, HashSet::from([0, 2, 3, 4]));
        let none = Places::new(&base, None);
        assert_eq!(none.of[3], (0, 3));
    }
}
